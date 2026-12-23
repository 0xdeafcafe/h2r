//! `cafc0` against the lifted body. Its callees (`b9dd0`, `e0dc0`, `11d090`,
//! `df380`, `30bf0`, `1697c0`, `b9ef0`, `b8d30`) are stubs; the locals the
//! callees read and write are compared with the vector.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::damage::guest::{ONE, ZERO};
use sim_objects::weapon_fire::eye::callee::{CHILD_POSITION, CROSS, CROUCH_FORCED, EYE_SHIFT, MARKER, NORMALIZE, QUERY};
use sim_objects::weapon_fire::eye::global::{BACK_OFF, HIT_SCALE, PULL};
use sim_objects::weapon_fire::eye::{DEFAULT_MARKER, FRAME};

const OUT: u32 = 0x0062_2000;
const TABLE: u32 = 0x0062_3000;
const OWNER_TABLE: u32 = 0x0062_3800;
/// The frame's lowest address.
const S: u32 = STACK - FRAME;

fn eye_fn(cx: Cx) -> EntryFuture {
    Box::pin(eye(cx))
}

fn fl(v: f32) -> Vec<u8> {
    v.to_bits().to_le_bytes().to_vec()
}

fn putf(w: &mut Writes, at: u32, v: f32) {
    w.push((at, fl(v)));
}

fn eye_regs() -> Regs {
    Regs { ecx: WEAPON, ..regs(OUT) }
}

/// A parent: the child's marker word, the parent's type, its record's name.
#[test]
fn child_matches() {
    for word in [0xffffu16, 0, 3, 0xfffe] {
        for ptype in [0u8, 1] {
            for name in [0u32, 0x1234_5678] {
                let mut w = world([0, 0, 0]);
                put(&mut w, body(1) + 0x14, PARENT);
                put16(&mut w, body(1) + 0x1fc, word);
                put8(&mut w, body(2) + 0xaa, ptype);
                put(&mut w, def(2) + 0x1cc, TABLE);
                let record = TABLE.wrapping_add((i32::from(word as i16) as u32).wrapping_mul(0xb0));
                put(&mut w, record + 0x60, name);
                put(&mut w, OUT, 0x3f80_0000);
                let stubs = [
                    Stub::new(CHILD_POSITION, 0, 0, 0),
                    Stub { effect: Some((S + 0xa4, 0x4000_0000)), second: Some((S + 0xa8, 0xc000_0000)), ..Stub::new(MARKER, 3, 12, 1) },
                ];
                let case = Case {
                    point: points::UNIT_EYE_POSITION.base,
                    writes: &w,
                    regs: eye_regs(),
                    stack: &[],
                    stubs: &stubs,
                    watch: &[(OUT, 12), (S + 0xa4, 12)],
                };
                let name = format!("cafc0 child {word:#x} {ptype} {name:#x}");
                if !check_masked(&name, &case, &eye_fn, 0) {
                    return;
                }
            }
        }
    }
}

/// A parentless object that is not a free biped: its owner's marker.
#[test]
fn seated_matches() {
    for (bit2, kind) in [(0x04u8, 0u8), (0, 1), (0x04, 2)] {
        for owner in [NONE, PARENT] {
            for word in [0xffffu16, 1, 4] {
                let mut w = world([0, 0, 0]);
                put(&mut w, body(1) + 0x14, NONE);
                put8(&mut w, body(1) + 0x10a, bit2);
                put8(&mut w, body(1) + 0xaa, kind);
                put(&mut w, body(1) + 0x24c, owner);
                put16(&mut w, body(2) + 0x1fc, word);
                put(&mut w, def(1) + 0x1cc, OWNER_TABLE);
                put(&mut w, 0x004e_3b44, TAGS);
                let record = OWNER_TABLE.wrapping_add((i32::from(word as i16) as u32).wrapping_mul(0xb0));
                put(&mut w, record + 8, 0x0abc_def0);
                let stubs = [Stub { effect: Some((S + 0xa4, 0x4000_0000)), second: Some((S + 0xac, 0x4040_0000)), ..Stub::new(MARKER, 3, 12, 1) }];
                let case = Case {
                    point: points::UNIT_EYE_POSITION.base,
                    writes: &w,
                    regs: eye_regs(),
                    stack: &[],
                    stubs: &stubs,
                    watch: &[(OUT, 12), (S + 0xa4, 12)],
                };
                let name = format!("cafc0 seated {bit2:#x} {kind} {owner:#x} {word:#x} {DEFAULT_MARKER:#x}");
                if !check_masked(&name, &case, &eye_fn, 0) {
                    return;
                }
            }
        }
    }
}

static HIT_THEN_HIT: [Answer; 2] = [
    Answer { eax: 1, effect: Some((S + 0x48, 0x3f00_0000)) },
    Answer { eax: 1, effect: Some((S + 0x48, 0x3f00_0000)) },
];
static HIT_THEN_MISS: [Answer; 2] = [Answer { eax: 1, effect: Some((S + 0x48, 0x3e80_0000)) }, ANSWER_NONE];
static MISS_THEN_HIT: [Answer; 2] = [Answer { eax: 0, effect: None }, Answer { eax: 1, effect: None }];
static MISS_THEN_MISS: [Answer; 1] = [ANSWER_NONE];

/// A free biped: the eye, the pull and the two queries.
#[test]
fn biped_matches() {
    let scripts: [&'static [Answer]; 4] = [&HIT_THEN_HIT, &HIT_THEN_MISS, &MISS_THEN_HIT, &MISS_THEN_MISS];
    for forced in [0u32, 1] {
        for length in [0.0f32, 2.0, f32::NAN] {
            for script in scripts {
                // The record's point (`+8`) lies before, on or beyond the eye.
                for (hit, delta) in [([1.0f32, 2.0, 3.0], 0.0f32), ([0.5, 0.25, -4.0], 1.0), ([9.0, 9.0, 9.0], -1.0)] {
                    let mut w = world([0, 0, 0]);
                    put(&mut w, body(1) + 0x14, NONE);
                    put8(&mut w, body(1) + 0x10a, 0);
                    put8(&mut w, body(1) + 0xaa, 0);
                    putf(&mut w, body(1) + 0x2c4, 0.75);
                    putf(&mut w, body(1) + 0xa0, 1.25);
                    putf(&mut w, def(1) + 0x218, 0.6);
                    putf(&mut w, def(1) + 0x21c, 0.3);
                    for (i, v) in [0.5f32, -1.5, 2.25].into_iter().enumerate() {
                        putf(&mut w, OUT + 4 * i as u32, v);
                        putf(&mut w, body(1) + 0x168 + 4 * i as u32, [0.1f32, 0.2, 0.9][i]);
                        putf(&mut w, S + 0x10 + 4 * i as u32, [0.7f32, 0.8, 0.2][i] + delta);
                        putf(&mut w, S + 0x34 + 4 * i as u32, [0.6f32, 0.0, 0.8][i]);
                        putf(&mut w, S + 0x4c + 4 * i as u32, hit[i]);
                    }
                    putf(&mut w, ONE, 1.0);
                    putf(&mut w, ZERO, 0.0);
                    putf(&mut w, PULL, 4.0);
                    putf(&mut w, HIT_SCALE, 0.5);
                    putf(&mut w, BACK_OFF, 0.0625);
                    putf(&mut w, S + 0x48, 0.25);
                    let stubs = [
                        Stub { effect: Some((OUT + 8, 0x4010_0000)), ..Stub::new(callee::WORLD_POSITION, 0, 0, 0) },
                        Stub::new(CROUCH_FORCED, 0, 0, forced),
                        Stub { effect: Some((S + 0x28, 0x3f00_0000)), ..Stub::new(CROSS, 0, 0, 0) },
                        Stub { effect: Some((S + 0x10, (0.7f32 + delta).to_bits())), ..Stub::new(EYE_SHIFT, 3, 12, 0) },
                        Stub { xmm0: length.to_bits(), ..Stub::new(NORMALIZE, 0, 0, 0) },
                        Stub { script, ..Stub::new(QUERY, 6, 24, 0) },
                    ];
                    let case = Case {
                        point: points::UNIT_EYE_POSITION.base,
                        writes: &w,
                        regs: eye_regs(),
                        stack: &[],
                        stubs: &stubs,
                        watch: &[(OUT, 12), (S + 0x10, 0x34), (S + 0x68, 2)],
                    };
                    let name = format!("cafc0 biped {forced} {length} {delta} {hit:?}");
                    if !check_masked(&name, &case, &eye_fn, 0) {
                        return;
                    }
                }
            }
        }
    }
}
