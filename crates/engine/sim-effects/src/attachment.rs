//! The delete's salt check `177590` (docs/engine/sim-effects/effects-parts.md): the
//! effect's object forgets the effect, over the objects store.
//!
//! The guest function looks the effect's object up (`badc0` with every kind
//! allowed) and walks the object's attachment table: eight-byte entries, a
//! kind byte then a handle word, at the body offset the signed word `+11e`
//! names, `+11c` bytes long. The first entry that holds the effect's handle
//! and has kind 2 gets its handle word set to -1; entries of other kinds
//! with the same handle are passed over.

use sim_objects::ObjectTable;
use sim_world::Handle;

use crate::table::NONE;

/// The body word holding the attachment table's size in bytes.
const SIZE: usize = 0x11c;
/// The body word holding the table's offset from the body's start.
const OFFSET: usize = 0x11e;
/// An attachment entry's size, its kind byte and handle word.
const ENTRY: usize = 8;
const KIND: usize = 0;
const KEY: usize = 4;
/// The kind of entry an effect makes.
pub const EFFECT_ENTRY: u8 = 2;

/// `177590 (esi: effect handle)`, given the effect's object (`+48`).
///
/// Nothing happens when the effect has no object, the object is not live,
/// or its table is empty. Returns whether an entry was cleared. A table
/// that reaches outside the body panics by name (`ObjectRecord::body_u32`),
/// as the offsets belong to a body that is not this object's.
pub fn forget_effect(objects: &mut ObjectTable, object: u32, effect: u32) -> bool {
    if object == NONE {
        return false;
    }
    let Some(record) = objects.get_mut(Handle::from_raw(object)) else {
        return false;
    };
    // `shr edx, 3` of the sign-extended word, then a signed test.
    let count = ((record.body_u16(SIZE) as i16 as i32 as u32) >> 3) as i32;
    if count <= 0 {
        return false;
    }
    let Some(table) = record.body_offset(OFFSET) else {
        return logging::gap!(false, "effect delete: the object's attachment table starts before its body (retail reads the record before it); no entry is found");
    };
    for entry in 0..count as usize {
        let at = table + entry * ENTRY;
        if record.body_u32(at + KEY) == effect && record.body_u8(at + KIND) == EFFECT_ENTRY {
            record.set_body_u32(at + KEY, NONE);
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_objects::ObjectRecord;

    const TABLE: usize = 0x130;

    /// An object with `entries` (kind, handle) in its attachment table.
    fn object(entries: &[(u8, u32)]) -> (ObjectTable, Handle) {
        let mut body = ObjectRecord::with_core(0, 1, 0x200);
        body.set_body_u16(SIZE, (entries.len() * ENTRY) as u16);
        body.set_body_u16(OFFSET, TABLE as u16);
        for (i, &(kind, key)) in entries.iter().enumerate() {
            body.set_body_u8(TABLE + i * ENTRY + KIND, kind);
            body.set_body_u32(TABLE + i * ENTRY + KEY, key);
        }
        let mut t = ObjectTable::default();
        let h = t.alloc(body).unwrap();
        (t, h)
    }

    fn keys(t: &ObjectTable, h: Handle, n: usize) -> Vec<u32> {
        let r = t.get(h).unwrap();
        (0..n).map(|i| r.body_u32(TABLE + i * ENTRY + KEY)).collect()
    }

    #[test]
    fn the_first_effect_entry_with_the_handle_is_cleared() {
        let (mut t, h) = object(&[(1, 0x77), (EFFECT_ENTRY, 0x77), (EFFECT_ENTRY, 0x77)]);
        assert!(forget_effect(&mut t, h.raw(), 0x77));
        assert_eq!(keys(&t, h, 3), [0x77, NONE, 0x77], "the kind-1 entry is passed over; only the first match goes");
    }

    #[test]
    fn another_handle_or_kind_changes_nothing() {
        let (mut t, h) = object(&[(EFFECT_ENTRY, 0x78), (3, 0x77)]);
        assert!(!forget_effect(&mut t, h.raw(), 0x77));
        assert_eq!(keys(&t, h, 2), [0x78, 0x77]);
    }

    #[test]
    fn no_object_a_stale_object_or_no_entries_do_nothing() {
        let (mut t, h) = object(&[]);
        assert!(!forget_effect(&mut t, h.raw(), 0x77), "an empty table");
        assert!(!forget_effect(&mut t, NONE, 0x77), "no object");
        let stale = Handle::from_raw(h.raw() ^ 0x0001_0000);
        assert!(!forget_effect(&mut t, stale.raw(), 0x77), "a handle whose salt is not the slot's");
    }

    #[test]
    fn a_negative_size_counts_as_a_huge_table_and_reads_past_the_body() {
        // The guest's shift is logical on the sign-extended word, so a
        // negative size walks until it leaves the body: a named panic here.
        let (mut t, h) = object(&[(1, 1)]);
        t.get_mut(h).unwrap().set_body_u16(SIZE, 0x8000);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| forget_effect(&mut t, h.raw(), 0x77)));
        assert!(r.is_err());
    }
}
