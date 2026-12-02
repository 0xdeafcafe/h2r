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
//! clock reads and a few adds. [`tick_marks`] takes what changed since the
//! last call, for the per-tick breakdown a capture keeps.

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
    /// Times one crossing until the guard drops.
    pub fn time(&'static self) -> Crossing {
        Crossing { seam: self, start: Instant::now() }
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
    start: Instant,
}

impl Drop for Crossing {
    fn drop(&mut self) {
        let ns = u64::try_from(Instant::now().duration_since(self.start).as_nanos()).unwrap_or(u64::MAX);
        self.seam.calls.fetch_add(1, Relaxed);
        self.seam.ns.fetch_add(ns, Relaxed);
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

/// The last [`tick_marks`] call's counters, to take the change from.
static LAST: Mutex<Vec<(&'static str, Counts)>> = Mutex::new(Vec::new());

/// What each seam did since the last call (seams that did nothing are left
/// out): the tick driver calls it once a tick, for the tick's breakdown.
pub fn tick_marks() -> Vec<(&'static str, Counts)> {
    let now = snapshot();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let out = now
        .iter()
        .filter_map(|(s, c)| {
            let before = last.iter().find(|(n, _)| *n == s.name).map_or(Counts::default(), |(_, b)| *b);
            let d = c.minus(before);
            (d.calls > 0).then_some((s.name, d))
        })
        .collect();
    *last = now.into_iter().map(|(s, c)| (s.name, c)).collect();
    out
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
    fn tick_marks_give_what_changed_since_the_last_call() {
        let s = seam("test seam marks", "write", "");
        drop(s.time());
        let _ = tick_marks();
        assert!(!tick_marks().iter().any(|(n, _)| *n == "test seam marks"), "nothing new");
        drop(s.time());
        drop(s.time());
        let m = tick_marks();
        let (_, c) = m.iter().find(|(n, _)| *n == "test seam marks").expect("the seam moved");
        assert_eq!(c.calls, 2);
    }
}
