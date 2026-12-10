//! The marker lookups an effect's creation makes, kept for the agent
//! (`world.effect_systems`, docs/extensions/agent/agent-api-world.md).
//!
//! `0x178360` makes each of an effect's locations from two lookups: the
//! object's markers (`b8d30`, [`crate::sim_native::marker::transforms`]) and,
//! when the effect carries a user, the first-person model's (`0x1662c1`,
//! which calls the wrapper `1d90b0`, [`crate::sim_native::marker::fill`], with
//! a node remap table). Each call made from those two functions is a [`Seen`]
//! row in a ring of [`CAPACITY`], newest last. Nothing reads the ring in the
//! game; it is an observer.

use std::collections::VecDeque;
use std::sync::Mutex;

/// Rows kept.
pub const CAPACITY: usize = 96;
/// `0x178360`'s body, up to the location from a creator's point `0x1786f0`.
pub const EFFECT_LOCATIONS: std::ops::Range<u32> = 0x0017_8360..0x0017_86f0;
/// `0x1662c1`, the first-person marker lookup.
pub const FIRST_PERSON: std::ops::Range<u32> = 0x0016_62c1..0x0016_6420;

/// Which lookup a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `b8d30` on the object, called from `0x178360`.
    Object,
    /// `1d90b0` with a remap table, called from `0x1662c1`.
    FirstPerson,
}

/// One lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub kind: Kind,
    /// The return address of the call.
    pub caller: u32,
    /// An object row: the effect element `0x178360` is building locations
    /// for (its `ebp`, the element's address); 0 for a first-person row.
    pub effect: u32,
    /// `b8d30`'s object; the render model's tag handle for a first-person row.
    pub object: u32,
    /// The group name (a string ID).
    pub name: u32,
    pub capacity: i32,
    /// Records written.
    pub count: u32,
    /// The first record's node word as written (after any remap).
    pub node: Option<u16>,
    /// A first-person row: the first selected instance's node byte before the remap.
    pub raw_node: Option<u16>,
    /// A first-person row: the remap table's address, its entry for `raw_node`, and its first eight entries.
    pub remap: u32,
    pub remap_entry: Option<u32>,
    pub remap_head: Vec<u32>,
}

static RING: Mutex<VecDeque<Seen>> = Mutex::new(VecDeque::new());

/// Keeps `row`, dropping the oldest past [`CAPACITY`].
pub fn record(row: Seen) {
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    if ring.len() == CAPACITY {
        ring.pop_front();
    }
    ring.push_back(row);
}

/// The rows, oldest first.
pub fn rows() -> Vec<Seen> {
    RING.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
}

/// Forgets every row (a map load).
pub fn clear() {
    RING.lock().unwrap_or_else(|e| e.into_inner()).clear();
    CHANGE_RING.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// What happened to an effect location (`0x1785c0` makes one, `0x16ba40` frees a datum).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `0x1785c0` made a location from a record: the record's node word,
    /// the flag argument, the effect element, the slot and the handle
    /// returned (-1 when none was made).
    Made { record_node: u16, flag: bool, effect: u32, slot: u32, handle: u32 },
    /// `0x16ba40` freed `handle` of the effect locations array, called
    /// from `caller`.
    Freed { handle: u32, caller: u32 },
}

/// Rows of [`changes`] kept.
pub const CHANGES: usize = 128;

static CHANGE_RING: Mutex<VecDeque<Change>> = Mutex::new(VecDeque::new());

/// Keeps `c`, dropping the oldest past [`CHANGES`].
pub fn record_change(c: Change) {
    let mut ring = CHANGE_RING.lock().unwrap_or_else(|e| e.into_inner());
    if ring.len() == CHANGES {
        ring.pop_front();
    }
    ring.push_back(c);
}

/// The location changes, oldest first.
pub fn changes() -> Vec<Change> {
    CHANGE_RING.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: u32) -> Seen {
        Seen {
            kind: Kind::Object,
            caller: 0x0017_84c6,
            effect: 0,
            object: n,
            name: 0x0f00_2720,
            capacity: 16,
            count: 1,
            node: Some(0),
            raw_node: None,
            remap: 0,
            remap_entry: None,
            remap_head: Vec::new(),
        }
    }

    #[test]
    fn the_ring_keeps_the_newest_rows() {
        clear();
        for n in 0..(CAPACITY as u32 + 3) {
            record(row(n));
        }
        let kept = rows();
        assert_eq!(kept.len(), CAPACITY);
        assert_eq!((kept[0].object, kept.last().unwrap().object), (3, CAPACITY as u32 + 2));
        clear();
        assert!(rows().is_empty());
    }

    #[test]
    fn effect_creation_and_the_first_person_lookup_are_ranges() {
        assert!(EFFECT_LOCATIONS.contains(&0x0017_84c6));
        assert!(!EFFECT_LOCATIONS.contains(&0x0017_8a00));
        assert!(FIRST_PERSON.contains(&0x0016_6390));
    }
}
