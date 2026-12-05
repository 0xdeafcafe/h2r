//! What each store seam costs: the counters the agent's `profile.stores`
//! answers (docs/extensions/agent/agent-api-render.md, "`profile`: where a
//! frame goes"). A seam is a named place where a store crosses between the
//! guest's memory and the Rust side: a watched reader
//! (`sim_bridge::object_writes::ObjectReads`, `sim_bridge::ai_reads::AiReads`,
//! the players' and the effects' readers), a whole import or a scatter.
//!
//! Each seam counts its crossings and their time, and a watched reader also
//! how many of its crossings the write watch vouched for, the pages the
//! watch found written, and the items (object slots, AI pools) it read and
//! kept. The counters are relaxed atomics, always on: a crossing costs two
//! clock reads and a few adds. The guest callouts of the tick's rows count
//! the same way in a list of their own ([`callout`]). A reader keeps its
//! last snapshot and takes the [`changes`] from it: the agent's capture
//! does so at every tick, for each slow frame's breakdown.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

use timeline::host_clock::Instant;

/// One seam's counters.
#[derive(Debug, Default)]
pub struct Seam {
    pub name: &'static str,
    /// What kind of store crossing: `read` (guest to Rust, whole),
    /// `watched` (guest to Rust over a write watch) or `write`.
    pub dir: &'static str,
    /// The item [`Seam::items`] counts: `slots`, `pools`, or empty.
    pub unit: &'static str,
    calls: AtomicU64,
    ns: AtomicU64,
    vouched: AtomicU64,
    pages: AtomicU64,
    read: AtomicU64,
    kept: AtomicU64,
    /// A callout's slowest call since the last [`Seam::take_slowest`].
    max_ns: AtomicU64,
    slowest: Mutex<Option<Slowest>>,
    /// Crossings made while a callout was in flight, which [`Seam::time`] times one in
    /// [`SAMPLE`] of.
    sampled: AtomicU64,
}

/// Callouts in flight ([`enter_callout`]).
static IN_CALLOUT: AtomicU64 = AtomicU64::new(0);

/// One crossing in this many is timed while a callout is in flight; its time is counted
/// this many times over.
pub const SAMPLE: u64 = 16;

/// A callout in flight: the seams crossed meanwhile are sampled ([`Seam::time`]), since the
/// callout's own counter ([`Seam::record`]) holds the whole of their time.
pub struct CalloutScope(());

/// Marks a callout in flight until the guard drops.
pub fn enter_callout() -> CalloutScope {
    IN_CALLOUT.fetch_add(1, Relaxed);
    CalloutScope(())
}

impl Drop for CalloutScope {
    fn drop(&mut self) {
        IN_CALLOUT.fetch_sub(1, Relaxed);
    }
}

/// A callout's slowest call in a window: its time and what it was called
/// with (the registers set, the first stack arguments and what the callee's
/// kind names, `engine::sim_tick`'s `slow_args`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Slowest {
    pub ns: u64,
    pub args: Vec<(&'static str, u32)>,
}

/// A seam's counters at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub calls: u64,
    pub ns: u64,
    /// Crossings the write watch vouched for (a watched reader's), the
    /// rest read whole.
    pub vouched: u64,
    /// Pages the watch found written, over every crossing.
    pub pages: u64,
    /// Items read again, and items kept as held.
    pub read: u64,
    pub kept: u64,
}

impl Counts {
    /// What changed from `b` to `self`.
    pub fn minus(self, b: Counts) -> Counts {
        Counts {
            calls: self.calls.wrapping_sub(b.calls),
            ns: self.ns.wrapping_sub(b.ns),
            vouched: self.vouched.wrapping_sub(b.vouched),
            pages: self.pages.wrapping_sub(b.pages),
            read: self.read.wrapping_sub(b.read),
            kept: self.kept.wrapping_sub(b.kept),
        }
    }
}

impl Seam {
    /// Times one crossing until the guard drops. The call is always counted; while a callout is
    /// in flight ([`enter_callout`]) one crossing in [`SAMPLE`] is timed, and its time counted
    /// [`SAMPLE`] times, so a callout's seams cost no clock reads of their own.
    pub fn time(&'static self) -> Crossing {
        if IN_CALLOUT.load(Relaxed) != 0 {
            let timed = self.sampled.fetch_add(1, Relaxed) % SAMPLE == 0;
            return Crossing { seam: self, start: timed.then(Instant::now), weight: SAMPLE };
        }
        Crossing { seam: self, start: Some(Instant::now()), weight: 1 }
    }

    /// One crossing of `ns` the caller timed itself (a callout's, from the clock reads it
    /// makes anyway for [`Seam::is_slowest`]).
    pub fn record(&self, ns: u64) {
        self.calls.fetch_add(1, Relaxed);
        self.ns.fetch_add(ns, Relaxed);
    }

    /// A watched reader's crossing: whether the watch vouched for it, and
    /// how many pages it found written.
    pub fn watched(&self, vouched: bool, pages: u64) {
        self.vouched.fetch_add(u64::from(vouched), Relaxed);
        self.pages.fetch_add(pages, Relaxed);
    }

    /// Items read again and items kept, in [`Seam::unit`]s.
    pub fn items(&self, read: u64, kept: u64) {
        self.read.fetch_add(read, Relaxed);
        self.kept.fetch_add(kept, Relaxed);
    }

    /// Whether a call of `ns` is the slowest since the last
    /// [`take_slowest`](Self::take_slowest): the caller then describes it
    /// with [`set_slowest`](Self::set_slowest).
    pub fn is_slowest(&self, ns: u64) -> bool {
        self.max_ns.fetch_max(ns, Relaxed) < ns
    }

    /// The slowest call's description ([`is_slowest`](Self::is_slowest)).
    pub fn set_slowest(&self, slow: Slowest) {
        *self.slowest.lock().unwrap_or_else(|e| e.into_inner()) = Some(slow);
    }

    /// The slowest call since the last take, and the window starts again.
    pub fn take_slowest(&self) -> Option<Slowest> {
        self.max_ns.store(0, Relaxed);
        self.slowest.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub fn counts(&self) -> Counts {
        Counts {
            calls: self.calls.load(Relaxed),
            ns: self.ns.load(Relaxed),
            vouched: self.vouched.load(Relaxed),
            pages: self.pages.load(Relaxed),
            read: self.read.load(Relaxed),
            kept: self.kept.load(Relaxed),
        }
    }
}

/// One crossing being timed; adds its call and time when dropped.
pub struct Crossing {
    seam: &'static Seam,
    /// When it began, `None` for a sampled crossing that is not timed.
    start: Option<Instant>,
    /// How many crossings its time stands for.
    weight: u64,
}

impl Drop for Crossing {
    fn drop(&mut self) {
        self.seam.calls.fetch_add(1, Relaxed);
        if let Some(start) = self.start {
            let ns = u64::try_from(Instant::now().duration_since(start).as_nanos()).unwrap_or(u64::MAX);
            self.seam.ns.fetch_add(ns.saturating_mul(self.weight), Relaxed);
        }
    }
}

/// Every seam made so far, in the order they were first named.
static SEAMS: Mutex<Vec<&'static Seam>> = Mutex::new(Vec::new());

fn seams() -> MutexGuard<'static, Vec<&'static Seam>> {
    SEAMS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The seam named `name`, made on first use. Hold the reference (a reader
/// keeps it, a seam function a `static OnceLock`): the lookup takes a lock.
pub fn seam(name: &'static str, dir: &'static str, unit: &'static str) -> &'static Seam {
    let mut all = seams();
    if let Some(s) = all.iter().find(|s| s.name == name) {
        return s;
    }
    let s: &'static Seam = Box::leak(Box::new(Seam { name, dir, unit, ..Seam::default() }));
    all.push(s);
    s
}

/// A seam a function names once: `seam_static!("world import_ai", "read", "pools")`.
#[macro_export]
macro_rules! seam_static {
    ($name:expr, $dir:expr, $unit:expr) => {{
        static SEAM: std::sync::OnceLock<&'static $crate::store_stats::Seam> = std::sync::OnceLock::new();
        *SEAM.get_or_init(|| $crate::store_stats::seam($name, $dir, $unit))
    }};
}

/// Every seam's counters since the process started.
pub fn snapshot() -> Vec<(&'static Seam, Counts)> {
    seams().iter().map(|s| (*s, s.counts())).collect()
}

/// The guest functions the tick's `World` rows call out to
/// (`crate::sim_tick::Callouts::call`), each a [`Seam`] with `dir`
/// `callout`: its calls and their time, the seams around the call included.
static CALLOUTS: Mutex<Vec<&'static Seam>> = Mutex::new(Vec::new());

/// The callout counter for the callee named `name`, made on first use.
pub fn callout(name: &'static str) -> &'static Seam {
    let mut all = CALLOUTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = all.iter().find(|s| s.name == name) {
        return s;
    }
    let s: &'static Seam = Box::leak(Box::new(Seam { name, dir: "callout", unit: "", ..Seam::default() }));
    all.push(s);
    s
}

/// [`callout`] for a name the caller holds a `&'static str` of, found without the lock after
/// the thread's first use: a callout made thousands of times a tick looks its counter up here.
pub fn callout_cached(name: &'static str) -> &'static Seam {
    thread_local! {
        static FOUND: std::cell::RefCell<std::collections::HashMap<(usize, usize), &'static Seam>> = std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let key = (name.as_ptr() as usize, name.len());
    if let Some(s) = FOUND.with(|f| f.borrow().get(&key).copied()) {
        return s;
    }
    let s = callout(name);
    FOUND.with(|f| f.borrow_mut().insert(key, s));
    s
}

/// The callout counter named `<prefix><addr in hex>` (`sim_ai_270930`), made
/// on first use: a port's entries and its guest calls are counted by address,
/// a name per address leaked once and found again through a map.
pub fn callout_at(prefix: &'static str, addr: u32) -> &'static Seam {
    static NAMED: Mutex<Option<std::collections::HashMap<(&'static str, u32), &'static Seam>>> = Mutex::new(None);
    let mut named = NAMED.lock().unwrap_or_else(|e| e.into_inner());
    let map = named.get_or_insert_with(Default::default);
    if let Some(s) = map.get(&(prefix, addr)) {
        return s;
    }
    let name: &'static str = Box::leak(format!("{prefix}{addr:x}").into_boxed_str());
    let s = callout(name);
    map.insert((prefix, addr), s);
    s
}

/// Every callee's counters since the process started.
pub fn callout_snapshot() -> Vec<(&'static Seam, Counts)> {
    CALLOUTS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|s| (*s, s.counts())).collect()
}

/// Each callee's slowest call since the last take, for the callees called
/// since: the agent's capture takes them at every tick mark.
pub fn callout_take_slowest() -> Vec<(&'static str, Slowest)> {
    let all: Vec<&'static Seam> = CALLOUTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    all.into_iter().filter_map(|s| s.take_slowest().map(|w| (s.name, w))).collect()
}

/// What changed from `before` to `now`, by name, leaving out what did
/// nothing: a reader of the counters keeps its last snapshot and diffs.
pub fn changes(now: &[(&'static Seam, Counts)], before: &[(&'static Seam, Counts)]) -> Vec<(&'static str, Counts)> {
    now.iter()
        .filter_map(|(s, c)| {
            let b = before.iter().find(|(x, _)| x.name == s.name).map_or(Counts::default(), |(_, b)| *b);
            let d = c.minus(b);
            (d.calls > 0).then_some((s.name, d))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seam_counts_its_crossings_time_and_items() {
        let s = seam("test seam counts", "read", "pools");
        assert!(std::ptr::eq(s, seam("test seam counts", "read", "pools")), "one seam per name");
        for vouched in [true, false, true] {
            let _t = s.time();
            s.watched(vouched, 2);
            s.items(1, 14);
        }
        let c = s.counts();
        assert_eq!((c.calls, c.vouched, c.pages, c.read, c.kept), (3, 2, 6, 3, 42));
        assert!(snapshot().iter().any(|(x, _)| x.name == "test seam counts"));
    }

    #[test]
    fn changes_give_what_moved_between_two_snapshots() {
        let s = seam("test seam changes", "write", "");
        let c = callout("test callee");
        drop(s.time());
        let before = snapshot();
        assert!(!changes(&snapshot(), &before).iter().any(|(n, _)| *n == "test seam changes"), "nothing new");
        drop(s.time());
        drop(s.time());
        let moved = changes(&snapshot(), &before);
        let (_, d) = moved.iter().find(|(n, _)| *n == "test seam changes").expect("the seam moved");
        assert_eq!(d.calls, 2);
        drop(c.time());
        assert!(!snapshot().iter().any(|(x, _)| x.name == "test callee"), "callouts are not seams");
        assert_eq!(callout_snapshot().iter().find(|(x, _)| x.name == "test callee").map(|(_, c)| c.calls), Some(1));
    }

    #[test]
    fn a_callout_keeps_its_slowest_call_until_taken() {
        let c = callout("test slowest callee");
        assert!(c.is_slowest(5));
        c.set_slowest(Slowest { ns: 5, args: vec![("eax", 1)] });
        assert!(!c.is_slowest(3), "a faster call is not kept");
        assert!(c.is_slowest(9));
        c.set_slowest(Slowest { ns: 9, args: vec![("eax", 2)] });
        let taken = callout_take_slowest();
        let (_, w) = taken.iter().find(|(n, _)| *n == "test slowest callee").expect("taken");
        assert_eq!(w, &Slowest { ns: 9, args: vec![("eax", 2)] });
        assert!(!callout_take_slowest().iter().any(|(n, _)| *n == "test slowest callee"), "the take starts a new window");
        assert!(c.is_slowest(1), "and the next call is the window's slowest");
    }

    /// While a callout is in flight a seam counts every crossing and times one in `SAMPLE`,
    /// counting that one `SAMPLE` times; outside one every crossing is timed. A callout's own
    /// call is recorded with the time its caller measured, and found again without the lock.
    #[test]
    fn a_callouts_seams_are_sampled_and_its_own_call_is_recorded() {
        let s = seam("test sampled seam", "write", "");
        let scope = enter_callout();
        for _ in 0..2 * SAMPLE {
            drop(s.time());
        }
        let c = s.counts();
        assert_eq!(c.calls, 2 * SAMPLE, "every crossing is counted");
        assert_eq!(c.ns % SAMPLE, 0, "two timed crossings are counted {SAMPLE} times each: {}", c.ns);
        drop(scope);
        let quiet = seam("test unsampled seam", "write", "");
        for _ in 0..3 {
            drop(quiet.time());
        }
        assert_eq!(quiet.counts().calls, 3);
        let name = "test recorded callee";
        let r = callout_cached(name);
        assert!(std::ptr::eq(r, callout(name)) && std::ptr::eq(r, callout_cached(name)));
        r.record(40);
        r.record(2);
        assert_eq!((r.counts().calls, r.counts().ns), (2, 42));
    }

    #[test]
    fn a_callout_by_address_is_named_by_its_prefix_and_hex() {
        let c = callout_at("test_at_", 0x27_0930);
        assert_eq!(c.name, "test_at_270930");
        assert!(std::ptr::eq(c, callout_at("test_at_", 0x27_0930)), "one counter per address");
        assert!(std::ptr::eq(c, callout("test_at_270930")), "the same counter as by its name");
        assert!(!std::ptr::eq(c, callout_at("test_other_", 0x27_0930)), "a prefix of its own");
    }
}
