//! Entry counts behind the agent's `profile.entries`
//! (docs/runtime/agent-api-render.md, "Entry counts"): how often each
//! watched lifted function entry is entered, so a range of lifted code that
//! never runs in a real game can be told from one that does.
//!
//! The watched set also lives in [`Dispatch`](crate::Dispatch) so the entry
//! table sees it: a watched entry's element holds the host-call thunk, like
//! an overridden one, so a direct call from another body reaches the
//! runner's step and is counted there. A call between two functions of one
//! generated body is a C call and is not an entry here.
//!
//! Unwatched, the runner pays one relaxed load of [`EntryCounts::armed`] per
//! dispatched transfer.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The counts of one runtime.
#[derive(Default)]
pub struct EntryCounts {
    armed: AtomicBool,
    counts: Mutex<HashMap<u32, u64>>,
}

impl EntryCounts {
    /// Whether any address is watched. The runner's only unwatched cost.
    #[inline(always)]
    pub(crate) fn armed(&self) -> bool {
        self.armed.load(Relaxed)
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u32, u64>> {
        self.counts.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Start counting `addrs` (those already counted keep their counts).
    pub(crate) fn watch(&self, addrs: &[u32]) {
        let mut g = self.lock();
        for &a in addrs {
            g.entry(a).or_insert(0);
        }
        self.armed.store(!g.is_empty(), Relaxed);
    }
    /// Stop counting and forget every count.
    pub(crate) fn clear(&self) {
        self.armed.store(false, Relaxed);
        self.lock().clear();
    }
    /// One entry to `pc`; call only when [`armed`](Self::armed).
    #[cold]
    #[inline(never)]
    pub(crate) fn note(&self, pc: u32) {
        if let Some(n) = self.lock().get_mut(&pc) {
            *n += 1;
        }
    }
    /// `(addr, entries)` for each of `addrs` (0 when not watched), in
    /// order; `reset` zeroes the counts it read.
    pub(crate) fn read(&self, addrs: &[u32], reset: bool) -> Vec<(u32, u64)> {
        let mut g = self.lock();
        addrs
            .iter()
            .map(|&a| match g.get_mut(&a) {
                Some(n) => (a, if reset { std::mem::take(n) } else { *n }),
                None => (a, 0),
            })
            .collect()
    }
    /// The watched addresses, ascending.
    pub(crate) fn watched(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.lock().keys().copied().collect();
        v.sort_unstable();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwatched_is_disarmed_and_counts_only_watched_addresses() {
        let c = EntryCounts::default();
        assert!(!c.armed());
        c.watch(&[]);
        assert!(!c.armed(), "an empty set stays disarmed");
        c.watch(&[0x1000, 0x2000]);
        assert!(c.armed());
        c.note(0x1000);
        c.note(0x1000);
        c.note(0x3000);
        assert_eq!(c.read(&[0x1000, 0x2000, 0x3000], false), [(0x1000, 2), (0x2000, 0), (0x3000, 0)]);
        // Watching more keeps the counts already taken.
        c.watch(&[0x1000, 0x4000]);
        assert_eq!(c.watched(), [0x1000, 0x2000, 0x4000]);
        assert_eq!(c.read(&[0x1000], true), [(0x1000, 2)]);
        assert_eq!(c.read(&[0x1000], false), [(0x1000, 0)]);
        c.clear();
        assert!(!c.armed() && c.watched().is_empty());
    }
}
