use super::*;
use sim_net::unit::Slot;

struct Defs {
    flags: u16,
    magazines: i32,
    capacity: i16,
}

impl Definitions for Defs {
    fn flags_word(&self, _: u32) -> u16 {
        self.flags
    }
    fn magazines(&self, _: u32) -> i32 {
        self.magazines
    }
    fn magazine_capacity(&self, _: u32) -> i16 {
        self.capacity
    }
    fn scenery_replicates(&self, _: u32) -> bool {
        false
    }
}

const DEFS: Defs = Defs { flags: 1, magazines: 1, capacity: 8 };

fn record(kind: u8) -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, kind, 0x400);
    r.set_body_u32(PARENT, NONE);
    r.set_body_u32(UNIT_PLAYER, NONE);
    r.set_body_u16(UNIT_CONTROL_SLOT, 0xffff);
    r.set_body_u16(UNIT_SEAT, 0xffff);
    for i in 0..4 {
        r.set_body_u32(UNIT_WEAPONS + 4 * i, NONE);
    }
    r.set_body_u32(UNIT_WEAPON_WORD, 0xffff_ffff);
    r
}

fn facts<'a>(objects: &'a ObjectTable, defs: &'a dyn Definitions, entity_of: &'a dyn Fn(u32) -> Option<u32>) -> Facts<'a> {
    Facts { objects, defs, entity_of }
}

#[test]
fn a_fresh_unit_record_matches_an_empty_unit() {
    let objects = ObjectTable::default();
    let r = record(0);
    let mut u = Unit::default();
    let none = |_: u32| None;
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &none)), 0, "nothing differs from the defaults");
    assert_eq!(u, Unit::default());
}

#[test]
fn the_players_index_and_the_control_slot_are_f10_and_both_set_is_skipped() {
    let objects = ObjectTable::default();
    let mut r = record(0);
    let mut u = Unit::default();
    let none = |_: u32| None;
    r.set_body_u32(UNIT_PLAYER, 0x0003_0002);
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &none)), 1 << 10);
    assert_eq!((u.w90, u.w92), (2, -1));
    r.set_body_u16(UNIT_CONTROL_SLOT, 5);
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &none)), 0, "a player and a slot: the record keeps its value");
    assert_eq!((u.w90, u.w92), (2, -1));
    r.set_body_u32(UNIT_PLAYER, NONE);
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &none)), 1 << 10);
    assert_eq!((u.w90, u.w92), (-1, 5));
}

#[test]
fn the_parent_is_f11_through_its_entity_and_needs_a_seat() {
    let objects = ObjectTable::default();
    let mut r = record(0);
    let mut u = Unit::default();
    let entity = |raw: u32| (raw == 0x77).then_some(0x1000_0004);
    r.set_body_u32(PARENT, 0x77);
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &entity)), 0, "no seat, no id");
    r.set_body_u16(UNIT_SEAT, 3);
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &entity)), 1 << 11);
    assert_eq!((u.id94, u.w98), (0x1000_0004, 3));
    r.set_body_u32(PARENT, 0x78);
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &entity)), 1 << 11, "a parent with no entity is none");
    assert_eq!((u.id94, u.w98), (NONE, -1));
}

#[test]
fn the_desired_aim_moves_by_a_step() {
    let objects = ObjectTable::default();
    let mut r = record(0);
    let mut u = Unit::default();
    let none = |_: u32| None;
    r.set_body_u32(UNIT_DESIRED_AIM, 1.0f32.to_bits());
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &none)), 1 << 12);
    assert_eq!(u.v9c, [1.0, 0.0, 0.0]);
    r.set_body_u32(UNIT_DESIRED_AIM, 1.00001f32.to_bits());
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &none)), 0, "under 1e-4");
}

#[test]
fn a_weapon_slot_is_its_definition_state_and_magazine() {
    let mut objects = ObjectTable::default();
    let mut w = record(2);
    w.set_body_u32(DEFINITION, 0x4242);
    w.set_body_u16(WEAPON_STATE, 4);
    w.set_body_u32(WEAPON_AMOUNT, 0.5f32.to_bits());
    w.set_body_u16(WEAPON_MAGAZINE_B, 12);
    w.set_body_u16(WEAPON_MAGAZINE_A, 3);
    let h = objects.alloc(w).unwrap();
    let mut r = record(0);
    r.set_body_u32(UNIT_WEAPONS + 4, h.raw());
    let mut u = Unit::default();
    let none = |_: u32| None;
    let mask = unit(&mut u, &r, &facts(&objects, &DEFS, &none));
    assert_eq!(mask, 1 << 15 | 1 << 19);
    assert_eq!(u.slots[1], Slot { id: 0x4242, w4: 4, w6: 12, w8: 3, f0c: 0.5 });
    assert_eq!(u.slots[0], Slot::default());
    let no_magazines = Defs { magazines: 0, ..DEFS };
    let mut u = Unit::default();
    unit(&mut u, &r, &facts(&objects, &no_magazines, &none));
    assert_eq!((u.slots[1].w6, u.slots[1].w8), (0, 0), "without magazines the words are 0");
}

#[test]
fn the_grenades_and_the_camouflage_are_f22_and_f23() {
    let objects = ObjectTable::default();
    let mut r = record(0);
    let mut u = Unit::default();
    let none = |_: u32| None;
    r.set_body_u16(UNIT_GRENADES, 0x0201);
    r.set_body_u32(UNIT_FLAGS, 8);
    r.set_body_u32(UNIT_CAMO_LEVEL, 2.0f32.to_bits());
    r.set_body_u32(UNIT_CAMO_RATE, (-1.0f32).to_bits());
    assert_eq!(unit(&mut u, &r, &facts(&objects, &DEFS, &none)), 1 << 22 | 1 << 23);
    assert_eq!((u.raw_ec, u.b_ee, u.f_f0, u.f_f4), ([1, 2], true, 1.0, 0.0));
}

#[test]
fn an_items_flag_is_bit_zero_of_the_byte() {
    let mut r = record(3);
    let mut it = Item::default();
    r.set_body_u8(ITEM_FLAGS, 0b11);
    assert_eq!(item(&mut it, &r), 1 << 10);
    assert_eq!(it.b90, 1);
    assert_eq!(item(&mut it, &r), 0);
}

#[test]
fn a_weapons_flags_state_and_amount() {
    let mut r = record(2);
    r.set_body_u32(DEFINITION, 7);
    r.set_body_u16(WEAPON_FLAGS, 0x0a00);
    r.set_body_u16(WEAPON_STATE, 6);
    r.set_body_u32(WEAPON_AMOUNT, 0.25f32.to_bits());
    r.set_body_u16(WEAPON_MAGAZINE_B, 40);
    r.set_body_u16(WEAPON_MAGAZINE_A, 2);
    let mut wp = Weapon::default();
    assert_eq!(weapon(&mut wp, &r, &DEFS), 1 << 11 | 1 << 12 | 1 << 13);
    assert_eq!((wp.b94, wp.w96, wp.f9c, wp.w98, wp.w9a), (0xa, 6, 0.25, 40, 2));
    assert_eq!(weapon(&mut wp, &r, &DEFS), 0, "nothing moved");
    let gated = Defs { flags: 0, ..DEFS };
    let mut wp = Weapon::default();
    assert_eq!(weapon(&mut wp, &r, &gated), 1 << 13, "the flags word gates f11 and f12");
}

#[test]
#[should_panic(expected = "no `Definitions` was given")]
fn a_weapon_without_definitions_is_a_named_gap() {
    let r = record(2);
    weapon(&mut Weapon::default(), &r, &NoDefinitions);
}
