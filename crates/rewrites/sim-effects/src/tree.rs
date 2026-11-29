//! The three object leaves the alive test `1794e0` used to call
//! (docs/engine/effects-parts.md, "The per-effect bodies"), over the
//! objects store: `badc0` with every kind allowed, the root ancestor
//! `baf80` and the function-values test `1794a0` (with its owner test
//! `b9ce0`). The walk's host answers them from the store; no guest call is
//! made.
//!
//! An object header is 12 bytes: salt, flags, kind, cluster and the body's
//! address. A body's parent is the datum at `+0x14`; its flags word `+4`.

use guest_layout::object::header;
use sim_objects::{ObjectCore, ObjectTable};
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

/// `1794a0 (object: stack 0, eax: object) -> al`: whether the object has
/// function values to follow: its header is [`header::ACTIVE`] (the slot's,
/// salt not compared) and neither it nor an ancestor is [`marked`].
pub fn has_function_values(objects: &ObjectTable, object: u32) -> bool {
    let Some((_, record)) = objects.at_slot_of(object) else {
        panic!("effects: the object {object:#x} of the function-values test is not in the objects store");
    };
    record.flags & header::ACTIVE != 0 && !marked(objects, object)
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
    fn function_values_need_an_active_header_and_no_mark() {
        let (mut t, hs) = table(2);
        attach(&mut t, hs[1], hs[0]);
        assert!(has_function_values(&t, hs[1].raw()));
        t.get_mut(hs[1]).unwrap().flags &= !header::ACTIVE;
        assert!(!has_function_values(&t, hs[1].raw()), "not active");
        t.get_mut(hs[1]).unwrap().flags |= header::ACTIVE;
        t.get_mut(hs[0]).unwrap().flags |= header::DELETE;
        assert!(!has_function_values(&t, hs[1].raw()), "the root is marked");
    }

    #[test]
    fn the_slot_is_indexed_without_the_salt() {
        // Retail's header index ignores the salt: a stale handle to a live
        // slot still reads that slot.
        let (t, hs) = table(1);
        let stale = hs[0].raw() ^ 0x0001_0000;
        assert_eq!(root(&t, stale), stale);
        assert!(has_function_values(&t, stale));
    }
}
