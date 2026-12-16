//! The sim thread's frame rows that come from outside the engine crate
//! (docs/extensions/agent/agent-api-sim.md, "Frame rows"): the hook links
//! at `RENDER_FRAME`, the main loop's items and the slices of the guest
//! threads that run on the same host thread. The hooks and the kernel
//! cannot reach `engine::frame_ledger`, so they charge time here and the
//! ledger drains it when a frame begins ([`drain`]).
//!
//! Cost: a clock read at each end of a hook link or loop item and one
//! short lock; a slice is one atomic add (the kernel reads its own clock).

use crate::host_clock::Instant;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// What a row times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One main-loop item, its own time (an item inside it is not in it).
    Loop,
    /// One hook link of the `RENDER_FRAME` chain.
    Hook,
}

/// Guest thread ids at or above this share the last slice slot.
pub const THREADS: usize = 64;

/// Slice nanoseconds by guest thread since the last drain.
static SLICES: [AtomicU64; THREADS] = [const { AtomicU64::new(0) }; THREADS];

/// Kernel-call nanoseconds by guest thread since the last drain.
static KERNEL: [AtomicU64; THREADS] = [const { AtomicU64::new(0) }; THREADS];

/// The frame's own guest thread ([`set_main`]); none until a frame begins.
static MAIN: AtomicU32 = AtomicU32::new(u32::MAX);

/// Frame steps open now ([`step_open`]).
static STEPS_OPEN: AtomicU32 = AtomicU32::new(0);

/// The loop items still open, innermost last, with the last clock mark and
/// the time inside the innermost that belongs to another row (a step, a
/// kernel call, another thread's slice).
struct Items {
    open: Vec<&'static str>,
    mark: Option<Instant>,
    excused: u64,
}

static NAMED: Mutex<Vec<(Kind, &'static str, u64)>> = Mutex::new(Vec::new());
static ITEMS: Mutex<Items> = Mutex::new(Items { open: Vec::new(), mark: None, excused: 0 });

fn lock<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn charge(kind: Kind, name: &'static str, ns: u64) {
    let mut named = lock(&NAMED);
    match named.iter_mut().find(|(k, n, _)| *k == kind && *n == name) {
        Some((_, _, total)) => *total = total.saturating_add(ns),
        None => named.push((kind, name, ns)),
    }
}

/// `ns` in the hook link `name`.
pub fn hook(name: &'static str, ns: u64) {
    charge(Kind::Hook, name, ns);
}

/// A guest thread ran a slice of `ns`.
#[inline]
pub fn slice(tid: u32, ns: u64) {
    SLICES[(tid as usize).min(THREADS - 1)].fetch_add(ns, Ordering::Relaxed);
    // Another thread's slice that ran inside an open item is its own row,
    // not the item's.
    if tid != MAIN.load(Ordering::Relaxed) {
        excuse(ns);
    }
}

/// The frame's own guest thread: its kernel calls get a row, and only
/// other threads' slices are taken out of the open loop item.
pub fn set_main(tid: u32) {
    MAIN.store(tid, Ordering::Relaxed);
}

/// A frame step (`engine::frame_ledger::time`) opens. A kernel call inside
/// a step is the step's time, not the kernel row's.
pub fn step_open() {
    STEPS_OPEN.fetch_add(1, Ordering::Relaxed);
}

/// See [`step_open`].
pub fn step_close() {
    let _ = STEPS_OPEN.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
}

/// A kernel call of `ns` on guest thread `tid` (the kernel's `invoke`). It
/// is a row of the frame's thread when no step is open, and not the open
/// loop item's own time.
#[inline]
pub fn kernel(tid: u32, ns: u64) {
    if tid != MAIN.load(Ordering::Relaxed) || STEPS_OPEN.load(Ordering::Relaxed) != 0 {
        return;
    }
    KERNEL[(tid as usize).min(THREADS - 1)].fetch_add(ns, Ordering::Relaxed);
    excuse(ns);
}

/// `ns` of the innermost open loop item's span belong to another row (a
/// step that ran inside it): they are not the item's own time. With no
/// item open there is nothing to take it from.
pub fn excuse(ns: u64) {
    let mut items = lock(&ITEMS);
    if !items.open.is_empty() {
        items.excused = items.excused.saturating_add(ns);
    }
}

/// The loop item `name` begins; the item it is inside stops charging.
pub fn enter(name: &'static str) {
    let now = Instant::now();
    let mut items = lock(&ITEMS);
    settle_top(&mut items, now);
    items.open.push(name);
    items.mark = Some(now);
}

/// The loop item `name` ends (and any item left open inside it, whose end
/// was skipped). An item that is not open is ignored.
pub fn exit(name: &'static str) {
    let now = Instant::now();
    let mut items = lock(&ITEMS);
    let Some(at) = items.open.iter().rposition(|&n| n == name) else {
        return;
    };
    while items.open.len() > at {
        settle_top(&mut items, now);
        items.open.pop();
        items.mark = Some(now);
    }
}

/// Charges the innermost open item the span since the last mark, less what
/// other rows took from it.
fn settle_top(items: &mut Items, now: Instant) {
    if let (Some(&top), Some(mark)) = (items.open.last(), items.mark) {
        charge(Kind::Loop, top, ns(now, mark).saturating_sub(items.excused));
    }
    items.excused = 0;
}

fn ns(now: Instant, mark: Instant) -> u64 {
    u64::try_from(now.saturating_duration_since(mark).as_nanos()).unwrap_or(u64::MAX)
}

/// What was charged since the last drain.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Drained {
    /// Loop items and hook links, in the order first charged.
    pub named: Vec<(Kind, &'static str, u64)>,
    /// Slice nanoseconds by guest thread id (the last slot holds every id
    /// from [`THREADS`] up); zero slots are left out.
    pub slices: Vec<(u32, u64)>,
    /// Kernel-call nanoseconds by guest thread id, outside any step.
    pub kernel: Vec<(u32, u64)>,
}

/// Takes what was charged and starts again; open loop items are dropped
/// (a frame begins between items).
pub fn drain() -> Drained {
    let named = std::mem::take(&mut *lock(&NAMED));
    {
        let mut items = lock(&ITEMS);
        items.open.clear();
        items.mark = None;
        items.excused = 0;
    }
    let take = |rows: &[AtomicU64; THREADS]| -> Vec<(u32, u64)> {
        rows.iter()
            .enumerate()
            .filter_map(|(tid, a)| Some((tid as u32, a.swap(0, Ordering::Relaxed))).filter(|&(_, n)| n != 0))
            .collect()
    };
    Drained { named, slices: take(&SLICES), kernel: take(&KERNEL) }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One global recorder: the tests that use it run one at a time.
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn hooks_add_up_by_name_in_first_charged_order() {
        let _one = lock(&ONE);
        drain();
        hook("a", 5);
        hook("b", 1);
        hook("a", 2);
        slice(3, 10);
        slice(3, 5);
        slice(200, 7);
        let d = drain();
        assert_eq!(d.named, [(Kind::Hook, "a", 7), (Kind::Hook, "b", 1)]);
        assert_eq!(d.slices, [(3, 15), (THREADS as u32 - 1, 7)]);
        assert_eq!(drain(), Drained::default(), "a drain starts again");
    }

    #[test]
    fn a_loop_item_inside_another_is_not_counted_in_it() {
        let _one = lock(&ONE);
        drain();
        let t0 = std::time::Instant::now();
        enter("outer");
        std::thread::sleep(std::time::Duration::from_millis(3));
        enter("inner");
        std::thread::sleep(std::time::Duration::from_millis(6));
        exit("inner");
        exit("outer");
        let wall = t0.elapsed().as_nanos() as u64;
        let d = drain();
        let get = |n| d.named.iter().find(|(_, k, _)| *k == n).map(|(_, _, v)| *v).unwrap();
        let (inner, outer) = (get("inner"), get("outer"));
        assert!(inner >= 6_000_000);
        // However long a loaded runner kept either sleep, the two items
        // share the wall time: outer counting inner would put their sum
        // past it by inner's whole 6 ms or more.
        assert!(outer >= 3_000_000 && outer + inner <= wall, "outer holds only its own time: {outer} + {inner} ns of {wall}");
        exit("never-opened");
        assert!(drain().named.is_empty());
    }

    #[test]
    fn what_other_rows_took_from_an_item_is_not_its_own_time() {
        let _one = lock(&ONE);
        drain();
        set_main(1);
        let t0 = std::time::Instant::now();
        enter("outer");
        std::thread::sleep(std::time::Duration::from_millis(8));
        excuse(6_000_000); // a step inside it
        kernel(1, 1_000_000); // the main thread's kernel call
        kernel(2, 9_000_000); // not the frame's thread: no row, no excuse
        slice(2, 500_000); // another thread ran inside it
        exit("outer");
        // However long a loaded runner kept the thread asleep, the item is
        // at most the wall time less the 7.5 ms others took, and at least
        // the 8 ms sleep less that.
        let wall = t0.elapsed().as_nanos() as u64;
        let d = drain();
        let outer = d.named.iter().find(|(_, k, _)| *k == "outer").unwrap().2;
        assert!(outer >= 500_000 && outer + 7_500_000 <= wall, "{outer}: the {wall} ns wall less the 7.5 ms others took");
        assert_eq!(d.kernel, [(1, 1_000_000)]);
        step_open();
        kernel(1, 5);
        step_close();
        step_close(); // an unmatched close stays at zero
        assert!(drain().kernel.is_empty(), "a kernel call inside a step is the step's");
        excuse(1); // nothing open: ignored
        enter("later");
        std::thread::sleep(std::time::Duration::from_millis(2));
        exit("later");
        let d = drain();
        assert!(d.named.iter().find(|(_, k, _)| *k == "later").unwrap().2 >= 2_000_000);
    }

    #[test]
    fn an_item_left_open_closes_with_the_one_around_it() {
        let _one = lock(&ONE);
        drain();
        enter("outer");
        enter("skipped");
        exit("outer");
        let d = drain();
        assert_eq!(d.named.len(), 2);
        assert!(lock(&ITEMS).open.is_empty());
    }
}
