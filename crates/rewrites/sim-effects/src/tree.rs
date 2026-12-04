//! The three object leaves the alive test `1794e0` used to call
//! (docs/rewrites/sim-effects/effects-parts.md, "The per-effect bodies"), over the
//! objects store: `badc0` with every kind allowed, the root ancestor
//! `baf80` and the function-values test `1794a0` (with its owner test
//! `b9ce0`). The walk's host answers them from the store; no guest call is
//! made.
//!
//! An object header is 12 bytes: salt, flags, kind, cluster and the body's
//! address. A body's parent is the datum at `+0x14`; its flags word `+4`.

use guest_layout::object::header;
use sim_objects::{ObjectCore, ObjectTable};
#[cfg(test)]
use sim_world::Handle;

use crate::table::NONE;

/// `badc0(object, -1)`: whether `object` names a live object. Retail
/// answers the body's address, which every live object has, when the handle
/// is not none, its index is below the high-water mark, its salt is not 0
/// and is the slot's, and the kind's bit is in the type bits (all of them
/// here).
pub fn valid(objects: &ObjectTable, object: u32) -> bool {
    object != NONE && objects.by_raw(object).is_some()
}

/// The longest parent chain followed: a loop in the links is a bug in the
/// store, not something retail's walks bound.
const CHAIN: usize = 1 << 16;

/// `baf80 (object: ecx) -> eax`: the root ancestor, following the parent
/// links from `object`; none in, none out. Retail indexes the header by the
/// handle's slot and does not compare the salt, so each step is the live
/// object in the slot ([`ObjectTable::at_slot_of`]); a slot the store does
/// not hold, or a loop, panics by name.
pub fn root(objects: &ObjectTable, object: u32) -> u32 {
    let mut root = NONE;
    let mut at = object;
    for _ in 0..CHAIN {
        if at == NONE {
            return root;
        }
        root = at;
        let Some((_, record)) = objects.at_slot_of(at) else {
            panic!("effects: the object {at:#x} on the alive test's parent chain is not in the objects store");
        };
        at = record.field(ObjectCore::PARENT).raw();
    }
    panic!("effects: the object {object:#x}'s parent chain does not end");
}

/// `b9ce0 (object: ecx) -> al`: whether `object` or an ancestor is marked
/// for deletion (header bit [`header::DELETE`]) or has body flag bit 0 set.
/// The headers are indexed by slot, as [`root`]'s.
pub fn marked(objects: &ObjectTable, object: u32) -> bool {
    let mut at = object;
    for _ in 0..CHAIN {
        let Some((_, record)) = objects.at_slot_of(at) else {
            panic!("effects: the object {at:#x} on the owner test's parent chain is not in the objects store");
        };
        if record.flags & header::DELETE != 0 || record.field(ObjectCore::BODY_FLAGS) & 1 != 0 {
            return true;
        }
        at = record.field(ObjectCore::PARENT).raw();
        if at == NONE {
            return false;
        }
    }
    panic!("effects: the object {object:#x}'s parent chain does not end");
}

/// `1794a0 (object: stack 0, eax: root) -> al`: whether the object has
/// function values to follow. `eax` is `baf80`'s answer for the object (the
/// alive test calls it first and leaves it in `eax`), so the header
/// [`header::ACTIVE`] bit read is the root's, by slot with the salt not
/// compared; the owner test `b9ce0` then walks from the stack's object and
/// must find neither it nor an ancestor [`marked`].
pub fn has_function_values(objects: &ObjectTable, root: u32, object: u32) -> bool {
    let Some((_, record)) = objects.at_slot_of(root) else {
        panic!("effects: the root {root:#x} of the function-values test is not in the objects store");
    };
    record.flags & header::ACTIVE != 0 && !marked(objects, object)
}

/// `b9d20 (object: eax) -> al`: whether the root of `object`'s parent chain
/// has header bit [`header::ATTACH`] set. The chain is `baf80`'s; the root's
/// header is indexed by slot, as there. Retail's none has no slot: it panics
/// by name (the lights ask it of an owner that is not none).
pub fn root_attached(objects: &ObjectTable, object: u32) -> bool {
    let at = root(objects, object);
    let Some((_, record)) = objects.at_slot_of(at) else {
        panic!("lights: the owner test's root {at:#x} (of {object:#x}) is not in the objects store");
    };
    record.flags & header::ATTACH != 0
}

/// The body word holding the object's function colour table's size in
/// bytes, and the word holding its offset from the body's start.
const COLOURS_SIZE: usize = 0x124;
const COLOURS_OFFSET: usize = 0x126;
/// A colour: three `f32` words.
const COLOUR: usize = 12;

/// `bad50 (eax: object, edi: function, esi: out)`: the change colour of
/// the object's function `function` as three words, or `None` when the
/// function is outside the table (retail then writes nothing).
///
/// The table holds `size / 24` entries of twelve bytes for the lower half
/// and as many for the upper; the effect takes the upper half's entry
/// `function`. `size` is the signed word, divided by 24 the way the
/// compiler divides it (a multiply by `0xaaaaaaab`, a shift, a rounding
/// toward zero). The object is the live one in the handle's slot, salt
/// not compared. A table that starts before the body, or an entry past
/// it, panics by name.
pub fn change_colour(objects: &ObjectTable, object: u32, function: i32) -> Option<[u32; 3]> {
    let Some((_, record)) = objects.at_slot_of(object) else {
        panic!("effects: the object {object:#x} of the change colour is not in the objects store");
    };
    let size = i32::from(record.body_u16(COLOURS_SIZE) as i16) as u32;
    // `mul 0xaaaaaaab` keeps the high half, `shr 3`, then a signed
    // round-toward-zero halving.
    let high = ((u64::from(size) * 0xaaaa_aaab) >> 32) as u32;
    let a = (high >> 3) as i32;
    let count = (a - (a >> 31)) >> 1;
    if function < 0 || function >= count {
        return None;
    }
    let Some(table) = record.body_offset(COLOURS_OFFSET) else {
        panic!("effects: the object's change colours start before its body");
    };
    let at = table + (count + function) as usize * COLOUR;
    Some([record.body_u32(at), record.body_u32(at + 4), record.body_u32(at + 8)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_objects::ObjectRecord;

    /// A table of `n` plain objects, parents unset.
    fn table(n: usize) -> (ObjectTable, Vec<Handle>) {
        let mut t = ObjectTable::default();
        let hs = (0..n).map(|_| t.alloc(ObjectRecord::with_core(header::ACTIVE, 1, 0x200)).unwrap()).collect();
        (t, hs)
    }

    fn attach(t: &mut ObjectTable, child: Handle, parent: Handle) {
        t.get_mut(child).unwrap().set_field(ObjectCore::PARENT, guest_layout::Datum(parent.raw()));
    }

    #[test]
    fn a_handle_is_valid_when_it_names_a_live_object() {
        let (mut t, hs) = table(2);
        assert!(valid(&t, hs[0].raw()));
        assert!(!valid(&t, NONE));
        // A stale salt.
        assert!(!valid(&t, hs[1].raw() ^ 0x0001_0000));
        t.delete(hs[1]).unwrap();
        assert!(!valid(&t, hs[1].raw()), "a freed slot");
        assert!(!valid(&t, 0x0005), "a slot past the high-water mark");
    }

    #[test]
    fn the_root_follows_parents_and_none_stays_none() {
        let (mut t, hs) = table(3);
        attach(&mut t, hs[2], hs[1]);
        attach(&mut t, hs[1], hs[0]);
        assert_eq!(root(&t, hs[2].raw()), hs[0].raw());
        assert_eq!(root(&t, hs[1].raw()), hs[0].raw());
        assert_eq!(root(&t, hs[0].raw()), hs[0].raw());
        assert_eq!(root(&t, NONE), NONE);
    }

    #[test]
    #[should_panic(expected = "parent chain does not end")]
    fn a_loop_in_the_parents_panics_by_name() {
        let (mut t, hs) = table(2);
        attach(&mut t, hs[0], hs[1]);
        attach(&mut t, hs[1], hs[0]);
        root(&t, hs[0].raw());
    }

    #[test]
    fn the_owner_test_sees_the_delete_header_bit_or_body_bit_up_the_chain() {
        let (mut t, hs) = table(3);
        attach(&mut t, hs[2], hs[1]);
        attach(&mut t, hs[1], hs[0]);
        assert!(!marked(&t, hs[2].raw()));
        t.get_mut(hs[0]).unwrap().flags |= header::DELETE;
        assert!(marked(&t, hs[2].raw()), "the root's header bit");
        assert!(marked(&t, hs[0].raw()), "itself");
        t.get_mut(hs[0]).unwrap().flags &= !header::DELETE;
        let body = t.get(hs[1]).unwrap().field(ObjectCore::BODY_FLAGS);
        t.get_mut(hs[1]).unwrap().set_field(ObjectCore::BODY_FLAGS, body | 1);
        assert!(marked(&t, hs[2].raw()), "the parent's body bit");
        assert!(!marked(&t, hs[0].raw()), "an ancestor only counts below it");
    }

    #[test]
    fn the_second_owner_test_reads_the_attach_bit_of_the_root() {
        let (mut t, hs) = table(3);
        attach(&mut t, hs[2], hs[1]);
        attach(&mut t, hs[1], hs[0]);
        assert!(!root_attached(&t, hs[2].raw()));
        t.get_mut(hs[2]).unwrap().flags |= header::ATTACH;
        t.get_mut(hs[1]).unwrap().flags |= header::ATTACH;
        assert!(!root_attached(&t, hs[2].raw()), "only the root's bit counts");
        t.get_mut(hs[0]).unwrap().flags |= header::ATTACH;
        assert!(root_attached(&t, hs[2].raw()));
        assert!(root_attached(&t, hs[0].raw()), "an orphan is its own root");
    }

    #[test]
    fn function_values_need_an_active_header_and_no_mark() {
        let (mut t, hs) = table(2);
        attach(&mut t, hs[1], hs[0]);
        let (child, parent) = (hs[1].raw(), hs[0].raw());
        assert!(has_function_values(&t, parent, child));
        // The header read is the root's, not the object's: a child whose own
        // header is not active still follows while its root is.
        t.get_mut(hs[1]).unwrap().flags &= !header::ACTIVE;
        assert!(has_function_values(&t, parent, child), "the root is active");
        t.get_mut(hs[1]).unwrap().flags |= header::ACTIVE;
        t.get_mut(hs[0]).unwrap().flags &= !header::ACTIVE;
        assert!(!has_function_values(&t, parent, child), "the root is not active");
        t.get_mut(hs[0]).unwrap().flags |= header::ACTIVE | header::DELETE;
        assert!(!has_function_values(&t, parent, child), "the root is marked");
    }

    #[test]
    fn the_change_colour_is_the_upper_half_of_the_function_table() {
        let (mut t, hs) = table(1);
        let r = t.get_mut(hs[0]).unwrap();
        // Size 48 is a count of 2: four entries, the upper two are taken.
        r.set_body_u16(0x124, 48);
        r.set_body_u16(0x126, 0x180);
        for word in 0..12 {
            r.set_body_u32(0x180 + word * 4, 0x1000 + word as u32);
        }
        assert_eq!(change_colour(&t, hs[0].raw(), 1), Some([0x1009, 0x100a, 0x100b]));
        assert_eq!(change_colour(&t, hs[0].raw(), 0), Some([0x1006, 0x1007, 0x1008]));
        for out in [-1, 2, 99] {
            assert_eq!(change_colour(&t, hs[0].raw(), out), None, "{out}");
        }
    }

    #[test]
    fn an_empty_function_table_has_no_change_colour() {
        let (t, hs) = table(1);
        assert_eq!(change_colour(&t, hs[0].raw(), 0), None);
    }

    #[test]
    fn the_slot_is_indexed_without_the_salt() {
        // Retail's header index ignores the salt: a stale handle to a live
        // slot still reads that slot.
        let (t, hs) = table(1);
        let stale = hs[0].raw() ^ 0x0001_0000;
        assert_eq!(root(&t, stale), stale);
        assert!(has_function_values(&t, stale, stale));
    }
}
