//! The kernel by hand. The differential against the lifted `dc230` is
//! `sim_bridge::sim_damage_appliers::callees`'s.

use super::*;
use crate::damage::guest::fake::Mem;

const RECORD: u32 = 0x6000;
const TABLE: u32 = 0x20000;
const INFO: u32 = 0x21000;
const LIST: u32 = 0x22000;

/// An object of tag 5 (section index 2) under a unit of tag 6 whose
/// definition's table holds key 77 at entry 2 and whose information weighs
/// key 77 at `0.5`; the record's tag 1 has the factor `4.0` at `+44`.
fn world() -> (Mem, Datum, Datum) {
    let mut m = Mem::new();
    let a = m.object(1, 0, 5);
    let b = m.object(2, 1, 6);
    m.write_u16(Mem::slot_body(1) + 0x1fc, 2);
    m.write_u32(RECORD, 1);
    m.put_f32(Mem::def_of(1) + 0x44, 4.0);
    m.write_u32(Mem::def_of(6) + 0x1cc, TABLE);
    m.write_u32(TABLE + 2 * 0xb0 + 4, 77);
    m.infos.insert(b.raw(), INFO);
    m.write_u32(INFO + 0xd8, 2);
    m.write_u32(INFO + 0xdc, LIST);
    m.write_u32(LIST, 5);
    m.write_u32(LIST + 0x14, 77);
    m.put_f32(LIST + 0x14 + 4, 0.5);
    (m, a, b)
}

#[test]
fn a_weighed_link_scales_by_the_row_and_the_definition() {
    let (mut m, a, b) = world();
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 2.0);
}

#[test]
fn everything_else_weighs_one() {
    // No information.
    let (mut m, a, b) = world();
    m.infos.clear();
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 1.0);
    // Not a unit, either side.
    let (mut m, a, b) = world();
    m.write_u8(Mem::slot_body(1) + 0xaa, 3);
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 1.0);
    let (mut m, a, b) = world();
    m.write_u8(Mem::slot_body(2) + 0xaa, 8);
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 1.0);
    // The record's definition has bit 13.
    let (mut m, a, b) = world();
    m.write_u32(Mem::def_of(1) + 0x14, 0x2000);
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 1.0);
    // No section index.
    let (mut m, a, b) = world();
    m.write_u16(Mem::slot_body(1) + 0x1fc, 0xffff);
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 1.0);
    // No row holds the key, or no rows.
    let (mut m, a, b) = world();
    m.write_u32(TABLE + 2 * 0xb0 + 4, 78);
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 1.0);
    let (mut m, a, b) = world();
    m.write_u32(INFO + 0xd8, 0);
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 1.0);
}

#[test]
fn the_first_matching_row_wins() {
    let (mut m, a, b) = world();
    m.write_u32(LIST, 77);
    m.put_f32(LIST + 4, 0.25);
    assert_eq!(chain_weight(&mut m, a, b, RECORD), 1.0);
}
