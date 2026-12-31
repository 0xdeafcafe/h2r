//! `H2_SIM_NEST=1` (off by default): nested timing by call target inside
//! named rows (docs/live/sim-bench/sim-attribution.md, "Nested timing by
//! call target").
//!
//! A row ([`row`]) is a tick phase or the phantom build. Inside one, every
//! guest call a Rust body makes ([`Kind::Guest`], keyed by its target) and
//! every async Rust entry the runtime runs ([`Kind::Rust`], keyed by its
//! address) is a frame on this thread's stack. A frame's inclusive time
//! runs from its open to its close; its exclusive time is that less its
//! children's inclusive time. So a guest call to `dd360` that the runtime
//! answers with the typed Rust body shows as a guest frame with almost no
//! exclusive time, a Rust frame `dd360` holding the typed body's own time,
//! and guest frames below it for the callees it awaits.
//!
//! Frames outside a row are not kept. A target that recurses (a frame
//! below it in the same row has the same kind and address) adds its calls
//! and exclusive time but not its inclusive time, which the outer frame
//! already holds. Off, each site costs one load of a cached flag.

use crate::host_clock::Instant;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// The variable that turns the timing on.
pub const ENV: &str = "H2_SIM_NEST";

/// 0 unread, 1 off, 2 on.
static ON: AtomicU8 = AtomicU8::new(0);

/// Whether `H2_SIM_NEST=1` was set when first asked (or [`set_on`]).
#[inline]
pub fn on() -> bool {
    match ON.load(Relaxed) {
        0 => {
            let on = std::env::var(ENV).as_deref() == Ok("1");
            ON.store(if on { 2 } else { 1 }, Relaxed);
            on
        }
        v => v == 2,
    }
}

/// Turns the timing on or off whatever the environment says (tests, and an
/// embedder that reads its own setting).
pub fn set_on(on: bool) {
    ON.store(if on { 2 } else { 1 }, Relaxed);
}

/// What a frame inside a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// A guest call made from Rust: the target's guest code, less the Rust
    /// entries it reaches.
    Guest,
    /// An async Rust entry the runtime ran at its address: the typed body,
    /// less the guest calls it awaits.
    Rust,
    /// A call a Rust body left to the runner, keyed by the callee ([`gap`]):
    /// the runner's round trip and the guest code it ran, less the frames
    /// it reached.
    Handed,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Guest => "guest",
            Kind::Rust => "rust",
            Kind::Handed => "handed",
        }
    }
}

/// Calls and time of one row or one target within a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Agg {
    pub calls: u64,
    pub incl_ns: u64,
    pub excl_ns: u64,
}

impl Agg {
    fn since(self, base: Agg) -> Agg {
        Agg {
            calls: self.calls.saturating_sub(base.calls),
            incl_ns: self.incl_ns.saturating_sub(base.incl_ns),
            excl_ns: self.excl_ns.saturating_sub(base.excl_ns),
        }
    }
}

/// Every row's and target's counters since the process started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// Per row name: the row's calls, its inclusive time and its own time
    /// (the Rust around its frames, and guest code no frame names).
    pub rows: HashMap<&'static str, Agg>,
    /// Per (row, kind, address).
    pub targets: HashMap<(&'static str, Kind, u32), Agg>,
    /// Frames dropped because they closed out of order (a guest call that
    /// never returned to its body, or a close on another thread).
    pub lost: u64,
}

impl Totals {
    /// What changed from `base` to `self`, leaving out what did nothing.
    pub fn since(&self, base: &Totals) -> Totals {
        let rows = self
            .rows
            .iter()
            .map(|(k, a)| (*k, a.since(base.rows.get(k).copied().unwrap_or_default())))
            .filter(|(_, a)| a.calls > 0)
            .collect();
        let targets = self
            .targets
            .iter()
            .map(|(k, a)| (*k, a.since(base.targets.get(k).copied().unwrap_or_default())))
            .filter(|(_, a)| a.calls > 0)
            .collect();
        Totals { rows, targets, lost: self.lost.saturating_sub(base.lost) }
    }

    /// One row's targets, largest exclusive time first.
    pub fn row_targets(&self, row: &str) -> Vec<(Kind, u32, Agg)> {
        let mut out: Vec<_> =
            self.targets.iter().filter(|((r, _, _), _)| *r == row).map(|((_, k, a), g)| (*k, *a, *g)).collect();
        out.sort_by(|a, b| b.2.excl_ns.cmp(&a.2.excl_ns).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
        out
    }
}

static TOTALS: Mutex<Option<Totals>> = Mutex::new(None);

/// Every row's and target's counters since the process started.
pub fn totals() -> Totals {
    TOTALS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn add(f: impl FnOnce(&mut Totals)) {
    f(TOTALS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Totals::default))
}

struct Open {
    row: &'static str,
    /// `None` for the row itself.
    kind: Option<Kind>,
    addr: u32,
    start: Instant,
    /// The inclusive time of the frames closed directly inside this one.
    child_ns: u64,
    /// This thread's count of opens when it opened: tells a [`Gap`]'s
    /// frame from a later one at the same depth.
    seq: u64,
}

thread_local! {
    static STACK: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    static SEQ: Cell<u64> = const { Cell::new(0) };
}

fn next_seq() -> u64 {
    SEQ.with(|c| {
        let n = c.get().wrapping_add(1);
        c.set(n);
        n
    })
}

/// An open frame or row: closes when dropped, or with [`Frame::close`].
#[must_use = "a frame closes when dropped"]
pub struct Frame {
    depth: usize,
}

impl Frame {
    pub fn close(self) {}
}

impl Drop for Frame {
    fn drop(&mut self) {
        close(self.depth);
    }
}

/// Opens a row named `name` on this thread: the frames until it closes are
/// counted under it. `None` when the timing is off, or a row or frame is
/// already open (rows do not nest; the outer row keeps the time).
pub fn row(name: &'static str) -> Option<Frame> {
    if !on() {
        return None;
    }
    STACK.with_borrow_mut(|s| {
        if !s.is_empty() {
            return None;
        }
        s.push(Open { row: name, kind: None, addr: 0, start: Instant::now(), child_ns: 0, seq: next_seq() });
        Some(Frame { depth: 0 })
    })
}

/// Opens a frame for `kind` at `addr` inside the open row. `None` when the
/// timing is off or no row is open on this thread.
#[inline]
pub fn enter(kind: Kind, addr: u32) -> Option<Frame> {
    if !on() {
        return None;
    }
    STACK.with_borrow_mut(|s| {
        let row = s.first()?.row;
        s.push(Open { row, kind: Some(kind), addr, start: Instant::now(), child_ns: 0, seq: next_seq() });
        Some(Frame { depth: s.len() - 1 })
    })
}

fn close(depth: usize) {
    let now = Instant::now();
    let mut lost = 0;
    let closed = STACK.with_borrow_mut(|s| {
        if s.len() <= depth {
            // Closed already by an outer frame's close, or on a thread that
            // never opened it.
            lost += 1;
            return None;
        }
        // Frames above this one never closed: drop them, unattributed.
        while s.len() > depth + 1 {
            s.pop();
            lost += 1;
        }
        let f = s.pop()?;
        let incl = u64::try_from(now.saturating_duration_since(f.start).as_nanos()).unwrap_or(u64::MAX);
        let excl = incl.saturating_sub(f.child_ns);
        if let Some(parent) = s.last_mut() {
            parent.child_ns = parent.child_ns.saturating_add(incl);
        }
        let recursive = f.kind.is_some() && s.iter().any(|o| o.kind == f.kind && o.addr == f.addr);
        Some((f.row, f.kind, f.addr, incl, excl, recursive))
    });
    if lost == 0 && closed.is_none() {
        return;
    }
    add(|t| {
        t.lost += lost;
        let Some((row, kind, addr, incl, excl, recursive)) = closed else { return };
        let agg = match kind {
            None => t.rows.entry(row).or_default(),
            Some(kind) => t.targets.entry((row, kind, addr)).or_default(),
        };
        agg.calls += 1;
        agg.excl_ns += excl;
        if !recursive {
            agg.incl_ns += incl;
        }
    });
}

/// A span that is not a frame: opened where a Rust body hands control
/// back to a caller it does not wrap (a phantom seat's call left to the
/// runner) and closed where control comes back to it (the seat's resume
/// at the call's site). It must close with the same frame on top of the
/// stack it opened under; then its exclusive time is its span less the
/// frames that closed under that frame meanwhile, and that frame counts
/// it as a child. Dropped without [`Gap::close`], it records nothing.
#[must_use = "a gap records only when closed"]
pub struct Gap {
    row: &'static str,
    kind: Kind,
    addr: u32,
    /// The stack's length and its top's `seq` at the open.
    depth: usize,
    seq: u64,
    /// The top's `child_ns` at the open.
    child_ns: u64,
    start: Instant,
}

/// Opens a [`Gap`] for `kind` at `addr` under the open frame. `None` when
/// the timing is off or no row is open on this thread.
#[inline]
pub fn gap(kind: Kind, addr: u32) -> Option<Gap> {
    if !on() {
        return None;
    }
    STACK.with_borrow(|s| {
        let row = s.first()?.row;
        let top = s.last()?;
        Some(Gap { row, kind, addr, depth: s.len(), seq: top.seq, child_ns: top.child_ns, start: Instant::now() })
    })
}

impl Gap {
    /// Close the span now. Under any frame but the one it opened under it
    /// records nothing (not even [`Totals::lost`]): its time stays with the
    /// frames, as when it is dropped.
    pub fn close(self) {
        let now = Instant::now();
        let closed = STACK.with_borrow_mut(|s| {
            if s.len() != self.depth {
                return None;
            }
            let top = s.last_mut()?;
            if top.seq != self.seq {
                return None;
            }
            let incl = u64::try_from(now.saturating_duration_since(self.start).as_nanos()).unwrap_or(u64::MAX);
            let children = top.child_ns.saturating_sub(self.child_ns);
            let excl = incl.saturating_sub(children);
            top.child_ns = top.child_ns.saturating_add(excl);
            let recursive = s.iter().any(|o| o.kind == Some(self.kind) && o.addr == self.addr);
            Some((incl, excl, recursive))
        });
        let Some((incl, excl, recursive)) = closed else { return };
        let (row, kind, addr) = (self.row, self.kind, self.addr);
        add(|t| {
            let agg = t.targets.entry((row, kind, addr)).or_default();
            agg.calls += 1;
            agg.excl_ns += excl;
            if !recursive {
                agg.incl_ns += incl;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spin(ns: u64) {
        let start = Instant::now();
        while (start.elapsed().as_nanos() as u64) < ns {}
    }

    /// The counters are process-wide; each test uses rows of its own name.
    fn mine(row: &str) -> Totals {
        let t = totals();
        Totals {
            rows: t.rows.into_iter().filter(|(r, _)| *r == row).collect(),
            targets: t.targets.into_iter().filter(|((r, _, _), _)| *r == row).collect(),
            lost: 0,
        }
    }

    #[test]
    fn exclusive_time_leaves_out_the_children_and_rows_hold_their_own() {
        set_on(true);
        assert!(enter(Kind::Guest, 1).is_none(), "no frame outside a row");
        let row = row("test nest row").expect("a row");
        assert!(super::row("test nest inner").is_none(), "rows do not nest");
        let call = enter(Kind::Guest, 0xdd360).unwrap();
        let body = enter(Kind::Rust, 0xdd360).unwrap();
        spin(200_000);
        let callee = enter(Kind::Guest, 0x1c4a20).unwrap();
        spin(400_000);
        callee.close();
        body.close();
        call.close();
        row.close();
        let t = mine("test nest row");
        let r = t.rows["test nest row"];
        let call = t.targets[&("test nest row", Kind::Guest, 0xdd360)];
        let body = t.targets[&("test nest row", Kind::Rust, 0xdd360)];
        let callee = t.targets[&("test nest row", Kind::Guest, 0x1c4a20)];
        assert_eq!((r.calls, call.calls, body.calls, callee.calls), (1, 1, 1, 1));
        assert!(callee.excl_ns >= 400_000 && callee.excl_ns == callee.incl_ns);
        assert!(body.excl_ns >= 200_000 && body.excl_ns < body.incl_ns - 399_000, "{body:?}");
        assert!(body.incl_ns >= callee.incl_ns + body.excl_ns);
        assert_eq!(call.incl_ns - call.excl_ns, body.incl_ns, "the call holds only its body");
        assert!(r.incl_ns >= call.incl_ns && r.excl_ns == r.incl_ns - call.incl_ns);
        let sum: u64 = t.targets.values().map(|a| a.excl_ns).sum::<u64>() + r.excl_ns;
        assert_eq!(sum, r.incl_ns, "exclusive times add up to the row");
        let order = t.row_targets("test nest row");
        // Which one is largest is the machine's: a busy one stops a spin half way.
        assert_eq!(order.len(), 3);
        assert!(order.is_sorted_by(|a, b| a.2.excl_ns >= b.2.excl_ns), "largest exclusive first: {order:?}");
    }

    #[test]
    fn a_recursive_target_counts_its_inclusive_time_once() {
        set_on(true);
        let row = row("test nest recursion").unwrap();
        let outer = enter(Kind::Guest, 0x10).unwrap();
        let inner = enter(Kind::Guest, 0x10).unwrap();
        spin(100_000);
        inner.close();
        outer.close();
        row.close();
        let t = mine("test nest recursion");
        let a = t.targets[&("test nest recursion", Kind::Guest, 0x10)];
        assert_eq!(a.calls, 2);
        assert_eq!(a.incl_ns, t.rows["test nest recursion"].incl_ns - t.rows["test nest recursion"].excl_ns);
        assert_eq!(a.excl_ns, a.incl_ns, "the exclusive parts add to the outer call");
    }

    #[test]
    fn frames_closed_out_of_order_are_dropped_and_counted() {
        set_on(true);
        let before = totals().lost;
        let row = row("test nest lost").unwrap();
        let outer = enter(Kind::Rust, 0x20).unwrap();
        let stuck = enter(Kind::Guest, 0x30).unwrap();
        outer.close();
        stuck.close();
        row.close();
        let t = mine("test nest lost");
        assert!(totals().lost >= before + 2, "the unclosed callee and its late close");
        assert!(!t.targets.contains_key(&("test nest lost", Kind::Guest, 0x30)));
        assert_eq!(t.targets[&("test nest lost", Kind::Rust, 0x20)].calls, 1);
        let base = totals();
        let row = super::row("test nest lost").unwrap();
        drop(row);
        let d = totals().since(&base);
        assert_eq!(d.rows["test nest lost"].calls, 1);
        assert!(!d.targets.keys().any(|(r, _, _)| *r == "test nest lost"), "since leaves out what did nothing");
    }

    #[test]
    fn a_gap_takes_its_span_less_the_frames_under_it_from_its_frame() {
        set_on(true);
        let row = row("test nest gap").unwrap();
        let call = enter(Kind::Guest, 0x186ab0).unwrap();
        let left = gap(Kind::Handed, 0x1a54a0).unwrap();
        spin(300_000);
        let resumed = enter(Kind::Rust, 0x1a5370).unwrap();
        spin(200_000);
        resumed.close();
        left.close();
        spin(100_000);
        call.close();
        row.close();
        let t = mine("test nest gap");
        let call = t.targets[&("test nest gap", Kind::Guest, 0x186ab0)];
        let left = t.targets[&("test nest gap", Kind::Handed, 0x1a54a0)];
        let resumed = t.targets[&("test nest gap", Kind::Rust, 0x1a5370)];
        assert_eq!((call.calls, left.calls, resumed.calls), (1, 1, 1));
        assert!(left.excl_ns >= 300_000 && left.excl_ns <= left.incl_ns - resumed.incl_ns, "{left:?}");
        assert!(call.excl_ns >= 100_000 && call.excl_ns < 300_000, "the gap left its frame: {call:?}");
        let r = t.rows["test nest gap"];
        let sum: u64 = t.targets.values().map(|a| a.excl_ns).sum::<u64>() + r.excl_ns;
        assert_eq!(sum, r.incl_ns, "exclusive times still add up to the row");
    }

    #[test]
    fn a_gap_closed_under_another_frame_records_nothing() {
        set_on(true);
        let row = row("test nest gap other").unwrap();
        let first = enter(Kind::Guest, 0x40).unwrap();
        let left = gap(Kind::Handed, 0x50).unwrap();
        first.close();
        let second = enter(Kind::Guest, 0x40).unwrap();
        left.close();
        second.close();
        row.close();
        let t = mine("test nest gap other");
        assert!(!t.targets.contains_key(&("test nest gap other", Kind::Handed, 0x50)));
    }
}
