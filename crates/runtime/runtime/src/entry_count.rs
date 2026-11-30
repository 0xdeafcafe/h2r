//! Entry counts behind the agent's `profile.entries`
//! (docs/extensions/agent/agent-api-render.md, "Entry counts"): how often each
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
//! dispatched transfer. Watched, a count is a dense array lookup: an index
//! over `[lowest, highest]` watched address maps an entry to its slot, and
//! the slot's `AtomicU64` takes the increment (a read lock on the structure,
//! no hashing), so `H2_COVERAGE=all` ([`crate::Runtime::watch_entries`] over
//! every lifted entry) stays cheap per entry (docs/extensions/agent/agent-api-render.md,
//! "Entry counts").

use std::collections::BTreeMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// The widest span from the lowest to the highest watched address: the index
/// holds a `u32` per byte of it (lazily zeroed, 256 MiB at the limit).
pub const MAX_SPAN: u32 = 1 << 26;

/// The watched entries: `index[addr - lo]` is slot + 1 (0: not watched).
#[derive(Default)]
struct Dense {
    lo: u32,
    index: Box<[u32]>,
    /// Ascending; slot `i` is `addrs[i]`.
    addrs: Box<[u32]>,
    counts: Box<[AtomicU64]>,
}

impl Dense {
    fn build(counts: BTreeMap<u32, u64>) -> Result<Self, String> {
        let (Some((&lo, _)), Some((&hi, _))) = (counts.first_key_value(), counts.last_key_value()) else {
            return Ok(Self::default());
        };
        let span = hi - lo;
        if span >= MAX_SPAN {
            return Err(format!(
                "watched entries span {lo:#x}..{hi:#x}; at most {MAX_SPAN:#x} bytes from lowest to highest"
            ));
        }
        let mut index = vec![0u32; span as usize + 1];
        for (i, a) in counts.keys().enumerate() {
            index[(a - lo) as usize] = i as u32 + 1;
        }
        Ok(Self {
            lo,
            index: index.into_boxed_slice(),
            addrs: counts.keys().copied().collect(),
            counts: counts.values().map(|&n| AtomicU64::new(n)).collect(),
        })
    }
    #[inline(always)]
    fn slot(&self, pc: u32) -> Option<usize> {
        match self.index.get(pc.wrapping_sub(self.lo) as usize) {
            Some(&s) if s != 0 => Some(s as usize - 1),
            _ => None,
        }
    }
}

/// The counts of one runtime.
#[derive(Default)]
pub struct EntryCounts {
    armed: AtomicBool,
    dense: RwLock<Dense>,
}

impl EntryCounts {
    /// Whether any address is watched. The runner's only unwatched cost.
    #[inline(always)]
    pub(crate) fn armed(&self) -> bool {
        self.armed.load(Relaxed)
    }
    fn read_lock(&self) -> std::sync::RwLockReadGuard<'_, Dense> {
        self.dense.read().unwrap_or_else(|e| e.into_inner())
    }
    /// Start counting `addrs` (those already counted keep their counts).
    /// Refused, with nothing changed, when the watched set would span more
    /// than [`MAX_SPAN`] bytes.
    pub(crate) fn watch(&self, addrs: &[u32]) -> Result<(), String> {
        let mut g = self.dense.write().unwrap_or_else(|e| e.into_inner());
        let mut all: BTreeMap<u32, u64> = g
            .addrs
            .iter()
            .zip(g.counts.iter())
            .map(|(&a, c)| (a, c.load(Relaxed)))
            .collect();
        for &a in addrs {
            all.entry(a).or_insert(0);
        }
        *g = Dense::build(all)?;
        self.armed.store(!g.addrs.is_empty(), Relaxed);
        Ok(())
    }
    /// Stop counting and forget every count.
    pub(crate) fn clear(&self) {
        self.armed.store(false, Relaxed);
        *self.dense.write().unwrap_or_else(|e| e.into_inner()) = Dense::default();
    }
    /// One entry to `pc`; call only when [`armed`](Self::armed).
    #[inline]
    pub(crate) fn note(&self, pc: u32) {
        let d = self.read_lock();
        if let Some(s) = d.slot(pc) {
            d.counts[s].fetch_add(1, Relaxed);
        }
    }
    /// `(addr, entries)` for each of `addrs` (0 when not watched), in
    /// order; `reset` zeroes the counts it read.
    pub(crate) fn read(&self, addrs: &[u32], reset: bool) -> Vec<(u32, u64)> {
        let d = self.read_lock();
        addrs
            .iter()
            .map(|&a| match d.slot(a) {
                Some(s) => (a, if reset { d.counts[s].swap(0, Relaxed) } else { d.counts[s].load(Relaxed) }),
                None => (a, 0),
            })
            .collect()
    }
    /// `(addr, entries)` for every watched entry entered at least once,
    /// ascending.
    pub(crate) fn entered(&self) -> Vec<(u32, u64)> {
        let d = self.read_lock();
        d.addrs
            .iter()
            .zip(d.counts.iter())
            .map(|(&a, c)| (a, c.load(Relaxed)))
            .filter(|&(_, n)| n > 0)
            .collect()
    }
    /// The watched addresses, ascending.
    pub(crate) fn watched(&self) -> Vec<u32> {
        self.read_lock().addrs.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwatched_is_disarmed_and_counts_only_watched_addresses() {
        let c = EntryCounts::default();
        assert!(!c.armed());
        c.watch(&[]).unwrap();
        assert!(!c.armed(), "an empty set stays disarmed");
        c.watch(&[0x1000, 0x2000]).unwrap();
        assert!(c.armed());
        c.note(0x1000);
        c.note(0x1000);
        c.note(0x3000);
        assert_eq!(c.read(&[0x1000, 0x2000, 0x3000], false), [(0x1000, 2), (0x2000, 0), (0x3000, 0)]);
        // Watching more keeps the counts already taken.
        c.watch(&[0x1000, 0x4000]).unwrap();
        assert_eq!(c.watched(), [0x1000, 0x2000, 0x4000]);
        assert_eq!(c.read(&[0x1000], true), [(0x1000, 2)]);
        assert_eq!(c.read(&[0x1000], false), [(0x1000, 0)]);
        c.clear();
        assert!(!c.armed() && c.watched().is_empty());
    }

    #[test]
    fn entered_lists_only_hit_entries_and_a_wide_span_is_refused() {
        let c = EntryCounts::default();
        c.watch(&[0x3000, 0x1000, 0x2000]).unwrap();
        c.note(0x2000);
        c.note(0x2000);
        c.note(0x2001);
        assert_eq!(c.entered(), [(0x2000, 2)]);
        assert!(c.watch(&[0x1000 + MAX_SPAN]).is_err());
        assert_eq!(c.watched(), [0x1000, 0x2000, 0x3000], "a refused watch changes nothing");
        assert_eq!(c.entered(), [(0x2000, 2)]);
    }
}
