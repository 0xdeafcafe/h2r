//! `1058b0` and `1055b0` against the lifted bodies. `1058b0`'s callees
//! (`b7360`, `101f20`, `cd660`, `1cd070`, `c9d00`) are stubs; `1055b0` calls
//! nothing and is compared on the vector it rotates.

use super::*;
use sim_objects::damage::guest::ONE;
use sim_objects::weapon_fire::spread::global::HALF;

const VECTOR: u32 = 0x0060_d000;
const AXIS: u32 = 0x0060_d100;

fn set_state_fn(cx: Cx) -> EntryFuture {
    Box::pin(set_state(cx))
}

fn spread_rotate_fn(cx: Cx) -> EntryFuture {
    Box::pin(spread_rotate(cx))
}

static NOT_STARTED: [Answer; 1] = [ANSWER_NONE];
static STARTED: [Answer; 1] = [Answer { eax: 1, effect: None }];
static SECOND_STARTS: [Answer; 2] = [ANSWER_NONE, Answer { eax: 1, effect: None }];
static NEITHER: [Answer; 2] = [ANSWER_NONE, ANSWER_NONE];

#[test]
fn set_state_matches() {
    let scripts: [&'static [Answer]; 4] = [&NOT_STARTED, &STARTED, &SECOND_STARTS, &NEITHER];
    let gates = [(0u32, 0u32), (0, 1), (0, 2), (0, 3), (1, 3), (0x100, u32::MAX)];
    for (force, current) in gates {
        for state in [0u32, 1, 2, 5, 10] {
            for animation in [0xffffu16, 0x10, 0xfff0] {
                for (flags, holder) in [(0u8, NONE), (1, NONE), (1, GRAND)] {
                    for (held, acts) in [(NONE, 0u32), (GRAND, 0), (GRAND, 1)] {
                        for script in scripts {
                            let mut w = world([0; 3]);
                            put(&mut w, body(1) + 0x178, current);
                            put16(&mut w, body(1) + 0x12a, animation);
                            put8(&mut w, body(1) + 0x12c, flags);
                            put(&mut w, body(1) + 0x154, holder);
                            let stubs = [
                                Stub::new(callee::MARK_CHANGED, 0, 0, 0),
                                Stub::new(callee::HELD_BY, 0, 0, held),
                                Stub::new(callee::UNIT_CAN_ACT, 0, 0, acts),
                                Stub { script, ..Stub::new(callee::ANIMATION_START, 5, 20, 0) },
                                Stub::new(callee::HOLDER_NOTICE, 3, 12, 0),
                            ];
                            let case = Case {
                                point: points::WEAPON_SET_STATE.base,
                                writes: &w,
                                regs: regs(JUNK),
                                stack: &[WEAPON, state, force],
                                stubs: &stubs,
                                watch: &[(body(1) + 0x178, 4)],
                            };
                            let name = format!("1058b0 {force:#x} {current:#x} {state} {animation:#x} {flags} {holder:#x} {held:#x} {acts}");
                            if !check_masked(&name, &case, &set_state_fn, 0xff) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn f(v: f32) -> Vec<u8> {
    v.to_bits().to_le_bytes().to_vec()
}

#[test]
fn spread_rotate_matches() {
    let vectors = [[1.0f32, 0.0, 0.0], [0.3, -0.4, 0.5]];
    let axes = [[0.0f32, 0.0, 1.0], [0.6, 0.8, 0.0]];
    for a in vectors {
        for b in axes {
            for index in [0u32, 1, 2, 3, 4, 0x8001, 0xdead_0005] {
                for flags in [0u32, 1, 2, 3] {
                    for mode in [1u32, 0, 2, 0x0001_0001] {
                        for scale in [0.0f32, 0.1, 1.0, -2.0] {
                            let mut w = world([0; 3]);
                            w.push((HALF, f(0.5)));
                            w.push((ONE, f(1.0)));
                            for (i, v) in a.iter().enumerate() {
                                w.push((VECTOR + 4 * i as u32, f(*v)));
                            }
                            for (i, v) in b.iter().enumerate() {
                                w.push((AXIS + 4 * i as u32, f(*v)));
                            }
                            let r = Regs { ecx: AXIS, edx: index, ..regs(VECTOR) };
                            let case = Case {
                                point: points::WEAPON_SPREAD_ROTATE.base,
                                writes: &w,
                                regs: r,
                                stack: &[mode, scale.to_bits(), flags],
                                stubs: &[],
                                watch: &[(VECTOR, 12)],
                            };
                            let name = format!("1055b0 {a:?} {b:?} {index:#x} {flags} {mode:#x} {scale}");
                            if !check(&name, &case, &spread_rotate_fn) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}
