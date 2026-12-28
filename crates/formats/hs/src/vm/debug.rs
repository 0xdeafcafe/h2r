//! Holding script threads at calls, and stepping them
//! (docs/formats/hs/hs_vm.md, "Stops and steps").
//!
//! A thread is held before a call runs for the first time: its frame is
//! pushed and its first-entry flag is still set. The scheduler leaves the
//! flag, sets the thread due on the next tick and finds it unstarted again,
//! until it is let go.
//!
//! What is stopped on and who is held live in a [`Debugger`], outside the
//! VM's state: the canonical bytes ([`super::VmState`]) never carry them,
//! and a VM rebuilt from those bytes finds them again. A held entry counts
//! only while its thread still stands where it was held.
use super::thread::{Category, DORMANT, FINISHED, FIRST_ENTRY, Thread};
use super::{Native, Vm};
use crate::{Datum, Node};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// Stop before the call `datum` starts. `script` is the index of the script
/// whose text the call is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stop {
    pub script: u16,
    pub datum: Datum,
}

/// How a held thread is let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Run to the next stop.
    On,
    /// Hold at the next call no deeper than this one: the next statement.
    Over,
    /// Hold at the very next call.
    In,
    /// Hold at the calling frame's next call, once the call around this one
    /// has returned.
    Out,
}

/// A thread held before the call `datum` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub thread: usize,
    /// The thread's own script.
    pub script: Option<u16>,
    pub datum: Datum,
}

/// Where a thread stands in its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// The innermost call that is waiting: the held call, or the call the
    /// thread sleeps in.
    pub datum: Datum,
    /// The script whose text `datum` is in.
    pub within: u16,
}

/// A thread and a frame of it: the slot's salt, the frame count and the top
/// frame's call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct At {
    salt: u16,
    depth: usize,
    datum: Datum,
}

/// A thread that was let go.
#[derive(Debug, Clone, Copy)]
struct Going {
    salt: u16,
    /// The call it was held at, to be let through once.
    pass: Option<At>,
    /// Hold at the next call with at most this many frames (0: none).
    limit: usize,
}

#[derive(Debug, Default)]
struct State {
    stops: BTreeMap<u32, u16>,
    held: BTreeMap<usize, At>,
    going: BTreeMap<usize, Going>,
}

#[derive(Debug, Default)]
struct Shared {
    /// Anything is in `state`: the one load a call costs otherwise.
    armed: AtomicBool,
    hits: AtomicU64,
    state: Mutex<State>,
}

/// Stops, held threads and steps. Clones share them.
#[derive(Debug, Clone, Default)]
pub struct Debugger(Arc<Shared>);

static LIVE: OnceLock<Debugger> = OnceLock::new();

impl Debugger {
    pub fn new() -> Self {
        Self::default()
    }

    /// The process's debugger: the one a VM with none of its own
    /// ([`Vm::set_debugger`]) obeys once something has asked for it. A
    /// running game's tools use it, so it outlives the VM a restore makes.
    pub fn live() -> &'static Debugger {
        LIVE.get_or_init(Self::new)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn arm(&self, s: &State) {
        let armed = !s.stops.is_empty() || !s.held.is_empty() || !s.going.is_empty();
        self.0.armed.store(armed, Ordering::Release);
    }

    /// Replace the whole set of stops. Held threads stay held.
    pub fn set_stops(&self, stops: impl IntoIterator<Item = Stop>) {
        let mut s = self.lock();
        s.stops = stops.into_iter().map(|b| (b.datum.0, b.script)).collect();
        self.arm(&s);
    }

    pub fn stops(&self) -> Vec<Stop> {
        self.lock()
            .stops
            .iter()
            .map(|(&datum, &script)| Stop { script, datum: Datum(datum) })
            .collect()
    }

    /// How many times a thread has become held, ever. A change says one has.
    pub fn hits(&self) -> u64 {
        self.0.hits.load(Ordering::Acquire)
    }

    /// Let go the thread in slot `thread`, or every held thread. Answers how
    /// many were let go.
    pub fn step(&self, thread: Option<usize>, how: Step) -> usize {
        let mut s = self.lock();
        let slots: Vec<usize> = match thread {
            Some(t) => s.held.contains_key(&t).then_some(t).into_iter().collect(),
            None => s.held.keys().copied().collect(),
        };
        for &t in &slots {
            let Some(at) = s.held.remove(&t) else { continue };
            let limit = match how {
                Step::On => 0,
                Step::Over => at.depth,
                Step::In => usize::MAX,
                Step::Out => at.depth - 1,
            };
            s.going.insert(t, Going { salt: at.salt, pass: Some(at), limit });
        }
        self.arm(&s);
        slots.len()
    }

    /// Drop every stop, held thread and step.
    pub fn clear(&self) {
        let mut s = self.lock();
        *s = State::default();
        self.arm(&s);
    }

    pub(super) fn forget(&self, thread: usize) {
        let mut s = self.lock();
        s.held.remove(&thread);
        s.going.remove(&thread);
        self.arm(&s);
    }

    /// Whether the thread in slot `t`, about to start the call `at` names,
    /// is to be held there.
    fn holds(&self, t: usize, at: At) -> bool {
        if !self.0.armed.load(Ordering::Acquire) {
            return false;
        }
        let mut s = self.lock();
        if s.held.remove(&t) == Some(at) {
            s.held.insert(t, at);
            return true;
        }
        let mut limit = 0;
        if let Some(going) = s.going.get_mut(&t) {
            if going.salt == at.salt {
                limit = going.limit;
                if going.pass.take() == Some(at) {
                    self.arm(&s);
                    return false;
                }
            } else {
                s.going.remove(&t);
            }
        }
        let hold = s.stops.contains_key(&at.datum.0) || at.depth <= limit;
        if hold {
            s.going.remove(&t);
            s.held.insert(t, at);
            self.0.hits.fetch_add(1, Ordering::AcqRel);
        }
        self.arm(&s);
        hold
    }
}

fn standing(t: &Thread) -> At {
    At {
        salt: t.salt,
        depth: t.frames.len(),
        datum: t.frames.last().map_or(Datum::NULL, |f| f.expr),
    }
}

impl Vm<'_> {
    /// Obey `debugger` in place of [`Debugger::live`].
    pub fn set_debugger(&mut self, debugger: Debugger) {
        self.debugger = Some(debugger);
    }

    /// The debugger this VM obeys, if any.
    pub fn debugger(&self) -> Option<&Debugger> {
        self.debugger.as_ref().or_else(|| LIVE.get())
    }

    /// Host control moved the thread in `slot`: it is held no longer.
    pub(super) fn forget_held(&self, slot: usize) {
        if let Some(debugger) = self.debugger() {
            debugger.forget(slot);
        }
    }

    /// Whether the top call of thread `t`, not yet started, is to be held.
    /// Only the map's script threads and command threads are: the others'
    /// callers read a result when the pass ends.
    pub(super) fn holds(&self, t: usize) -> bool {
        let Some(debugger) = self.debugger() else { return false };
        let Some(thread) = self.thread(t) else { return false };
        matches!(thread.category, Category::Script | Category::External)
            && debugger.holds(t, standing(thread))
    }

    /// Whether the thread in `slot` is held where it stands.
    pub fn is_held(&self, slot: usize) -> bool {
        let Some(debugger) = self.debugger() else { return false };
        if !debugger.0.armed.load(Ordering::Acquire) {
            return false;
        }
        let Some(thread) = self.thread(slot) else { return false };
        thread.flags & FIRST_ENTRY != 0 && debugger.lock().held.get(&slot) == Some(&standing(thread))
    }

    /// The held threads, in slot order.
    pub fn held(&self) -> Vec<Held> {
        self.threads()
            .filter(|&(slot, _)| self.is_held(slot))
            .map(|(slot, t)| Held { thread: slot, script: t.script, datum: standing(t).datum })
            .collect()
    }

    /// Where the thread in `slot` stands. `None` for a thread that is
    /// finished, dormant or in no call.
    pub fn position(&self, slot: usize) -> Option<Position> {
        let t = self.thread(slot)?;
        if matches!(t.wake, FINISHED | DORMANT) || t.frames.len() < 2 {
            return None;
        }
        let top = t.frames.len() - 1;
        // A call that was pushed and not started is its caller waiting (a
        // `sleep_until` between two looks at its condition), unless the
        // thread is held before it.
        let index = if t.flags & FIRST_ENTRY != 0 && top >= 2 && !self.is_held(slot) {
            top - 1
        } else {
            top
        };
        let mut datum = t.frames[index].expr;
        let mut below = index;
        // `sleep` returns before the thread yields, leaving `begin` on top:
        // the statement before the next one is the one waiting.
        if index == top
            && t.flags & FIRST_ENTRY == 0
            && let Some(done) = self.last_statement(datum, Datum(t.frames[index].local(0).0))
        {
            datum = done;
            below = index + 1;
        }
        let within = t.frames[..below]
            .iter()
            .rev()
            .filter_map(|f| self.scenario().node(f.expr).ok())
            .find(|n| n.script_call())
            .map(|n| n.opcode)
            .or(t.script)?;
        Some(Position { datum, within })
    }

    /// The call a `begin` at `expr` ran last, when `next` is the statement
    /// it runs after it.
    fn last_statement(&self, expr: Datum, next: Datum) -> Option<Datum> {
        let node = |d: Datum| -> Option<Node> { self.scenario().node(d).ok().copied() };
        let call = node(expr)?;
        let builtin = !call.script_call()
            && self.catalog().function(call.opcode).is_ok_and(|f| {
                Native::at(f.evaluate) == Some(Native::Begin)
            });
        if !builtin {
            return None;
        }
        let mut at = node(Datum(call.data))?.next;
        for _ in 0..self.scenario().nodes().len() {
            if at == Datum::NULL || at == next {
                return None;
            }
            let child = node(at)?;
            if child.next == next {
                return (!child.atom()).then_some(at);
            }
            at = child.next;
        }
        None
    }
}
