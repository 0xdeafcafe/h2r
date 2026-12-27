//! `e0ef0` ([`sim_objects::biped::state3_step`]) against the lifted body on
//! one memory (`crate::lifted_diff`; needs `H2_XBE`, else each test passes
//! without running). `e4050` runs in the lifted body; so do `e16b0`, `e1a80`
//! and `e0e00`, which run as kernels on the typed side (their frames lie
//! below the one compared), and `e1b60`, which the animation start runs
//! in Rust on the typed side. So do `1ecef0` and `1ed430`
//! ([`state3_step::relax`]), which also have their own comparisons. Other callees are stubs. What a callee
//! would leave in the frame is written into it first, on both sides. The body, the
//! cluster rows and the frame are compared. Each seed fills the body, the
//! definitions and the frame with pseudo-random words, sets the words the
//! step branches on, and picks the stubs' answers, mostly the ones that let
//! the step go on.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};
use guest_layout::points;
use sim_objects::biped::place;
use sim_objects::biped::ragdoll_transition::TRANSITION_RATE;
use sim_objects::biped::state1::{START_FRAME_BYTES, callee as s1, global as s1g};
use sim_objects::biped::state3_step::{self, callee as a, global as g};
use sim_objects::damage::guest::GuestMem;
use sim_objects::kinds::biped::tail;
use sim_objects::x80::f80_from_f64;

use crate::lifted_diff::{Answer, Case, Rng, STACK, Stub, Writes, check_masked, fill, put, putf};
use crate::sim_damage_appliers::callees::Rt;

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const DEF2: u32 = 0x0064_2800;
const CLOCK_AT: u32 = 0x0064_2c00;
const COUNTER_AT: u32 = 0x0064_2d00;
const VEC_A: u32 = 0x0064_2e00;
const VEC_B: u32 = 0x0064_2e20;
const TABLE_AT: u32 = 0x0064_3000;
const ROWS: u32 = 0x0064_3400;
const RECS: u32 = 0x0064_4000;
const PTRS: u32 = 0x0064_4400;
const NODES: u32 = 0x0064_4800;
const ANIMS: u32 = 0x0064_4c00;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;
const TAG2: u32 = 0xe3e3_000a;
const HANDLE: u32 = 3;
const NONE: u32 = u32::MAX;
/// The body's timer block.
const TIMER: u32 = 0x3ec;
const RELAX_SECONDS: u32 = 0x0045_dc5c;
const ACCELERATION_SECONDS: u32 = 0x0045_dc68;

async fn entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    let al = state3_step::state3_step(&mut rt, e.esp, object, e.edi).await;
    Ok(Ret::new(u32::from(al), 4))
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

const ANIMATIONS: [&[Answer]; 4] = [
    &[Answer { eax: 1, effect: None }, Answer { eax: 0, effect: None }],
    &[Answer { eax: 0, effect: None }, Answer { eax: 0, effect: None }],
    &[Answer { eax: 2, effect: None }, Answer { eax: 1, effect: None }],
    &[Answer { eax: 1, effect: None }, Answer { eax: 2, effect: None }],
];

fn check(seed: u32, state: u8) -> bool {
    let t = STACK - 0x4c;
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    fill(&mut w, BODY, 0x400, &mut rng);
    fill(&mut w, DEF, 0x300, &mut rng);
    fill(&mut w, DEF2, 0x40, &mut rng);
    fill(&mut w, RECS, 0x400, &mut rng);
    fill(&mut w, NODES, 0x400, &mut rng);
    // The step's frame and the callees' frames below it.
    fill(&mut w, t - 0x80, 0xcc, &mut rng);
    fill(&mut w, ANIMS, 0x100, &mut rng);
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    put(&mut w, TAGS + ((TAG2 & 0xffff) << 4) + 8, DEF2);
    put(&mut w, DEF + 0x38, TAG2);
    put(&mut w, DEF2 + 0x24, rng.pick(&[0, 1, 7, 7, 7, NONE]));
    // The definition's flags, the body's state and flag words.
    put(&mut w, DEF + 0x1f0, rng.pick(&[0, 0, 0, 0x800]));
    w.push((BODY + 0x34b, vec![state]));
    w.push((BODY + 0x3dc, vec![3]));
    w.push((BODY + 0x399, vec![3]));
    put(&mut w, BODY + 0x14, NONE);
    w.push((BODY + 0xc1, vec![rng.pick(&[0, 1, 1]) as u8]));
    w.push((BODY + 0x3fd, vec![rng.pick(&[0, 1, 1]) as u8]));
    w.push((BODY + 0x3fe, vec![rng.pick(&[0, 0, 1]) as u8]));
    w.push((BODY + 0x348, (rng.next() as u16 & !0x0400).to_le_bytes().to_vec()));
    w.push((BODY + 0x112, rng.pick(&[0xffff, 3]).to_le_bytes()[..2].to_vec()));
    put(&mut w, BODY + 0x134, rng.pick(&[0, 0x0800_0000, 0x0800_0000, 0x1234_0000]));
    put(&mut w, BODY + 0xb4, rng.pick(&[NONE, HANDLE, HANDLE, HANDLE]));
    // The row the handle names, its records and their nodes.
    put(&mut w, g::PHYSICS_RECORDS, TABLE_AT);
    put(&mut w, TABLE_AT + 0x44, ROWS);
    let row = ROWS + HANDLE * 0xa0;
    put(&mut w, row + 4, rng.pick(&[0x800, 0x800, 0x800, 0]));
    put(&mut w, row + 0x70, RECS);
    put(&mut w, row + 0x74, rng.pick(&[0, 1, 2, 3, 3, 0xffff_fffd]));
    // The unit's record byte, channels and the row an index of none reads.
    w.push((row + 0x18, vec![rng.pick(&[0, 1, 2, 0x80]) as u8]));
    put(&mut w, row + 0x80, rng.pick(&[0, 1, 3]));
    put(&mut w, ROWS.wrapping_add(0xffff * 0xa0) + 4, rng.pick(&[0, 0x800]));
    // The animation start's definition entry and record list.
    put(&mut w, DEF + 0x288, ANIMS);
    w.push((BODY + 0x3ff, vec![rng.pick(&[0, 1]) as u8]));
    w.push((BODY + 0x114, rng.pick(&[0, 52, 104]).to_le_bytes()[..2].to_vec()));
    w.push((BODY + 0x116, 0x200u16.to_le_bytes().to_vec()));
    // The cluster object's answer (up to 7) indexes the records.
    for i in 0..8u32 {
        put(&mut w, RECS + 0x40 + 0x60 * i, PTRS + 0x10 * i);
        put(&mut w, PTRS + 0x10 * i + 0x3c, NODES + 0x80 * i);
    }
    // The globals.
    put(&mut w, g::COUNTER, COUNTER_AT);
    put(&mut w, COUNTER_AT + 0x1130, 5);
    put(&mut w, g::RANDOM_STATE, 0x0064_2f00);
    put(&mut w, 0x0046_8788, VEC_A);
    put(&mut w, g::OFFSET_VECTOR, VEC_B);
    put(&mut w, g::WAKE_VECTOR, 0x1111_2222);
    put(&mut w, g::CLOCK, CLOCK_AT);
    w.push((CLOCK_AT + 2, 30u16.to_le_bytes().to_vec()));
    // `1ec5f0`, which the lifted side runs: the tick length, the rate and
    // a start tick, or none.
    putf(&mut w, CLOCK_AT + 4, 1.0 / 30.0);
    putf(&mut w, TRANSITION_RATE, 2.0);
    put(&mut w, tail::STATE3_STAMP.at(BODY), rng.pick(&[NONE, 0, 0x8000]));
    for i in 0..3u32 {
        putf(&mut w, VEC_A + 4 * i, rng.float());
        putf(&mut w, VEC_B + 4 * i, rng.float());
    }
    w.push((g::DEBUG_BYTES, vec![rng.pick(&[0, 0, 0, 1]) as u8, rng.pick(&[0, 0, 0, 0, 1]) as u8]));
    for (at, v) in [
        (g::K_ONE, 1.0f32),
        (g::K_RATE, 1.0),
        (0x0045_dc70, 1.0e-3),
        (RELAX_SECONDS, 0.2),
        (ACCELERATION_SECONDS, 0.1),
        (0x0045_dd1c, 2.0),
        (0x0045_dc28, -1.0),
        (0x0045_dc0c, 0.5),
        (0x0045_df20, 0.1),
        (s1g::K_LIFT, 0.25),
        (s1g::K_W2, 0.75),
        (s1g::K_W3, 0.125),
    ] {
        putf(&mut w, at, v);
    }

    // `e1b60`'s frame, its entry below the animation start's (`A - 8`)
    // frame after two pushes: the record `181bd0` would fill, its count
    // and record byte.
    let f = t - 12 - 8 - START_FRAME_BYTES - 0x10 - place::FRAME;
    fill(&mut w, f + 4, 0x10, &mut rng);
    put(&mut w, f + place::slot::RECORD, rng.pick(&[0, 1, 7, 7, 0x8000_0000]));
    w.push((f + place::slot::RECORD + 4, vec![rng.pick(&[0, 1, 2, 2, 0x80]) as u8]));

    let pass = |rng: &mut Rng| u32::from(rng.next() % 8 != 0);
    let (gate, start) = (pass(&mut rng), pass(&mut rng));
    let now = rng.next() & 0xffff;
    put(&mut w, CLOCK_AT + 8, now);
    timer_block(&mut w, BODY + TIMER, now, &mut rng);
    let animation = ANIMATIONS[rng.next() as usize % 4];
    let object_new = rng.pick(&[NONE, 5, 7, 7, 2]);
    let st0 = f80_from_f64(f64::from(0.5 + (rng.next() % 8) as f32 * 0.25));
    let stubs = [
        Stub::new(a::STATE_GATE, 1, 4, gate),
        Stub { script: animation, ..Stub::new(a::ANIMATION_READY, 1, 4, 0) },
        Stub { edx_low: true, ..Stub::new(a::SETTLE, 1, 4, 0) },
        Stub::new(s1::UNIT_RELEASE, 0, 0, 0),
        Stub::new(s1::POSITION, 0, 0, 0),
        Stub::new(place::callee::SELECT, 1, 4, rng.next()),
        Stub::new(place::callee::TRY, 7, 0x1c, rng.pick(&[0, 1, 0x100, 0xffff_ff01])),
        Stub::new(place::callee::APPLY, 7, 0x1c, start),
        Stub::new(s1::UNIT_RESET, 0, 0, 0),
        Stub::new(s1::CHANNEL_WEIGHT, 1, 4, 0),
        Stub { xmm0: rng.pick(&[0, 1.0f32.to_bits()]), ..Stub::new(s1::RECORD_WEIGHT, 0, 0, 0) },
        Stub::new(a::CLUSTER_OBJECT, 1, 4, object_new),
        Stub { st0: Some(st0), ..Stub::new(a::RANDOM_RANGE, 2, 8, 0) },
        Stub { xmm0: (1.0 + (rng.next() % 3) as f32).to_bits(), ..Stub::new(a::RECORD_WEIGHT, 0, 0, 0) },
        Stub { xmm0: rng.pick(&[0, 1.0f32.to_bits(), 0.5f32.to_bits()]), ..Stub::new(a::NORMALISE, 0, 0, 0) },
        Stub::new(a::IMPULSE, 0, 0, 0),
        Stub::new(a::RECORD_INDEX, 0, 0, rng.pick(&[0, 1, 2, 0xffff])),
        Stub::new(a::FALLBACK, 1, 4, 0),
        Stub::new(a::WAKE, 1, 4, 0),
        Stub::new(a::REQUEST, 2, 8, 0),
    ];
    let case = Case {
        point: 0x000e_0ef0,
        writes: &w,
        regs: Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &[(t, 0x4c), (BODY, 0x400), (COUNTER_AT + 0x1130, 4)],
    };
    check_masked(&format!("e0ef0 seed {seed} state {state}"), &case, &entry_fn, 0xff)
}

#[test]
fn the_typed_state3_step_matches_the_lifted_one() {
    for seed in 1..=300 {
        for state in [0u8, 0, 0, 1, 2, 0xff] {
            if !check(seed, state) {
                return;
            }
        }
    }
}

/// The timer block's bytes and recorded death, around `now`. The bytes at
/// `+11` and `+12` are the caller's to set.
fn timer_block(w: &mut Writes, timer: u32, now: u32, rng: &mut Rng) {
    for at in [0x0c, 0x0e] {
        w.push((timer + at, vec![rng.pick(&[0, 1]) as u8]));
    }
    // Both sides of the six tick wait.
    w.push((timer + 0x10, vec![rng.pick(&[0, 5, 6, 7, 0xff]) as u8]));
    let age = rng.pick(&[0, 2, 3, 4, 100, 0xffff_ffff]);
    put(w, timer + 0x60, rng.pick(&[NONE, now.wrapping_sub(age), now.wrapping_sub(age)]));
    put(w, timer + 0x64, rng.next() & 7);
    for k in 0..3 {
        put(w, timer + 0x68 + 4 * k, rng.next());
    }
}

/// The waits' clock and constants.
fn waits(w: &mut Writes, rng: &mut Rng) -> u32 {
    let now = rng.next() & 0xffff;
    put(w, g::CLOCK, CLOCK_AT);
    w.push((CLOCK_AT + 2, rng.pick(&[30u32, 60, 0, 0xffff]).to_le_bytes()[..2].to_vec()));
    put(w, CLOCK_AT + 8, now);
    putf(w, RELAX_SECONDS, 0.2);
    putf(w, ACCELERATION_SECONDS, 0.1);
    now
}

async fn can_relax_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let rt = Rt::new(&cx, e.esp);
    let relaxes = state3_step::relax::can_relax(&rt, e.eax);
    Ok(Ret::new(u32::from(relaxes), 0))
}

fn can_relax_fn(cx: Cx) -> EntryFuture {
    Box::pin(can_relax_entry(cx))
}

async fn death_acceleration_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let out = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    let death = state3_step::relax::death_acceleration(&rt, e.ecx);
    if let Some(death) = death {
        rt.write_u32(out, death.node);
        for (k, word) in (0..).zip(death.vector) {
            rt.write_u32(e.esi + 4 * k, word);
        }
    }
    Ok(Ret::new(u32::from(death.is_some()), 4))
}

fn death_acceleration_fn(cx: Cx) -> EntryFuture {
    Box::pin(death_acceleration_entry(cx))
}

#[test]
fn can_relax_matches_the_lifted_one() {
    for seed in 1..=200 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        let now = waits(&mut w, &mut rng);
        timer_block(&mut w, BODY, now, &mut rng);
        w.push((BODY + 0x11, vec![rng.pick(&[0, 1, 1, 1]) as u8]));
        w.push((BODY + 0x12, vec![rng.pick(&[0, 0, 0, 1]) as u8]));
        let case = Case {
            point: 0x001e_cef0,
            writes: &w,
            regs: Regs { eax: BODY, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[],
        };
        if !check_masked(&format!("1ecef0 seed {seed}"), &case, &can_relax_fn, u32::MAX) {
            return;
        }
    }
}

#[test]
fn death_acceleration_matches_the_lifted_one() {
    for seed in 1..=200 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        let now = waits(&mut w, &mut rng);
        timer_block(&mut w, BODY, now, &mut rng);
        fill(&mut w, VEC_A, 0x10, &mut rng);
        put(&mut w, VEC_B, rng.next());
        let case = Case {
            point: 0x001e_d430,
            writes: &w,
            regs: Regs { ecx: BODY, esi: VEC_A, ..Default::default() },
            stack: &[VEC_B],
            stubs: &[],
            watch: &[(VEC_A, 0x10), (VEC_B, 4)],
        };
        if !check_masked(&format!("1ed430 seed {seed}"), &case, &death_acceleration_fn, 0xff) {
            return;
        }
    }
}
