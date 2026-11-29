//! The kernels by hand. The differential against the lifted bodies is
//! `sim_bridge::sim_projectile_leaves`'s.

use super::*;
use crate::damage::guest::fake::Mem;

const TABLE_OFFSET: u32 = 0x200;

/// An object (slot 1) whose attachment slot is `index` in a table of
/// `entries` entries at `+200`, the second of which holds handle `0x77`.
fn world(index: i32, entries: u16) -> (Mem, Datum) {
    let mut m = Mem::new();
    let o = m.object(1, 3, 5);
    let b = Mem::slot_body(1);
    m.write_u32(b + body::SLOT, index as u32);
    m.write_u16(b + body::OFFSET, TABLE_OFFSET as u16);
    m.write_u16(b + body::SIZE, entries * 8);
    m.write_u8(b + TABLE_OFFSET + 8, ATTACHMENT);
    m.write_u32(b + TABLE_OFFSET + 8 + 4, 0x77);
    (m, o)
}

#[test]
fn the_attachment_is_the_slots_entry_when_it_holds_one() {
    let (m, o) = world(1, 4);
    assert_eq!(attachment(&m, o), 0x77);
    // Another entry, of another kind.
    let (m, o) = world(2, 4);
    assert_eq!(attachment(&m, o), u32::MAX);
    // No slot, a negative one, one past the table.
    for (index, entries) in [(-1, 4), (-2, 4), (4, 4), (1, 1), (1, 0)] {
        let (m, o) = world(index, entries);
        assert_eq!(attachment(&m, o), u32::MAX, "slot {index} of {entries}");
    }
}

#[test]
fn a_negative_table_size_is_a_large_count() {
    let (mut m, o) = world(1, 4);
    m.write_u16(Mem::slot_body(1) + body::SIZE, 0xfff8);
    assert_eq!(attachment(&m, o), 0x77);
}

#[test]
fn setting_marks_the_entry_and_stores_the_handle() {
    let (mut m, o) = world(2, 4);
    let b = Mem::slot_body(1);
    assert_eq!(attachment_set(&mut m, o, 0x99), 2);
    assert_eq!(m.read_u8(b + TABLE_OFFSET + 16), ATTACHMENT);
    assert_eq!(m.read_u32(b + TABLE_OFFSET + 16 + 4), 0x99);
    assert_eq!(attachment(&m, o), 0x99);
    // No slot: the body comes back and nothing is written.
    let (mut m, o) = world(-1, 4);
    assert_eq!(attachment_set(&mut m, o, 0x99), b);
    assert_eq!(m.read_u8(b + TABLE_OFFSET + 16), 0);
    let (mut m, o) = world(4, 4);
    assert_eq!(attachment_set(&mut m, o, 0x99), b);
}

#[test]
fn the_state_is_raised_never_lowered() {
    let (mut m, o) = world(0, 1);
    let b = Mem::slot_body(1);
    m.write_u16(b + body::STATE, 3);
    assert_eq!(raise_state(&mut m, o, 5), b);
    assert_eq!(m.read_u16(b + body::STATE), 5);
    raise_state(&mut m, o, 2);
    assert_eq!(m.read_u16(b + body::STATE), 5);
    raise_state(&mut m, o, 5);
    assert_eq!(m.read_u16(b + body::STATE), 5);
    // Signed: all ones is -1.
    raise_state(&mut m, o, 0xffff);
    assert_eq!(m.read_u16(b + body::STATE), 5);
    m.write_u16(b + body::STATE, 0xfffe);
    raise_state(&mut m, o, 0xffff);
    assert_eq!(m.read_u16(b + body::STATE), 0xffff);
}

fn perp(v: [f32; 3]) -> [f32; 3] {
    let mut m = Mem::new();
    for (i, c) in v.into_iter().enumerate() {
        m.put_f32(0x100 + 4 * i as u32, c);
    }
    perpendicular(&mut m, 0x200, 0x100);
    [m.f32_at(0x200), m.f32_at(0x204), m.f32_at(0x208)]
}

#[test]
fn the_perpendicular_uses_the_pair_off_the_largest_component() {
    // x is smallest: (0, z, -y).
    assert_eq!(perp([0.5, 2.0, 3.0]), [0.0, 3.0, -2.0]);
    // y is smallest: (-z, 0, x).
    assert_eq!(perp([2.0, 0.5, 3.0]), [-3.0, 0.0, 2.0]);
    // z is smallest: (y, -x, 0).
    assert_eq!(perp([2.0, 3.0, 0.5]), [3.0, -2.0, 0.0]);
    // Magnitudes: a negative component compares by its size.
    assert_eq!(perp([-0.5, 2.0, -3.0]), [0.0, -3.0, -2.0]);
    // Ties go to the first branch.
    assert_eq!(perp([1.0, 1.0, 1.0]), [0.0, 1.0, -1.0]);
}

#[test]
fn a_nan_component_fails_the_ordered_tests() {
    // y NaN: not the first branch, and `z >= y` is false: the third.
    let [a, b, c] = perp([1.0, f32::NAN, 2.0]);
    assert!(a.is_nan());
    assert_eq!((b, c), (-1.0, 0.0));
    // x NaN: the second branch, carrying x's bits.
    let [a, b, c] = perp([f32::NAN, 1.0, 2.0]);
    assert_eq!((a, b), (-2.0, 0.0));
    assert!(c.is_nan());
}

#[test]
fn the_root_flag_is_read_from_the_top_of_the_parent_chain() {
    let mut m = Mem::new();
    let child = m.object(1, 0, 5);
    let parent = m.object(2, 1, 5);
    let root = m.object(3, 1, 5);
    m.write_u32(Mem::slot_body(1) + body::PARENT, parent.raw());
    m.write_u32(Mem::slot_body(2) + body::PARENT, root.raw());
    let header = |slot: u32| crate::damage::guest::fake::HEADERS + slot * 12;
    m.write_u8(header(1) + 2, 0x40);
    assert_eq!(root_flag(&m, child), 0);
    m.write_u8(header(3) + 2, 0x40);
    assert_eq!(root_flag(&m, child), 1);
    assert_eq!(root_flag(&m, root), 1);
    m.write_u8(header(3) + 2, 0xbf);
    assert_eq!(root_flag(&m, parent), 0);
}

struct Effects {
    m: Mem,
    count: u16,
    log: Vec<String>,
}

crate::damage::guest::fake::delegate_guest_mem!(Effects, m);

impl AttachmentHost for Effects {
    async fn effect_count(&mut self, effect: u32, elapsed: f32) -> u16 {
        self.log.push(format!("count {effect:x} {elapsed}"));
        self.count
    }
    async fn effect_run(&mut self, effect: u32, count: u32) {
        self.log.push(format!("run {effect:x} {count}"));
    }
}

fn effects(flags: u8, count: u16) -> (Effects, u32) {
    let mut m = Mem::new();
    m.write_u32(EFFECTS, 0x8000);
    m.write_u32(0x8000 + 0x44, 0x9000);
    // Effect 2 lies two effects in.
    let at = 0x9000 + 2 * EFFECT_SIZE;
    m.write_u8(at + 2, flags);
    m.write_u32(at + 8, 5);
    m.put_f32(at + 0x2c, 1.5);
    (Effects { m, count, log: vec![] }, at)
}

#[test]
fn an_effect_with_its_flag_runs_for_at_least_one_count_and_grows() {
    use crate::lights::block_on;
    for (count, want) in [(3u16, 3u32), (1, 1), (0, 1), (0xffff, 1), (0x8000, 1)] {
        let (mut e, at) = effects(1, count);
        block_on(attachment_update(&mut e, 0xe500_0002, 0, 0.25));
        assert_eq!(e.log, ["count e5000002 0.25".to_string(), format!("run e5000002 {want}")]);
        assert_eq!(e.m.f32_at(at + 0x2c), 1.75);
        assert_eq!(e.m.read_u32(at + 8), 5);
    }
}

#[test]
fn without_the_flag_it_only_grows_and_a_reset_clears_the_flag_and_the_word() {
    use crate::lights::block_on;
    let (mut e, at) = effects(0, 3);
    block_on(attachment_update(&mut e, 0xe500_0002, 0, 0.5));
    assert!(e.log.is_empty());
    assert_eq!(e.m.f32_at(at + 0x2c), 2.0);
    let (mut e, at) = effects(3, 3);
    block_on(attachment_update(&mut e, 0xe500_0002, 1, 0.5));
    assert!(e.log.is_empty());
    assert_eq!((e.m.read_u8(at + 2), e.m.read_u32(at + 8)), (2, u32::MAX));
}
