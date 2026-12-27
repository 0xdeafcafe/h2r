//! The typed `d9f70`, `da110`, `daaa0`, `dae60` and `d74e0` against the
//! lifted bodies on one memory (`crate::lifted_diff`; needs `H2_XBE`, else
//! the tests pass without running). Every guest callee is a stub both sides
//! see as a call, but `d9e70`, `d9ff0`, `da860` (under `da110`) and `d72e0`,
//! `d73c0`, `d6f90` (under `d74e0`), which run lifted on one side and as
//! Rust on the other with their own callees stubbed (their own tests are
//! `section_callees`'); the damage information is the Rust leaf on the
//! typed side and the lifted `d5b60` on the other. Each test runs seeded
//! worlds (the seed names a failing case) drawn from the values that steer
//! the branches. `eax` is compared on `al` for `d9f70` and not at all for the
//! others, whose callers read none of it.
//!
//! What the harness does not compare: the x87 stack (an `st0` stub answer is
//! pushed on the lifted side and left there, under the stores that pop the
//! result), and the frames' own bytes beyond the ones watched (retail keeps
//! temporaries there that no reader sees).
//!
//! Branches no seed reaches: `da110`'s region case past 4 (retail jumps
//! through its table `0xda848` into padding; the kernel logs a gap), and a
//! `d05c0` step that answers after the iterator's loop has ended once in
//! the same run (the stub's script repeats its last answer).

use super::*;
use crate::lifted_diff::{Answer, Case, Rng, STACK, Stub, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::Regs;
use sim_objects::damage::guest::{MODE_RECORD, ONE, SMALL, ZERO};
use sim_objects::damage::scale::{RANDOM, RANGE_SCALE};
use sim_objects::damage::{area_test, state_tail};

const MAX: u32 = u32::MAX;
const ARRAY: u32 = 0x0062_0000;
const DATA_PTR: u32 = 0x0062_0100;
/// Slot `n`'s body at `BODIES + n * 0x800`.
const BODIES: u32 = 0x0062_1000;
const TAGS: u32 = 0x0062_5000;
/// Tag `t`'s definition at `DEFS + t * 0x400`.
const DEFS: u32 = 0x0062_6000;
const INFO: u32 = 0x0062_8000;
const SECTIONS: u32 = 0x0062_8400;
/// Section `i`'s states at `STATES + i * 0x400`, eight of `0x50` bytes.
const STATES: u32 = 0x0062_8800;
const REGION_LIST: u32 = 0x0062_9000;
const ROWS: u32 = 0x0062_9400;
/// `ba690`'s list: eight bytes a region, the level at `+1`.
const LIST: u32 = 0x0062_9800;
const MODE_AT: u32 = 0x0062_a000;
const TIME: u32 = 0x0062_a100;
const SEED: u32 = 0x0062_a200;
const SEATS: u32 = 0x0062_a300;
const PLAYERS_AT: u32 = 0x0062_a400;
const PLAYER_ROWS: u32 = 0x0062_b000;
const REQUESTS_AT: u32 = 0x0062_c000;
/// The caller's `0x34`-byte record (`+2c`, `+2e` the masks, `+30` flags).
const FRAME_REC: u32 = 0x0062_d000;
/// `d74e0`'s record, and the body elements it reads a centre through.
const RECORD: u32 = 0x0062_d400;
const EL_TABLE: u32 = 0x0062_e000;
const EL_DATA: u32 = 0x0062_e100;
const EL_ARRAY: u32 = 0x0062_f000;
const EL_R: u32 = 0x0062_f800;
const EL_C: u32 = 0x0063_0000;
/// The body's section records (its `+122`).
const RECORDS: u32 = 0x200;
const STATE: u32 = 0x50;
const KEY_A: u32 = 0x0bad_000a;
const KEY_B: u32 = 0x0bad_000b;
const SEAT_KEY: u32 = 0x5ea7;
const SEEDS: u32 = 400;
/// The owner block (`d9e70` reads its three words).
const OWNER: u32 = 0x0063_1000;
/// `d9ff0`'s blocks and entries under definition 7.
const END_BLOCKS: u32 = 0x0063_1100;
const END_ENTRIES: u32 = 0x0063_1200;

fn body(slot: u32) -> u32 {
    BODIES + slot * 0x800
}

fn def(tag: u32) -> u32 {
    DEFS + tag * 0x400
}

fn handle(slot: u32) -> u32 {
    0xe200_0000 | slot
}

fn states(section: u32) -> u32 {
    STATES + section * 0x400
}

/// Memory both sides start from, applied in order.
#[derive(Default)]
struct W(Vec<(u32, Vec<u8>)>);

impl W {
    fn u32(&mut self, at: u32, v: u32) -> &mut Self {
        self.0.push((at, v.to_le_bytes().to_vec()));
        self
    }
    fn u16(&mut self, at: u32, v: u16) -> &mut Self {
        self.0.push((at, v.to_le_bytes().to_vec()));
        self
    }
    fn u8(&mut self, at: u32, v: u8) -> &mut Self {
        self.0.push((at, vec![v]));
        self
    }
    fn f32(&mut self, at: u32, v: f32) -> &mut Self {
        self.u32(at, v.to_bits())
    }
    fn zero(&mut self, at: u32, len: u32) -> &mut Self {
        self.0.push((at, vec![0; len as usize]));
        self
    }
}

/// Floats that steer the comparisons: zero, a half, one, two, below zero.
const FLOATS: [u32; 6] = [0, 0x3f00_0000, 0x3f80_0000, 0x4000_0000, 0xbf80_0000, 0];

/// One state entry, each field from the values that steer the kernels.
fn put_state(w: &mut W, r: &mut Rng, at: u32) {
    w.zero(at, STATE);
    w.u16(at + 2, r.pick(&[0, 1, 2, 3, 4]) as u16);
    let mut flags = 0;
    for bits in [
        0x1e, 0x40_0000, 0x20, 0x40, 0x100, 0x200, 0x2_0000, 0x400, 0xf800, 1, 0x1_0000, 0x80, 0x8_0000, 0x10_0000, 0x20_0000,
        0x80_0000, 0x100_0000,
    ] {
        if r.next() % 4 == 0 {
            flags |= bits;
        }
    }
    w.u32(at + 4, flags);
    w.u32(at + 8, r.pick(&[0, 0, 0x3f00_0000, 0x3f80_0000]));
    w.u32(at + 0x10, r.pick(&[MAX, 0x77])).u32(at + 0x24, 0x2424);
    w.u32(at + 0x18, r.pick(&[MAX, 0x88])).u32(at + 0x28, 0x2828);
    w.u16(at + 0x20, r.pick(&[0xffff, 0, 2, 3, 4]) as u16);
    w.u16(at + 0x22, r.pick(&[0xffff, 0, 1]) as u16);
    w.u32(at + 0x2c, r.pick(&[0, 0, 0x3f00_0000, 0xbf80_0000]));
    w.u32(at + 0x34, r.pick(&[MAX, 0x99])).u32(at + 0x38, 0x3838);
    w.u32(at + 0x3c, r.pick(&[0, MAX, KEY_A, KEY_B]));
    w.u32(at + 0x40, r.pick(&[0, MAX, SEAT_KEY, 0x4444]));
    w.u32(at + 0x44, r.pick(&[0, 0, 0x3f00_0000, 0x4000_0000]));
    w.u32(at + 0x48, r.pick(&[0, MAX, 0x4848]));
    w.u32(at + 0x4c, r.pick(&FLOATS));
}

/// The world every kernel reads: the image's constants and globals, the
/// object (slot 1, its header type drawn), its children (slots 2 and 3,
/// slot 2 also the seat's rider), its sibling (slot 4), the information
/// (two sections of eight states, two regions), the seat rows, the players
/// and the caller's record.
fn base(w: &mut W, r: &mut Rng) {
    w.f32(ONE, 1.0).f32(SMALL, 1.0e-4).f32(section::SPAN_FLOOR, 1.0e-4).f32(section::LEVEL_SCALE, 255.0);
    w.u32(RANGE_SCALE, 0x3780_0080).f32(area_object::global::CLOSE, 0.25).f32(area_object::global::MINUS_ONE, -1.0);
    w.u32(points::OBJECTS.base, ARRAY).u32(ARRAY + DATA, DATA_PTR).u32(points::TAG_ENTRIES.base, TAGS);
    for tag in [1u32, 5, 6, 7] {
        w.u32(TAGS + (tag << 4) + 8, def(tag));
    }
    w.u32(def(5) + 0x38, 7).u32(def(6) + 0x38, 7).u32(def(7) + 0x60, 1).u32(def(7) + 0x64, INFO);
    for slot in 1..7u32 {
        let header = DATA_PTR + 12 * slot;
        let kind = if slot == 1 { r.pick(&[0, 0, 1, 2, 3, 5]) as u8 } else { 0 };
        w.u32(header, 0).u8(header + 3, kind).u32(header + 8, body(slot));
        let b = body(slot);
        w.zero(b, 0x400);
        w.u32(b, if slot == 1 { 5 } else { 6 });
        w.u32(b + 0x0c, MAX).u32(b + 0x10, MAX).u32(b + 0x14, MAX).u32(b + 0xb4, MAX).u32(b + 0x13c, MAX);
        w.u16(b + 0x120, 2 << 3).u16(b + 0x122, RECORDS as u16);
    }
    w.u32(MODE_RECORD, MODE_AT).u8(MODE_AT + 0x0c, r.pick(&[0, 4]) as u8).u32(MODE_AT + 8, r.pick(&[1, 2]));
    w.u32(section::GAME_TIME, TIME).u16(TIME + 2, r.pick(&[30, 60]) as u16);
    w.u32(RANDOM, SEED).u32(SEED, r.next());
    w.u32(section::SEAT_TABLE, SEATS).u32(SEATS, section::SEAT_CALLBACK);
    w.u32(section::PLAYERS, PLAYERS_AT).u32(PLAYERS_AT + 0x44, PLAYER_ROWS);
    w.u16(PLAYER_ROWS + 0x21c + 0x28, r.pick(&[0xffff, 2]) as u16);
    w.u32(section::REQUESTS, REQUESTS_AT);

    w.zero(INFO, 0x100);
    w.u8(INFO + 0x11, r.next() as u8).u32(INFO + 0xc0, SECTIONS).u32(INFO + 0xe0, r.pick(&[0, 2, 5])).u32(INFO + 0xe4, REGION_LIST);
    w.zero(REGION_LIST, 5 * 0x14);
    for i in 0..5u32 {
        w.u32(REGION_LIST + i * 0x14 + 4, r.pick(&[KEY_A, 5])).u32(REGION_LIST + i * 0x14 + 8, r.pick(&[KEY_A, KEY_B]));
        // `da860`'s weights.
        w.u32(REGION_LIST + i * 0x14 + 0x0c, r.pick(&FLOATS));
    }
    // `d9e70`'s owner block, and `d9ff0`'s blocks (definition 7's `+50`,
    // `+54`): an entry keyed by the state's end word `0x4848` names the
    // children's tag 6 or none.
    w.u32(OWNER, 0x0e0e_0000).u32(OWNER + 4, 0x0e0e_0004).u32(OWNER + 8, 0x0e0e_0008);
    w.u32(def(7) + 0x50, r.pick(&[0, 1])).u32(def(7) + 0x54, END_BLOCKS).zero(END_BLOCKS, 0x38).zero(END_ENTRIES, 0x20);
    w.u32(END_BLOCKS + 0x1c, r.pick(&[0, 2])).u32(END_BLOCKS + 0x20, END_ENTRIES);
    for k in 0..2u32 {
        w.u32(END_ENTRIES + k * 0x10, r.pick(&[0x4848, 0x77])).u32(END_ENTRIES + k * 0x10 + 0x0c, r.pick(&[6, MAX]));
    }
    w.zero(SECTIONS, 2 * 0x38);
    for i in 0..2u32 {
        let s = SECTIONS + i * 0x38;
        w.u8(s + 4, r.pick(&[0, 4]) as u8).u32(s + 0x0c, r.pick(&[0, 1, 3, 8, 8])).u32(s + 0x10, states(i));
        w.u32(s + 0x24, r.pick(&FLOATS));
        for k in 0..8 {
            put_state(w, r, states(i) + k * STATE);
        }
        let rec = body(1) + RECORDS + i * 8;
        w.u16(rec, r.pick(&[0, 1, 5, 0xfe, 0xff]) as u16).u8(rec + 2, r.pick(&[0, 0x80, 0xfe, 0xff]) as u8);
        w.u16(rec + 4, r.pick(&[0, 3, 3 | 3 << 3, 2 | 4 << 3]) as u16).u16(rec + 6, r.next() as u16);
    }

    let b = body(1);
    w.u32(b + 4, r.pick(&[0, 1, 1 << 26])).u32(b + 0x10, r.pick(&[MAX, handle(2)])).u8(b + 0xaa, r.pick(&[0, 1, 2]) as u8);
    w.u32(b + 0xd4, r.pick(&[MAX, 0x0102])).u16(b + 0xe0, r.next() as u16).u16(b + 0xe2, r.next() as u16);
    w.u8(b + 0x212, r.pick(&[0xff, 0, 1]) as u8).u32(b + 0x218, r.pick(&[MAX, 0xe000_0005])).u32(b + 0x21c, 0xe000_0006);
    w.u16(b + 0x352, r.next() as u16);
    w.u32(body(2) + 4, r.pick(&[0, 1 << 26])).u32(body(2) + 0x0c, handle(3)).u32(body(2) + 0x13c, r.pick(&[MAX, 0xe001_0001]));
    w.u32(body(3) + 4, r.pick(&[0, 1 << 26]));
    w.u32(def(5) + 0x1c8, r.pick(&[0, 2])).u32(def(5) + 0x1cc, ROWS);
    w.zero(ROWS, 3 * 0xb0);
    for k in 0..2u32 {
        let row = ROWS + k * 0xb0;
        w.u32(row, r.pick(&[0, 1 << 19])).u32(row + 4, r.pick(&[SEAT_KEY, 0x4444])).u32(row + 0xac, r.pick(&[0, 1]));
    }
    w.zero(FRAME_REC, 0x34).u32(FRAME_REC + 0x30, r.pick(&[0, 0x400, 0x404]));
    w.zero(LIST, 0x20);
    for i in 0..4u32 {
        w.u8(LIST + 8 * i + 1, r.pick(&[0x80, 2, 5]) as u8);
    }
}

/// `d05c0`'s answers: three children (the iterator's word `+8` the seat or
/// node, the third none), then the end. The child itself is the stub's
/// second word, slot 2, at `+4`.
const fn steps(iterator: u32) -> [Answer; 4] {
    [
        Answer { eax: 1, effect: Some((iterator + 8, 0)) },
        Answer { eax: 1, effect: Some((iterator + 8, 1)) },
        Answer { eax: 1, effect: Some((iterator + 8, 0xffff)) },
        Answer { eax: 0, effect: None },
    ]
}

/// `da110`'s entry `ESP` in each test, its iterator `0x30` and its seat
/// block `0x20` below it.
const STATE_E: u32 = STACK;
const AMOUNT_STATE_E: u32 = STACK - 0x48;
const EFFECT_STATE_E: u32 = STACK - 0x3c;
static STEPS_STATE: [Answer; 4] = steps(STATE_E - 0x30);
static STEPS_AMOUNT: [Answer; 4] = steps(AMOUNT_STATE_E - 0x30);
static STEPS_EFFECT: [Answer; 4] = steps(EFFECT_STATE_E - 0x30);

/// Every callee of the four section kernels: `ba690` fills the count and
/// the list's pointer around `d9f70`'s entry `check`, `d05c0` steps the
/// iterator of the `da110` entered at `state`, and the seat callback writes
/// its block's first word.
fn section_stubs(r: &mut Rng, check: u32, state: u32, steps: &'static [Answer]) -> Vec<Stub> {
    vec![
        Stub {
            effect: Some((check + 4, r.pick(&[0, 1, 2]))),
            second: Some((check - 0xc, LIST)),
            ..Stub::new(section::REGIONS, 1, 4, 0x1111)
        },
        Stub::new(section::STATE_NOTICE, 3, 0xc, 0xa836),
        Stub::new(section::ATTACH, 2, 8, 0x58c0),
        Stub::new(section::REPLICA_SETTLE, 1, 4, 0x9b90),
        Stub::new(section::REGION_STATE, 4, 0x10, 0xa6f0),
        Stub { script: steps, second: Some((state - 0x30 + 4, handle(2))), ..Stub::new(section::NEXT_CHILD, 0, 0, 0) },
        Stub::new(section::CHILD_RELEASE, 1, 4, 0x9c60),
        Stub::new(section::STATE_EFFECT, 2, 8, 0x9d60),
        // `d9e70` runs lifted on one side and as Rust on the other: its
        // callees, the place writing two words its record copies.
        Stub::new(state_tail::MARKER, 3, 0xc, r.pick(&[0, 1, 0x1_0000])),
        Stub::new(state_tail::DATA_INIT, 1, 4, 0x6660),
        Stub { effect: Some((spawn_frame(state) + 0xf0, 0x00f0_00f0)), second: Some((spawn_frame(state) + 0xd0, 0x00d0_00d0)), ..Stub::new(state_tail::PLACE, 0, 0, 0xa300) },
        Stub::new(state_tail::AREA, 2, 8, 0x6c80),
        Stub::new(section::BARREL_MARK, 0, 0, 0x0390),
        Stub::new(section::BARREL_CLEAR, 0, 0, 0x03e0),
        Stub::new(section::DETACHED, 0, 0, 0xd4e0),
        Stub { check_live_in: true, ..Stub::new(section::DETONATE, 3, 0xc, 0xc330) },
        Stub::new(section::OBJECT_TEST, 3, 0xc, r.pick(&[0, 1, 0x100])),
        Stub::new(section::DEPLETE, 4, 0x10, 0x6800),
        Stub::new(section::ROOT_FLAG, 0, 0, r.pick(&[0, 1, 0x100])),
        Stub { check_live_in: true, ..Stub::new(section::WAKE, 5, 0x14, 0xef30) },
        Stub::new(section::ANNOUNCE, 0, 0, 0x8b70),
        Stub::new(section::PARENT_NOTICE, 0, 0, 0x7360),
        Stub {
            effect: Some((state - 0x20, r.pick(&[0x1e, 0x55]))),
            ..Stub::new(section::SEAT_CALLBACK, 2, 8, r.pick(&[0, 1, 0x1ff]))
        },
        Stub::new(section::REQUEST, 2, 8, 0x6980),
        // `d9ff0`'s, likewise.
        Stub::new(state_tail::DESTROYED, 1, 4, 0x6bc0),
    ]
}

/// The frame of the `d9e70` that the `da110` entered at `state` runs: below
/// `da110`'s frame, three arguments and the return address.
fn spawn_frame(state: u32) -> u32 {
    state - section::STATE_FRAME - 0x10 - state_tail::SPAWN_FRAME
}

fn regs() -> Regs {
    Regs { eax: 0xdead_beef, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

/// What every section kernel may write: the object's body (its records,
/// flags, the vehicle's word), the children's flags, the caller's record
/// and the stream's seed.
const SECTION_WATCH: [(u32, u32); 5] = [(BODIES + 0x800, 0x400), (BODIES + 0x1000 + 4, 4), (BODIES + 0x1800 + 4, 4), (FRAME_REC, 0x34), (SEED, 4)];

fn run(name: &str, w: &W, regs: Regs, stack: &[u32], stubs: &[Stub], watch: &[(u32, u32)], mask: u32, entry: &guest_layout::entry::EntryFn, point: u32) -> bool {
    let case = Case { point, writes: &w.0, regs, stack, stubs, watch };
    check_masked(name, &case, entry, mask)
}

// ---- d9f70 ----

fn check_fn(cx: Cx) -> EntryFuture {
    Box::pin(check_entry(cx))
}

#[test]
fn the_typed_state_check_matches_the_lifted_one() {
    for region in [0xffffu16, 0, 1, 3] {
        for count in [0u32, 2, 4] {
            for level in [0x80u8, 2, 5] {
                for w20 in [0u16, 3, 5, 0xffff, 0x8000] {
                    let mut w = W::default();
                    base(&mut w, &mut Rng::new(u32::from(region) ^ count));
                    let entry = states(1) + 2 * STATE;
                    w.u16(entry + 0x22, region).u16(entry + 0x20, w20);
                    for i in 0..4u32 {
                        w.u8(LIST + 8 * i + 1, level.wrapping_add(i as u8));
                    }
                    // `ba690` writes the count over the object's slot.
                    let stubs = [Stub {
                        effect: Some((STACK + 4, count)),
                        second: Some((STACK - 0xc, LIST)),
                        ..Stub::new(section::REGIONS, 1, 4, 0x1111)
                    }];
                    let regs = Regs { eax: 1, ecx: 2, edx: INFO, ..regs() };
                    let name = format!("d9f70 region {region:#x} count {count} level {level:#x} w20 {w20:#x}");
                    if !run(&name, &w, regs, &[handle(1)], &stubs, &[], 0xff, &check_fn, points::DAMAGE_STATE_CHECK.base) {
                        return;
                    }
                }
            }
        }
    }
}

// ---- da110 ----

fn state_fn(cx: Cx) -> EntryFuture {
    Box::pin(state_entry(cx))
}

#[test]
fn the_typed_state_change_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed);
        let mut w = W::default();
        base(&mut w, &mut r);
        // `d9e70`'s frame, whose area record is compared.
        w.zero(spawn_frame(STATE_E), state_tail::SPAWN_FRAME);
        let (index, state) = (r.pick(&[0, 1]), r.next() % 8);
        let stubs = section_stubs(&mut r, STACK, STATE_E, &STEPS_STATE);
        let stack = [INFO, handle(1), OWNER, index, FRAME_REC];
        let regs = Regs { eax: state, ..regs() };
        // The iterator and the seat block, which callees read.
        let mut watch = SECTION_WATCH.to_vec();
        watch.push((STATE_E - 0x30, 0x30));
        watch.push((spawn_frame(STATE_E) + 8, 0x88));
        let name = format!("da110 seed {seed} section {index} state {state}");
        if !run(&name, &w, regs, &stack, &stubs, &watch, 0, &state_fn, points::DAMAGE_SECTION_STATE.base) {
            return;
        }
    }
}

// ---- daaa0 ----

fn amount_fn(cx: Cx) -> EntryFuture {
    Box::pin(amount_entry(cx))
}

#[test]
fn the_typed_amount_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x00a0_0000);
        let mut w = W::default();
        base(&mut w, &mut r);
        // The section index, past the body's count too.
        let index = r.pick(&[0, 1, 1, 2, MAX]);
        let amount = f32::from_bits(r.pick(&[0, 0x3f00_0000, 0x3f80_0000, 0x4000_0000, 0x4120_0000, 0xbf80_0000, 0x7f80_0000]));
        // `d9f70` runs at `e - 38`, `da110` at `e - 48`.
        let stubs = section_stubs(&mut r, STACK - 0x38, AMOUNT_STATE_E, &STEPS_AMOUNT);
        let stack = [INFO, handle(1), OWNER, index, amount.to_bits(), FRAME_REC];
        let name = format!("daaa0 seed {seed} section {index:#x} amount {amount}");
        if !run(&name, &w, regs(), &stack, &stubs, &SECTION_WATCH, 0, &amount_fn, points::DAMAGE_SECTION_AMOUNT.base) {
            return;
        }
    }
}

// ---- dae60 ----

fn effect_fn(cx: Cx) -> EntryFuture {
    Box::pin(effect_entry(cx))
}

#[test]
fn the_typed_section_effect_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x00e6_0000);
        let mut w = W::default();
        base(&mut w, &mut r);
        let index = r.pick(&[0, 1]);
        // `da110` runs at `e - 3c`; `d9f70` is not called.
        let stubs = section_stubs(&mut r, STACK - 0x38, EFFECT_STATE_E, &STEPS_EFFECT);
        let stack = [INFO, handle(1), OWNER, index, FRAME_REC];
        let name = format!("dae60 seed {seed} section {index}");
        if !run(&name, &w, regs(), &stack, &stubs, &SECTION_WATCH, 0, &effect_fn, points::DAMAGE_SECTION_EFFECT.base) {
            return;
        }
    }
}

// ---- d74e0 ----

fn area_fn(cx: Cx) -> EntryFuture {
    Box::pin(area_entry(cx))
}

/// The record, the definition (tag 1) and the body element `d74e0` reads.
fn area_world(w: &mut W, r: &mut Rng) {
    // `d6f90`'s frame below `d74e0`'s (entered at `e - 6c`), and the hit its
    // casts leave in the result at `+4c`.
    let blocked = STACK - 0x6c - area_test::BLOCKED_FRAME;
    w.zero(blocked, area_test::BLOCKED_FRAME);
    for k in 0..3u32 {
        w.f32(blocked + 0x4c + 8 + 4 * k, [0.5, 1.5, 0.25][k as usize]);
    }
    w.f32(area_test::MARK_SCALE, 0.5).f32(ZERO, 0.0);
    w.zero(RECORD, 0x80).u32(RECORD, 1).u32(RECORD + 4, r.pick(&[0, 0x40, 0x2000]));
    for k in 0..3u32 {
        w.f32(RECORD + 0x30 + 4 * k, [1.0, 2.0, 0.5][k as usize]);
    }
    // The cone's direction: a unit vector, or one off by more than `1e-4`.
    let unit = r.pick(&[0, 1, 2]);
    let dir = match unit {
        0 => [1.0f32, 0.0, 0.0],
        1 => [0.6, 0.8, 0.0],
        _ => [0.5, 0.5, 0.0],
    };
    for (k, v) in dir.into_iter().enumerate() {
        w.f32(RECORD + 0x6c + 4 * k as u32, v);
    }
    let d = def(1);
    w.zero(d, 0x80);
    w.u32(d, r.pick(&[0, 0x3f00_0000, 0x4000_0000])).u32(d + 4, r.pick(&[0, 0x3f80_0000, 0x4120_0000]));
    // `+0c` bits 0 and 1, `+14` the area tests' flags, `+18` the radius.
    w.u32(d + 0x14, r.pick(&[0, 1, 8, 0x8000, 0x1000, 0x1408, 0x9009])).u32(d + 0x18, r.pick(&[0, 0x3f00_0000]));
    w.u32(RECORD + 0x0c, r.pick(&[0, handle(1)])).u8(DATA_PTR + 12 + 2, r.pick(&[0, 0, 0x10]) as u8).u32(def(5) + 0xbc, r.pick(&[0, 2]));
    w.u32(d + 0x0c, r.pick(&[0, 1, 2, 3])).u32(d + 0x28, r.pick(&[0, 0x3e80_0000])).u32(d + 0x2c, r.pick(&[0, 0, 0x3f80_0000, 0x4000_0000]));
    w.u32(d + 0x64, r.pick(&[0, 0x4000_0000])).u32(d + 0x68, r.pick(&[0, 0x3f80_0000, 0x4120_0000]));
    // The object (slot 1): its sibling (slot 4), its child (slot 2), its
    // element, its centre and the information's flag byte.
    let b = body(1);
    w.u32(b + 0x0c, r.pick(&[MAX, handle(4)])).u32(b + 0x10, r.pick(&[MAX, handle(2)]));
    w.u32(b + 0xb4, r.pick(&[MAX, 0xe100_0001])).u8(b + 0xaa, r.pick(&[0, 1, 2, 12]) as u8);
    for k in 0..3u32 {
        w.f32(b + 0x30 + 4 * k, [3.0, 1.0, 0.0][k as usize]).f32(b + 0x168 + 4 * k, [0.25, -0.5, 1.0][k as usize]);
    }
    w.u8(INFO, r.pick(&[0, 8]) as u8);
    // The element table: element 1 with `count` records, the first
    // flagged or not, its centre at `[[[+70] + 40] + 3c] + 70`.
    let el = EL_DATA + 0xa0;
    w.u32(area_object::global::ELEMENTS, EL_TABLE).u32(EL_TABLE + 0x44, EL_DATA).zero(EL_DATA, 0x140);
    w.u32(el + 0x70, EL_ARRAY).u32(el + 0x74, r.pick(&[0, 1, 2]));
    w.zero(EL_ARRAY, 0x100).u32(EL_ARRAY + 0x40, EL_R).u32(EL_ARRAY + 0xa0, EL_R + 0x100);
    w.zero(EL_R, 0x200).u8(EL_R + 0x40, r.pick(&[0, 1]) as u8).u32(EL_R + 0x3c, EL_C);
    w.zero(EL_C, 0x80);
    for k in 0..3u32 {
        w.f32(EL_C + 0x70 + 4 * k, [2.0, 2.0, 1.0][k as usize]);
    }
    // `baff0`'s nearest point and vector, at `e - 3c` and `e - 30`.
    for k in 0..3u32 {
        w.f32(STACK - 0x3c + 4 * k, [1.25, 2.0, 0.5][k as usize]).f32(STACK - 0x30 + 4 * k, [0.0, 1.0, 0.0][k as usize]);
    }
    // A child's frame lies `0x74` lower: its nearest point too.
    for k in 0..3u32 {
        w.f32(STACK - 0x74 - 0x3c + 4 * k, [1.0, 2.0, 0.75][k as usize]).f32(STACK - 0x74 - 0x30 + 4 * k, 0.0);
    }
    // `badc0` answers the object's body or none; its player at `+13c`.
    w.u32(body(1) + 0x13c, r.pick(&[MAX, 0xe001_0001]));
}

#[test]
fn the_typed_area_object_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x0074_e000);
        let mut w = W::default();
        base(&mut w, &mut r);
        area_world(&mut w, &mut r);
        let angle = f32::from_bits(r.pick(&[0, 0x3e80_0000, 0x3f80_0000, 0x4000_0000]));
        let stubs = [
            // `d72e0`, `d73c0` and `d6f90` run lifted on one side and as Rust
            // on the other: their callees.
            Stub::new(area_test::TEAM, 0, 0, r.pick(&[0, 1, 0x100])),
            Stub { xmm0: r.pick(&[0, 0x3f00_0000, 0x4000_0000]), ..Stub::new(area_test::DIFFICULTY, 1, 4, 0x9700) },
            Stub { ecx_out: Some(0x1697c0), ..Stub::new(area_test::CAST, 6, 0x18, r.pick(&[0, 1, 0x100])) },
            Stub::new(area_test::ROOT, 0, 0, r.pick(&[MAX, handle(4)])),
            Stub { check_live_in: true, effect: Some((STACK - 0x3c, r.pick(&[0x3fa0_0000, 0x3f80_0000]))), ..Stub::new(area_object::callee::NEAREST, 1, 4, 0xaff0) },
            Stub { ecx_out: Some(0x30bf0), xmm0: r.pick(&[0, 0x3f80_0000, 0x4000_0000]), ..Stub::new(area_object::callee::NORMALIZE, 0, 0, 0x0bf0) },
            Stub { ecx_out: Some(0x322bd8), st0: Some(guest_layout::entry::f80_from_f32(angle)), ..Stub::new(area_object::callee::ARC_COSINE, 0, 0, 0x2bd8) },
            // badc0..bae18 only touches integer registers. d7947 still
            // tests the distance weight in XMM0 after the d78ec lookup.
            Stub { preserve_xmm0: true, ecx_out: Some(0xbadc0), ..Stub::new(area_object::callee::LOOKUP, 1, 4, r.pick(&[0, body(1)])) },
            Stub::new(area_object::callee::PLAYER_OF, 0, 0, r.pick(&[MAX, 0xe001_0001])),
            Stub::new(area_object::callee::PLAYER_DAMAGE, 7, 0x1c, 0x3d10),
            Stub { check_live_in: true, ..Stub::new(area_object::callee::INSTANCE, 6, 0x18, 0x7b80) },
        ];
        let walk = r.pick(&[0, 1, 0x100]);
        let stack = [RECORD, handle(1), walk];
        let watch = [(RECORD, 0x80), (SEED, 4)];
        let name = format!("d74e0 seed {seed} walk {walk:#x} angle {angle}");
        if !run(&name, &w, regs(), &stack, &stubs, &watch, 0, &area_fn, points::DAMAGE_AREA_OBJECT.base) {
            return;
        }
    }
}
