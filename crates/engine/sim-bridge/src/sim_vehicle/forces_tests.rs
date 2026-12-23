//! The contact forces `206090` ([`sim_objects::vehicle_physics::forces`],
//! through `crate::sim_vehicle_forces::forces_entry`) against the lifted
//! body on one memory (`crate::lifted_diff::check_balanced`; needs
//! `H2_XBE`, else the test passes without running). Every guest callee is
//! a stub; the contact setup `207ab0` is Rust on the typed side and the
//! lifted original on the other. Compared: the callout log (registers and
//! stack arguments), `eax` and the bytes popped, the lifted x87 stack back
//! where it started, and every byte the function writes: its frame's
//! locals (the contact records, the hold record, the fed handles), the
//! argument words, the buffer (its anti-gravity points, its `+70`, its
//! contacts), both vectors and the holds.
//!
//! The world here is also the solver's (`solve_tests::solve_world` calls
//! [`forces_fill`] and [`forces_world`]), so every test that runs the
//! lifted solver against the kernel runs the forces too, the kernel on the
//! typed side and the lifted `206090` on the other; [`forces_frame`] fills
//! the forces' frame below the solver's.
//!
//! The rows, the vectors, the holds and the frame are pseudo-random floats;
//! the words the function branches or indexes on are set by the case: the
//! anti-gravity count and probe bytes, the component's probe flag, shape
//! and hold list, the contacts' release, rolling and ground bytes, the
//! records' active byte and other body, the other body's fixed byte, motion
//! type and mass, the holds' counts, flags and words, and the handles the
//! hold feed answers.
//!
//! Branches no seed reaches: the fed-handle list full at 32 (a buffer holds
//! at most four contacts here, two handles each), and the divide by a zero
//! anti-gravity count (the loop runs only while the count is positive).

use super::physics_tests::{CLOCK_AT, Rng, fill, put, putf, regs, world};
use super::solve_tests::{
    BLOCKS, BLOCKS_LEN, BUF, COMPONENT_DATA, FORCE, FRICTION_ROWS, MOTION, OBJECT, RIGID, SET, VTABLE, fill_stack,
    solve_world,
};
use super::*;
use crate::lifted_diff::{Answer, Case, STACK, Stub, check_balanced};
use guest_layout::entry::EntryFuture;
use sim_objects::vehicle_physics::forces::{FRAME_BYTES, callee, global};

type Writes = Vec<(u32, Vec<u8>)>;

/// The anti-gravity rows, the vectors the globals point at, and the hold
/// lists' and holds' arrays and data.
const AG_ROWS: u32 = 0x0064_c000;
const VECTORS: u32 = 0x0064_c200;
const LISTS: u32 = 0x0064_c400;
const LIST_DATA: u32 = 0x0064_c500;
const HOLDS: u32 = 0x0064_c600;
const HOLD_DATA: u32 = 0x0064_c700;
const HOLD_LEN: u32 = 0xa0 * 3;
/// The other rigid body's motion type virtual: any address, a stub on
/// both sides.
const MOTION_TYPE: u32 = 0x00ee_0100;
/// The component's hold list (slot 1), the first of three holds (slots 0
/// to 2), and the physics component `solve_tests` places in slot 1.
const LIST: u32 = 0xd1d1_0001;
const HOLD: u32 = 0xc0c0_0000;
const COMPONENT: u32 = 0xe5e5_0001;

/// The random floats the forces read beyond the solver's world: the set's
/// first words (when the case owns it), the friction and anti-gravity rows,
/// the vectors, the holds, the component's record and the rigid body.
/// Before the solver's words, which set some of them.
pub(super) fn forces_fill(w: &mut Writes, rng: &mut Rng, set: u32, own_set: bool) {
    if own_set {
        fill(w, set, 0x40, rng);
    }
    fill(w, FRICTION_ROWS, 0x4c * 4, rng);
    fill(w, AG_ROWS, 0x4c * 4, rng);
    fill(w, VECTORS, 0x40, rng);
    fill(w, HOLD_DATA, HOLD_LEN, rng);
    fill(w, COMPONENT_DATA + 0xa0, 0xa0, rng);
    fill(w, RIGID + 4, 0x3c, rng);
}

/// The words the forces branch or index on, and the constants and globals
/// they read. After the solver's words: these win.
pub(super) fn forces_world(w: &mut Writes, rng: &mut Rng, set: u32, own_set: bool) {
    const PICK: [f32; 8] = [1.0, 0.5, 0.01, 2.0, 3.0, 0.3, 10.0, 0.0];
    for at in [
        global::TILT,
        global::RIPPLE_SPREAD,
        global::TWO,
        global::RIPPLE_RATE,
        global::RIPPLE_STEP,
        global::RIPPLE_SCALE,
        global::RIPPLE_BIAS,
        global::PUSH_HIGH,
        global::PUSH_LOW,
        global::HALF,
        global::PUSH_FLOOR,
        global::HOLD_SECONDS,
        global::HOLD_GROWTH,
    ] {
        putf(w, at, PICK[(rng.next() >> 5) as usize % PICK.len()]);
    }
    // Retail's `K_ZERO` is a threshold the solver's damping also reads:
    // zero on most cases, so the exact-zero tests are reached.
    putf(w, global::ZERO_SCALAR, [0.0f32, 0.0, 0.01, 1.0][(rng.next() >> 5) as usize % 4]);

    // The globals: the vectors, the gravity, the no-material word, the
    // hold arrays, the clock's tick.
    put(w, global::ZERO, VECTORS);
    put(w, global::UP, VECTORS + 0x10);
    put(w, global::NORMAL, VECTORS + 0x20);
    put(w, global::GRAVITY, VECTORS + 0x30);
    w.push((global::NO_MATERIAL, (rng.next() as u16).to_le_bytes().to_vec()));
    put(w, global::HOLD_LISTS, LISTS);
    put(w, LISTS + 0x44, LIST_DATA);
    put(w, global::HOLDS, HOLDS);
    put(w, HOLDS + 0x44, HOLD_DATA);
    put(w, CLOCK_AT + 8, rng.next() % 5000);

    // The buffer's object and set; the anti-gravity points' probe bytes;
    // the contacts' rolling and release bytes.
    put(w, BUF, OBJECT);
    if own_set {
        put(w, set + 0x3c, (rng.next() >> 3) % 5);
    }
    put(w, set + 0x40, AG_ROWS);
    for i in 0..4 {
        let r = rng.next();
        w.push((BUF + 0xe0 + 0xa8 * i + 0x31, vec![(r & 1) as u8]));
        let c = BUF + 0xb10 + 0xd8 * i;
        w.push((c + 0x82, vec![((r >> 1) & 1) as u8]));
        w.push((c + 0x83, vec![u8::from((r >> 2) & 3 == 0)]));
        w.push((c + 0xb3, vec![u8::from((r >> 4) & 7 == 0)]));
    }

    // The component (slot 1): its probe flag (`+4` bit 5), shape (`+9c`)
    // and hold list (`+20`). The other body: fixed (`+40`), its motion
    // type, its mass.
    let r = rng.next();
    let component = COMPONENT_DATA + 0xa0;
    put(w, component + 4, if r & 1 != 0 { 0x20 } else { 0x1f });
    put(w, component + 0x9c, if r & 2 != 0 { 0x0bad_0001 } else { 0 });
    put(w, component + 0x20, if r & 0xc != 0 { LIST } else { u32::MAX });
    w.push((MOTION + 0x40, vec![u8::from(r & 0x30 == 0)]));
    put(w, VTABLE + 0x18, MOTION_TYPE);
    putf(w, RIGID + 0x2c, [0.0f32, 0.5, 2.0, 1.0e-3, -1.0][(r >> 6) as usize % 5]);

    // The hold list: up to three holds, each with its count, flags and
    // words (equal words on some, so a continued hold is found).
    let n = (r >> 9) % 4;
    w.push((LIST_DATA + 0x40 + 2, (n as u16).to_le_bytes().to_vec()));
    for k in 0..3 {
        put(w, LIST_DATA + 0x40 + 4 + 4 * k, HOLD + k);
    }
    for k in 0..3 {
        let hold = HOLD_DATA + 0xa0 * k;
        let r = rng.next();
        w.push((hold + 8, ((r % 3) as u16).to_le_bytes().to_vec()));
        w.push((hold + 0xd, vec![if r & 0x10 != 0 { 0xff } else { 0 }]));
        w.push((hold + 0xe, vec![u8::from(r & 0x60 != 0)]));
        w.push((hold + 0x10, vec![if r & 0x80 != 0 { 1 } else { 2 }]));
        w.push((hold + 0x11, vec![((r >> 8) & 1) as u8]));
        w.push((hold + 0x2c, ((r >> 9) as u16 & 1).to_le_bytes().to_vec()));
        w.push((hold + 0x2e, 0u16.to_le_bytes().to_vec()));
        put(w, hold + 0x94, if r & 0x400 != 0 { u32::MAX } else { (r >> 12) % 4000 });
    }
}

/// The forces' frame below `entry` as random floats, then the sixteen
/// contact records `1821d0` would fill: active or not, the other body
/// (the component in slot 1, its first rigid body) or none, ground or not.
pub(super) fn forces_frame(w: &mut Writes, rng: &mut Rng, entry: u32) {
    let a = entry - FRAME_BYTES;
    fill(w, a, FRAME_BYTES, rng);
    for k in 0..16 {
        let record = a + 0x1dc + 0x3c * k;
        let r = rng.next();
        w.push((record, vec![u8::from(r & 3 != 0)]));
        put(w, record + 0x24, if r & 4 != 0 { COMPONENT } else { u32::MAX });
        put(w, record + 0x28, 0);
        w.push((record + 0x2c, vec![((r >> 3) & 1) as u8]));
    }
}

/// The forces' entry `ESP` when the solver enters at `solve_entry`.
pub(super) fn below_solve(solve_entry: u32) -> u32 {
    ((solve_entry - 4) & !0xf) - 0xd0 - 0x10
}

const fn answer(eax: u32) -> Answer {
    Answer { eax, effect: None }
}

/// What the hold feed answers, call by call: the first of each pair's
/// upper bits reach the second's flag; the second's is the handle kept.
static FEED_REPEATS: [Answer; 8] = [
    answer(0xabcd_ef00),
    answer(HOLD),
    answer(1),
    answer(HOLD),
    answer(0x200),
    answer(HOLD + 1),
    answer(3),
    answer(HOLD + 2),
];
static FEED_NONE: [Answer; 8] = [
    answer(0),
    answer(u32::MAX),
    answer(0x1ff),
    answer(HOLD + 2),
    answer(0),
    answer(HOLD + 1),
    answer(0),
    answer(HOLD),
];
static FEED_ONE: [Answer; 1] = [answer(HOLD + 1)];
static FEED_OTHERS: [Answer; 4] = [answer(5), answer(0x0bad_0005), answer(7), answer(0x0bad_0007)];

/// The forces' guest callees but the root velocity (the solver's stubs
/// have it), as stubs.
pub(super) fn forces_stubs(seed: u32) -> Vec<Stub> {
    let feeds: [&'static [Answer]; 4] = [&FEED_REPEATS, &FEED_NONE, &FEED_ONE, &FEED_OTHERS];
    vec![
        Stub { xmm0: [0.25f32, -0.5, 1.0, 0.0][(seed >> 2) as usize % 4].to_bits(), ..Stub::new(callee::NOISE, 1, 4, 0x4444_0000) },
        Stub::new(callee::PROBE, 0, 0, [0, 1, 0x100, 0xff01][(seed >> 4) as usize % 4]),
        Stub::new(callee::CONTACT_RECORDS, 4, 0x10, 0),
        Stub::new(MOTION_TYPE, 0, 0, [6, 0, 1, 0x106][(seed >> 6) as usize % 4]),
        Stub::new(callee::PUSH, 0, 0, 0),
        Stub { script: feeds[(seed >> 8) as usize % 4], ..Stub::new(callee::HOLD_FEED, 5, 0x14, 0) },
        Stub::new(callee::HOLD_RELEASE, 2, 8, 0),
        Stub::new(callee::HOLD_LOOKUP, 4, 0x10, 0),
        Stub::new(callee::HOLD_RUN, 3, 0xc, 0),
        Stub::new(callee::HOLD_END, 0, 0, 0),
    ]
}

fn forces_fn(cx: Cx) -> EntryFuture {
    Box::pin(crate::sim_vehicle_forces::forces_entry(cx))
}

#[test]
fn the_typed_contact_forces_match_the_lifted_one() {
    for seed in 1..=600 {
        let mut w = world(seed, 0x300);
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b1) | 1);
        // No contacts, one, many.
        let contacts = [0u32, 1, 2, 4, 3][seed as usize % 5];
        solve_world(&mut w, &mut rng, SET, true, contacts);
        fill_stack(&mut w, &mut rng, STACK);
        forces_frame(&mut w, &mut rng, STACK);
        let mut stubs = forces_stubs(seed);
        stubs.push(Stub::new(callee::ROOT_VELOCITY, 1, 4, 0));
        let a = STACK - FRAME_BYTES;
        let case = Case {
            point: points::VEHICLE_CONTACT_FORCES.base,
            writes: &w,
            regs: regs(),
            stack: &[BUF, FORCE, FORCE + 0x10],
            stubs: &stubs,
            watch: &[
                (STACK + 4, 0xc),
                (a + 0x10, FRAME_BYTES - 0x10),
                (BUF, 0x400),
                (BLOCKS, BLOCKS_LEN),
                (FORCE, 0x20),
                (HOLD_DATA, HOLD_LEN),
            ],
        };
        if !check_balanced(&format!("206090 seed {seed}"), &case, &forces_fn, u32::MAX) {
            return;
        }
    }
}
