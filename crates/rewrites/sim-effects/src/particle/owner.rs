//! The effect owner's 16 system pairs, as Rust-owned data
//! (docs/rewrites/sim-effects/sim-effects.md, "Effect location walk and owner pairs").
//!
//! An effect datum holds 16 `(key, system)` pairs at `+0x110`, 8 bytes each,
//! that bound how many systems it owns. A pair is free when its system word
//! is -1 and its key is 0. [`has_free_pair`](Pairs::has_free) is `0x178af0`,
//! [`add`](Pairs::add) is `0x178b30` and [`forget`](Pairs::forget) is
//! `0x178b80`; the guest-memory versions are `crate::systems::{has_free_pair,
//! add_pair, forget}`.

use std::collections::BTreeMap;

use super::records::NONE;

/// An effect's pair count.
pub const PAIRS: usize = 16;

/// One effect's pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pairs {
    /// `(key, system)`; free is `(0, NONE)`.
    slots: [(u32, u32); PAIRS],
}

impl Default for Pairs {
    fn default() -> Self {
        Self { slots: [(0, NONE); PAIRS] }
    }
}

impl Pairs {
    fn free(slot: (u32, u32)) -> bool {
        slot.1 == NONE && slot.0 == 0
    }

    /// `0x178af0`: whether one pair is free.
    pub fn has_free(&self) -> bool {
        self.slots.iter().any(|&s| Self::free(s))
    }

    /// `0x178b30`: the first free pair takes `(key, system)`; none free
    /// changes nothing. Whether one was taken.
    pub fn add(&mut self, key: u32, system: u32) -> bool {
        match self.slots.iter_mut().find(|s| Self::free(**s)) {
            Some(slot) => {
                *slot = (key, system);
                true
            }
            None => false,
        }
    }

    /// `0x178b80`: the first pair whose system is `system` becomes free;
    /// none matching changes nothing.
    pub fn forget(&mut self, system: u32) {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.1 == system) {
            *slot = (0, NONE);
        }
    }

    /// The pairs as `(key, system)`, free ones `(0, NONE)`.
    pub fn slots(&self) -> [(u32, u32); PAIRS] {
        self.slots
    }

    /// Pairs read from an effect datum's `+0x110` block.
    pub fn from_slots(slots: [(u32, u32); PAIRS]) -> Self {
        Self { slots }
    }

    /// The pairs in use.
    pub fn used(&self) -> usize {
        self.slots.iter().filter(|&&s| !Self::free(s)).count()
    }
}

/// The owners of a stepper's systems, by owner handle.
#[derive(Debug, Default)]
pub struct Owners {
    by: BTreeMap<u32, Pairs>,
}

impl Owners {
    /// A new owner with every pair free.
    pub fn open(&mut self, owner: u32) {
        self.by.insert(owner, Pairs::default());
    }

    /// `0x173fd0`'s test: an owner of [`NONE`] is unbounded; any other must
    /// have a free pair (an owner never opened has none).
    pub fn has_free(&self, owner: u32) -> bool {
        owner == NONE || self.by.get(&owner).is_some_and(Pairs::has_free)
    }

    pub fn add(&mut self, owner: u32, key: u32, system: u32) {
        if let Some(p) = self.by.get_mut(&owner) {
            p.add(key, system);
        }
    }

    pub fn forget(&mut self, owner: u32, system: u32) {
        if let Some(p) = self.by.get_mut(&owner) {
            p.forget(system);
        }
    }

    /// Drop an owner whose pairs are all free.
    pub fn close_if_empty(&mut self, owner: u32) {
        if self.by.get(&owner).is_some_and(|p| p.used() == 0) {
            self.by.remove(&owner);
        }
    }

    pub fn used(&self, owner: u32) -> usize {
        self.by.get(&owner).map_or(0, Pairs::used)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_pairs_then_none_free() {
        let mut p = Pairs::default();
        for i in 0..16 {
            assert!(p.has_free());
            assert!(p.add(0x100 + i, i));
        }
        assert!(!p.has_free());
        assert!(!p.add(1, 1));
        p.forget(5);
        assert!(p.has_free());
        assert!(p.add(9, 77));
        assert_eq!(p.used(), 16);
    }

    #[test]
    fn a_key_of_zero_with_a_system_is_not_free() {
        let mut p = Pairs::default();
        assert!(p.add(0, 3));
        assert_eq!(p.used(), 1);
        p.forget(4);
        assert_eq!(p.used(), 1);
    }

    #[test]
    fn a_none_owner_is_unbounded_and_an_unopened_one_has_none() {
        let mut o = Owners::default();
        assert!(o.has_free(NONE));
        assert!(!o.has_free(3));
        o.open(3);
        assert!(o.has_free(3));
    }
}
