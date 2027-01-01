//! How many of a scenario's object names have an object: the length of the
//! table at `[0x4de2d0]`, one handle per name
//! (docs/engine/sim-objects/object-update.md, "Object names").
//!
//! `b67c0` makes the table ([`crate::object_storage`]), `b69d0` empties it,
//! `bf050` claims a name and `bf090` gives it back. Retail repeats the
//! length, 640, in every function that reads the table (`cmp ax, 280h`), and
//! `bf050` writes with no bound. Here each of them asks [`limit`] or
//! [`index`], so the table and its readers always hold the same number.
//!
//! The number is `pool_sizes::Pool::ObjectNames`'s: this build's, or
//! retail's under `H2_POOLS=original`. A test that compares a body with the
//! lifted original holds [`at`]`(ObjectLimits::RETAIL.names)` while it runs.

use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::limits::ObjectLimits;

/// Set when the game-state block had no room for this build's table.
static KEPT_RETAIL: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// What [`at`] asked for on this thread.
    static ASKED: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The names that have a place in the table: `0..limit()`.
pub fn limit() -> u32 {
    if let Some(names) = ASKED.get() {
        return names;
    }
    if KEPT_RETAIL.load(Ordering::Relaxed) {
        return ObjectLimits::RETAIL.names;
    }
    pool_sizes::sizes().of(pool_sizes::Pool::ObjectNames)
}

/// `name`'s place in the table; `None` for -1 and for a name past the
/// table, which has no object.
pub fn index(name: i16) -> Option<u32> {
    u32::try_from(name).ok().filter(|&n| n < limit())
}

/// The table was made at retail's length: every reader stops there too.
pub fn keep_retail() {
    KEPT_RETAIL.store(true, Ordering::Relaxed);
}

/// Holds [`limit`] at `names` on this thread until dropped.
#[must_use = "the limit goes back when this is dropped"]
pub struct At {
    before: Option<u32>,
    /// It belongs to the thread that made it.
    thread: PhantomData<*const ()>,
}

/// [`limit`] at `names` on this thread, for a comparison with the lifted
/// original.
pub fn at(names: u32) -> At {
    At { before: ASKED.replace(Some(names)), thread: PhantomData }
}

impl Drop for At {
    fn drop(&mut self) {
        ASKED.set(self.before);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_past_the_table_has_no_place() {
        let _names = at(0x800);
        assert_eq!(index(-1), None);
        assert_eq!(index(0), Some(0));
        assert_eq!(index(1351), Some(1351));
        assert_eq!(index(2047), Some(2047));
        assert_eq!(index(2048), None);
        assert_eq!(index(i16::MAX), None);
    }

    #[test]
    fn a_comparison_runs_at_retails_length_and_gives_it_back() {
        let _ours = at(0x800);
        {
            let _retail = at(ObjectLimits::RETAIL.names);
            assert_eq!((index(639), index(640)), (Some(639), None));
        }
        assert_eq!(index(640), Some(640));
    }
}
