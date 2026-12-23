//! `c8290` against the lifted body. Its callees are stubs: the eye `cafc0`
//! runs in Rust on both sides' memory (the object has a parent, so the eye
//! is the parent's position `b9ef0` and no marker), `30bf0`, `baf40`,
//! `16a7c0` and `ba1d0` are stubbed.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::weapon_fire::eye::callee::{CHILD_POSITION, NORMALIZE};
use sim_objects::weapon_fire::origin::{FRAME, callee::{CARRIER, ROOT_VELOCITY, SEGMENT_CLIP}, global::{FALLBACK, UP}};

const DIRECTION: u32 = 0x0062_4000;
const POSITION: u32 = 0x0062_4100;
const SPREAD: u32 = 0x0062_4200;
const UP_VECTOR: u32 = 0x0062_4300;
const FALLBACK_VECTOR: u32 = 0x0062_4400;
const VELOCITY: u32 = 0x0062_4500;
/// The frame's lowest address.
const S: u32 = STACK - FRAME;

fn shot_origin_fn(cx: Cx) -> EntryFuture {
    Box::pin(shot_origin(cx))
}

fn f(v: f32) -> Vec<u8> {
    v.to_bits().to_le_bytes().to_vec()
}

static NORMALISED: [Answer; 2] = [
    Answer { eax: 0, effect: Some((S + 0x10, 0x3f00_0000)) },
    Answer { eax: 0, effect: Some((S + 0x1c, 0x3e80_0000)) },
];

#[test]
fn shot_origin_matches() {
    // The flags carry junk above their low byte.
    let flag = |on: bool, junk: u32| if on { junk | 1 } else { junk };
    for project in [false, true] {
        for aim in [false, true] {
            for clip in [false, true] {
                for spread in [0u32, SPREAD] {
                    for length in [0.0f32, 2.0, f32::NAN] {
                        for clipped in [0u32, 1] {
                            let junk = if clipped == 0 { 0x100 } else { 0x200 };
                            let mut w = world([0; 3]);
                            put(&mut w, body(1) + 0x14, PARENT);
                            put(&mut w, body(2) + 0x14, NONE);
                            put16(&mut w, body(1) + 0x1fc, 0xffff);
                            put(&mut w, UP, UP_VECTOR);
                            put(&mut w, FALLBACK, FALLBACK_VECTOR);
                            for i in 0..3u32 {
                                let x = i as f32;
                                w.push((DIRECTION + 4 * i, f(0.25 + x * 0.5)));
                                w.push((POSITION + 4 * i, f(1.5 - x)));
                                w.push((SPREAD + 4 * i, f(0.1 + x * 0.05)));
                                w.push((UP_VECTOR + 4 * i, f([0.0, 0.0, 1.0][i as usize])));
                                w.push((FALLBACK_VECTOR + 4 * i, f([1.0, 0.0, 0.0][i as usize])));
                                w.push((body(1) + 0x168 + 4 * i, f(0.9 - 0.3 * x)));
                                w.push((S + 0x10 + 4 * i, f(0.2 + x)));
                                w.push((S + 0x1c + 4 * i, f(0.3 - x)));
                                w.push((S + 0x28 + 4 * i, f(2.0 + 0.5 * x)));
                            }
                            // The eye is the parent's position: `b9ef0` writes it into the frame.
                            let stubs = [
                                Stub { effect: Some((S + 0x28, 0x4010_0000)), second: Some((S + 0x2c, 0x3f40_0000)), ..Stub::new(CHILD_POSITION, 0, 0, 0) },
                                Stub { script: &NORMALISED, xmm0: length.to_bits(), ..Stub::new(NORMALIZE, 0, 0, 0) },
                                Stub::new(CARRIER, 0, 0, GRAND),
                                Stub { effect: Some((S + 0x1c, 0x4080_0000)), ..Stub::new(SEGMENT_CLIP, 1, 4, clipped) },
                                Stub::new(ROOT_VELOCITY, 1, 4, 0),
                            ];
                            let stack = [WEAPON, VELOCITY, spread, flag(project, 0x100), flag(aim, 0x200), flag(clip, junk)];
                            let case = Case {
                                point: points::WEAPON_SHOT_ORIGIN.base,
                                writes: &w,
                                regs: Regs { ecx: POSITION, ..regs(DIRECTION) },
                                stack: &stack,
                                stubs: &stubs,
                                watch: &[(DIRECTION, 12), (POSITION, 12), (S + 0x10, 0x24)],
                            };
                            let name = format!("c8290 {project} {aim} {clip} {spread:#x} {length} {clipped}");
                            if !check_masked(&name, &case, &shot_origin_fn, 0) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}
