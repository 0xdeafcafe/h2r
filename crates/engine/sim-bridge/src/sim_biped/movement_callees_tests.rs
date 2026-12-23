//! The movement entries of [`super::callees`] (`dfa60`, `e59e0`, `e0c70`,
//! `e2e90`) against the lifted bodies on one memory (`crate::lifted_diff`;
//! needs `H2_XBE`, else each test passes without running). Every guest
//! callee is a stub; what one would leave behind (the matrix, the walk's
//! byte) is the frame's seeded words or the stub's effect, on both sides.
//! The frames are compared where retail's locals lie, with the body and
//! the vectors and records the entries write; `dfa60`'s x87 stack is held
//! to where it started (`check_balanced`).

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, Regs};
use guest_layout::points;
use sim_objects::biped::movement_callees::{callee as a, global as ag};

use super::callees;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, check_masked, fill, put, putf};

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const CLOCK_AT: u32 = 0x0064_2c00;
const GLOBALS_AT: u32 = 0x0064_2d00;
const ELEMENT: u32 = 0x0064_2e00;
const TABLE_AT: u32 = 0x0064_2f00;
const ROWS: u32 = 0x0064_3000;
const CROUCH: u32 = 0x0064_3800;
const POS: u32 = 0x0064_4000;
const LOOK: u32 = 0x0064_4040;
const ZERO_AT: u32 = 0x0064_4080;
const RECORD: u32 = 0x0064_40c0;
const OUT: u32 = 0x0064_4100;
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

/// The objects array with the biped in slot 1 and its definition.
fn objects(w: &mut Writes, rng: &mut Rng) {
    fill(w, BODY, 0x500, rng);
    put(w, points::OBJECTS.base, ARRAY);
    put(w, ARRAY + DATA, DATA_PTR);
    put(w, DATA_PTR + 12 + 8, BODY);
    put(w, BODY, TAG);
    put(w, points::TAG_ENTRIES.base, TAGS);
    put(w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
}

fn regs() -> Regs {
    Regs { eax: OBJECT, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

fn gate_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::crouch_gate(cx))
}

fn vectors_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::movement_vectors(cx))
}

fn walk_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::crouch_walk(cx))
}

fn record_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::state_record(cx))
}

fn gate_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let locals = STACK - 0x10;
    objects(&mut w, &mut rng);
    fill(&mut w, locals, 0x10, &mut rng);
    fill(&mut w, CROUCH, 0x21c * 3, &mut rng);
    put(&mut w, BODY + 0x13c, rng.pick(&[NONE, 2, 2, 2, 0x0001_0002]));
    put(&mut w, ag::PLAYERS, TABLE_AT);
    put(&mut w, TABLE_AT + 0x44, CROUCH);
    let record = CROUCH + 2 * 0x21c;
    put16(&mut w, record + 0x17c, rng.pick(&[0, 5, 10, 20, 0xfff0]) as u16);
    put16(&mut w, record + 0x17e, rng.pick(&[0, 1, 2, 7]) as u16);
    put(&mut w, ag::GAME_GLOBALS, GLOBALS_AT);
    put(&mut w, GLOBALS_AT + 0xf4, ELEMENT);
    putf(&mut w, ELEMENT + 0x20, f32::from_bits(rng.pick(&[0.1f32.to_bits(), 0.05f32.to_bits(), 0])));
    putf(&mut w, ELEMENT + 0x24, f32::from_bits(rng.pick(&[0.2f32.to_bits(), (1.0f32 / 30.0).to_bits(), 0, 0.5f32.to_bits()])));
    putf(&mut w, ELEMENT + 0x28, f32::from_bits(rng.pick(&[1.0f32.to_bits(), 0.5f32.to_bits(), 3.0f32.to_bits()])));
    putf(&mut w, ELEMENT + 0x2c, rng.float());
    put(&mut w, ag::CLOCK, CLOCK_AT);
    put16(&mut w, CLOCK_AT + 2, rng.pick(&[30, 30, 60, 0xfff0]) as u16);
    putf(&mut w, ag::K_ONE, 1.0);
    putf(&mut w, ag::K_ZERO, 0.0);
    let curve = rng.pick(&[0, 1.0f32.to_bits(), 0.25f32.to_bits(), 0x8000_0000, 0x7fc0_0000]);
    let stubs = [Stub { xmm0: curve, ..Stub::new(a::CURVE, 0, 0, rng.next()) }];
    let case = Case {
        point: points::BIPED_CROUCH_GATE.base,
        writes: &w,
        regs: regs(),
        stack: &[],
        stubs: &stubs,
        watch: &[(locals, 0x10), (BODY, 0x500)],
    };
    check_balanced(&format!("dfa60 seed {seed}"), &case, &gate_fn, 0)
}

#[test]
fn the_typed_crouch_gate_matches_the_lifted_one() {
    for seed in 1..=400 {
        if !gate_case(seed) {
            return;
        }
    }
}

fn vectors_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    // The matrix `ba160` fills: the frame's seeded words.
    let matrix = STACK - 0x34;
    objects(&mut w, &mut rng);
    fill(&mut w, matrix, 0x34, &mut rng);
    if rng.next() % 3 == 0 {
        putf(&mut w, matrix, 1.0);
    }
    fill(&mut w, POS, 12, &mut rng);
    fill(&mut w, LOOK, 12, &mut rng);
    fill(&mut w, ZERO_AT, 12, &mut rng);
    put16(&mut w, BODY + 0x12a, rng.pick(&[0x200, 0xff00]) as u16);
    put(&mut w, ag::ZERO_VECTOR, ZERO_AT);
    putf(&mut w, ag::K_ONE, 1.0);
    let stubs = [Stub::new(a::WORLD_MATRIX, 1, 4, rng.next()), Stub::new(a::BLOCK_FRAME, 2, 8, rng.pick(&[0, 1, 1, 0x100, 0x101]))];
    let case = Case {
        point: points::BIPED_MOVEMENT_VECTORS.base,
        writes: &w,
        regs: Regs { ebx: LOOK, esi: POS, ..regs() },
        stack: &[],
        stubs: &stubs,
        watch: &[(matrix, 0x34), (POS, 12), (LOOK, 12), (BODY, 0x500)],
    };
    check_masked(&format!("e59e0 seed {seed}"), &case, &vectors_fn, 0)
}

#[test]
fn the_typed_movement_vectors_match_the_lifted_ones() {
    for seed in 1..=300 {
        if !vectors_case(seed) {
            return;
        }
    }
}

fn walk_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let slot = STACK - 4;
    objects(&mut w, &mut rng);
    fill(&mut w, DEF, 0x300, &mut rng);
    put8(&mut w, BODY + 0x3aa, rng.pick(&[0, 1, 1, 0xfe]) as u8);
    put(&mut w, BODY + 0xb4, rng.pick(&[UNIT, UNIT, UNIT, NONE]));
    put(&mut w, 0x0051_e9b8, TABLE_AT);
    put(&mut w, TABLE_AT + 0x44, ROWS);
    let row = ROWS + UNIT * 160;
    fill(&mut w, row, 160, &mut rng);
    put8(&mut w, row + 0x18, rng.pick(&[0, 1, 2, 0x80]) as u8);
    put(&mut w, row + 0x74, rng.pick(&[3, 3, 1, 0]));
    put(&mut w, ag::CLOCK, CLOCK_AT);
    putf(&mut w, CLOCK_AT + 4, rng.float());
    putf(&mut w, ag::K_WALK, rng.float());
    let stubs = [
        Stub { effect: Some((slot, rng.next())), ..Stub::new(a::WALK, 6, 0x18, rng.pick(&[0, 1, 1, 0x100])) },
        Stub::new(a::REQUEST, 2, 8, rng.next()),
    ];
    let case = Case {
        point: points::BIPED_CROUCH_WALK.base,
        writes: &w,
        regs: Regs { ecx: rng.next(), ebx: OBJECT, ..regs() },
        stack: &[],
        stubs: &stubs,
        watch: &[(slot, 4), (BODY, 0x500)],
    };
    check_masked(&format!("e0c70 seed {seed}"), &case, &walk_fn, 0)
}

#[test]
fn the_typed_crouch_walk_matches_the_lifted_one() {
    for seed in 1..=300 {
        if !walk_case(seed) {
            return;
        }
    }
}

fn record_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    objects(&mut w, &mut rng);
    fill(&mut w, RECORD, 12, &mut rng);
    fill(&mut w, OUT, 4, &mut rng);
    put16(&mut w, BODY + 0x34c, rng.pick(&[0, 0, 0, 1, 2]) as u16);
    put8(&mut w, BODY + 0x3dc, rng.pick(&[2, 2, 5, 1, 3]) as u8);
    put16(&mut w, BODY + 0x12a, rng.pick(&[0x200, 0xff00]) as u16);
    put(&mut w, RECORD + 4, rng.pick(&[0x0400_000c, 0x0400_000c, 0x0400_000c, 0]));
    let kind = rng.pick(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, NONE]);
    let byte = rng.next();
    let stubs = [Stub::new(a::BLOCK_HAS, 0, 0, rng.pick(&[0, 1, 0x100]))];
    let case = Case {
        point: points::BIPED_STATE_RECORD.base,
        writes: &w,
        regs: Regs { ebx: RECORD, edi: RECORD + 4, ..regs() },
        stack: &[kind, byte, OUT],
        stubs: &stubs,
        watch: &[(RECORD, 12), (OUT, 4), (BODY, 0x500)],
    };
    check_masked(&format!("e2e90 seed {seed}"), &case, &record_fn, 0)
}

#[test]
fn the_typed_state_record_matches_the_lifted_one() {
    for seed in 1..=300 {
        if !record_case(seed) {
            return;
        }
    }
}
