//! `f87f0` against the lifted body: the callees are stubs; what they would
//! leave in the frame (the point, the target's vector) is written into it
//! first, on both sides.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::projectile_target as target;

fn target_fn(cx: Cx) -> EntryFuture {
    Box::pin(target_point(cx))
}

const ENTRIES: u32 = 0x0063_2000;
const DEFINITION: u32 = 0x0063_2400;
const UP_AT: u32 = 0x0063_2800;
const CLOCK_AT: u32 = 0x0063_2900;
const OUT: u32 = 0x0063_2a00;
const TAG: u32 = 0xe3e3_0009;

#[derive(Clone, Copy)]
struct Aim {
    flags: u32,
    homing: f32,
    body: [f32; 3],
    point: [f32; 3],
    velocity: [f32; 3],
    vector: [f32; 3],
    /// The clock: none, or (rate, count).
    clock: Option<(f32, u32)>,
    clock_running: bool,
    length: f32,
    noise: f32,
}

impl Aim {
    const BASE: Aim = Aim {
        flags: 0,
        homing: 0.0,
        body: [0.0; 3],
        point: [3.0, 4.0, 0.5],
        velocity: [0.0; 3],
        vector: [0.0, 0.0, 1.0],
        clock: Some((0.25, 7)),
        clock_running: true,
        length: 2.0,
        noise: 0.3,
    };
}

fn aim_world(a: &Aim) -> Writes {
    let mut w = world(5, u32::MAX, 0, 0, u32::MAX);
    let b = body(1);
    put(&mut w, b, TAG);
    put(&mut w, b + 0x144, OBJECT);
    for i in 0..3u32 {
        put(&mut w, b + 0x30 + 4 * i, a.body[i as usize].to_bits());
        put(&mut w, b + 0x88 + 4 * i, a.velocity[i as usize].to_bits());
    }
    put(&mut w, points::TAG_ENTRIES.base, ENTRIES);
    put(&mut w, ENTRIES + ((TAG & 0xffff) << 4) + 8, DEFINITION);
    put(&mut w, DEFINITION + 0xbc, a.flags);
    put(&mut w, DEFINITION + 0x198, a.homing.to_bits());
    for (at, v) in [
        (0x0045_dbc0u32, 1.0f32),
        (0x0045_dbdc, 1e-4),
        (0x0045_dc0c, 10.0),
        (0x0045_dc00, 100.0),
        (0x0044_ae88, 3.0),
        (0x0045_dc68, 0.5),
        (0x0045_dc1c, 0.5),
        (0x0045_e180, 0.75),
        (0x0045_dc64, 1.5),
        (0x0043_f17c, 0.7),
        (0x0041_23ec, 0.9),
        (0x0045_dddc, 1.25),
    ] {
        put(&mut w, at, v.to_bits());
    }
    put(&mut w, target::UP, UP_AT);
    for (i, c) in [0.0f32, 0.0, 1.0].into_iter().enumerate() {
        put(&mut w, UP_AT + 4 * i as u32, c.to_bits());
    }
    match a.clock {
        Some((rate, count)) => {
            put(&mut w, target::CLOCK, CLOCK_AT);
            put8(&mut w, CLOCK_AT, u8::from(a.clock_running));
            put(&mut w, CLOCK_AT + 4, rate.to_bits());
            put(&mut w, CLOCK_AT + 8, count);
        }
        None => {
            put(&mut w, target::CLOCK, 0);
            // The wander mode reads the clock's `+4` and `+8` without a
            // null test (the pointer is never null in the game); with no
            // clock they are the words at addresses 4 and 8, zero on both
            // sides.
            put(&mut w, 4, 0);
            put(&mut w, 8, 0);
        }
    }
    // What the callees leave in the frame: the point, the target's vector.
    let e = STACK - target::FRAME_BYTES - 12;
    for i in 0..3u32 {
        put(&mut w, e + 0x24 + 4 * i, a.point[i as usize].to_bits());
        put(&mut w, e + 0x30 + 4 * i, a.vector[i as usize].to_bits());
    }
    w
}

fn aim_check(a: &Aim, what: &str) -> bool {
    let w = aim_world(a);
    let stubs = [
        Stub::new(SEAT_POINT, 0, 0, 0),
        Stub::new(OBJECT_VECTOR, 1, 4, 0),
        Stub { xmm0: a.length.to_bits(), ..Stub::new(NORMALIZE, 0, 0, 0) },
        // The second draw reuses the clock and phase registers from the first.
        Stub { check_live_in: true, xmm0: a.noise.to_bits(), ..Stub::new(NOISE, 1, 4, 0) },
    ];
    // The frame under the three saved registers (`edi`, `esi`, `ebp`, which
    // are not the kernel's to write). In the wander mode (bit 7 clear, and
    // bit 9 clear or the body on the point) retail's last steps run after the pops and use the
    // frame's top two words (`[esp+28h]`, `[esp+2Ch]`) as scratch: dead on
    // return, so they are left out there.
    let frame = STACK - target::FRAME_BYTES - 12;
    let dist = a.point.iter().zip(&a.body).map(|(p, b)| f64::from(p - b).powi(2)).sum::<f64>().sqrt();
    let wander = a.flags & 0x80 == 0 && (a.flags & 0x200 == 0 || dist <= 1e-4);
    let kept = if wander { target::FRAME_BYTES - 8 } else { target::FRAME_BYTES };
    let watch = [(frame + 12, kept), (OUT, 12)];
    let case = Case {
        point: points::PROJECTILE_TARGET_POINT.base,
        writes: &w,
        regs: Regs { ebx: OUT, ..regs(0x77, 0x5678) },
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &watch,
    };
    check_masked(&format!("f87f0 {what}"), &case, &target_fn, 0)
}

#[test]
fn the_typed_target_matches_the_lifted_one_over_the_three_modes() {
    for flags in [0u32, 0x80, 0x200, 0x280] {
        for body_at in [[0.0f32; 3], [3.0, 4.0, 0.5], [1.0, -2.0, 0.25], [300.0, 4.0, 0.5], [3.0, 4.0 + 1e-5, 0.5], [12.0, 4.0, 0.5]] {
            for homing in [0.0f32, 0.5, -1.0] {
                for velocity in [[0.0f32; 3], [3.0, 0.0, 0.0], [1e-3, 2.0, -1.0]] {
                    let a = Aim { flags, body: body_at, homing, velocity, ..Aim::BASE };
                    if !aim_check(&a, &format!("flags {flags:#x} body {body_at:?} homing {homing} velocity {velocity:?}")) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_target_matches_the_lifted_one_over_the_clock_and_the_noise() {
    for flags in [0u32, 0x200] {
        for clock in [None, Some((0.25f32, 7u32)), Some((1.0, 0xffff_fff0)), Some((0.5, 0))] {
            for running in [false, true] {
                for length in [0.0f32, 2.0, f32::NAN, -1.0, 40.0] {
                    for noise in [0.0f32, 0.3, -2.0] {
                        for body_at in [[12.0f32, 4.0, 0.5], [300.0, 4.0, 0.5], [0.0; 3]] {
                            let a = Aim { flags, clock, clock_running: running, length, noise, body: body_at, ..Aim::BASE };
                            if !aim_check(&a, &format!("flags {flags:#x} clock {clock:?} running {running} length {length} noise {noise} body {body_at:?}")) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}
