//! The table wakes against the guest leaves (`wake.rs`) on the same
//! shape: after each, every header's flags are equal.

use super::*;
use crate::synth::Pool;
use crate::table::ObjectRecord;
use crate::wake::Stack;
use guest_layout::object::header;
use guest_layout::{Datum, ObjectType};

const S: Stack = Stack { esp: 0x0055_ff00, ebx: 0xb0b0_b0b0, esi: 0x5151_5151, edi: 0xd1d1_d1d1 };

/// The same objects in the guest's pool and in the table. Slot `i` is the
/// `i`th object added, in both.
struct Both {
    p: Pool,
    t: ObjectTable,
    handles: Vec<u32>,
}

impl Both {
    fn new() -> Self {
        Both { p: Pool::new(), t: ObjectTable::default(), handles: Vec::new() }
    }

    fn add(&mut self, kind: ObjectType, flags: u8) -> u32 {
        let h = self.t.alloc(ObjectRecord::with_core(flags, kind as u8, 0x130)).expect("a free slot");
        let d = self.p.add(h.index(), h.salt(), kind, flags);
        assert_eq!(d.raw(), h.raw());
        self.handles.push(h.raw());
        h.raw()
    }

    /// `child` under `parent` as its last child, CHILD set, as `synth::Pool::attach`.
    fn attach(&mut self, child: u32, parent: u32) {
        self.p.attach(Datum(child), Datum(parent));
        let mut last = None;
        let mut next = self.rec(parent).field(ObjectCore::FIRST_CHILD).raw();
        while next != NONE {
            last = Some(next);
            next = self.rec(next).field(ObjectCore::NEXT_SIBLING).raw();
        }
        match last {
            None => self.edit(parent, |r| r.set_field(ObjectCore::FIRST_CHILD, Datum(child))),
            Some(l) => self.edit(l, |r| r.set_field(ObjectCore::NEXT_SIBLING, Datum(child))),
        }
        self.edit(child, |r| {
            r.set_field(ObjectCore::PARENT, Datum(parent));
            r.flags |= header::CHILD;
        });
    }

    fn rec(&self, raw: u32) -> &ObjectRecord {
        self.t.by_raw(raw).expect("a live object")
    }

    fn edit(&mut self, raw: u32, f: impl FnOnce(&mut ObjectRecord)) {
        f(self.t.get_mut(sim_world::Handle::from_raw(raw)).expect("a live object"));
    }

    /// Every header's flags agree between the table and the guest's pool.
    fn agree(&self) {
        for &h in &self.handles {
            let guest = self.p.header((h & 0xffff) as u16).flags(&self.p.ram).unwrap();
            assert_eq!(self.rec(h).flags, guest, "flags of {h:08x}");
        }
    }
}

fn chain() -> (Both, [u32; 3]) {
    let mut b = Both::new();
    let a = b.add(ObjectType::Vehicle, header::ACTIVE);
    // An awake ancestor does not stop the walk: its parent is woken too.
    let m = b.add(ObjectType::Biped, header::ACTIVE | header::AWAKE);
    let c = b.add(ObjectType::Weapon, header::ACTIVE);
    b.attach(c, m);
    b.attach(m, a);
    (b, [a, m, c])
}

#[test]
fn wake_sets_awake_up_the_whole_parent_chain_as_the_guest_does() {
    let (mut b, [a, m, c]) = chain();
    wake(&mut b.t, c).unwrap();
    crate::wake::wake(&mut b.p.ram, c, S).unwrap();
    b.agree();
    for h in [a, m, c] {
        assert_ne!(b.rec(h).flags & header::AWAKE, 0, "{h:08x}");
    }
}

#[test]
fn wake_leaves_an_awake_object_and_none_alone() {
    let mut b = Both::new();
    let a = b.add(ObjectType::Scenery, header::ACTIVE);
    let c = b.add(ObjectType::Scenery, header::ACTIVE | header::AWAKE);
    b.attach(c, a);
    wake(&mut b.t, c).unwrap();
    wake(&mut b.t, NONE).unwrap();
    crate::wake::wake(&mut b.p.ram, c, S).unwrap();
    b.agree();
    assert_eq!(b.rec(a).flags & header::AWAKE, 0, "the parent of an awake object stays asleep");
}

#[test]
fn root_follows_parents_and_none_is_none() {
    let (b, [a, _, c]) = chain();
    assert_eq!(root(&b.t, c), Ok(a));
    assert_eq!(root(&b.t, a), Ok(a));
    assert_eq!(root(&b.t, NONE), Ok(NONE));
    assert_eq!(crate::wake::root(&b.p.ram, c, 0).unwrap().eax, a);
}

#[test]
fn wake_children_wakes_bipeds_vehicles_and_creatures_depth_first_as_the_guest_does() {
    let mut b = Both::new();
    let top = b.add(ObjectType::Scenery, header::ACTIVE);
    let biped = b.add(ObjectType::Biped, header::ACTIVE);
    let weapon = b.add(ObjectType::Weapon, header::ACTIVE);
    let creature = b.add(ObjectType::Creature, header::ACTIVE);
    let vehicle = b.add(ObjectType::Vehicle, header::ACTIVE);
    let scenery = b.add(ObjectType::Scenery, header::ACTIVE);
    b.attach(biped, top);
    b.attach(weapon, top);
    b.attach(scenery, top);
    b.attach(creature, biped);
    b.attach(vehicle, weapon);
    wake_children(&mut b.t, top).unwrap();
    crate::wake::wake_children(&mut b.p.ram, top, S).unwrap();
    b.agree();
    assert_eq!(b.rec(scenery).flags & header::AWAKE, 0, "scenery with nothing under it stays asleep");
    for h in [biped, creature, vehicle, weapon, top] {
        assert_ne!(b.rec(h).flags & header::AWAKE, 0, "{h:08x}");
    }
}

#[test]
fn wake_for_post_goes_to_the_root_and_sets_post_when_active_as_the_guest_does() {
    let mut b = Both::new();
    let a = b.add(ObjectType::Vehicle, header::ACTIVE);
    let c = b.add(ObjectType::Biped, header::ACTIVE);
    b.attach(c, a);
    assert_eq!(wake_for_post(&mut b.t, c), Ok(a));
    crate::wake::wake_for_post(&mut b.p.ram, c, S).unwrap();
    b.agree();
    assert_eq!(b.rec(a).flags & (header::AWAKE | header::POST), header::AWAKE | header::POST);
    assert_eq!(b.rec(c).flags & header::POST, 0, "POST goes on the root only");
    // Not ACTIVE: no POST, but the children pass still runs.
    let d = b.add(ObjectType::Scenery, 0);
    let e = b.add(ObjectType::Biped, header::ACTIVE);
    b.attach(e, d);
    wake_for_post(&mut b.t, d).unwrap();
    crate::wake::wake_for_post(&mut b.p.ram, d, S).unwrap();
    b.agree();
    assert_eq!(b.rec(d).flags & header::POST, 0);
}

#[test]
fn a_link_to_a_free_slot_and_a_parent_cycle_are_named_errors() {
    let mut b = Both::new();
    let a = b.add(ObjectType::Biped, header::ACTIVE);
    let c = b.add(ObjectType::Biped, header::ACTIVE);
    b.edit(a, |r| r.set_field(ObjectCore::PARENT, Datum(0x8000_0040)));
    assert_eq!(wake(&mut b.t, a), Err(WakeError::Dangling { handle: 0x8000_0040 }));
    assert_eq!(root(&b.t, a), Err(WakeError::Dangling { handle: 0x8000_0040 }));
    b.edit(a, |r| r.set_field(ObjectCore::PARENT, Datum(c)));
    b.edit(c, |r| r.set_field(ObjectCore::PARENT, Datum(a)));
    assert!(matches!(root(&b.t, a), Err(WakeError::Cycle { .. })));
}
