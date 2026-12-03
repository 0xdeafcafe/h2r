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
use std::sync::atomic::{AtomicU64, Ordering};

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

/// The loop items still open, innermost last, with the last clock mark.
struct Items {
    open: Vec<&'static str>,
    mark: Option<Instant>,
}

static NAMED: Mutex<Vec<(Kind, &'static str, u64)>> = Mutex::new(Vec::new());
static ITEMS: Mutex<Items> = Mutex::new(Items { open: Vec::new(), mark: None });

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
}

/// The loop item `name` begins; the item it is inside stops charging.
pub fn enter(name: &'static str) {
    let now = Instant::now();
    let mut items = lock(&ITEMS);
    if let (Some(&top), Some(mark)) = (items.open.last(), items.mark) {
        charge(Kind::Loop, top, ns(now, mark));
    }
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
        let top = items.open.pop().expect("an open item");
        if let Some(mark) = items.mark {
            charge(Kind::Loop, top, ns(now, mark));
        }
        items.mark = Some(now);
    }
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
}

/// Takes what was charged and starts again; open loop items are dropped
/// (a frame begins between items).
pub fn drain() -> Drained {
    let named = std::mem::take(&mut *lock(&NAMED));
    {
        let mut items = lock(&ITEMS);
        items.open.clear();
        items.mark = None;
    }
    let slices = SLICES
        .iter()
        .enumerate()
        .filter_map(|(tid, a)| Some((tid as u32, a.swap(0, Ordering::Relaxed))).filter(|&(_, n)| n != 0))
        .collect();
    Drained { named, slices }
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
        enter("outer");
        std::thread::sleep(std::time::Duration::from_millis(3));
        enter("inner");
        std::thread::sleep(std::time::Duration::from_millis(6));
        exit("inner");
        exit("outer");
        let d = drain();
        let get = |n| d.named.iter().find(|(_, k, _)| *k == n).map(|(_, _, v)| *v).unwrap();
        assert!(get("inner") >= 6_000_000);
        assert!(get("outer") >= 3_000_000 && get("outer") < get("inner") + 3_000_000, "outer holds only its own time");
        exit("never-opened");
        assert!(drain().named.is_empty());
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
