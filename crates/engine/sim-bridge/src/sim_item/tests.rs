//! The follow and the spin against their lifted bodies over seeded worlds
//! (`crate::lifted_diff`, which needs the base XBE). The follow's callees
//! are stubs; the spin it calls runs as itself on both sides (the lifted
//! `10d5f0` and the Rust kernel), so the cases check the follow's call of
//! it too.

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, fill, put, putf};

/// The frame `0x10b850` keeps below its entry `ESP`.
const F: u32 = STACK - follow::FRAME;

const OBJS: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const OTHER_BODY: u32 = 0x0060_1400;
const TAGS: u32 = 0x0060_2400;
const DEFINITION: u32 = 0x0060_2500;
const OTHER_DEFINITION: u32 = 0x0060_2600;
const TIME: u32 = 0x0060_2700;
const GRAVITY: u32 = 0x0060_2780;
const ZERO: u32 = 0x0060_27c0;
const BSP: u32 = 0x0060_2800;
const SURFACES: u32 = 0x0060_2900;
const MATRICES: u32 = 0x0060_3000;

/// Slot 3, salt `0xe203`; the object the hit names is slot 5.
const OBJECT: u32 = 0xe203_0003;
const OTHER: u32 = 0x1111_0005;
/// The definitions' tags: slots 2 and 6.
const TAG: u32 = 0x0005_0002;
const OTHER_TAG: u32 = 0x0007_0006;
/// The body's bytes the cases fill.
const BODY_BYTES: u32 = 0x170;

fn follow_fn(cx: Cx) -> EntryFuture {
    Box::pin(follow_entry(cx))
}

fn spin_fn(cx: Cx) -> EntryFuture {
    Box::pin(spin_entry(cx))
}

fn half(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn byte(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

/// A vector that reaches the branches: random, tiny, or zero.
fn vector(w: &mut Writes, at: u32, rng: &mut Rng) {
    let mode = rng.next() % 4;
    for k in 0..3 {
        let x = match mode {
            0 | 1 => rng.float(),
            2 => rng.float() * 0.0004,
            _ => 0.0,
        };
        putf(w, at + 4 * k, x);
    }
}

/// The object table, the tags and the game time both bodies read.
fn world(w: &mut Writes, rng: &mut Rng) {
    put(w, 0x004e_0300, OBJS);
    put(w, OBJS + 0x44, HEADERS);
    byte(w, HEADERS + 3 * 12 + 3, rng.pick(&[0, 1, 3, 6]) as u8);
    put(w, HEADERS + 3 * 12 + 8, BODY);
    byte(w, HEADERS + 5 * 12 + 3, rng.pick(&[0, 1, 3, 6, 7, 9]) as u8);
    put(w, HEADERS + 5 * 12 + 8, OTHER_BODY);
    put(w, OTHER_BODY, OTHER_TAG);
    put(w, 0x004e_3b44, TAGS);
    put(w, TAGS + 2 * 16 + 8, DEFINITION);
    put(w, TAGS + 6 * 16 + 8, OTHER_DEFINITION);
    put(w, DEFINITION + 0xbc, rng.pick(&[0, 4, 1, 5]));
    byte(w, DEFINITION + 2, rng.pick(&[0, 0x40]) as u8);
    byte(w, OTHER_DEFINITION + 2, rng.pick(&[0, 0x40]) as u8);
    put(w, 0x0051_0c54, TIME);
    half(w, TIME + 2, (rng.next() % 300) as u16);
    put(w, TIME + 4, rng.pick(&[1.0f32 / 30.0, 1.0 / 60.0, 0.5].map(f32::to_bits)));
}

/// The body both kernels start from.
fn body(w: &mut Writes, rng: &mut Rng) {
    fill(w, BODY, BODY_BYTES, rng);
    put(w, BODY, TAG);
    put(w, BODY + 4, rng.pick(&[0x100, 0x100, 0x2000_0100, 0x4100, 0, 0x2000_4100]));
    half(w, BODY + 0x112, rng.pick(&[0xffff, 1]) as u16);
    byte(w, BODY + 0xc1, rng.pick(&[0, 0, 1]) as u8);
    byte(w, BODY + 0x12c, rng.pick(&[0, 0x10, 0x20, 0x40, 0x30, 0x50]) as u8);
    byte(w, BODY + 0x13a, rng.pick(&[0, 3, 4, 0xfe, 0xff]) as u8);
    put(w, BODY + 0x14c, rng.pick(&[NONE, 7]));
    vector(w, BODY + 0x94, rng);
    // A unit axis and an angle's sine and cosine, or what the body holds.
    if rng.next() % 2 == 0 {
        putf(w, BODY + 0x158, 0.0);
        putf(w, BODY + 0x15c, 0.6);
        putf(w, BODY + 0x160, 0.8);
        putf(w, BODY + 0x164, 0.25);
        putf(w, BODY + 0x168, 0.968_245_8);
    }
}

/// One input to `0x10b850`: the world, the body, J's record and the
/// marker block in the frame as the callees leave them; and its stubs.
fn follow_case(rng: &mut Rng) -> (Writes, Vec<Stub>) {
    let mut w = Writes::new();
    world(&mut w, rng);
    body(&mut w, rng);
    put(&mut w, 0x0051_e9c4, GRAVITY);
    put(&mut w, GRAVITY, rng.pick(&[0, 4.17f32.to_bits()]));
    put(&mut w, 0x0046_87a4, ZERO);
    fill(&mut w, ZERO, 12, rng);
    half(&mut w, 0x0046_86c4, rng.next() as u16);
    put(&mut w, 0x004e_0340, BSP);
    put(&mut w, BSP + 0x2c, SURFACES);
    for s in 0..4 {
        half(&mut w, SURFACES + 8 * s + 6, rng.pick(&[0, 1, 0xffff]) as u16);
    }

    // The frame (the four saved registers below it are not compared).
    w.push((F - 0x20, vec![0; 0x30]));
    fill(&mut w, F + 0x10, follow::FRAME - 0x10, rng);
    let record = F + follow::slot::RECORD;
    put(&mut w, record, rng.pick(&[0, 1, 1, 2, 3, 3, 4, 4]));
    match rng.next() % 3 {
        0 => {
            putf(&mut w, F + follow::slot::NORMAL, 0.0);
            putf(&mut w, F + follow::slot::NORMAL + 4, 0.0);
            putf(&mut w, F + follow::slot::NORMAL + 8, 1.0);
        }
        1 => {
            putf(&mut w, F + follow::slot::NORMAL, 0.6);
            putf(&mut w, F + follow::slot::NORMAL + 4, 0.0);
            putf(&mut w, F + follow::slot::NORMAL + 8, 0.8);
        }
        _ => {}
    }
    put(&mut w, F + follow::slot::OBJECT, rng.pick(&[OTHER, OBJECT]));
    put(&mut w, F + follow::slot::SURFACE, rng.next() % 4);
    byte(&mut w, F + follow::slot::HIT_FLAGS, rng.pick(&[0, 0x20, 0x21]) as u8);
    if rng.next() % 2 == 0 {
        // A slow approach, so the hit slides or rests.
        fill(&mut w, F + follow::slot::OLD_VELOCITY, 12, rng);
        putf(&mut w, F + follow::slot::OLD_VELOCITY + 8, -0.25);
    }

    let marker = Stub { ecx_low: true, ..Stub::new(follow::addr::MARKER, 3, 12, rng.pick(&[0, 1, 0x1_0000])) };
    let length = rng.pick(&[0, 1.0f32.to_bits(), 0.5f32.to_bits()]);
    let stubs = vec![
        Stub::new(follow::addr::SETTLE, 1, 4, rng.next()),
        Stub::new(follow::addr::MOVE, 3, 12, rng.pick(&[0, 1, 0x100])),
        Stub::new(follow::addr::QUERY, 6, 0x18, rng.pick(&[0, 1, 1, 1, 0x100])),
        Stub::new(follow::addr::CONTACT, 2, 8, 0),
        Stub::new(follow::addr::ATTACHED_MOVE, 2, 8, 0),
        Stub::new(follow::addr::SET_ANGULAR, 1, 4, 0),
        Stub::new(follow::addr::NODE_MATRICES, 1, 4, MATRICES),
        Stub::new(follow::addr::TO_LOCAL, 0, 0, 0),
        Stub::new(follow::addr::SURFACE_DIRECTION, 0, 0, rng.pick(&[0, 1, 0x100])),
        Stub { xmm0: length, ..Stub::new(follow::addr::NORMALIZE, 0, 0, rng.next()) },
        Stub::new(follow::addr::POINT_CLEAR, 4, 16, rng.pick(&[0, 1])),
        Stub::new(follow::addr::PLACE, 3, 12, 0),
        Stub::new(follow::addr::SET_VELOCITY, 1, 4, 0),
        Stub::new(follow::addr::PHYSICS, 2, 8, 0),
        Stub::new(follow::addr::WAKE, 2, 8, rng.next()),
        marker,
        Stub::new(follow::addr::MARKER_PLACE, 2, 8, 0),
    ];
    (w, stubs)
}

#[test]
fn the_follow_matches_the_lifted_body() {
    for seed in 0..600 {
        let mut rng = Rng::new(seed);
        let (writes, stubs) = follow_case(&mut rng);
        let case = Case {
            point: points::ITEM_FOLLOW.base,
            writes: &writes,
            regs: Regs { eax: 0x1357_9bdf, ecx: 0x1234_5678, edx: 0x9abc_def0, ebx: 0x0bad_f00d, ..Regs::default() },
            stack: &[OBJECT],
            stubs: &stubs,
            // The frame above the saved registers, and the body.
            watch: &[(F + 0x10, follow::FRAME - 0x10), (BODY, BODY_BYTES)],
        };
        // The update keeps the whole `eax` under its own byte.
        if !check_balanced(&format!("item follow, seed {seed}"), &case, &follow_fn, u32::MAX) {
            return;
        }
    }
}

#[test]
fn the_spin_matches_the_lifted_body() {
    for seed in 0..400 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        world(&mut w, &mut rng);
        body(&mut w, &mut rng);
        w.push((STACK - spin::FRAME, vec![0; spin::FRAME as usize]));
        let case = Case {
            point: points::ITEM_SPIN.base,
            writes: &w,
            regs: Regs { eax: OBJECT, ecx: 0x1234_5678, edx: 0x9abc_def0, ..Regs::default() },
            stack: &[],
            stubs: &[],
            // The frame and the turn the body keeps.
            watch: &[(STACK - spin::FRAME, spin::FRAME), (BODY + 0x12c, 1), (BODY + 0x158, 0x14)],
        };
        // No caller reads its `eax`.
        if !check_balanced(&format!("item spin, seed {seed}"), &case, &spin_fn, 0) {
            return;
        }
    }
}
