//! Halo's contact listener, and the manager's removal ([`removal`]),
//! resumed across the guest calls their activity holds make (docs/engine/sim-havok/havok-convex.md, "Halo's contact
//! callback"). The effect code the holds call (`0x00177260`, `0x0018a6c0`,
//! `0x00175fa0`, `0x00189650`, `0x0017b030`, `0x002284c0`, `0x00227af0`)
//! is not ported here, so each is a call into the guest at retail's stack
//! ([`commit::Step::Guest`]), and the listener continues after it.
//!
//! A Rust function cannot stop in the middle, so the listener is run again
//! from its start after each call and replays up to it:
//!
//! ```text
//! run 1:  reads seg 0 live ─ call 0 (new: stack stored, stop)
//! run 2:  reads seg 0 recorded ─ call 0 (eax 0, writes dropped)
//!         reads seg 1 live ─ call 1 (new: stop)
//! run 3:  seg 0, call 0, seg 1 recorded ─ call 1 (eax 1) ─ seg 2 live ─ done
//! ```
//!
//! [`Replay`] serves each finished stretch's base reads as the guest's
//! memory held them then ([`commit::Resume::segments`]); [`Guest`]
//! answers each finished call with its eax ([`commit::Resume::answers`])
//! and drops the stretch's writes, which the guest's memory already holds,
//! and stores the next call's stack. The listener reads and writes the
//! same words in the same order each run, so the replay is exact; a word a
//! replay asks for that the stretch did not read is [`Fallback::Memory`].
use super::activity_hold::{Calls, Frame};
use super::{Fallback, Fpu, put_word};
use crate::commit::{self, GuestCall};
use crate::mem::{Journal, Words};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// The listener's view of the guest's memory: recorded stretches first,
/// then the live journal, whose base reads it records.
pub struct Replay<'r, 'w> {
    live: &'r Journal<'w>,
    segments: &'r [BTreeMap<u32, u32>],
    index: Cell<usize>,
    seen: RefCell<BTreeMap<u32, u32>>,
}

impl<'r, 'w> Replay<'r, 'w> {
    pub fn new(live: &'r Journal<'w>, segments: &'r [BTreeMap<u32, u32>]) -> Self {
        Self { live, segments, index: Cell::new(0), seen: RefCell::new(BTreeMap::new()) }
    }

    /// The stretch after the next call.
    fn next(&self) {
        self.index.set(self.index.get() + 1);
    }

    /// The live stretch's base reads.
    pub fn seen(self) -> BTreeMap<u32, u32> {
        self.seen.into_inner()
    }
}

impl Words for Replay<'_, '_> {
    fn get(&self, addr: u32) -> Option<u32> {
        if let Some(segment) = self.segments.get(self.index.get()) {
            return segment.get(&addr).copied();
        }
        let v = self.live.get(addr)?;
        self.seen.borrow_mut().entry(addr).or_insert(v);
        Some(v)
    }
}

/// The holds' calls out as guest calls: each finished one answered from
/// `answers`, the first new one stored on the stack [`Calls::site`] named
/// and kept in [`Guest::pending`], the listener then refused with the
/// callee's address. A call with no site (an entry without the `_at`
/// stack) is refused the same way, with nothing pending.
pub struct Guest<'g, 'r, 'w> {
    replay: &'g Replay<'r, 'w>,
    answers: &'g [u32],
    made: usize,
    site: Option<(u32, u32)>,
    pub pending: Option<GuestCall>,
}

impl<'g, 'r, 'w> Guest<'g, 'r, 'w> {
    pub fn new(replay: &'g Replay<'r, 'w>, answers: &'g [u32]) -> Self {
        Self { replay, answers, made: 0, site: None, pending: None }
    }

    /// One call out: replayed, or stored and stopped at. `frame` is the
    /// hold's when the callee takes pointers into it: flushed to the guest
    /// before a new call, read back after a replayed one.
    fn call(&mut self, j: &mut Journal, frame: Option<&mut Frame>, mut c: GuestCall, args: &[u32]) -> Result<u32, Fallback> {
        let site = self.site.take();
        if self.pending.is_some() {
            return Err(Fallback::Virtual(c.target));
        }
        let n = self.made;
        self.made += 1;
        if let Some(&eax) = self.answers.get(n) {
            j.discard();
            self.replay.next();
            if let Some(f) = frame {
                f.reload(j)?;
            }
            return Ok(eax);
        }
        let Some((esp, ret)) = site else {
            return Err(Fallback::Virtual(c.target));
        };
        if let Some(f) = frame {
            f.flush(j)?;
        }
        put_word(j, esp, ret)?;
        for (i, &a) in args.iter().enumerate() {
            put_word(j, esp.wrapping_add(4 + 4 * i as u32), a)?;
        }
        c.esp = esp;
        c.ret = ret;
        c.pop = 4 * args.len() as u32;
        self.pending = Some(c);
        Err(Fallback::Virtual(c.target))
    }
}

impl Calls for Guest<'_, '_, '_> {
    fn site(&mut self, esp: u32, ret: u32) {
        self.site = Some((esp, ret));
    }

    fn destroy_effect(&mut self, j: &mut Journal, _: Fpu, handle: u32, arg: u32) -> Result<(), Fallback> {
        let c = GuestCall { target: 0x0017_7260, edi: handle, ..GuestCall::default() };
        self.call(j, None, c, &[arg]).map(|_| ())
    }

    fn adopt_effect(&mut self, j: &mut Journal, _: Fpu, handle: u32, owner: u32) -> Result<u32, Fallback> {
        let c = GuestCall { target: 0x0018_a6c0, eax: handle, esi: handle, ..GuestCall::default() };
        self.call(j, None, c, &[owner])
    }

    fn spawn_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, request: u32) -> Result<u32, Fallback> {
        let c = GuestCall { target: 0x0017_5fa0, ..GuestCall::default() };
        self.call(j, Some(f), c, &[request])
    }

    fn attach_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, block: u32, record: u32) -> Result<(), Fallback> {
        let c = GuestCall { target: 0x0018_9650, eax: block, ..GuestCall::default() };
        self.call(j, Some(f), c, &[record]).map(|_| ())
    }

    fn update_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, effect: u32, vector: u32, level: u32, args: [u32; 3]) -> Result<bool, Fallback> {
        let c = GuestCall { target: 0x0017_b030, ecx: effect, eax: vector, xmm0: level, ..GuestCall::default() };
        self.call(j, Some(f), c, &args).map(|eax| eax & 0xff != 0)
    }

    fn contact_effects(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, entry: u32, args: [u32; 10]) -> Result<(), Fallback> {
        let c = GuestCall { target: 0x0022_84c0, ecx: entry, ebx: entry, ..GuestCall::default() };
        self.call(j, Some(f), c, &args).map(|_| ())
    }

    fn contact_geometry(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, out_a: u32, out_b: u32, args: [u32; 8]) -> Result<(), Fallback> {
        let c = GuestCall { target: 0x0022_7af0, eax: out_a, edi: out_b, ebx: args[0], ..GuestCall::default() };
        self.call(j, Some(f), c, &args).map(|_| ())
    }

    fn object_call(&mut self, j: &mut Journal, target: u32, this: u32, arg: u32) -> Result<u32, Fallback> {
        let c = GuestCall { target, ecx: this, ..GuestCall::default() };
        self.call(j, None, c, &[arg])
    }
}

/// Halo's contact listener (`super::callback::listener_with`) run once
/// toward its next guest call: `Ok(None)` when it finished, `Ok(Some)`
/// with the call when it stopped at one. Either way its writes since the
/// last call are put in `j`; a stop adds the stretch's reads to `resume`.
pub fn listener(j: &mut Journal, fpu: Fpu, this: u32, event: u32, esp: u32, resume: &mut commit::Resume) -> Result<Option<GuestCall>, Fallback> {
    resumable(j, resume, |inner, calls| super::callback::listener_with(inner, fpu, calls, this, event, esp))
}

/// The manager's removal (`super::removal::remove_with`, `0x00318e60`) run
/// once toward its next guest call, as [`listener`] runs the listener:
/// [`commit::Removed::Done`] with its eax when it finished,
/// [`commit::Removed::Guest`] with the call when it stopped at one (a
/// listener or constraint destructor it does not transcribe, or a
/// contact release's effect code).
pub fn removal(j: &mut Journal, fpu: Fpu, manager: u32, id: u32, esp: u32, resume: &mut commit::Resume) -> Result<commit::Removed, Fallback> {
    let mut eax = None;
    let stopped = resumable(j, resume, |inner, calls| {
        eax = Some(super::removal::remove_with(inner, fpu, calls, manager, id, esp)?.0);
        Ok(())
    })?;
    match (stopped, eax) {
        (Some(call), _) => Ok(commit::Removed::Guest(call)),
        (None, Some(eax)) => Ok(commit::Removed::Done(eax)),
        (None, None) => Err(Fallback::Memory),
    }
}

/// Any walk over the holds' calls ([`Calls`]) run once toward its next
/// guest call, as [`listener`] runs the listener: the walk gets the
/// replaying journal and the guest calls, and must make every call out
/// through them, each after its [`Calls::site`].
pub fn resumable<F>(j: &mut Journal, resume: &mut commit::Resume, walk: F) -> Result<Option<GuestCall>, Fallback>
where
    F: FnOnce(&mut Journal, &mut dyn Calls) -> Result<(), Fallback>,
{
    let (result, pending, writes, seen) = {
        let replay = Replay::new(&*j, &resume.segments);
        let mut guest = Guest::new(&replay, &resume.answers);
        let mut inner = Journal::new(&replay);
        let result = walk(&mut inner, &mut guest);
        let pending = guest.pending;
        let writes = inner.finish();
        (result, pending, writes, replay.seen())
    };
    let stopped = match (result, pending) {
        (Ok(()), None) => None,
        (Err(Fallback::Virtual(target)), Some(call)) if target == call.target => Some(call),
        // A refusal some caller swallowed: the listener ran past its call.
        (Ok(()), Some(_)) => return Err(Fallback::Memory),
        (Err(e), _) => return Err(e),
    };
    for (at, v) in writes {
        put_word(j, at, v)?;
    }
    if stopped.is_some() {
        resume.segments.push(seen);
    }
    Ok(stopped)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPU: Fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };

    struct Mem(BTreeMap<u32, u32>);

    impl Words for Mem {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied()
        }
    }

    /// A stand-in listener: reads `0x100`, writes `0x104`, calls a guest
    /// `destroy_effect` with the word read, then reads `0x108` (which the
    /// call sets) plus the first word into `0x10c`.
    fn walk(j: &mut Journal, calls: &mut dyn Calls) -> Result<(), Fallback> {
        let a = super::super::word(j, 0x100)?;
        put_word(j, 0x104, a + 1)?;
        calls.site(0x8000, 0x1234);
        calls.destroy_effect(j, FPU, a, 1)?;
        let b = super::super::word(j, 0x108)?;
        put_word(j, 0x10c, a + b)
    }

    fn run(mem: &Mem, resume: &mut commit::Resume) -> (Result<Option<GuestCall>, Fallback>, BTreeMap<u32, u32>) {
        let mut outer = Journal::new(mem);
        let result = resumable(&mut outer, resume, walk);
        (result, outer.finish())
    }

    #[test]
    fn a_walk_stops_at_its_guest_call_and_replays_past_it() {
        let mut mem = Mem([(0x100, 7), (0x104, 0), (0x108, 0), (0x10c, 0)].into_iter().collect());
        let mut resume = commit::Resume::default();
        let (result, writes) = run(&mem, &mut resume);
        let call = result.unwrap().unwrap();
        assert_eq!(call.target, 0x0017_7260);
        assert_eq!(resume.segments.len(), 1);
        assert_eq!((call.esp, call.ret, call.pop, call.edi), (0x8000, 0x1234, 4, 7));
        assert_eq!(writes.get(&0x104), Some(&8));
        assert_eq!((writes.get(&0x8000), writes.get(&0x8004)), (Some(&0x1234), Some(&1)));
        // The guest applies the writes and runs the call, which changes
        // 0x100 (a word the first stretch read) and sets 0x108.
        for (at, v) in writes {
            mem.0.insert(at, v);
        }
        mem.0.insert(0x100, 99);
        mem.0.insert(0x108, 5);
        resume.answers.push(0);
        let (result, writes) = run(&mem, &mut resume);
        assert_eq!(result, Ok(None));
        // The replayed stretch's write is dropped and its read is the one
        // recorded (7, not 99); the live stretch's write is kept.
        assert_eq!(writes.into_iter().collect::<Vec<_>>(), vec![(0x10c, 12)]);
    }

    #[test]
    fn a_call_without_a_site_is_refused_with_nothing_pending() {
        let mem = Mem([(0x100, 7)].into_iter().collect());
        let outer = Journal::new(&mem);
        let replay = Replay::new(&outer, &[]);
        let mut guest = Guest::new(&replay, &[]);
        let mut inner = Journal::new(&replay);
        assert_eq!(guest.adopt_effect(&mut inner, FPU, 3, 4), Err(Fallback::Virtual(0x0018_a6c0)));
        assert!(guest.pending.is_none());
    }
}
