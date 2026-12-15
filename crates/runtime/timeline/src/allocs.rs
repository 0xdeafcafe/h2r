//! A per-thread count of heap allocations, for timers that want to say how
//! many a span made (`bots::timing`). The process's global allocator bumps
//! it (`mem_watch::TaggedAllocator`); a binary whose allocator does not
//! reads zero on every thread, which a timer reports as not counted.
//!
//! The counter is const, destructor-free thread-local storage, so the
//! allocator can touch it without allocating.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

/// Set once the global allocator has counted anything.
static COUNTING: AtomicBool = AtomicBool::new(false);

/// One allocation (or growing reallocation) on this thread. Called from
/// the global allocator.
#[inline]
pub fn note() {
    let _ = COUNT.try_with(|c| {
        let n = c.get();
        if n == 0 {
            COUNTING.store(true, Ordering::Relaxed);
        }
        c.set(n.wrapping_add(1));
    });
}

/// Allocations this thread has made so far.
#[inline]
pub fn thread() -> u64 {
    COUNT.try_with(Cell::get).unwrap_or(0)
}

/// Whether the global allocator counts allocations at all.
pub fn counting() -> bool {
    COUNTING.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_per_thread() {
        let before = super::thread();
        super::note();
        super::note();
        assert_eq!(super::thread() - before, 2);
        assert!(super::counting());
        std::thread::spawn(|| assert_eq!(super::thread(), 0))
            .join()
            .unwrap();
    }
}
