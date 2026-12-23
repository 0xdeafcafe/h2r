//! The kernel by hand. The differential against the lifted `d9b60` is
//! `sim_bridge::sim_damage_appliers::callees`'s.

use super::*;
use crate::damage::guest::fake::{Mem, MODES, delegate_guest_mem};
use crate::lights::block_on;

const RECORD: u32 = 0x6000;
const BLOCK: u32 = 0x6400;
const AMOUNT: u32 = 0x6800;
const SEED_AT: u32 = 0x6c00;
const WORLD_AT: u32 = 0x6d00;
const SET: u32 = 0x6e00;

struct S {
    m: Mem,
    found: u32,
    modifier: f32,
    chain: u32,
    relation: f32,
    difficulty: f32,
    chevy: bool,
    calls: Vec<&'static str>,
}

delegate_guest_mem!(S, m);

impl ScaleHost for S {
    async fn lookup(&mut self, _handle: u32, _mask: u32) -> u32 {
        self.calls.push("lookup");
        self.found
    }
    async fn ai_modifier(&mut self, _actor: u32, amount: u32, _record: u32) {
        self.calls.push("ai");
        let v = self.m.f32_at(amount) * self.modifier;
        self.m.put_f32(amount, v);
    }
    async fn owner_chain(&mut self, _object: Datum) -> u32 {
        self.calls.push("chain");
        self.chain
    }
    async fn relation(&mut self, _chain: u32, _owner: u32) -> f32 {
        self.calls.push("relation");
        self.relation
    }
    async fn difficulty(&mut self) -> f32 {
        self.calls.push("difficulty");
        self.difficulty
    }
    fn chevy(&self) -> bool {
        self.chevy
    }
}

/// A record with no owner, a fixed block (`+10` equals `+14`: 2.0; `+0c`:
/// 3.0), a share of 0.5 and a factor of 2.0: `((1 - 0.5) * 3 + 2 * 0.5) *
/// 2 = 5`. The relation table is empty.
fn world() -> (S, Datum) {
    let mut m = Mem::new();
    let victim = m.object(1, 0, 5);
    m.write_u32(RECORD + 0x0c, u32::MAX);
    m.write_u16(RECORD + 0x10, 0xffff);
    m.put_f32(RECORD + 0x54, 0.5);
    m.put_f32(RECORD + 0x5c, 2.0);
    m.put_f32(BLOCK + 0x0c, 3.0);
    m.put_f32(BLOCK + 0x10, 2.0);
    m.put_f32(BLOCK + 0x14, 2.0);
    m.write_u32(RANDOM, SEED_AT);
    m.write_u32(SEED_AT, 1);
    m.put_f32(RANGE_SCALE, 1.0 / 65536.0);
    m.write_u32(WORLD, WORLD_AT);
    m.write_u32(DIFFICULTY_SET, SET - 0xc4);
    m.set_mode(0, 0);
    (S { m, found: 0, modifier: 1.0, chain: 0, relation: 1.0, difficulty: 0.5, chevy: false, calls: vec![] }, victim)
}

fn run(s: &mut S, victim: Datum) -> Scale {
    block_on(scale(s, AMOUNT, RECORD, BLOCK, victim))
}

#[test]
fn a_fixed_range_is_the_blend_of_the_share() {
    let (mut s, v) = world();
    assert_eq!(run(&mut s, v), Scale { value: 5.0, flag: false });
    assert!(s.calls.is_empty());
}

#[test]
fn a_range_draws_from_the_stream_and_steps_it() {
    let (mut s, v) = world();
    s.m.put_f32(BLOCK + 0x10, 1.0);
    s.m.put_f32(BLOCK + 0x14, 3.0);
    s.m.put_f32(RECORD + 0x54, 1.0);
    s.m.put_f32(RECORD + 0x5c, 1.0);
    let seed = 1u32.wrapping_mul(0x19660d).wrapping_add(0x3c6e_f35f);
    let draw = f64::from(seed >> 16) / 65536.0;
    let want = (draw * 2.0 + 1.0) as f32;
    assert_eq!(run(&mut s, v).value, want);
    assert_eq!(s.m.read_u32(SEED_AT), seed);
    // A NaN bound counts as a range.
    let (mut s, v) = world();
    s.m.put_f32(BLOCK + 0x14, f32::NAN);
    run(&mut s, v);
    assert_ne!(s.m.read_u32(SEED_AT), 1);
}

#[test]
fn the_owners_ai_modifier_changes_the_amount_and_a_unit_vs_unit_rule_zeroes_it() {
    let (mut s, v) = world();
    s.m.write_u32(RECORD + 0x0c, 0xe000_0003);
    let owner = s.m.object(3, 0, 9);
    s.found = Mem::slot_body(3);
    s.m.write_u32(s.found + 0x24c, u32::MAX);
    s.m.write_u32(s.found + 0x12c, 4);
    s.modifier = 0.5;
    assert_eq!(run(&mut s, v).value, 2.5);
    assert_eq!(s.calls, ["lookup", "ai"]);
    let _ = owner;
    // Game type 1, a unit victim with bit 31 at +134, an owner word not 1.
    let (mut s, v) = world();
    s.m.write_u32(RECORD + 0x0c, 0xe000_0003);
    s.m.object(3, 0, 9);
    s.found = Mem::slot_body(3);
    s.m.write_u32(s.found + 0x24c, u32::MAX);
    s.m.set_mode(0, 1);
    s.m.write_u32(Mem::slot_body(1) + 0x134, 0x8000_0000);
    assert_eq!(run(&mut s, v).value, 0.0);
    s.m.write_u16(s.found + 0x138, 1);
    assert_eq!(run(&mut s, v).value, 5.0);
}

#[test]
fn a_relation_table_entry_scales_by_the_relation_and_clears_the_byte_at_zero() {
    let (mut s, v) = world();
    s.m.write_u32(WORLD_AT + 0xc14, 2);
    s.m.write_u32(RELATION_TABLE + 8, 1);
    s.m.write_u8(RECORD + 0x68, 7);
    s.relation = 0.5;
    assert_eq!(run(&mut s, v), Scale { value: 2.5, flag: false });
    assert_eq!(s.m.read_u8(RECORD + 0x68), 7);
    s.relation = 0.0;
    assert_eq!(run(&mut s, v).value, 0.0);
    assert_eq!(s.m.read_u8(RECORD + 0x68), 0);
}

#[test]
fn the_difficulty_applies_for_a_record_word_unless_its_bit_is_set() {
    let (mut s, v) = world();
    s.m.set_mode(0, 1);
    s.m.write_u16(RECORD + 0x10, 3);
    assert_eq!(run(&mut s, v), Scale { value: 2.5, flag: true });
    // Bit `3 * 16 + 1` of the set.
    let bit = 3 * 16 + 1;
    s.m.write_u32(SET + (bit / 32) * 4, 1 << (bit % 32));
    assert_eq!(run(&mut s, v), Scale { value: 5.0, flag: false });
    // A word outside 0..16 never reads the set.
    s.m.write_u16(RECORD + 0x10, 0x20);
    assert_eq!(run(&mut s, v), Scale { value: 2.5, flag: true });
    // Another game type: the amount as it is.
    s.m.set_mode(0, 2);
    assert_eq!(run(&mut s, v), Scale { value: 5.0, flag: false });
    let _ = MODES;
}

/// A vehicle is object type 1 and a biped 0 ([`world`]'s victim is a biped).
#[test]
fn the_chevy_cheat_makes_the_scale_against_a_vehicle_nothing_and_leaves_the_byte() {
    let (mut s, _) = world();
    let car = s.m.object(2, 1, 6);
    s.chevy = true;
    assert_eq!(run(&mut s, car), Scale { value: 0.0, flag: false });
    // The byte the steps cleared stays cleared; the cheat does not touch it.
    let (mut s, _) = world();
    let car = s.m.object(2, 1, 6);
    s.chevy = true;
    s.m.write_u32(WORLD_AT + 0xc14, 2);
    s.m.write_u32(RELATION_TABLE + 8, 1);
    s.m.write_u8(RECORD + 0x68, 7);
    s.relation = 0.0;
    assert_eq!(run(&mut s, car), Scale { value: 0.0, flag: false });
    assert_eq!(s.m.read_u8(RECORD + 0x68), 0);
}

#[test]
fn the_chevy_cheat_spares_what_is_not_a_vehicle_and_off_is_retail() {
    let (mut s, biped) = world();
    s.chevy = true;
    assert_eq!(run(&mut s, biped).value, 5.0);
    let (mut s, _) = world();
    let car = s.m.object(2, 1, 6);
    assert_eq!(run(&mut s, car).value, 5.0);
}
