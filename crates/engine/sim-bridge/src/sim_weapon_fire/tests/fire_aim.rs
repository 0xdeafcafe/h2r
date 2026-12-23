//! `1fddd0` against the lifted body. Its callees (`30bf0`, `1fe120`,
//! `11d000`) are stubs; the frame's locals are compared with the vectors and
//! the pointers the caller passes.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::weapon_fire::aim_source::{FRAME, callee::{PERPENDICULAR, PLAYER_AIM}, global::{PLAYERS, TARGETS}};
use sim_objects::weapon_fire::eye::callee::NORMALIZE;

const PLAYER_ARRAY: u32 = 0x0063_0000;
const PLAYER_DATA: u32 = 0x0063_1000;
const TARGET_ARRAY: u32 = 0x0063_4000;
const TARGET_DATA: u32 = 0x0063_5000;
const REFERENCE: u32 = 0x0063_6000;
const OUT: u32 = 0x0063_6100;
const AIM: u32 = 0x0063_6200;
const ANGLE: u32 = 0x0063_6300;
const ID: u32 = 0x0063_6400;
/// The player's handle: slot 1, junk above.
const PLAYER: u32 = 0xabcd_0001;
const RECORD: u32 = PLAYER_DATA + 0x888;
const TARGET: u32 = TARGET_DATA + 2 * 0x3c;
/// The frame's lowest address.
const S: u32 = STACK - FRAME;

fn aim_source_fn(cx: Cx) -> EntryFuture {
    Box::pin(aim_source(cx))
}

fn f(v: f32) -> Vec<u8> {
    v.to_bits().to_le_bytes().to_vec()
}

/// One input of the sweep.
#[derive(Clone, Copy, Debug)]
struct Input {
    mode: u16,
    stored: u8,
    armed: u16,
    target: u32,
    count: u16,
    aim: u32,
    id: u32,
    toward: bool,
    length: f32,
}

fn inputs() -> Vec<Input> {
    let mut all = Vec::new();
    for mode in [2u16, 4, 7] {
        for stored in [0u8, 1] {
            for armed in [1u16, 2] {
                for target in [NONE, 0x9999_0002] {
                    for count in [0u16, 1, 0xffff] {
                        for aim in [0u32, AIM] {
                            for id in [0u32, ID] {
                                for toward in [false, true] {
                                    for length in [0.0f32, 2.0, f32::NAN] {
                                        all.push(Input { mode, stored, armed, target, count, aim, id, toward, length });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    all
}

#[test]
fn aim_source_matches() {
    use ir::interp::Memory;
    let Some(image) = lifted::image::Image::get() else { return };
    // The typed body reads the image's constants from the guest: the same
    // words the lifted side reads from the image's RAM.
    let ram = &image.ram;
    let constants: Vec<(u32, u32)> = [
        sim_objects::weapon_fire::aim_source::global::THRESHOLD,
        sim_objects::weapon_fire::aim_source::global::SCALE_A,
        sim_objects::weapon_fire::aim_source::global::SCALE_B,
        sim_objects::damage::guest::ZERO,
    ]
    .into_iter()
    .map(|at| {
        let mut ram = ram.clone();
        let mut word = [0u8; 4];
        ram.read(at, &mut word).unwrap();
        (at, u32::from_le_bytes(word))
    })
    .collect();
    for i in inputs() {
        let mut w = Writes::new();
        for &(at, v) in &constants {
            put(&mut w, at, v);
        }
        put(&mut w, PLAYERS, PLAYER_ARRAY);
        put(&mut w, PLAYER_ARRAY + 0x44, PLAYER_DATA);
        put(&mut w, TARGETS, TARGET_ARRAY);
        put(&mut w, TARGET_ARRAY + 0x44, TARGET_DATA);
        put16(&mut w, RECORD + 0x6fe, i.mode);
        put16(&mut w, RECORD + 0x722, i.armed);
        put(&mut w, RECORD + 0x724, i.target);
        put8(&mut w, RECORD + 0x7a8, i.stored);
        put(&mut w, RECORD + 0x7ac, 0x1357_9bdf);
        put(&mut w, RECORD + 0x7bc, 0x2468_ace0);
        put16(&mut w, TARGET + 0x24, i.count);
        put(&mut w, TARGET + 0x20, 0x5555_0001);
        put(&mut w, ID, JUNK);
        put(&mut w, AIM, JUNK);
        put(&mut w, ANGLE, JUNK);
        // The aim vector `1fe120` writes into the frame: along or across the direction.
        let (ax, ay) = if i.toward { (0.6f32, 0.3f32) } else { (-0.6, -0.3) };
        for n in 0..3u32 {
            let x = n as f32;
            w.push((RECORD + 0x7b0 + 4 * n, f(0.6 - 0.3 * x)));
            w.push((RECORD + 0x79c + 4 * n, f(3.0 + x)));
            w.push((REFERENCE + 4 * n, f(1.0 - 0.5 * x)));
            w.push((OUT + 4 * n, f(0.25 + x)));
            w.push((S + 0x14 + 4 * n, f(0.5 + x)));
        }
        w.push((S + 0x20, f(ax)));
        w.push((S + 0x24, f(ay)));
        w.push((S + 0x28, f(0.1)));
        let stubs = [
            Stub { xmm0: i.length.to_bits(), ..Stub::new(NORMALIZE, 0, 0, 0) },
            Stub {
                effect: Some((S + 0x20, ax.to_bits())),
                second: Some((S + 0x24, ay.to_bits())),
                ..Stub::new(PLAYER_AIM, 0, 0, 0)
            },
            // `11d000` answers its out vector (`projectile_leaves`): the cross.
            Stub::new(PERPENDICULAR, 0, 0, S + 0x14),
        ];
        let case = Case {
            point: points::WEAPON_AIM_SOURCE.base,
            writes: &w,
            regs: Regs { edi: OUT, edx: REFERENCE, ..regs(PLAYER) },
            stack: &[i.aim, ANGLE, i.id],
            stubs: &stubs,
            watch: &[(OUT, 12), (S + 0x0c, 0x20), (AIM, 4), (ANGLE, 4), (ID, 4)],
        };
        // The answer is `al`; the rest of `eax` is the frame byte's.
        if !check_masked(&format!("1fddd0 {i:?}"), &case, &aim_source_fn, 0xff) {
            return;
        }
    }
}
