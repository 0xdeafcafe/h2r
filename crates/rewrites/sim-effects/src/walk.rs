//! The effect walk of the phase entry `0x176e40`, over the effects pool.
//!
//! Retail reads the tick length once, then visits the live effects of the
//! array at `[0x4ea93c]` in index order. For each:
//!
//! 1. `0x1794e0(handle)` (`bodies::alive`): true skips the effect (it was
//!    deleted or its owner is gone);
//! 2. `0x179730` (`bodies::culled`): true skips it (suspended or culled);
//! 3. if the effect's flag byte has bit 6 ([`flag::RETIRES`]) and its
//!    lifetime word is -1, `0x1774f0` (`bodies::delete`) deletes it;
//! 4. otherwise `0x1792b0(handle, dt)` (a guest callout) runs its events.
//!
//! The next live index is scanned after each effect, from the pool as the
//! callees left it, as retail scans the array's bitmap with its header
//! read again. The row is `engine::effects_seam::rows`; this is what it
//! asks the pool.

use crate::table::{EffectTable, NONE, flag};

/// The effects array's pointer and an element's size.
pub use crate::table::{ARRAY, STRIDE as DATUM};

/// The guest functions the walk calls, in its order.
pub const ALIVE: u32 = 0x0017_94e0;
pub const CULLED: u32 = 0x0017_9730;
pub const DELETE: u32 = 0x0017_74f0;
pub const UPDATE: u32 = 0x0017_92b0;

/// The first live effect's handle.
pub fn first(t: &EffectTable) -> Option<u32> {
    t.next_live(0).map(|h| h.raw())
}

/// The live effect's handle after `handle`'s slot.
pub fn next(t: &EffectTable, handle: u32) -> Option<u32> {
    t.next_live((handle & 0xffff) + 1).map(|h| h.raw())
}

/// Step 3: the effect is deleted instead of updated. A handle that is no
/// longer live is a bug in the walk: it panics by name.
pub fn retires(t: &EffectTable, handle: u32) -> bool {
    let Some(effect) = t.handle_at(handle as u16).and_then(|h| t.get(h)) else {
        panic!("effects: the walk's handle {handle:#x} is not live at its retire test");
    };
    effect.flags() & flag::RETIRES != 0 && effect.lifetime() == NONE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::Effect;

    fn table(live: &[u16]) -> EffectTable {
        let mut t = EffectTable::new(0x100, 0x6566);
        let top = live.iter().copied().max().map_or(0, |m| m + 1);
        // Fill every slot first: the pool reuses the lowest free slot, so
        // freeing as it goes would hand the same slot out again.
        let handles: Vec<_> = (0..top).map(|_| t.alloc(Effect::default()).unwrap()).collect();
        for (slot, h) in handles.into_iter().enumerate() {
            if !live.contains(&(slot as u16)) {
                t.delete(h).unwrap();
            }
        }
        t
    }

    #[test]
    fn the_walk_visits_live_slots_in_index_order() {
        let t = table(&[3, 4, 33, 69]);
        let mut seen = Vec::new();
        let mut h = first(&t);
        while let Some(handle) = h {
            seen.push(handle & 0xffff);
            h = next(&t, handle);
        }
        assert_eq!(seen, [3, 4, 33, 69]);
        assert_eq!(first(&table(&[])), None);
    }

    #[test]
    fn a_handle_is_the_pools_salt_and_index() {
        let t = table(&[2]);
        let handle = first(&t).unwrap();
        assert_eq!(handle, t.handle_at(2).unwrap().raw());
        assert_eq!(handle & 0xffff, 2);
        assert_ne!(handle >> 16, 0);
    }

    #[test]
    fn a_flagged_effect_with_no_lifetime_retires() {
        let mut t = table(&[0, 1]);
        let h = t.handle_at(0).unwrap();
        assert!(!retires(&t, h.raw()));
        t.get_mut(h).unwrap().set_flags(flag::RETIRES);
        assert!(!retires(&t, h.raw()), "a lifetime of 0 holds it");
        t.get_mut(h).unwrap().set_lifetime(NONE);
        assert!(retires(&t, h.raw()));
        t.get_mut(h).unwrap().set_flags(0xffff & !flag::RETIRES);
        assert!(!retires(&t, h.raw()), "bit 6 only");
    }

    #[test]
    #[should_panic(expected = "effects: the walk's handle 0x5 is not live at its retire test")]
    fn a_retire_test_of_a_free_slot_panics_by_name() {
        retires(&table(&[0]), 5);
    }
}
