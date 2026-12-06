//! The kernel by hand. The differential against the lifted `db210` is
//! `sim_bridge::sim_damage_appliers::callees`'s.

use std::collections::HashMap;

use super::*;
use crate::damage::guest::fake::{Mem, delegate_guest_mem};
use crate::lights::block_on;

const F: u32 = 0x9_0000;
const RECORD: u32 = 0x6000;
const TABLE: u32 = 0x20000;
const INFO: u32 = 0x21000;
const ROWS: u32 = 0x22000;

struct S {
    m: Mem,
    /// The unit children `d05c0` steps through, per object.
    lists: HashMap<u32, Vec<u32>>,
    cursors: HashMap<u32, usize>,
    team: bool,
    applied: Vec<(u32, u32, u32, f32)>,
    teams: Vec<(u32, u32)>,
}

delegate_guest_mem!(S, m);

impl NoticeHost for S {
    async fn next_child(&mut self, iterator: u32) -> bool {
        let object = self.m.read_u32(iterator);
        let at = self.cursors.entry(object).or_default();
        let list = self.lists.get(&object).cloned().unwrap_or_default();
        if *at < list.len() {
            self.m.write_u32(iterator + 4, list[*at]);
            *at += 1;
            true
        } else {
            *at = 0;
            false
        }
    }
    async fn team_test(&mut self, ecx: u32, esi: u32) -> bool {
        self.teams.push((ecx, esi));
        self.team
    }
    async fn apply(&mut self, record: u32, object: Datum) {
        // The copy's flags, its `+5c` and where it lay.
        self.applied.push((record, object.raw(), self.m.read_u32(record + 4), self.m.f32_at(record + 0x5c)));
    }
}

/// The object (slot 1, tag 5) with a unit child (slot 2, tag 6, section 0)
/// at `(1, 0, 0)`. The information's one row has the key 77 the section's
/// entry names, reaches 2 and gives 1.0 inside and 3.0 outside; the record
/// is at the origin and the definition multiplies by 2.0 and 4.0.
fn world() -> (S, Datum, Datum) {
    let mut m = Mem::new();
    let object = m.object(1, 0, 5);
    let child = m.object(2, 0, 6);
    m.infos.insert(object.raw(), INFO);
    m.write_u32(Mem::def_of(5) + 0x1cc, TABLE);
    m.write_u32(TABLE + 4, 77);
    m.write_u32(INFO + 0xd8, 1);
    m.write_u32(INFO + 0xdc, ROWS);
    m.write_u32(ROWS, 77);
    m.put_f32(ROWS + 8, 2.0);
    m.put_f32(ROWS + 0x0c, 1.0);
    m.put_f32(ROWS + 0x10, 3.0);
    m.write_u32(RECORD, 1);
    m.write_u32(RECORD + 4, 0x11);
    m.put_f32(RECORD + 0x5c, 5.0);
    m.write_u32(RECORD + 0x18, u32::MAX);
    m.write_u32(RECORD + 0x0c, u32::MAX);
    m.put_f32(Mem::def_of(1) + 0x48, 2.0);
    m.put_f32(Mem::def_of(1) + 0x4c, 4.0);
    m.write_u16(Mem::slot_body(2) + 0x1fc, 0);
    m.put_f32(Mem::slot_body(2) + 0x30, 1.0);
    m.write_u32(Mem::slot_body(1) + 0x10, child.raw());
    let mut lists = HashMap::new();
    lists.insert(object.raw(), vec![child.raw()]);
    (S { m, lists, cursors: HashMap::new(), team: true, applied: vec![], teams: vec![] }, object, child)
}

fn run(s: &mut S, object: Datum) {
    block_on(notice(s, F, RECORD, object));
}

#[test]
fn a_child_inside_the_reach_is_applied_with_the_inside_amount_on_a_copy() {
    let (mut s, o, c) = world();
    run(&mut s, o);
    // 5.0 * (1.0 * 2.0), the flags with bit 9, in the frame's copy.
    assert_eq!(s.applied, [(F + local::COPY, c.raw(), 0x211, 10.0)]);
    // The record itself is left as it was.
    assert_eq!(s.m.f32_at(RECORD + 0x5c), 5.0);
    assert_eq!(s.m.read_u32(RECORD + 4), 0x11);
}

#[test]
fn a_child_outside_the_reach_takes_the_outside_amount() {
    let (mut s, o, c) = world();
    s.m.put_f32(Mem::slot_body(2) + 0x30, 3.0);
    run(&mut s, o);
    assert_eq!(s.applied, [(F + local::COPY, c.raw(), 0x211, 60.0)]);
}

#[test]
fn a_child_the_rules_pass_over_is_not_applied() {
    // No section index.
    let (mut s, o, _) = world();
    s.m.write_u16(Mem::slot_body(2) + 0x1fc, 0xffff);
    run(&mut s, o);
    assert!(s.applied.is_empty());
    // The record's causer.
    let (mut s, o, c) = world();
    s.m.write_u32(RECORD + 0x18, c.raw());
    run(&mut s, o);
    assert!(s.applied.is_empty());
    // The record's owner, when the definition asks.
    let (mut s, o, c) = world();
    s.m.write_u32(RECORD + 0x0c, c.raw());
    run(&mut s, o);
    assert_eq!(s.applied.len(), 1);
    s.applied.clear();
    s.m.write_u32(Mem::def_of(1) + 0x14, 1);
    run(&mut s, o);
    assert!(s.applied.is_empty());
    // The team test, when the definition asks.
    let (mut s, o, _) = world();
    s.m.write_u32(Mem::def_of(1) + 0x14, 8);
    s.m.write_u16(RECORD + 0x10, 0x1234);
    s.m.write_u16(Mem::slot_body(2) + 0x138, 0x4321);
    s.team = false;
    run(&mut s, o);
    assert!(s.applied.is_empty());
    assert_eq!(s.teams.len(), 1);
    assert_eq!(s.teams[0].0 & 0xffff, 0x4321);
    assert_eq!(s.teams[0].1 & 0xffff, 0x1234);
    // No row holds the key, or the information has none.
    let (mut s, o, _) = world();
    s.m.write_u32(TABLE + 4, 78);
    run(&mut s, o);
    assert!(s.applied.is_empty());
    let (mut s, o, _) = world();
    s.m.write_u32(INFO + 0xd8, 0);
    run(&mut s, o);
    assert!(s.applied.is_empty());
}

#[test]
fn a_vehicle_child_with_a_block_is_told_in_a_frame_below() {
    let (mut s, o, _) = world();
    s.lists.clear();
    // The child is a vehicle of tag 6 whose definition links tag 9, which
    // has a block; it has a passenger (slot 3, tag 5-like, section 0).
    s.m.write_u8(Mem::slot_body(2) + 0xaa, 1);
    s.m.write_u32(Mem::def_of(6) + 0x38, 9);
    s.m.write_u32(Mem::def_of(9) + 0x60, 1);
    s.m.write_u32(Mem::def_of(9) + 0x64, 0x5555);
    let rider = s.m.object(3, 0, 6);
    s.m.write_u32(Mem::slot_body(2) + 0x10, rider.raw());
    s.m.infos.insert(Datum(0xe000_0002).raw(), INFO);
    s.m.write_u32(Mem::def_of(6) + 0x1cc, TABLE);
    s.m.write_u16(Mem::slot_body(3) + 0x1fc, 0);
    s.m.put_f32(Mem::slot_body(3) + 0x30, 1.0);
    s.lists.insert(0xe000_0002, vec![rider.raw()]);
    run(&mut s, o);
    // The copy the first frame made is what the second copies, so the flags
    // carry bit 9 already, and the second frame lies `0xc8` below.
    assert_eq!(s.applied, [(F - CHILD_FRAME_DELTA + local::COPY, rider.raw(), 0x211, 10.0)]);
    // Without the block nothing is told.
    let (mut s2, o2, _) = world();
    s2.lists.clear();
    s2.m.write_u8(Mem::slot_body(2) + 0xaa, 1);
    s2.m.write_u32(Mem::def_of(6) + 0x38, 9);
    s2.m.write_u32(Mem::def_of(9) + 0x60, 0);
    run(&mut s2, o2);
    assert!(s2.applied.is_empty());
}
