//! The typed unit bodies against the lifted originals, body by body: the
//! lifted function runs over a synthetic object pool on the owner's image
//! (every callee that is not part of the body is a callout), and the typed
//! system runs as an async entry over the same pool. Both must leave the
//! same objects and the same callout log: the target and the inputs the
//! callee reads (the registers and stack words it takes, the memory they
//! point at, never an address in either side's own frame), answered by one
//! seeded stub. The stubs that write (`1e3370`, `b9dd0`, `b8d30`) write the
//! same bytes on both sides. `kernels_diff` holds the unit callouts
//! (`d0080`, `110ab0`, `cc010`, `ca0b0`) to their lifted bodies alone.
//!
//! Needs the user's XBE (`lifted::image`); skipped without it.

use super::*;
use guest_layout::entry::{self, Regs, Step};
use guest_layout::points;
use ir::interp::{Cpu, Flow, MemFault};
use lifted::Code;
use lifted::image::Image;
use runtime::exec::HARNESS_EXIT;
use runtime::guest::{Guest, Permissions};
use std::sync::{Arc, Mutex};

mod anim_leaves_diff;
mod kernels_diff;
mod requests_diff;

const RAM: u32 = 8 << 20;
const STACK: u32 = 0x007f_0000;
const STEPS: u64 = 4_000_000;

const ARRAY: u32 = 0x0060_0000;
const BITMAP: u32 = 0x0060_0800;
const DATA: u32 = 0x0060_1000;
const BODIES: u32 = 0x0061_0000;
const BODY: u32 = 0x400;
const TAGS_AT: u32 = 0x0062_0000;
const DEFS: u32 = 0x0062_1000;
const DEF: u32 = 0x400;
const TIME: u32 = 0x0062_8000;
const PLAYER_GLOBALS_AT: u32 = 0x0062_8100;
const GLOBALS_AT: u32 = 0x0062_8200;
const GLOBALS_BLOCK: u32 = 0x0062_8300;
const SLOTS: u32 = 8;
/// The tag index header, and the definitions: the unit's, two weapons' and
/// the vehicle's.
const TAG_HEADER: u32 = 0x0062_0800;
const DEF_COUNT: u32 = 4;
const NONE: u32 = u32::MAX;

/// The unit, its two weapons, its driver and gunner, a vehicle with a node
/// matrix, and a spare.
const UNIT: u32 = 0;
const WEAPON_A: u32 = 1;
const WEAPON_B: u32 = 2;
const DRIVER_SLOT: u32 = 3;
const GUNNER_SLOT: u32 = 4;
const VEHICLE: u32 = 5;

fn handle(slot: u32) -> u32 {
    ((0xe200 + slot) << 16) | slot
}

fn body_at(slot: u32) -> u32 {
    BODIES + slot * BODY
}

fn def_handle(index: u32) -> u32 {
    ((0xe300 + index) << 16) | index
}

/// A definition's group: the typed store answers a tag only as its own group.
fn def_group(index: u32) -> [u8; 4] {
    match index {
        1 | 2 => *b"weap",
        3 => *b"vehi",
        _ => *b"bipd",
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
    fn chance(&mut self, n: u32) -> bool {
        self.below(n) == 0
    }
    /// A float from a few sizes, including zero and negatives.
    fn float(&mut self) -> u32 {
        [0.0f32, 0.25, 0.5, 1.0, 2.5, -1.5, 30.0, 1.0e-4][self.below(8) as usize].to_bits()
    }
    fn pick(&mut self, set: &[u32]) -> u32 {
        set[self.below(set.len() as u32) as usize]
    }
}

struct OnGuest<'a>(&'a mut Guest);

impl ir::interp::Memory for OnGuest<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.0.read_bytes(addr, buf, 1).map_err(|f| MemFault { addr: f.addr, write: false })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        self.0.write_bytes(addr, data, 1).map_err(|f| MemFault { addr: f.addr, write: true })
    }
}

/// `n` floats at `at`, a function of `v`: zeros, units, halves and wide
/// values, so both sides see the same frame.
fn put_floats(g: &mut Guest, at: u32, v: u32, n: u32) {
    const PICK: [f32; 8] = [0.0, 1.0, -1.0, 0.5, -0.25, 3.0, 1.0e4, -2.5e3];
    for k in 0..n {
        w32(g, at.wrapping_add(4 * k), PICK[((v.rotate_left(3 * k) >> 1) & 7) as usize].to_bits());
    }
}
fn w32(g: &mut Guest, at: u32, v: u32) {
    g.set_u32(at, v).unwrap();
}
fn w16(g: &mut Guest, at: u32, v: u16) {
    g.set_u16(at, v).unwrap();
}
fn w8(g: &mut Guest, at: u32, v: u8) {
    g.set_u8(at, v).unwrap();
}

/// A unit's body: the fields the control and state updates read, from the
/// values a case draws. Links are to the pool's other objects or none.
fn unit_body(g: &mut Guest, r: &mut Rng, slot: u32, kind: u8, vehicle_parent: bool) {
    let b = body_at(slot);
    w32(g, b, def_handle(0));
    w32(g, b + 0x0c, NONE);
    w32(g, b + 0x10, NONE);
    w32(g, b + 0x14, if vehicle_parent { handle(VEHICLE) } else { NONE });
    w8(g, b + 0x18, r.below(3) as u8);
    w8(g, b + 0x19, if r.chance(3) { 8 } else { 0 });
    for k in 0..3 {
        w32(g, b + 0x70 + 4 * k, r.float());
    }
    w8(g, b + 0xaa, kind);
    w16(g, b + 0x10a, if r.chance(5) { 4 } else { 0 });
    w32(g, b + 0x13c, if r.chance(2) { 0x1234 } else { NONE });
    let mut flags = 0u32;
    for bit in [1u32, 21, 22] {
        if r.chance(4) {
            flags |= 1 << bit;
        }
    }
    w32(g, b + 0x134, flags);
    let mut control = r.next();
    if r.chance(3) {
        control &= 0x0000_ffff;
    }
    w32(g, b + 0x148, control);
    for off in [0x150u32, 0x15c, 0x180, 0x1b0] {
        for k in 0..3 {
            w32(g, b + off + 4 * k, r.float());
        }
    }
    w32(g, b + 0x1c0, r.float());
    w32(g, b + 0x1c4, r.float());
    w32(g, b + 0x1ec, r.pick(&[0, 0, 1, 2, 3, 30, 60, u32::MAX]));
    w32(g, b + 0x1f0, [0u32, 1, 0x1_0000, 0x1_0004][r.below(4) as usize]);
    w8(g, b + 0x1f5, r.pick(&[0, 1, 2, 0xff]) as u8);
    w8(g, b + 0x1fa, r.pick(&[0, 1, 2]) as u8);
    w8(g, b + 0x1fb, r.pick(&[0, 1, 2]) as u8);
    // The held slots and the slots the last update saw.
    let held = |r: &mut Rng| r.pick(&[0xff, 0, 1, 2, 3]) as u8;
    let mut now_slots = [0xffu8; 2];
    for k in 0..2 {
        let (now, last) = (held(r), held(r));
        now_slots[k as usize] = now;
        w8(g, b + 0x212 + k, now);
        w8(g, b + 0x216 + k, if r.chance(2) { now } else { last });
    }
    for k in 0..4 {
        w32(g, b + 0x218 + 4 * k, r.pick(&[NONE, handle(WEAPON_A), handle(WEAPON_B), handle(WEAPON_A)]));
    }
    // A slot the unit holds (`212`, `213`) names a weapon: the state update's
    // last call `d1540` reads each held weapon's definition, which retail
    // does through a none handle only by reading past the object table, and
    // `unit_update::finish` names it instead.
    for now in now_slots {
        if now < 4 && g.u32(b + 0x218 + 4 * u32::from(now)).unwrap() == NONE {
            w32(g, b + 0x218 + 4 * u32::from(now), handle(WEAPON_A));
        }
    }
    w8(g, b + 0x23c, r.pick(&[0xff, 0, 1]) as u8);
    w8(g, b + 0x23d, r.pick(&[0xff, 0, 1]) as u8);
    w8(g, b + 0x240, r.pick(&[0xff, 0, 1, 2]) as u8);
    w8(g, b + 0x241, r.pick(&[0xff, 0, 1, 2]) as u8);
    w32(g, b + 0x248, if slot == UNIT && r.chance(2) { handle(DRIVER_SLOT) } else { NONE });
    w32(g, b + 0x24c, if slot == UNIT && r.chance(2) { handle(GUNNER_SLOT) } else { NONE });
    w32(g, b + 0x334, r.float());
    w32(g, b + 0x338, r.float());
    // The record word: out of play bits sometimes.
    w16(g, b + 0x346, 0x2b0);
    w32(g, b + 0x2b4, r.pick(&[0, 0x0400_0000, 0x0800_0000, 0x0040_0000, 0x100, 0x4_0000]));
}

/// The unit's movement inputs, from a stream of their own so the other
/// bodies' cases are what they were: the aim and look it moves from, the
/// rate byte, the limits record (its offset word, flag byte and four
/// floats each for the aim and the look), and the definition's five rates.
fn movement_fields(g: &mut Guest, seed: u64) {
    let mut r = Rng(seed.wrapping_mul(0xd1b5_4a32_d192_ed03) | 1);
    let b = body_at(UNIT);
    for off in [0x168u32, 0x18c] {
        for k in 0..3 {
            w32(g, b + off + 4 * k, r.float());
        }
    }
    // The velocities the turns move from, and the unit's up vector.
    for off in [0x174u32, 0x198, 0x7c] {
        for k in 0..3 {
            w32(g, b + off + 4 * k, r.float());
        }
    }
    w8(g, b + 0x1bc, r.below(2) as u8);
    w16(g, b + 0x33e, 0x2c0);
    // Bits 5 and 6 arm the aim's and the look's clamp and update.
    w8(g, b + 0x2c0, (r.below(4) << 5) as u8);
    for k in 0..8 {
        w32(g, b + 0x2c4 + 4 * k, [-1.5f32, -0.5, 0.0, 0.5, 1.5, 3.0, -3.0, 1.0][r.below(8) as usize].to_bits());
    }
    let rates = [0.0f32, 0.0, 0.5, 1.0, 2.0, 4.0];
    for off in [0x144u32, 0x148, 0x14c, 0x150, 0x154] {
        w32(g, DEFS + off, rates[r.below(6) as usize].to_bits());
    }
}

/// The seat records of the definitions: four of `0xb0` bytes, in the pool's
/// free page.
const SEAT_BLOCK: u32 = 0x0062_4000;
/// Where a unit's animation block sits in its body, and where the image
/// keeps the five names `c7070` compares an overlay with.
const ANIM_AT: u16 = 0x380;
/// The graph entry `1daea0` is answered with, and its marker list.
const ENTRY_AT: u32 = 0x0060_5000;
const LIST_AT: u32 = 0x0060_5100;
/// The game globals' record (the phase byte at `+0xc`), and the globals the
/// delay's effect is read through (`[[[4e034c] + 0x144] + 0x48]`).
const GAME_AT: u32 = 0x0060_5200;
const DELAY_AT: u32 = 0x0060_5300;
const DELAY_REC: u32 = 0x0060_5400;
const DELAY_GLOBAL: u32 = 0x004e_034c;
/// The players' datum array (`16bae0` reads it through `[4e8c24]`), its
/// slots' data, and the slot size.
const PLAYER_ARRAY_AT: u32 = 0x0060_6000;
const PLAYER_DATA_AT: u32 = 0x0060_6100;
const PLAYER_SLOT: u32 = 0x20;
/// The `imm32`s of the two stance names `1143d0` compares.
const STANCE_NAMES_AT: [usize; 2] = [0x0011_4410, 0x0011_4424];
const LINK_NAMES_AT: usize = 0x0046_7430;

/// The inputs of the typed leaves (`kinds::{unit, biped}`), from a stream of
/// their own: the definitions' seat records (the seat is the unit's, zero),
/// the channels block's gate bytes, each unit's animation block (its names the image's own five, a pair of
/// its immediates or another), the ramp's kind and age, and the biped's
/// landing bytes.
fn leaf_fields(g: &mut Guest, ram: &ir::interp::FlatMemory, seed: u64) {
    let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
    let imm = |at: usize| u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
    for d in 0..DEF_COUNT {
        w32(g, DEFS + d * DEF + 0x1c8, 4);
        w32(g, DEFS + d * DEF + 0x1cc, SEAT_BLOCK);
    }
    for k in 0..4u32 {
        w32(g, SEAT_BLOCK + 0xb0 * k, r.next());
    }
    let names: Vec<u32> = (0..5).map(|k| imm(LINK_NAMES_AT + 4 * k)).chain([0x55, 0x66]).collect();
    for slot in [UNIT, DRIVER_SLOT, GUNNER_SLOT] {
        let b = body_at(slot);
        let a = b + u32::from(ANIM_AT);
        w16(g, b + 0x12a, ANIM_AT);
        w32(g, a, r.pick(&[NONE, 0x55, 7]));
        w16(g, a + 6, r.pick(&[0xffff, 0, 3]) as u16);
        w32(g, a + 0x68, r.pick(&[NONE, 0, 5]));
        w32(g, a + 0x7c, r.pick(&names));
        // The channels block (the word at `+33e`, `0x2c0`): the gates' bytes.
        w8(g, b + 0x2c0 + 0x89, r.pick(&[0, 1]) as u8);
        w8(g, b + 0x2c0 + 0x8b, r.below(4) as u8);
        w8(g, b + 0x350, r.pick(&[0, 1, 2, 3, 5]) as u8);
        w8(g, b + 0x351, r.below(120) as u8);
        w8(g, b + 0xc1, r.below(2) as u8);
        w8(g, b + 0x348, r.below(4) as u8);
        w8(g, b + 0x399, r.pick(&[0, 5, 15, 16, 0xff]) as u8);
        w8(g, b + 0x3dc, r.pick(&[0, 1, 2, 3]) as u8);
    }
}

/// The inputs of the typed leaf functions (`unit_update::leaves`,
/// `ObjectRecord::grenade_pick`), from a stream of their own: the graph
/// entry's marker list `1daea0` answers with, each unit's first channel
/// (the element word, the time, the flag byte), its stance name sometimes
/// one of the two the stance test compares, the grenade counts, the game
/// phase and the delay's effect.
fn leaf_fields_2(g: &mut Guest, ram: &ir::interp::FlatMemory, seed: u64) {
    let mut r = Rng(seed.wrapping_mul(0x9e6c_63d0_676a_9a99) | 1);
    let imm = |at: usize| u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
    w32(g, ENTRY_AT + 0x4c, r.pick(&[0, 1, 2, 3, 4]));
    w32(g, ENTRY_AT + 0x50, LIST_AT);
    for k in 0..4 {
        w16(g, LIST_AT + 4 * k, r.pick(&[0, 1, 2, 1, 0]) as u16);
        w16(g, LIST_AT + 4 * k + 2, r.pick(&[0xffff, 0, 1, 3, 40]) as u16);
    }
    let stances = STANCE_NAMES_AT.map(imm);
    for slot in [UNIT, DRIVER_SLOT, GUNNER_SLOT] {
        let b = body_at(slot);
        let a = b + u32::from(ANIM_AT);
        w32(g, a + 4, r.next());
        w32(g, a + 0x1c, r.float());
        w8(g, a + 0x11, r.pick(&[0, 2, 8, 0xa, 1]) as u8);
        if r.chance(2) {
            w32(g, a + 0x7c, r.pick(&stances));
        }
        w8(g, b + 0x23e, r.pick(&[0, 1, 5, 0xff]) as u8);
        w8(g, b + 0x23f, r.pick(&[0, 1, 5, 0xff]) as u8);
    }
    // The players' datum array: three slots, each with a salt or none, and
    // the unit's player and controller slots now and last time.
    w32(g, points::PLAYERS.base, PLAYER_ARRAY_AT);
    w32(g, PLAYER_ARRAY_AT + 0x24, PLAYER_SLOT);
    w32(g, PLAYER_ARRAY_AT + 0x38, 3);
    w32(g, PLAYER_ARRAY_AT + 0x44, PLAYER_DATA_AT);
    for slot in 0..3 {
        w16(g, PLAYER_DATA_AT + PLAYER_SLOT * slot, r.pick(&[0, 0x7001, 0x7001, 0x7002]) as u16);
    }
    for slot in [UNIT, DRIVER_SLOT, GUNNER_SLOT] {
        let b = body_at(slot);
        w32(g, b + 0x130, r.pick(&[NONE, 5, 6]));
        w32(g, b + 0x2a8, r.pick(&[NONE, 0x1234, 0x7001_0001, 0x7002_0002, 0x7001_0002]));
        w32(g, b + 0x2ac, r.pick(&[NONE, 5, 6]));
    }
    w32(g, points::GAME_GLOBALS.base, GAME_AT);
    w8(g, GAME_AT + 0xc, r.pick(&[0, 0, 4]) as u8);
    w32(g, DELAY_GLOBAL, DELAY_AT);
    w32(g, DELAY_AT + 0x144, r.pick(&[0, DELAY_REC]));
    w32(g, DELAY_REC + 0x48, r.pick(&[NONE, 0x1234_0005]));
}

/// The timers' inputs (`c6740`), from a stream of their own so the other
/// bodies' cases are what they were: the timed ticks, the deferred injury
/// notice (its word, ticks, amount and source) and the delayed effect's
/// byte, at the unit part's offsets from the body's `0x12c`
/// (`sim_objects::unit_part::UnitPart`). The ticks sit at 0, 1 and 2, the 1
/// twice, so a case counts one down to nothing and reaches the notice and the
/// delay's callouts.
fn timer_fields(g: &mut Guest, seed: u64) {
    const PART: u32 = 0x12c;
    let mut r = Rng(seed.wrapping_mul(0xa24b_aed4_963e_e407) | 1);
    for slot in [UNIT, DRIVER_SLOT, GUNNER_SLOT] {
        let b = body_at(slot) + PART;
        w16(g, b + 0x19c, r.pick(&[0, 3, 0xffff]) as u16);
        w16(g, b + 0x19e, r.pick(&[0, 1, 1, 2]) as u16);
        w32(g, b + 0x1a0, r.pick(&[0, 9, 0x4000_0000]));
        w32(g, b + 0x1a4, r.pick(&[NONE, handle(DRIVER_SLOT), handle(GUNNER_SLOT)]));
        w32(g, b + 0x1b8, r.pick(&[0, 0x3f80_0000]));
        w16(g, b + 0x1bc, r.pick(&[0, 1, 1, 2]) as u16);
        w8(g, b + 0xc8, r.pick(&[0, 1, 1, 2]) as u8);
    }
}

/// The image a case runs on: the owner's RAM with the pool, the tags and
/// the globals the two updates read written over it.
fn pool_image(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    crate::tag_store::reset();
    let mut g = Guest::new();
    g.map_zeroed(0, RAM, Permissions::RW).unwrap();
    g.write_bytes(0, &ram.bytes, 1).unwrap();
    // Zero the pool's pages: the image's own bytes are not ours.
    for (at, len) in [(ARRAY, 0x1_0000u32), (BODIES, 0x1_0000), (TAGS_AT, 0x9000)] {
        g.write_bytes(at, &vec![0u8; len as usize], 1).unwrap();
    }
    w32(&mut g, guest_layout::global::OBJECTS.base, ARRAY);
    w32(&mut g, points::TAG_ENTRIES.base, TAGS_AT);
    // The typed tag store reads through the index: its header, and each
    // entry's group and full datum.
    w32(&mut g, guest_layout::global::TAG_INDEX.base, TAG_HEADER);
    w32(&mut g, TAG_HEADER + 0x18, DEF_COUNT);
    w32(&mut g, points::GAME_TIME.base, TIME);
    w32(&mut g, points::PLAYER_GLOBALS.base, PLAYER_GLOBALS_AT);
    w32(&mut g, points::GLOBALS_TAG.base, GLOBALS_AT);
    w16(&mut g, TIME + 2, 30);
    w32(&mut g, TIME + 4, (1.0f32 / 30.0).to_bits());
    w32(&mut g, TIME + 8, 100 + r.below(400));
    w8(&mut g, PLAYER_GLOBALS_AT + 6, r.below(2) as u8);
    w32(&mut g, GLOBALS_AT + 0x134, GLOBALS_BLOCK);
    w32(&mut g, GLOBALS_BLOCK + 0xb8, r.pick(&[0, 1, 3, 5]));
    w32(&mut g, GLOBALS_BLOCK + 0xc8, r.pick(&[NONE, 0x11, 0x12]));
    w32(&mut g, GLOBALS_BLOCK + 0xd0, r.pick(&[NONE, 0x21, 0x22]));
    // Four definitions: the unit's, a weapon's, a second weapon's and the
    // vehicle's.
    for d in 0..DEF_COUNT {
        let def = DEFS + d * DEF;
        w32(&mut g, TAGS_AT + 16 * d, u32::from_be_bytes(def_group(d)));
        w32(&mut g, TAGS_AT + 16 * d + 4, def_handle(d));
        w32(&mut g, TAGS_AT + 16 * d + 8, def);
        let mut flags = 0u32;
        for bit in [10u32, 11, 28] {
            if r.chance(5) {
                flags |= 1 << bit;
            }
        }
        w32(&mut g, def + 0xbc, flags);
        for off in [0x1d4u32, 0x1d8, 0x1dc, 0x1e0] {
            w32(&mut g, def + off, [0.25f32, 0.5, 1.0, 2.0][r.below(4) as usize].to_bits());
        }
        w16(&mut g, def + 0x1fe, r.pick(&[0, 1, 2, 4, 0xfffe]) as u16);
        w32(&mut g, def + 0x270, r.pick(&[NONE, 0x31, 0x32]));
        w32(&mut g, def + 0x278, r.pick(&[NONE, 0x41, 0x42]));
    }
    // The objects array.
    w32(&mut g, ARRAY + 0x20, 16);
    w32(&mut g, ARRAY + 0x24, 12);
    w8(&mut g, ARRAY + 0x29, 1);
    w32(&mut g, ARRAY + 0x2c, 0x6440_7440);
    w32(&mut g, ARRAY + 0x34, SLOTS);
    w32(&mut g, ARRAY + 0x38, SLOTS);
    w32(&mut g, ARRAY + 0x3c, SLOTS);
    w16(&mut g, ARRAY + 0x40, 0xe200 + SLOTS as u16);
    w32(&mut g, ARRAY + 0x44, DATA);
    w32(&mut g, ARRAY + 0x48, BITMAP);
    w32(&mut g, BITMAP, (1 << SLOTS) - 1);
    for s in 0..SLOTS {
        let h = DATA + s * 12;
        w16(&mut g, h, 0xe200 + s as u16);
        w8(&mut g, h + 3, [0u8, 3, 3, 0, 0, 1, 0, 0][s as usize]);
        w16(&mut g, h + 6, BODY as u16);
        w32(&mut g, h + 8, body_at(s));
    }
    let vehicle_parent = r.chance(2);
    let which = [0, 1][r.below(2) as usize];
    unit_body(&mut g, &mut r, UNIT, which, vehicle_parent);
    movement_fields(&mut g, seed);
    unit_body(&mut g, &mut r, DRIVER_SLOT, 0, false);
    unit_body(&mut g, &mut r, GUNNER_SLOT, 0, false);
    leaf_fields(&mut g, ram, seed);
    leaf_fields_2(&mut g, ram, seed);
    timer_fields(&mut g, seed);
    // The weapons: their definition and links.
    for (slot, d) in [(WEAPON_A, 1), (WEAPON_B, 2)] {
        let b = body_at(slot);
        w32(&mut g, b, def_handle(d));
        for off in [0x0c, 0x10, 0x14] {
            w32(&mut g, b + off, NONE);
        }
    }
    // The vehicle: no links, one node matrix at `0x300 + node * 0x34`.
    let v = body_at(VEHICLE);
    w32(&mut g, v, def_handle(3));
    for off in [0x0c, 0x10, 0x14] {
        w32(&mut g, v + off, NONE);
    }
    w16(&mut g, v + 0x116, 0x100);
    for k in 0..(3 * 0x34 / 4) {
        w32(&mut g, v + 0x100 + 4 * k, r.float());
    }
    // The game's random stream (`[[4e7408]]`, `d0080`'s draw): its seed in
    // the pool's free page.
    w32(&mut g, RANDOM_SEED_PTR, RANDOM_SEED_AT);
    w32(&mut g, RANDOM_SEED_AT, (seed as u32).wrapping_mul(0x2545_f491) ^ 0x5bd1_e995);
    g
}

/// The pointer to the game's random seed, and where the pool keeps it.
const RANDOM_SEED_PTR: u32 = 0x004e_7408;
const RANDOM_SEED_AT: u32 = 0x0060_7000;

/// The call a callee is asked, normalised to what it reads.
type Log = Vec<(u32, Vec<u32>)>;

/// A callout's registers and its stack words, as the callee finds them.
/// Six stack words cover the widest callee (`c7840` takes five).
#[derive(Clone, Copy)]
struct Raw {
    eax: u32,
    ecx: u32,
    #[allow(dead_code)]
    edx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
    a: [u32; 6],
}

/// The words at `at`, as the callee reads them: a vector, a frame.
fn words(g: &Guest, at: u32, n: u32) -> Vec<u32> {
    (0..n).map(|k| g.u32(at.wrapping_add(4 * k)).unwrap()).collect()
}

/// What a callout reads: the registers and stack words by target, and the
/// memory the pointers it takes point at (never a pointer itself where it
/// is into either side's own frame).
fn inputs(g: &Guest, target: u32, r: &Raw) -> Vec<u32> {
    let Raw { eax, ecx, edx, ebx, esi, edi, a } = *r;
    let w = |at: u32, n: u32| words(g, at, n);
    match target {
        0xe68c0 => vec![ecx, a[0]],
        0x113da0 | 0x113df0 | 0x1143d0 | 0xf42f0 | 0xcc380 | 0xd0d20 | 0x10f5f0 => vec![eax],
        // The seats' callouts: the marker frame, the positions, the state
        // clear and apply, and the view test.
        0xb8d30 => vec![a[0], a[1], a[2], ecx & 0xff],
        0xb9dd0 => vec![eax],
        0xe69c0 => vec![ecx, edi],
        0xe6900 => {
            let at = |k: u32| g.u32(edi.wrapping_add(k)).unwrap();
            vec![eax, at(0), at(4), at(8) & 0xffff, (at(8) >> 16) & 0xffff]
        }
        0x138880 => vec![],
        // The controller binding calls of `d0d20`.
        0xa94b0 => vec![eax],
        0xa9440 => vec![eax, esi],
        0xa7bc0 => vec![edx],
        0xa9500 => vec![edi, ebx],
        // The graph's element, the animation step, the delay's notice and
        // the injury notice: the unit is the handle, every pointer read
        // through.
        0x1daea0 => vec![edx, a[0]],
        0x1d9240 => vec![ecx, ebx & 0xff, a[0]],
        0xd6660 => vec![a[0]],
        0xd7b80 => vec![eax, ecx, esi, a[1], a[2], a[3], a[4], a[5], u32::from(g.u16(a[0].wrapping_add(0x7c)).unwrap())],
        0x1c9c80 => vec![eax, ecx, edx, esi, a[0], a[1], a[2], a[3]],
        0x189210 => [vec![eax, esi], w(edi, 4)].concat(),
        0x100430 => vec![a[0], a[1] & 0xffff, a[2]],
        0xe6fe0 => vec![eax, ecx],
        0x100880 => vec![eax, ebx],
        // `d0080`'s actor facing: the actor, the desired facing (twice), the
        // body, and the unit with `bl` cleared.
        0x1e3370 => vec![eax, ecx, esi, edi, ebx],
        0xc7070 => vec![ecx],
        // The movement's callouts.
        0xc4970 => vec![ecx],
        0xbba20 => vec![eax],
        t => panic!("the stub does not know callee {t:#x}"),
    }
}

/// The bytes the callee pops.
fn pop(target: u32) -> u32 {
    match target {
        0xe68c0 | 0x1daea0 | 0x1d9240 | 0xd6660 => 4,
        0xb8d30 => 12,
        0x100430 => 12,
        0x1c9c80 => 16,
        0xd7b80 => 24,
        _ => 0,
    }
}

/// What a callout answers: `eax`, and `xmm0` when the callee returns a
/// float there.
#[derive(Clone, Copy, Default)]
struct Ans {
    eax: u32,
    ecx: u32,
    xmm0: Option<u32>,
}

/// Answer one callout: `eax`, and the bytes it writes. The same on both
/// sides: a function of the target, its inputs and the call's index.
fn answer(g: &mut Guest, ram: &ir::interp::FlatMemory, seed: u64, n: usize, target: u32, i: &[u32], raw: &Raw) -> Ans {
    let mut h = (seed ^ u64::from(target)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for w in i {
        h = (h ^ u64::from(*w)).wrapping_mul(0x0100_0000_01b3).rotate_left(7);
    }
    h = (h ^ n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let v = (h >> 24) as u32;
    let mut ecx = 0x1357;
    let eax = match target {
        0xc4970 | 0xbba20 => v & 1,
        // The actor writes the desired facing and answers whether it did.
        0x1e3370 => {
            for k in 0..3 {
                w32(g, i[1] + 4 * k, [0.0f32, 0.5, 1.0, -1.0][((v >> (2 * k)) & 3) as usize].to_bits());
            }
            (v >> 8) & 1
        }
        // The linked unit's name: the image's own immediates or another.
        0x10f5f0 => {
            let imm = |at: u32| u32::from_le_bytes(ram.bytes[at as usize..at as usize + 4].try_into().unwrap());
            [imm(0xc4cf5), imm(0xc4cfd), imm(0xc4dfd), imm(0xc4e05), 0x55][(v % 5) as usize]
        }
        0x1daea0 => ENTRY_AT,
        // The marker frame is written at `ebx + 0x38`; found by turns.
        0xb8d30 => {
            put_floats(g, raw.ebx.wrapping_add(0x38), v, 13);
            v & 1
        }
        0xb9dd0 => {
            put_floats(g, raw.esi, v, 3);
            0
        }
        0x138880 => v & 1,
        // The notice builder `d6660 (edx: out; stack: effect)` zeroes the
        // 0x88-byte notice and sets its word at `+0x7c` from the global
        // word `[0x47d8e0]`; `d7b80` is told that word.
        0xd6660 => {
            let at = 0x47_d8e0usize;
            let word = u16::from_le_bytes([ram.bytes[at], ram.bytes[at + 1]]);
            w16(g, raw.edx.wrapping_add(0x7c), word);
            // d6685..d669f leaves the notice's +0x22 word in ecx and none in eax.
            let at = 0x46_86c4usize;
            ecx = u32::from(u16::from_le_bytes([ram.bytes[at], ram.bytes[at + 1]]));
            u32::MAX
        }
        0x113da0 | 0x113df0 | 0xf42f0 | 0xcc380 | 0xc7070 | 0xe6fe0 | 0x100880 => v & 1,
        _ => 0,
    };
    Ans { eax, ecx, xmm0: None }
}

/// The lifted function from `root` over `g`, its callouts logged and
/// answered.
fn run_lifted(image: &Image, g: &mut Guest, root: u32, unit: u32, seed: u64, inline: &[u32]) -> (Log, u32) {
    let mut code = image.original();
    code.prime(root);
    for &p in inline {
        code.prime(p);
    }
    let mut cpu = Cpu {
        gpr: [unit, 0x9876_5432, 0xfe3420, 0x7b1c, STACK, 0xaabbcc, 0x5151, 0xe37],
        eip: root,
        eflags: 0xa93,
        ..Default::default()
    };
    // The game thread's x87 control word: 53-bit precision.
    cpu.x87.control = 0x027f;
    w32(g, STACK, HARNESS_EXIT);
    w32(g, STACK + 4, unit);
    let mut log = Log::new();
    for _ in 0..STEPS {
        if cpu.eip == HARNESS_EXIT {
            assert!(
                cpu.gpr[4] == STACK + 8 || cpu.gpr[4] == STACK + 4,
                "the root pops its stack argument or none (eax holds it)"
            );
            return (log, cpu.gpr[0]);
        }
        let flow = lifted::code::step(&mut code, &mut cpu, &mut OnGuest(g))
            .unwrap_or_else(|e| panic!("root {root:#x} seed {seed}: {e}"));
        let Flow::Call { target, .. } = flow else { continue };
        if target == root || inline.contains(&target) {
            continue;
        }
        let sp = cpu.gpr[4];
        // A domain error in the movement clamp's acos reaches the CRT's
        // per-thread data accessor. The rig has no kernel TLS. Give it
        // reserved space above the entry frame so _errno can return +8.
        // The lifted CRT still selects the error and writes errno itself.
        if root == points::UNIT_MOVEMENT.base && target == 0x326079 {
            cpu.gpr[0] = STACK + 0x100;
            cpu.eip = g.u32(sp).unwrap();
            cpu.gpr[4] = sp + 4;
            continue;
        }
        let a = [0, 4, 8, 12, 16, 20].map(|k| g.u32(sp + 4 + k).unwrap());
        let [eax, ecx, edx, ebx, _, _, esi, edi] = cpu.gpr;
        let raw = Raw { eax, ecx, edx, ebx, esi, edi, a };
        let i = inputs(g, target, &raw);
        let ans = answer(g, &image.ram, seed, log.len(), target, &i, &raw);
        log.push((target, i));
        let ret = g.u32(sp).unwrap();
        if let Some(x) = ans.xmm0 {
            cpu.xmm[0] = u128::from(x);
        }
        cpu.gpr[0] = ans.eax;
        cpu.gpr[1] = ans.ecx;
        // `d6660` leaves `edx` as it found it (the notice's address, which
        // its caller pushes next).
        cpu.gpr[2] = if target == 0xd6660 { edx } else { 0x2468 };
        cpu.gpr[4] = sp + 4 + pop(target);
        cpu.eip = ret;
    }
    panic!("root {root:#x} seed {seed}: no end in {STEPS} steps");
}

/// The typed entry over `g`.
fn run_typed<F>(image: &Image, g: Guest, entry: F, unit: u32, seed: u64) -> (Log, u32, Guest)
where
    F: FnOnce(entry::Cx) -> entry::EntryFuture,
{
    let mem = Arc::new(Mutex::new(g));
    {
        let mut m = mem.lock().unwrap();
        w32(&mut m, STACK, 0xdead);
        w32(&mut m, STACK + 4, unit);
    }
    let regs = Regs { esp: STACK, eax: unit, ..Default::default() };
    let cx = entry::Cx::new(Arc::clone(&mem), regs);
    let mut fut = entry(cx.clone());
    let mut log = Log::new();
    let did;
    loop {
        assert!(log.len() < 4000, "seed {seed}: the typed side never ends");
        match entry::poll(&mut fut, &cx) {
            Step::Done(r) => {
                did = r.unwrap().eax;
                break;
            }
            Step::Call(c) => {
                let mut g = mem.lock().unwrap();
                let a = [0, 1, 2, 3, 4, 5].map(|k| c.args.get(k).copied().unwrap_or(0));
                let raw = Raw {
                    eax: c.eax.unwrap_or(0),
                    ecx: c.ecx.unwrap_or(0),
                    edx: c.edx.unwrap_or(0),
                    ebx: c.ebx.unwrap_or(0),
                    esi: c.esi.unwrap_or(0),
                    edi: c.edi.unwrap_or(0),
                    a,
                };
                let i = inputs(&g, c.target, &raw);
                let ans = answer(&mut g, &image.ram, seed, log.len(), c.target, &i, &raw);
                log.push((c.target, i));
                drop(g);
                let xmm0 = ans.xmm0.map_or(regs.xmm0, u128::from);
                entry::resume(&cx, Regs { eax: ans.eax, ecx: ans.ecx, xmm0, ..regs });
            }
        }
    }
    drop(fut);
    drop(cx);
    (log, did, Arc::try_unwrap(mem).ok().unwrap().into_inner().unwrap())
}

/// The objects as bytes: the array, its bitmap and every body.
fn objects(g: &Guest) -> Vec<u8> {
    let mut v = vec![0u8; (BODIES + SLOTS * BODY - ARRAY) as usize];
    g.read_bytes(ARRAY, &mut v, 1).unwrap();
    v
}

async fn control_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::control(&mut host, unit).await;
    host.flush();
    Ok(Ret::new(u32::from(did), 4))
}

async fn state_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::state(&mut host, unit).await;
    host.flush();
    Ok(Ret::new(u32::from(did), 4))
}

/// `c6740 (unit: eax) -> al`: the timers, `ret 0`.
async fn timers_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.entry().eax);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::timers(&mut host, unit).await;
    host.flush();
    Ok(Ret::new(u32::from(did), 0))
}

/// `c5eb0 (unit: eax) -> al`: the powered seats, `ret 0`.
async fn seats_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.entry().eax);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::seats(&mut host, unit).await;
    host.flush();
    Ok(Ret::new(u32::from(did), 0))
}

async fn movement_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::movement(&mut host, unit).await;
    host.flush();
    Ok(Ret::new(u32::from(did), 4))
}

/// Run `cases` seeds of one body: lifted against typed.
fn body<F>(root: &points::Point, inline: &[u32], cases: u64, entry: impl Fn(Cx) -> F)
where
    F: std::future::Future<Output = EntryResult> + Send + 'static,
{
    body_reaching(root, inline, cases, 2, entry);
}

/// [`body`], asking the cases to reach at least `cases / rarity` callouts:
/// a body whose callout sits behind many gates is reached by a few cases.
fn body_reaching<F>(root: &points::Point, inline: &[u32], cases: u64, rarity: u64, entry: impl Fn(Cx) -> F)
where
    F: std::future::Future<Output = EntryResult> + Send + 'static,
{
    let Some(image) = Image::get() else { return };
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM as usize);
    let mut callouts = 0;
    for seed in 1..=cases {
        let unit = handle(UNIT);
        let mut lifted_g = pool_image(&ram, seed);
        let typed_g = pool_image(&ram, seed);
        let (lifted_log, lifted_eax) = run_lifted(image, &mut lifted_g, root.base, unit, seed, inline);
        let (typed_log, typed_eax, typed_g) =
            run_typed(image, typed_g, |cx| Box::pin(entry(cx)), unit, seed);
        assert_eq!(lifted_log, typed_log, "{} seed {seed}: the callouts", root.name);
        assert_eq!(lifted_eax as u8, typed_eax as u8, "{} seed {seed}: the answer", root.name);
        let (lo, to) = (objects(&lifted_g), objects(&typed_g));
        if lo != to {
            let first: Vec<String> = (0..lo.len())
                .filter(|&i| lo[i] != to[i])
                .take(12)
                .map(|i| format!("{:#x}: lifted {:#04x} typed {:#04x}", ARRAY as usize + i, lo[i], to[i]))
                .collect();
            panic!("{} seed {seed}: the objects differ: {}", root.name, first.join("; "));
        }
        callouts += lifted_log.len();
    }
    // A coverage check, not a comparison (the logs and objects above are
    // compared exactly): the typed leaves run inline in the lifted original,
    // so a case's log holds only the callouts that remain, about a half a
    // case apiece for the shortest body.
    assert!(callouts as u64 * rarity >= cases, "{}: the cases reach the callouts ({callouts})", root.name);
}

#[test]
fn animation_marker_reads_only_the_first_matching_frame() {
    // The header and event list both cross the guest address boundary.
    let clip = layout::JmadAnimations::at(0xffff_ffb0);
    let check = |flag, count, events: &[(u32, u16)], expected| {
        let header = [(0xffff_fffc, count), (0, 0xffff_fffc)];
        let mut header = header.into_iter();
        let mut events = events.iter().copied();
        let result = read_animation_marker(clip, flag, |at| {
            let (addr, value) = events.next().unwrap();
            assert_eq!(at, addr);
            value
        }, |at| {
            let (addr, value) = header.next().unwrap();
            assert_eq!(at, addr);
            value
        });
        assert_eq!(result, expected);
        assert!(header.next().is_none() && events.next().is_none());
    };
    check(true, 3, &[(0xffff_fffc, 1), (0, 0), (2, 0xfffe)], -2);
    check(false, 2, &[(0xffff_fffc, 1), (0xffff_fffe, 17)], 17);
    check(false, 1, &[(0xffff_fffc, 0)], -1);
    check(true, 0, &[], -1);
    check(true, u32::MAX, &[], -1);
}

/// A full image would hide extra loads of the other sound or an unused
/// count. Supply only the reads the original makes, in instruction order.
#[test]
fn zoom_sound_reads_only_the_selected_fields() {
    fn check(armed: bool, out: bool, reads: &[(u32, u32)], sound: u32, levels: i32) {
        let next = std::cell::Cell::new(0);
        let read = |addr| {
            let i = next.get();
            let (expected, value) = reads[i];
            assert_eq!(addr, expected, "read {i}");
            next.set(i + 1);
            value
        };
        let weapon = armed.then(|| layout::Weap::at(0x1000));
        let result = read_zoom_sound(weapon, out, |at| read(at) as u16, read);
        assert_eq!(result, ZoomSound { sound: Datum(sound), levels });
        assert_eq!(next.get(), reads.len());
    }

    // The second count supplies the scale. Zoom out needs only the gate.
    check(true, false, &[(0x11fe, 2), (0x1270, 7), (0x11fe, 4)], 7, 4);
    check(true, true, &[(0x11fe, 1), (0x1278, 8)], 8, 0);
    // Signed nonpositive weapon counts fall through to the binoculars.
    let globals = (points::GLOBALS_TAG.base, 0x2000);
    let player = (0x2134, 0x3000);
    for count in [0, 0xffff] {
        check(true, false, &[(0x11fe, count), globals, player, (0x30c8, 9), (0x30b8, 3)], 9, 3);
    }
    check(false, true, &[globals, player, (0x30d0, u32::MAX)], u32::MAX, 0);
}

#[test]
fn the_typed_state_update_matches_c58f0() {
    // `c85c0` (the idle test) is typed inside the update and lifted in the
    // original: it runs inline there, its callouts the same.
    // The state test `e6fe0` and the channels block's gates `113da0` and
    // `113df0` are typed too.
    // The channel gate steps `113d20` and `113d60` run inline (the
    // animation step they call, `1d9240`, is a callout), as do the grenade
    // pick `cbec0` and the finish `d1540` with the hand test `101640`.
    // The weapon hold `110ab0` with its overlay test `c70b0` (and `c7070`)
    // is typed too.
    let inline = [
        points::UNIT_IDLE_TEST.base,
        0xe6fe0,
        0x113da0,
        0x113df0,
        0x113d20,
        0x113d60,
        0xcbec0,
        0xd1540,
        0x101640,
        points::UNIT_WEAPON_HOLD.base,
        0xc70b0,
        0xc7070,
    ];
    body(&points::UNIT_UPDATE_STATE, &inline, 400, state_entry);
}

#[test]
fn the_typed_powered_seats_match_c5eb0() {
    // The seats' first step `d0c10`, the control refresh `ce0c0` with its
    // frame `d1080`, and the landing test `e4050` with the seconds
    // conversion `1469f0` are typed and run inline in the lifted original;
    // the marker frame, the positions, the state calls and the view test
    // are callouts in both.
    let inline = [0xd0c10, 0xce0c0, 0xd1080, 0xe6fe0, 0xe4050, 0x1469f0];
    body(&points::UNIT_POWERED_SEATS, &inline, 400, seats_entry);
}

#[test]
fn the_typed_timers_match_c6740() {
    // The delay `cffc0` is typed inside the timers and lifted in the
    // original: it runs inline there, its notice (`d6660`, `d7b80`)
    // a callout in both, and the wake `b7360` typed.
    body(&points::UNIT_TIMERS, &[0xcffc0, 0xb7360], 400, timers_entry);
}

#[test]
fn the_typed_control_update_matches_c49b0() {
    // The ramp's test `f42f0`, the driver test `cc380` and the linked
    // unit's overlay name `10f5f0` and test `c7070` are typed inside the
    // update and lifted in the original: they run inline there.
    // The linked unit's state `10f720` (with the graph's marker scans
    // `1dae20` and `1dae50`; the element lookup `1daea0` is a callout) and
    // the stance test `1143d0` are typed too.
    // The seat facing `d0080` is typed too (its actor facing `1e3370` a
    // callout in both).
    // The control read `d0d20` is typed too, with the player array's test
    // `16bae0` (the binding calls it makes are callouts).
    let inline = [
        0xf42f0,
        0xcc380,
        0x10f5f0,
        0xc7070,
        0x10f720,
        0x1143d0,
        0x1dae20,
        0x1dae50,
        0xd0d20,
        0x16bae0,
        points::UNIT_SEAT_FACING.base,
    ];
    body(&points::UNIT_UPDATE_CONTROL, &inline, 400, control_entry);
}

/// `_ftol2`, the x87 step the movement's bytes end in: typed in `fx`.
const FTOL2: u32 = 0x322b0c;

#[test]
fn the_typed_movement_matches_c60c0() {
    // The clamp `cba50` is typed inside the movement and lifted in the
    // original: it runs inline there, with the normalise `30bf0` and
    // `_ftol2` the typed side computes itself. The aim update `c7840` is
    // typed in the movement and lifted in the original, with its callees
    // and the CRT's `acos`.
    // The clamp's test `c4970` and its seat test `c48f0` are typed too, and
    // the world leaves: the unit's frame `b9fc0`, the matrix `1420f0`, the
    // perpendicular `11d000`, the angle `11ce20` (with the CRT's `acos`, in
    // the aim's callees), the projection `1201a0` and the turn `11f0d0`.
    let mut inline = vec![
        points::UNIT_CLAMP_DIRECTION.base,
        0x30bf0,
        FTOL2,
        points::UNIT_AIM_UPDATE.base,
        0xc4970,
        0xc48f0,
        0xb9fc0,
        0x1420f0,
        0x11d000,
        0x11ce20,
        0x1201a0,
        0x11f0d0,
        // The acos domain error path, _87except, masked exception and control word,
        // matherr, errno selection and _errno.
        0x327f47, 0x3293f0, 0x3246b5, 0x324c0d, 0x324be9, 0x333108, 0x3248a2, 0x3250e5,
    ];
    inline.extend(AIM_CALLEES);
    body(&points::UNIT_MOVEMENT, &inline, 400, movement_entry);
}

/// What the lifted aim update runs inline: its three callees (`c7300`
/// calls itself), the normalise, and the CRT's `acos` with its helpers.
const AIM_CALLEES: [u32; 9] = [0xc7300, 0xc75d0, 0xc7750, 0x30bf0, 0x322bd8, 0x322bf5, 0x32800c, 0x32802f, 0x327fb0];

/// The aim update's inputs: a block in the pool's free page.
const AIM_AT: u32 = 0x0060_4000;
const AIM_DESIRED: u32 = AIM_AT;
const AIM_CURRENT: u32 = AIM_AT + 0x10;
const AIM_FRAME: u32 = AIM_AT + 0x20;
const AIM_VELOCITY: u32 = AIM_AT + 0x60;
const AIM_LIMITS: u32 = AIM_AT + 0x70;
const AIM_TICK: f32 = 1.0 / 30.0;

/// Fills the block from `seed`: two directions, a frame, a velocity and
/// limits (a span that wraps, one that does not, a pinched one), and the
/// two rates (returned).
fn fill_aim(g: &mut Guest, seed: u64) -> (f32, f32) {
    let mut r = Rng(seed.wrapping_mul(0xa24b_aed4_963e_e407) | 1);
    let unit = |r: &mut Rng| [0.0f32, 1.0, -1.0, 0.5, -0.5, std::f32::consts::FRAC_1_SQRT_2, 0.25, -0.25][r.below(8) as usize].to_bits();
    for k in 0..3 {
        w32(g, AIM_DESIRED + 4 * k, unit(&mut r));
        w32(g, AIM_CURRENT + 4 * k, unit(&mut r));
        w32(g, AIM_VELOCITY + 4 * k, if r.chance(3) { 0 } else { unit(&mut r) });
    }
    for k in 0..13 {
        w32(g, AIM_FRAME + 4 * k, unit(&mut r));
    }
    let spans = [(-4.0f32, 4.0f32), (-1.5, 1.5), (-0.5, 1.0), (-3.0, 3.0), (0.25, 0.25), (-3.5, 3.5)];
    let (y0, y1) = spans[r.below(6) as usize];
    let (p0, p1) = spans[r.below(6) as usize];
    for (k, v) in [y0, y1, p0, p1].iter().enumerate() {
        w32(g, AIM_LIMITS + 4 * k as u32, v.to_bits());
    }
    let rates = [0.25f32, 0.5, 1.0, 2.0, 4.0, 8.0];
    (rates[r.below(6) as usize], rates[r.below(6) as usize])
}

/// The lifted `c7840` over `g`: the registers and five stack words the
/// movement gives it, every callee inline.
fn run_lifted_aim(image: &Image, g: &mut Guest, rates: (f32, f32)) {
    let root = points::UNIT_AIM_UPDATE.base;
    let mut code = image.original();
    code.prime(root);
    for p in AIM_CALLEES {
        code.prime(p);
    }
    let mut cpu = Cpu {
        gpr: [AIM_DESIRED, 0x1111, 0x2222, 0x3333, STACK, 0x4444, AIM_FRAME, AIM_CURRENT],
        eip: root,
        eflags: 0xa93,
        ..Default::default()
    };
    cpu.x87.control = 0x027f;
    w32(g, STACK, HARNESS_EXIT);
    for (k, v) in
        [AIM_TICK.to_bits(), AIM_VELOCITY, AIM_LIMITS, rates.0.to_bits(), rates.1.to_bits()].iter().enumerate()
    {
        w32(g, STACK + 4 + 4 * k as u32, *v);
    }
    for _ in 0..STEPS {
        if cpu.eip == HARNESS_EXIT {
            assert_eq!(cpu.gpr[4], STACK + 24, "c7840 pops its five arguments");
            return;
        }
        let flow = lifted::code::step(&mut code, &mut cpu, &mut OnGuest(g))
            .unwrap_or_else(|e| panic!("c7840: {e}"));
        if let Flow::Call { target, .. } = flow {
            assert!(
                target == root || AIM_CALLEES.contains(&target),
                "c7840 calls {target:#x}, which the differential does not run inline"
            );
        }
    }
    panic!("c7840: no end in {STEPS} steps");
}

#[test]
fn the_typed_aim_update_matches_c7840() {
    let Some(image) = Image::get() else { return };
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM as usize);
    let constants = |g: &Guest| {
        let f = |at: u32| f32::from_bits(g.u32(at).unwrap());
        unit_update::AimConstants {
            tau: f(0x43f17c),
            wrap_span: f(0x45ddfc),
            one: f(0x45dbc0),
            neg_one: f(0x45dbcc),
            small: f(0x45dbdc),
            hi: f(0x45dddc),
            lo: f(0x45df50),
            half: f(0x45dbbc),
            two: f(0x45dc0c),
            c10: f(0x45dc10),
            tiny: f(0x45dc70),
        }
    };
    let (mut arrived, mut moving) = (0, 0);
    for seed in 1..=600u64 {
        let mut lifted_g = pool_image(&ram, seed);
        let rates = fill_aim(&mut lifted_g, seed);
        let mut typed_g = pool_image(&ram, seed);
        fill_aim(&mut typed_g, seed);
        run_lifted_aim(image, &mut lifted_g, rates);

        let floats = |g: &Guest, at: u32, n: u32| -> Vec<f32> {
            words(g, at, n).into_iter().map(f32::from_bits).collect()
        };
        let v3 = |g: &Guest, at: u32| -> [f32; 3] { floats(g, at, 3).try_into().unwrap() };
        let input = unit_update::aim::AimIn {
            desired: v3(&typed_g, AIM_DESIRED),
            current: v3(&typed_g, AIM_CURRENT),
            velocity: v3(&typed_g, AIM_VELOCITY),
            frame: floats(&typed_g, AIM_FRAME, 13).try_into().unwrap(),
            limits: floats(&typed_g, AIM_LIMITS, 4).try_into().unwrap(),
            tick: AIM_TICK,
            rate_a: rates.0,
            rate_b: rates.1,
            zero: v3(&typed_g, g_ptr(&typed_g)),
        };
        let out = unit_update::aim::aim_update(&constants(&typed_g), &input);
        let bits = |v: [f32; 3]| v.map(f32::to_bits);
        assert_eq!(
            bits(out.aim).to_vec(),
            words(&lifted_g, AIM_CURRENT, 3),
            "c7840 seed {seed}: the aim"
        );
        assert_eq!(
            bits(out.velocity).to_vec(),
            words(&lifted_g, AIM_VELOCITY, 3),
            "c7840 seed {seed}: the velocity"
        );
        if out.velocity == input.zero {
            arrived += 1;
        } else {
            moving += 1;
        }
    }
    assert!(arrived > 0 && moving > 0, "c7840: the cases reach both ends (arrived {arrived}, moving {moving})");
}

/// The constant vector `[0x4687a4]` points at: where the aim update leaves
/// the velocity on arrival.
fn g_ptr(g: &Guest) -> u32 {
    g.u32(0x4687a4).unwrap()
}

/// `c5890` hands its `esi` to `189210` as the object `b8d30` looks the
/// marker up on, so the callout must set it to the unit, not leave the
/// caller's (the 05b_deltatowers fault read through `0x440af4`).
#[test]
fn the_light_state_callout_holds_the_unit_in_esi() {
    let call = light_state_call(Datum(0xe3c8_0159), 5, 0x0061_0400);
    assert_eq!(
        (call.target, call.eax, call.esi, call.edi),
        (0x000c_5890, Some(5), Some(0xe3c8_0159), Some(0x0061_0400))
    );
}

/// `c85c0 (unit: eax) -> al`, `ret 0`, as the entry runs it but ending in a
/// flush (the entry keeps its table for the next one).
async fn idle_leaf(cx: Cx) -> EntryResult {
    let unit = Datum(cx.entry().eax);
    let mut host = UnitCalls::new(cx, unit);
    let idle = unit_update::idle(&mut host, unit).await;
    host.flush();
    Ok(Ret::new(u32::from(idle), 0))
}

#[test]
fn the_typed_idle_test_matches_c85c0() {
    // The state test `e6fe0` is typed in the kernel and lifted in the
    // original: it runs inline there. The weapon test `100880` is a callout
    // in both.
    // The weapon test sits behind the parent, flag and seven state tests, so
    // about one case in ten reaches it (43 of 400).
    body_reaching(&points::UNIT_IDLE_TEST, &[0xe6fe0], 400, 16, idle_leaf);
}

/// The seat iterator's record, in the pool's free RAM.
const ITER: u32 = 0x0063_0000;

/// A seed's hierarchy over the pool: the vehicle, the unit, its driver and
/// gunner and the two weapons, each (but the first) under an earlier one or
/// none, the units' kinds and carried bits and seats varied.
fn seat_tree(g: &mut Guest, seed: u64) {
    let mut r = Rng(seed.wrapping_mul(0xd1b5_4a32_d192_ed03) | 1);
    let nodes = [VEHICLE, UNIT, DRIVER_SLOT, GUNNER_SLOT, WEAPON_A, WEAPON_B];
    for &s in &nodes {
        let b = body_at(s);
        for off in [0x0c, 0x10, 0x14] {
            w32(g, b + off, NONE);
        }
        let kind = match s {
            VEHICLE => 1,
            WEAPON_A | WEAPON_B => 2,
            _ => r.below(2) as u8,
        };
        w8(g, b + 0xaa, kind);
        w32(g, b + 4, r.below(2) << 26);
        w16(g, b + 0x1fc, r.next() as u16);
    }
    for (i, &s) in nodes.iter().enumerate().skip(1) {
        if r.chance(4) {
            continue;
        }
        let p = nodes[r.below(i as u32) as usize];
        let (b, pb) = (body_at(s), body_at(p));
        w32(g, b + 0x14, handle(p));
        // Prepend: the new child's sibling is the old first child.
        let first = g.u32(pb + 0x10).unwrap();
        w32(g, b + 0x0c, first);
        w32(g, pb + 0x10, handle(s));
    }
}

/// The lifted leaf at `root` over `g`, with `eax`, `ebx` and `edx` set; it
/// makes no callout. Answers `eax`.
fn lifted_leaf(image: &Image, g: &mut Guest, root: u32, eax: u32, ebx: u32, edx: u32) -> u32 {
    let mut code = image.original();
    code.prime(root);
    let mut cpu = Cpu {
        gpr: [eax, 0x9876_5432, edx, ebx, STACK, 0xaabbcc, 0x5151, 0xe37],
        eip: root,
        eflags: 0xa93,
        ..Default::default()
    };
    cpu.x87.control = 0x027f;
    w32(g, STACK, HARNESS_EXIT);
    for _ in 0..STEPS {
        if cpu.eip == HARNESS_EXIT {
            return cpu.gpr[0];
        }
        let flow = lifted::code::step(&mut code, &mut cpu, &mut OnGuest(g))
            .unwrap_or_else(|e| panic!("root {root:#x}: {e}"));
        if let Flow::Call { target, .. } = flow {
            panic!("root {root:#x} called {target:#x}");
        }
    }
    panic!("root {root:#x}: no end in {STEPS} steps");
}

/// The typed entry `entry` over the shared guest `mem`; it makes no callout.
fn typed_leaf<F>(mem: &Arc<Mutex<Guest>>, regs: Regs, entry: impl FnOnce(Cx) -> F) -> u32
where
    F: std::future::Future<Output = EntryResult> + Send + 'static,
{
    w32(&mut mem.lock().unwrap(), STACK, 0xdead);
    let cx = entry::Cx::new(Arc::clone(mem), regs);
    let mut fut: entry::EntryFuture = Box::pin(entry(cx.clone()));
    match entry::poll(&mut fut, &cx) {
        Step::Done(r) => r.unwrap().eax,
        Step::Call(c) => panic!("a seat leaf called {:#x}", c.target),
    }
}

async fn begin_leaf(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = UnitCalls::new(cx, Datum(e.eax));
    leaves::seats_begin(&host, Datum(e.eax), e.ebx);
    host.flush();
    Ok(Ret::new(e.eax, 0))
}

async fn next_leaf(cx: Cx) -> EntryResult {
    let it = cx.entry().edx;
    let root = cx.read(|m| m.u32(it)).unwrap();
    let mut host = UnitCalls::new(cx, Datum(root));
    let found = leaves::seats_next(&host, it);
    host.flush();
    Ok(Ret::new(u32::from(found), 0))
}

#[test]
fn the_typed_seat_iterator_matches_d0620_and_d0690() {
    let Some(image) = Image::get() else { return };
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM as usize);
    let (mut found, mut walks) = (0, 0);
    for seed in 1..=400u64 {
        let unit = handle([UNIT, DRIVER_SLOT, GUNNER_SLOT, VEHICLE][(seed % 4) as usize]);
        let mut lifted_g = pool_image(&ram, seed);
        let typed_g = pool_image(&ram, seed);
        seat_tree(&mut lifted_g, seed);
        let mem = Arc::new(Mutex::new(typed_g));
        seat_tree(&mut mem.lock().unwrap(), seed);
        // The words the walk leaves unset stay as the frame had them.
        for k in 0..6 {
            w32(&mut lifted_g, ITER + 4 * k, 0xdead_0000 + k);
            w32(&mut mem.lock().unwrap(), ITER + 4 * k, 0xdead_0000 + k);
        }
        lifted_leaf(image, &mut lifted_g, points::UNIT_SEATS_BEGIN.base, unit, ITER, 0);
        let regs = Regs { esp: STACK, eax: unit, ebx: ITER, ..Default::default() };
        typed_leaf(&mem, regs, begin_leaf);
        let same = |lifted_g: &Guest, mem: &Arc<Mutex<Guest>>, what: &str| {
            let t = mem.lock().unwrap();
            assert_eq!(words(lifted_g, ITER, 6), words(&t, ITER, 6), "seed {seed}: the iterator after {what}");
            assert!(objects(lifted_g) == objects(&t), "seed {seed}: the objects after {what}");
        };
        same(&lifted_g, &mem, "d0620");
        walks += 1;
        for step in 0..12 {
            let l = lifted_leaf(image, &mut lifted_g, points::UNIT_SEATS_NEXT.base, 0, 0, ITER) as u8;
            let regs = Regs { esp: STACK, edx: ITER, ..Default::default() };
            let t = typed_leaf(&mem, regs, next_leaf) as u8;
            assert_eq!(l, t, "seed {seed} step {step}: d0690's answer");
            same(&lifted_g, &mem, "d0690");
            if l == 0 {
                break;
            }
            found += 1;
        }
    }
    assert!(found > 0 && walks > 0, "the cases find seated units ({found} in {walks} walks)");
}
