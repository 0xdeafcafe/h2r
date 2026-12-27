//! The sub-state 1 entries of [`super::callees`] (`e16b0`, `e1a80`,
//! `e0e00`, `e1b60`) against the lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running). Every guest callee is a stub; what one would leave in the
//! frame (the position, `181bd0`'s record) is the frame's seeded words, on
//! both sides. `e16b0` runs the tick inline on the typed side and the
//! lifted `e0e00` on the other; `e16b0` and `e1a80` run `e1b60` inline on
//! the typed side and its lifted body on the other. The frames are
//! compared where retail's locals lie, with the bodies, the records and
//! the unit row.
//!
//! Unreached: a record list longer than a few records (a negative byte
//! count is a loop of hundreds of millions in retail too).

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, Regs, Ret};
use guest_layout::points;
use sim_objects::biped::place;
use sim_objects::biped::ragdoll_transition::{TRANSITION_RATE, ragdoll_transition_fraction};
use sim_objects::biped::state1::{callee as a, global as ag};
use sim_objects::kinds::biped::tail;

use super::callees;
use crate::sim_damage_appliers::callees::Rt;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_masked, fill, put, putf};

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const ANIMS: u32 = 0x0064_2800;
const CLOCK_AT: u32 = 0x0064_2c00;
const TABLE_AT: u32 = 0x0064_2d00;
const ROWS: u32 = 0x0064_3000;
const NODES: u32 = 0x0064_3800;
const PTRS: u32 = 0x0064_3c00;
const POINTS: u32 = 0x0064_4000;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;
const UNIT: u32 = 5;
const NONE: u32 = u32::MAX;

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

/// The objects array with the biped in slots 1 to 4, its definition, and the
/// unit table with its row `UNIT` (and the row `ffff` an index of none
/// reads, its flags only).
fn world(w: &mut Writes, rng: &mut Rng) -> u32 {
    fill(w, BODY, 0x500, rng);
    fill(w, ROWS + UNIT * 160, 160, rng);
    put(w, points::OBJECTS.base, ARRAY);
    put(w, ARRAY + DATA, DATA_PTR);
    // Slots 1 to 4 all hold the biped, so the handle's low bits vary.
    for slot in 1..=4 {
        put(w, DATA_PTR + 12 * slot + 8, BODY);
    }
    put(w, BODY, TAG);
    put(w, points::TAG_ENTRIES.base, TAGS);
    put(w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    put(w, ag::UNITS, TABLE_AT);
    put(w, TABLE_AT + 0x44, ROWS);
    put(w, ROWS.wrapping_add(0xffff * 160) + 4, rng.pick(&[0, 0x800]));
    put(w, ROWS.wrapping_add(0xffff * 160) + 0x74, rng.pick(&[0, 1, 3, 33]));
    put(w, BODY + 0xb4, rng.pick(&[UNIT, UNIT, UNIT, NONE]));
    let row = ROWS + UNIT * 160;
    put(w, row + 4, rng.pick(&[0x800, 0x800, 0, 0xffff_f7ff]));
    row
}

fn regs() -> Regs {
    Regs { eax: OBJECT, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

fn start_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::animation_start(cx))
}

fn periodic_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::state1_periodic(cx))
}

fn tick_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::state1_tick(cx))
}

/// The tick's words: the state, the channel count and the constants.
fn tick_words(w: &mut Writes, rng: &mut Rng, row: u32) {
    put(w, row + 0x80, rng.pick(&[0, 1, 2, 4, 0x8000_0000]));
    for (at, v) in [(ag::K_ONE, 1.0f32), (ag::K_W0, rng.float()), (ag::K_W2, rng.float()), (ag::K_W3, rng.float())] {
        putf(w, at, v);
    }
}

/// The words the ragdoll transition fraction reads, both sides running
/// `1ec5f0`: no transition, one under way, one done, one not begun and an
/// unordered tick length.
fn fade_words(w: &mut Writes, rng: &mut Rng) {
    let now = rng.next();
    let start = rng.pick(&[0, 3, 3000, 0xffff_fffb]);
    let start = rng.pick(&[NONE, now, now.wrapping_sub(start)]);
    put(w, tail::STATE3_STAMP.at(BODY), start);
    put(w, ag::CLOCK, CLOCK_AT);
    put(w, CLOCK_AT + 8, now);
    put(w, CLOCK_AT + 4, rng.pick(&[0x3d08_8889, 0x3d08_8889, 0, 0x7fc0_0000]));
    put(w, TRANSITION_RATE, rng.pick(&[2.0f32.to_bits(), 0.5f32.to_bits()]));
    putf(w, ag::K_ONE, 1.0);
}

fn tick_stubs(rng: &mut Rng) -> [Stub; 1] {
    [Stub::new(a::CHANNEL_WEIGHT, 1, 4, rng.next())]
}

fn fade_fn(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let entry = cx.entry();
        let body = entry.eax - tail::TIMER_BLOCK;
        let fraction = ragdoll_transition_fraction(&Rt::new(&cx, entry.esp), body);
        Ok(Ret::new(0, 0).with_xmm0(fraction))
    })
}

#[test]
fn the_typed_ragdoll_transition_fraction_matches_the_original() {
    for seed in 1..=200 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        fade_words(&mut w, &mut rng);
        let case = Case {
            point: 0x001e_c5f0,
            writes: &w,
            regs: Regs { eax: BODY + tail::TIMER_BLOCK, ..regs() },
            stack: &[],
            stubs: &[],
            watch: &[],
        };
        if !check_masked(&format!("1ec5f0 seed {seed}"), &case, &fade_fn, 0) {
            return;
        }
    }
}

/// The frame of `e1b60` (in Rust on the typed side, lifted on the other)
/// whose entry `ESP` is `esp`: the record `181bd0` would fill, its count
/// and record byte.
fn place_frame(w: &mut Writes, rng: &mut Rng, esp: u32) {
    let f = esp - place::FRAME;
    fill(w, f + 4, 0x10, rng);
    put(w, f + place::slot::RECORD, rng.pick(&[0, 1, 7, 7, 0x8000_0000]));
    put8(w, f + place::slot::RECORD + 4, rng.pick(&[0, 1, 2, 2, 0x80]) as u8);
}

/// `e1b60`'s guest callees.
fn place_stubs(rng: &mut Rng) -> [Stub; 3] {
    [
        Stub::new(place::callee::SELECT, 1, 4, rng.next()),
        Stub::new(place::callee::TRY, 7, 0x1c, rng.pick(&[0, 1, 0x100, 0xffff_ff01])),
        Stub::new(place::callee::APPLY, 7, 0x1c, rng.pick(&[0, 1, 1, 0x100, 0xffff_ff01])),
    ]
}

fn start_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let locals = STACK - 0x18;
    let row = world(&mut w, &mut rng);
    fill(&mut w, DEF, 0x300, &mut rng);
    fill(&mut w, ANIMS, 0x180, &mut rng);
    fill(&mut w, locals, 0x18, &mut rng);
    put(&mut w, DEF + 0x288, ANIMS);
    put8(&mut w, BODY + 0x3ff, rng.pick(&[0, 1, 2]) as u8);
    put8(&mut w, BODY + 0xc0, rng.pick(&[0, 0x40, 0xbf, 0xff]) as u8);
    put16(&mut w, BODY + 0x348, rng.pick(&[0, 0x200, 0x200, 0xfdff]) as u16);
    // The record list: up to three records of 52 bytes at `+200`.
    put16(&mut w, BODY + 0x114, rng.pick(&[0, 51, 52, 104, 156]) as u16);
    put16(&mut w, BODY + 0x116, 0x200);
    putf(&mut w, ag::K_LIFT, rng.float());
    put8(&mut w, BODY + 0x3dc, rng.pick(&[3, 3, 1]) as u8);
    put16(&mut w, BODY + 0x112, rng.pick(&[0xffff, 3]) as u16);
    put(&mut w, ag::CLOCK, CLOCK_AT);
    put(&mut w, CLOCK_AT + 8, rng.next());
    put(&mut w, row + 0x74, rng.pick(&[0, 1, 3, 3, 32, 33]));
    // `e1b60` is called below `A - 4`, after two pushes.
    place_frame(&mut w, &mut rng, locals - 0xc - 0x10);
    tick_words(&mut w, &mut rng, row);
    fade_words(&mut w, &mut rng);
    let [channel] = tick_stubs(&mut rng);
    let [select, try_, apply] = place_stubs(&mut rng);
    let stubs = [
        Stub::new(a::UNIT_RELEASE, 0, 0, rng.next()),
        Stub::new(a::POSITION, 0, 0, rng.next()),
        Stub::new(a::REQUEST, 2, 8, rng.next()),
        select,
        try_,
        apply,
        Stub::new(a::UNIT_RESET, 0, 0, rng.next()),
        channel,
    ];
    let case = Case {
        point: points::BIPED_ANIMATION_START.base,
        writes: &w,
        regs: regs(),
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &[(locals, 0x18), (BODY, 0x500), (row, 160)],
    };
    check_masked(&format!("e16b0 seed {seed}"), &case, &start_fn, 0xff)
}

#[test]
fn the_typed_animation_start_matches_the_lifted_one() {
    for seed in 1..=400 {
        if !start_case(seed) {
            return;
        }
    }
}

fn periodic_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let locals = STACK - 0x10;
    let row = world(&mut w, &mut rng);
    fill(&mut w, locals, 0x10, &mut rng);
    fill(&mut w, POINTS, 0x300, &mut rng);
    put8(&mut w, BODY + 0x34b, rng.pick(&[1, 1, 1, 0]) as u8);
    put8(&mut w, row + 0x18, rng.pick(&[0, 1, 2, 2, 0x80, 0xff]) as u8);
    put(&mut w, row + 0x74, rng.pick(&[3, 3, 3, 2, 0, NONE]));
    put(&mut w, row + 0x70, NODES);
    for i in 0..3 {
        put(&mut w, NODES + 96 * i + 0x40, PTRS + 0x40 * i);
        put(&mut w, PTRS + 0x40 * i + 0x3c, POINTS + 0x100 * i);
    }
    let weight = rng.pick(&[0, 1.0f32.to_bits(), 0.5f32.to_bits()]);
    // `e1b60` is called below `B - 8`, after two pushes.
    place_frame(&mut w, &mut rng, locals - 4 - 0x14);
    let [select, try_, apply] = place_stubs(&mut rng);
    let stubs = [Stub { xmm0: weight, ..Stub::new(a::RECORD_WEIGHT, 0, 0, rng.next()) }, select, try_, apply];
    let case = Case {
        point: points::BIPED_STATE1_PERIODIC.base,
        writes: &w,
        regs: regs(),
        stack: &[],
        stubs: &stubs,
        watch: &[(locals, 0x10), (BODY, 0x500), (row, 160)],
    };
    check_masked(&format!("e1a80 seed {seed}"), &case, &periodic_fn, 0)
}

#[test]
fn the_typed_state1_periodic_matches_the_lifted_one() {
    for seed in 1..=300 {
        if !periodic_case(seed) {
            return;
        }
    }
}

fn tick_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let locals = STACK - 0x14;
    let row = world(&mut w, &mut rng);
    fill(&mut w, locals, 0x14, &mut rng);
    put8(&mut w, BODY + 0x3dc, rng.pick(&[3, 3, 3, 1]) as u8);
    tick_words(&mut w, &mut rng, row);
    fade_words(&mut w, &mut rng);
    let stubs = tick_stubs(&mut rng);
    let case = Case {
        point: points::BIPED_STATE1_TICK.base,
        writes: &w,
        regs: Regs { eax: rng.pick(&[OBJECT, 0xe200_0002, 0xe200_0003, 0xe200_0004]), ..regs() },
        stack: &[],
        stubs: &stubs,
        watch: &[(locals, 0x14), (BODY, 0x500), (row, 160)],
    };
    check_masked(&format!("e0e00 seed {seed}"), &case, &tick_fn, 0)
}

#[test]
fn the_typed_state1_tick_matches_the_lifted_one() {
    for seed in 1..=300 {
        if !tick_case(seed) {
            return;
        }
    }
}

fn place_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::state1_place(cx))
}

fn place_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let row = world(&mut w, &mut rng);
    put(&mut w, row + 0x74, rng.pick(&[0, 1, 3, 3, 32, 33, NONE]));
    place_frame(&mut w, &mut rng, STACK);
    fill(&mut w, POINTS, 12, &mut rng);
    let [select, try_, apply] = place_stubs(&mut rng);
    let stubs = [select, try_, apply];
    let f = STACK - place::FRAME;
    let case = Case {
        point: points::BIPED_STATE1_PLACE.base,
        writes: &w,
        regs: Regs { edi: OBJECT, eax: 0x1357, ..regs() },
        stack: &[POINTS, rng.next()],
        stubs: &stubs,
        // The mask, the answer and the record, the body and the unit row.
        watch: &[(f + 4, 0x10), (BODY, 0x500), (row, 160)],
    };
    check_masked(&format!("e1b60 seed {seed}"), &case, &place_fn, u32::MAX)
}

#[test]
fn the_typed_state1_place_matches_the_lifted_one() {
    for seed in 1..=300 {
        if !place_case(seed) {
            return;
        }
    }
}
