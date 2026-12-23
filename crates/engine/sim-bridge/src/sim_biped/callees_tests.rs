//! The five entries of [`super::callees`] (`e3380`, `e3700`, `e3910`,
//! `113e40`, `e1670`) against the lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running). Every guest callee is a stub; what a callee would leave in the
//! frame (the positions, the velocities, the ray's record) is written into
//! it first, on both sides, or by the stubs' effects. `ddf60` runs inline on
//! the typed side and in the lifted body on the other. The frames are
//! compared where retail's locals lie, with the bodies they write.
//!
//! Unreached: `113e40`'s block at address 0 (a body offset by a signed
//! half-word cannot reach it here), and the x87 refusals of the turn's
//! model (a velocity whose angle `fcos` cannot reduce).

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, Regs};
use guest_layout::points;
use sim_objects::biped::{queries::{callee as q, global as qg}, seat::{callee as s, global as sg}, turn::{callee as tc, global as t}};
use sim_objects::x80::f80_from_f64;

use super::callees;
use crate::lifted_diff::{Answer, Case, Rng, STACK, Stub, Writes, check_masked, fill, put, putf};

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const PBODY: u32 = 0x0064_1800;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const DEF2: u32 = 0x0064_2800;
const MATG: u32 = 0x0064_2c00;
const ELEMENT: u32 = 0x0064_2d00;
const MODE_AT: u32 = 0x0064_2e00;
const CLOCK_AT: u32 = 0x0064_2e40;
const VEC_A: u32 = 0x0064_2e80;
const VEC_B: u32 = 0x0064_2ec0;
const GRAVITY_AT: u32 = 0x0064_2f00;
const STRUCT_AT: u32 = 0x0064_2f40;
const SURFACES: u32 = 0x0064_3000;
const OBJECT: u32 = 0xe200_0001;
const PARENT: u32 = 0xe200_0002;
const TAG: u32 = 0xe3e3_0009;
const TAG2: u32 = 0xe3e3_000a;
const NONE: u32 = u32::MAX;

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

/// The objects array with the biped in slot 1 and its parent in slot 2,
/// and the tag table with their definitions.
fn objects(w: &mut Writes) {
    put(w, points::OBJECTS.base, ARRAY);
    put(w, ARRAY + DATA, DATA_PTR);
    put(w, DATA_PTR + 12 + 8, BODY);
    put(w, DATA_PTR + 24 + 8, PBODY);
    put(w, BODY, TAG);
    put(w, PBODY, TAG2);
    put(w, points::TAG_ENTRIES.base, TAGS);
    put(w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    put(w, TAGS + ((TAG2 & 0xffff) << 4) + 8, DEF2);
}

fn seat_update_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::seat_update(cx))
}

fn seat_exit_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::seat_exit(cx))
}

fn turn_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::state3_turn(cx))
}

fn post_state_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::post_state(cx))
}

fn root_scale_fn(cx: Cx) -> EntryFuture {
    Box::pin(callees::root_scale(cx))
}

const RAYS: [&[Answer]; 4] = [
    &[Answer { eax: 1, effect: None }],
    &[Answer { eax: 0, effect: None }, Answer { eax: 1, effect: None }],
    &[Answer { eax: 0, effect: None }, Answer { eax: 0, effect: None }],
    &[Answer { eax: 0x100, effect: None }, Answer { eax: 0x101, effect: None }],
];

fn seat_update_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let locals = STACK - 0x84;
    fill(&mut w, BODY, 0x400, &mut rng);
    fill(&mut w, PBODY, 0x400, &mut rng);
    fill(&mut w, DEF2, 0x100, &mut rng);
    fill(&mut w, locals, 0x84, &mut rng);
    objects(&mut w);
    put(&mut w, BODY + 0x14, PARENT);
    put(&mut w, DEF2 + 0xbc, rng.pick(&[0x40, 0x40, 0x40, 0, 0xffff_ffbf]));
    put(&mut w, BODY + 0x12c, rng.pick(&[7, 7, 7, NONE]));
    let block = rng.pick(&[0x200, 0x200, 0xff00]) as u16;
    put16(&mut w, BODY + 0x12a, block);
    let block_at = BODY.wrapping_add(block as i16 as u32);
    put(&mut w, block_at + 0x7c, rng.pick(&[0x0e00_00c3, 1, 1, 1, 1]));
    // The clock: 30 ticks a second.
    put(&mut w, sg::TIME, CLOCK_AT);
    put16(&mut w, CLOCK_AT + 2, rng.pick(&[30, 30, 30, 0xfff0]) as u16);
    let tick = 10_000 + rng.next() % 64;
    put(&mut w, CLOCK_AT + 8, tick);
    put(&mut w, BODY + 0x244, tick.wrapping_sub(rng.pick(&[200, 200, 121, 120, 50])));
    put8(&mut w, PBODY + 0x34c, rng.pick(&[200, 200, 31, 30]) as u8);
    put(&mut w, BODY + 0x38c, rng.pick(&[NONE, NONE, tick - 20, tick - 15, tick - 14, tick.wrapping_sub(0x8000_0000)]));
    // The surface test's words.
    put(&mut w, BODY + 0x35c, rng.pick(&[NONE, NONE, 3]));
    put(&mut w, BODY + 0x354, rng.pick(&[0, 1, 2, NONE]));
    put(&mut w, BODY + 0x360, rng.pick(&[NONE, NONE, 4]));
    put(&mut w, sg::STRUCTURE, STRUCT_AT);
    put(&mut w, STRUCT_AT + 0x2c, SURFACES);
    for i in 0..3 {
        put8(&mut w, SURFACES + 8 * i + 4, rng.pick(&[0, 1, 3, 2]) as u8);
    }
    // The vectors and constants.
    put(&mut w, sg::DOWN_VECTOR, VEC_A);
    put(&mut w, sg::GRAVITY, GRAVITY_AT);
    for i in 0..3 {
        putf(&mut w, VEC_A + 4 * i, rng.float());
    }
    putf(&mut w, GRAVITY_AT, 4.171_259_4);
    for (at, v) in [
        (sg::K_HALF, 0.5f32),
        (sg::K_LIFT, 0.25),
        (sg::K_REACH, 1.5),
        (sg::K_SCALE, 0.1),
        (sg::K_ZERO, 0.0),
        (sg::K_CLEAR, rng.float()),
        (sg::K_SPEED, rng.float()),
        (sg::K_LENGTH, 1.0),
    ] {
        putf(&mut w, at, v);
    }
    let length = f80_from_f64(f64::from(rng.pick(&[0, 1, 2, 3]) as f32 * 0.75));
    let normal = rng.pick(&[0, 1.0f32.to_bits(), 0.5f32.to_bits(), 0x8000_0000]);
    let stubs = [
        Stub::new(s::WORLD_POSITION, 0, 0, 0),
        Stub { script: RAYS[rng.next() as usize % 4], ..Stub::new(s::SWEEP, 6, 0x18, 0) },
        Stub { xmm0: normal, ..Stub::new(s::NORMALIZE, 0, 0, 0) },
        Stub { st0: Some(length), ..Stub::new(s::LENGTH, 0, 0, 0) },
        Stub::new(s::SEAT_EVENT, 2, 8, 0),
    ];
    let case = Case {
        point: points::BIPED_SEAT_UPDATE.base,
        writes: &w,
        regs: Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &[(locals, 0x84), (BODY, 0x400), (PBODY, 0x400)],
    };
    check_masked(&format!("e3380 seed {seed}"), &case, &seat_update_fn, 0)
}

#[test]
fn the_typed_seat_update_matches_the_lifted_one() {
    for seed in 1..=600 {
        if !seat_update_case(seed) {
            return;
        }
    }
}

fn seat_exit_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let a = STACK - 0xac;
    let l = |o: u32| a + o;
    fill(&mut w, BODY, 0x400, &mut rng);
    fill(&mut w, PBODY, 0x400, &mut rng);
    fill(&mut w, DEF, 0x200, &mut rng);
    fill(&mut w, DEF2, 0x200, &mut rng);
    fill(&mut w, l(0x10), 0x9c, &mut rng);
    objects(&mut w);
    put(&mut w, sg::GLOBALS, MATG);
    put(&mut w, MATG + 0x144, ELEMENT);
    putf(&mut w, ELEMENT + 0x5c, f32::from_bits(rng.pick(&[5.0f32.to_bits(), 1.0f32.to_bits(), 30.0f32.to_bits()])));
    put(&mut w, ELEMENT + 0x28, 0xeeee_0005);
    put(&mut w, BODY + 0x134, rng.pick(&[0, 0, 0, 0x200, 0xffff_fdff]));
    put(&mut w, DEF + 0x1f0, rng.pick(&[0, 0, 0, 4]));
    put8(&mut w, BODY + 0x10a, rng.pick(&[0, 0, 0, 0x80, 4, 0x7b]) as u8);
    put(&mut w, sg::MODE_RECORD, MODE_AT);
    put(&mut w, MODE_AT + 8, rng.pick(&[0, 1, 1, 2]));
    put16(&mut w, BODY + 0x348, rng.pick(&[0, 0x800, 0x800, 0xf7ff]) as u16);
    put(&mut w, BODY + 0x14, rng.pick(&[NONE, PARENT, PARENT]));
    put8(&mut w, PBODY + 0xaa, rng.pick(&[1, 1, 0, 33, 2]) as u8);
    put(&mut w, DEF2 + 0x1ec, rng.pick(&[0x40, 0x40, 0]));
    put8(&mut w, BODY + 0x3dc, rng.pick(&[1, 1, 1, 0]) as u8);
    put(&mut w, BODY + 0x13c, rng.pick(&[NONE, NONE, 3]));
    put(&mut w, BODY + 4, rng.pick(&[0x4_0000, 0x4_0000, 0, 0xfffb_ffff]));
    let speed = |rng: &mut Rng| f32::from_bits(rng.pick(&[(-20.0f32).to_bits(), (-10.0f32).to_bits(), (-3.0f32).to_bits(), 0, 2.0f32.to_bits()]));
    let (v1, v2, crouch) = (speed(&mut rng), speed(&mut rng), rng.float());
    let stubs = [
        Stub { effect: Some((l(0x1c), v1.to_bits())), ..Stub::new(s::ROOT_VELOCITY, 1, 4, 0) },
        Stub { effect: Some((l(0x20), crouch.to_bits())), ..Stub::new(s::CROUCH_HEIGHT, 1, 4, rng.pick(&[0, 1, 0x100])) },
        Stub { effect: Some((l(0x1c), v2.to_bits())), ..Stub::new(s::SUPPORT_VELOCITY, 3, 0xc, rng.pick(&[0, 0, 1])) },
        Stub::new(s::PLAYER_DROP, 0, 0, 0),
        Stub::new(s::DAMAGE_INIT, 1, 4, 0),
        Stub::new(s::DAMAGE_OWNER, 2, 8, rng.next()),
        Stub::new(s::DAMAGE_SEND, 6, 0x18, 0),
        Stub::new(s::KEEP, 0, 0, rng.pick(&[0, 0, 1])),
        Stub::new(s::DELETE, 1, 4, 0),
    ];
    let case = Case {
        point: points::BIPED_SEAT_EXIT.base,
        writes: &w,
        regs: Regs { eax: OBJECT, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[],
        stubs: &stubs,
        watch: &[(l(0x10), 0x9c), (BODY, 0x400)],
    };
    check_masked(&format!("e3700 seed {seed}"), &case, &seat_exit_fn, 0)
}

#[test]
fn the_typed_seat_exit_matches_the_lifted_one() {
    for seed in 1..=600 {
        if !seat_exit_case(seed) {
            return;
        }
    }
}

fn turn_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let locals = STACK - 0x24;
    fill(&mut w, BODY, 0x100, &mut rng);
    fill(&mut w, locals, 0x24, &mut rng);
    objects(&mut w);
    // A still velocity now and then: all three zero, or below the bound.
    match rng.next() % 4 {
        0 => (0..3).for_each(|i| putf(&mut w, BODY + 0x94 + 4 * i, 0.0)),
        1 => (0..3).for_each(|i| putf(&mut w, BODY + 0x94 + 4 * i, 1.0e-5)),
        _ => {}
    }
    put(&mut w, t::TICK, CLOCK_AT);
    putf(&mut w, CLOCK_AT + 4, f32::from_bits(rng.pick(&[(1.0f32 / 30.0).to_bits(), 0.5f32.to_bits(), 0])));
    put(&mut w, t::RESET_FORWARD, VEC_A);
    put(&mut w, t::RESET_UP, VEC_B);
    for i in 0..3 {
        putf(&mut w, VEC_A + 4 * i, rng.float());
        putf(&mut w, VEC_B + 4 * i, rng.float());
    }
    for (at, v) in [(t::K_ONE, 1.0f32), (t::K_SMALL, 1.0e-4), (t::K_ZERO, 0.0)] {
        putf(&mut w, at, v);
    }
    let normal = rng.pick(&[0, 1.0f32.to_bits(), 1.0f32.to_bits(), 0.5f32.to_bits(), 0x8000_0000, 0x7fc0_0000]);
    let stubs = [Stub { xmm0: normal, ..Stub::new(tc::NORMALIZE, 0, 0, 0) }];
    let case = Case {
        point: points::BIPED_STATE3_TURN.base,
        writes: &w,
        regs: Regs { eax: OBJECT, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[],
        stubs: &stubs,
        watch: &[(locals, 0x24), (BODY, 0x100)],
    };
    check_masked(&format!("e3910 seed {seed}"), &case, &turn_fn, 0)
}

#[test]
fn the_typed_state3_turn_matches_the_lifted_one() {
    for seed in 1..=600 {
        if !turn_case(seed) {
            return;
        }
    }
}

fn post_state_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    // From below the body: a block at `-100` lies there.
    fill(&mut w, BODY - 0x100, 0x500, &mut rng);
    objects(&mut w);
    let block = rng.pick(&[0x200, 0x200, 0xff00]) as u16;
    put16(&mut w, BODY + 0x12a, block);
    let at = BODY.wrapping_add(block as i16 as u32);
    put(&mut w, at + 0x68, rng.pick(&[5, 5, 5, NONE]));
    put(&mut w, at, rng.pick(&[1, 1, 1, NONE]));
    put16(&mut w, at + 6, rng.pick(&[1, 1, 1, 0xffff]) as u16);
    put8(&mut w, at + 0x6c, rng.pick(&[0, 0, 2, 1, 0xff]) as u8);
    // The block's two channels, which `10ee20` reads (in Rust on the typed
    // side, its lifted body on the other).
    for ch in [at, at + 0x40] {
        if ch != at {
            put(&mut w, ch, rng.pick(&[NONE, 0, 5]));
            put16(&mut w, ch + 6, rng.pick(&[0xffff, 0, 3]) as u16);
        }
        put8(&mut w, ch + 0x11, rng.pick(&[0, 1, 8, 9, 2]) as u8);
        put8(&mut w, ch + 0x12, rng.pick(&[0, 1, 3]) as u8);
    }
    let stubs: [Stub; 0] = [];
    let case = Case {
        point: points::BIPED_POST_STATE.base,
        writes: &w,
        regs: Regs { eax: OBJECT, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[],
        stubs: &stubs,
        watch: &[(BODY, 0x400)],
    };
    check_masked(&format!("113e40 seed {seed}"), &case, &post_state_fn, u32::MAX)
}

#[test]
fn the_typed_post_state_matches_the_lifted_one() {
    for seed in 1..=300 {
        if !post_state_case(seed) {
            return;
        }
    }
}

fn root_scale_case(seed: u32) -> bool {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    fill(&mut w, BODY, 0x400, &mut rng);
    objects(&mut w);
    put8(&mut w, BODY + 0x34b, rng.pick(&[1, 1, 0, 2]) as u8);
    put8(&mut w, BODY + 0x3dc, rng.pick(&[3, 3, 1, 0]) as u8);
    putf(&mut w, qg::K_SCALE, rng.float());
    let fade = rng.pick(&[0, 1.0f32.to_bits(), 0.25f32.to_bits(), 0x7fc0_0000]);
    let stubs = [Stub { xmm0: fade, ..Stub::new(q::FADE, 0, 0, rng.next()) }];
    let case = Case {
        point: points::BIPED_ROOT_SCALE.base,
        writes: &w,
        regs: Regs { eax: OBJECT, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[],
        stubs: &stubs,
        watch: &[(BODY, 0x400)],
    };
    check_masked(&format!("e1670 seed {seed}"), &case, &root_scale_fn, 0)
}

#[test]
fn the_typed_root_scale_matches_the_lifted_one() {
    for seed in 1..=200 {
        if !root_scale_case(seed) {
            return;
        }
    }
}
