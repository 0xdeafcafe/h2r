//! The bookkeeping of reads in flight: which are pending, which are done,
//! which to hand over and which to drop (docs/extensions/game/vr-head-look.md,
//! "Latency"). It holds no GPU state, so the rules are tested without a
//! device; [`crate::readback::PipelinedReader`] runs them.
//!
//! A read is admitted with a `tag` (the eye stream's pose id; 0 means
//! untagged and is never stale). It is completed when its bytes arrive,
//! in any order. [`Ring::drain`] hands over the completed reads oldest
//! first and drops, as stale, any read whose tag is older than the newest
//! tag already handed over (or found ahead of it in the same drain): a
//! newer picture went out, so an older one is not worth feeding.
//! A tag below the newest one seen starts a new run of ids (each headset
//! connection, replay and posed rig counts from 1 again) and restarts the
//! order, so the new run is not dropped as older than the last.

/// What [`Ring::drain`] says about one read.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict<T> {
    /// Hand it over.
    Deliver(T),
    /// A newer picture went first; answer it with an error.
    Stale(T),
}

struct Slot<T> {
    seq: u64,
    tag: u64,
    done: Option<T>,
}

/// Up to `cap` reads in flight, in request order.
pub struct Ring<T> {
    cap: usize,
    next: u64,
    slots: Vec<Slot<T>>,
    /// The newest tag handed over.
    newest: u64,
}

impl<T> Ring<T> {
    pub fn new(cap: usize) -> Self {
        Self { cap, next: 0, slots: Vec::new(), newest: 0 }
    }

    /// Reads admitted and not yet handed over or dropped.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Whether a new read would be refused (the saturation guard).
    pub fn is_full(&self) -> bool {
        self.slots.len() >= self.cap
    }

    /// Admits a read: its sequence number, or `None` with the ring full.
    pub fn admit(&mut self, tag: u64) -> Option<u64> {
        if self.is_full() {
            return None;
        }
        // A tag below the newest handed over or admitted is a new run of
        // ids (a reconnected headset, a replay, an agent's posed rig: each
        // starts its ids again): the order restarts with it, and the reads
        // still in flight become untagged so none of them outranks it.
        // Without this every later read is stale until the ids pass the
        // old run's, and the stream and `vr.capture` hand over nothing.
        if tag != 0 && (tag < self.newest || self.slots.iter().any(|s| s.tag > tag)) {
            self.newest = 0;
            for slot in &mut self.slots {
                slot.tag = 0;
            }
        }
        let seq = self.next;
        self.next += 1;
        self.slots.push(Slot { seq, tag, done: None });
        Some(seq)
    }

    /// The read `seq` has its bytes (or its error). Unknown reads are
    /// ignored.
    pub fn complete(&mut self, seq: u64, value: T) {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.seq == seq) {
            slot.done = Some(value);
        }
    }

    /// The completed reads to answer now, oldest first. A pending read
    /// does not hold back a completed one behind it. Of the completed
    /// reads only those not older (by tag) than the newest completed or
    /// handed over are delivered; the rest are stale. A pending read
    /// older than a delivered one is stale when it completes.
    pub fn drain(&mut self) -> Vec<Verdict<T>> {
        let mut out = Vec::new();
        let top = self.slots.iter().filter(|s| s.done.is_some()).map(|s| s.tag).max().unwrap_or(0);
        let mut at = 0;
        while at < self.slots.len() {
            if self.slots[at].done.is_none() {
                at += 1;
                continue;
            }
            let Slot { tag, done, .. } = self.slots.remove(at);
            let Some(value) = done else { continue };
            let stale = tag != 0 && (tag < self.newest || tag < top);
            if stale {
                out.push(Verdict::Stale(value));
            } else {
                self.newest = self.newest.max(tag);
                out.push(Verdict::Deliver(value));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delivered<T: Copy>(v: &[Verdict<T>]) -> Vec<T> {
        v.iter().filter_map(|v| if let Verdict::Deliver(x) = v { Some(*x) } else { None }).collect()
    }

    /// The ring refuses reads past its capacity and admits again once
    /// one is handed over (the saturation guard's rule).
    #[test]
    fn a_full_ring_refuses_until_a_read_is_handed_over() {
        let mut ring = Ring::new(3);
        let seqs: Vec<_> = (1..=3).map(|t| ring.admit(t).unwrap()).collect();
        assert!(ring.is_full());
        assert!(ring.admit(4).is_none());
        ring.complete(seqs[0], 'a');
        assert_eq!(delivered(&ring.drain()), vec!['a']);
        assert!(!ring.is_full());
        assert!(ring.admit(4).is_some());
    }

    /// A completed read does not wait for a pending older one; the
    /// older one, finishing later, is dropped by its tag.
    #[test]
    fn a_ready_read_goes_ahead_of_a_pending_older_one_which_is_then_stale() {
        let mut ring = Ring::new(3);
        let s: Vec<_> = (1..=3).map(|t| ring.admit(t).unwrap()).collect();
        ring.complete(s[2], 'c');
        ring.complete(s[1], 'b');
        assert_eq!(ring.drain(), vec![Verdict::Stale('b'), Verdict::Deliver('c')]);
        ring.complete(s[0], 'a');
        assert_eq!(ring.drain(), vec![Verdict::Stale('a')]);
        assert!(ring.is_empty());
    }

    /// Reads that finish in request order are all delivered: nothing is
    /// dropped when no newer picture went ahead.
    #[test]
    fn reads_that_finish_in_order_are_all_delivered() {
        let mut ring = Ring::new(3);
        let s: Vec<_> = (1..=3).map(|t| ring.admit(t).unwrap()).collect();
        for (i, c) in ['a', 'b', 'c'].into_iter().enumerate() {
            ring.complete(s[i], c);
            assert_eq!(delivered(&ring.drain()), vec![c]);
        }
    }

    /// Ids that start again (a new headset run, a replay, a posed rig)
    /// restart the order: the new run's reads are delivered, not dropped
    /// as older than the last run's.
    #[test]
    fn a_new_run_of_ids_is_delivered_after_a_higher_old_one() {
        let mut ring = Ring::new(3);
        let old = ring.admit(176_726).unwrap();
        ring.complete(old, 'o');
        assert_eq!(delivered(&ring.drain()), vec!['o']);
        let pending_old = ring.admit(176_727).unwrap();
        let first = ring.admit(38).unwrap();
        ring.complete(first, 'a');
        assert_eq!(delivered(&ring.drain()), vec!['a']);
        ring.complete(pending_old, 'p');
        assert_eq!(delivered(&ring.drain()), vec!['p'], "the old run's read in flight is untagged, not a new top");
        let next = ring.admit(39).unwrap();
        ring.complete(next, 'b');
        assert_eq!(delivered(&ring.drain()), vec!['b']);
    }

    /// A read older by tag than one already handed over is dropped and
    /// frees its slot.
    #[test]
    fn a_read_older_than_one_delivered_is_dropped_by_tag() {
        let mut ring = Ring::new(3);
        let old = ring.admit(5).unwrap();
        let new = ring.admit(9).unwrap();
        ring.complete(new, 'n');
        assert_eq!(delivered(&ring.drain()), vec!['n']);
        ring.complete(old, 'o');
        assert_eq!(ring.drain(), vec![Verdict::Stale('o')]);
        assert!(ring.is_empty());
    }

    /// Tag 0 is untagged: delivered whatever came before it.
    #[test]
    fn untagged_reads_are_never_stale() {
        let mut ring = Ring::new(3);
        let a = ring.admit(7).unwrap();
        let b = ring.admit(0).unwrap();
        ring.complete(a, 'a');
        ring.complete(b, 'b');
        assert_eq!(delivered(&ring.drain()), vec!['a', 'b']);
    }

    /// Completing an unknown read changes nothing.
    #[test]
    fn completing_an_unknown_read_is_ignored() {
        let mut ring: Ring<char> = Ring::new(2);
        ring.complete(42, 'x');
        assert!(ring.drain().is_empty());
    }
}
