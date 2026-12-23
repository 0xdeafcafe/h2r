//! `fc330`, `fcbc0` and `fcea0` against the lifted bodies: every guest
//! callee is a stub, and what a callee would leave in the frame (the
//! object's transform, the sweep's record, the packet's first word, the
//! sound slots) is written into it first, on both sides. The frames are
//! compared where retail's locals lie; saved registers and return addresses
//! are not the kernels' to write.

use super::*;
use crate::lifted_diff::STACK;
use guest_layout::entry::f80_from_f32;

const PARENT: u32 = 0xe200_0002;
const CHILD_A: u32 = 0xe200_0003;
const CHILD_B: u32 = 0xe200_0004;
pub(super) const TABLE_AT: u32 = 0x0063_2000;
pub(super) const DEF_AT: u32 = 0x0063_2400;
const MODE_AT: u32 = 0x0063_2800;
const CLOCK_AT: u32 = 0x0063_2840;
const ZERO_AT: u32 = 0x0063_2880;
const SOUND_AT: u32 = 0x0063_2890;
const UP_AT: u32 = 0x0063_28a0;
const SPAWN_AT: u32 = 0x0063_28b0;
pub(super) const SEED_AT: u32 = 0x0063_28c0;
const POS_AT: u32 = 0x0063_2900;
const FWD_AT: u32 = 0x0063_2910;
const VEC_AT: u32 = 0x0063_2920;
const EXTRA_AT: u32 = 0x0063_2930;
pub(super) const TAG: u32 = 0xe3e3_0009;
pub(super) const NONE: u32 = u32::MAX;

use sim_objects::projectile_detonate::{callee as a, global as g};

pub(super) fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

pub(super) fn putf(w: &mut Writes, at: u32, v: f32) {
    put(w, at, v.to_bits());
}

/// An object in slot `slot` of kind `kind`.
pub(super) fn object(w: &mut Writes, slot: u32, kind: u8) {
    let header = DATA_PTR + 12 * slot;
    put8(w, header + 3, kind);
    put(w, header + 8, body(slot));
}

/// The tables, constants and pointers every case reads.
pub(super) fn tables(w: &mut Writes, mode: u8, game_type: u32) {
    put(w, points::TAG_ENTRIES.base, TABLE_AT);
    put(w, TABLE_AT + ((TAG & 0xffff) << 4) + 8, DEF_AT);
    put(w, 0x004e_6948, MODE_AT);
    put8(w, MODE_AT + 0x0c, mode);
    put(w, MODE_AT + 8, game_type);
    put(w, g::CLOCK, CLOCK_AT);
    putf(w, CLOCK_AT + 4, 0.5);
    put(w, g::ZERO_VECTOR, ZERO_AT);
    put(w, g::SOUND_VECTOR, SOUND_AT);
    put(w, g::UP_VECTOR, UP_AT);
    put(w, g::SPAWN_VECTOR, SPAWN_AT);
    put(w, g::RANDOM_STATE, SEED_AT);
    for i in 0..3u32 {
        putf(w, ZERO_AT + 4 * i, 0.25 * i as f32);
        putf(w, SOUND_AT + 4 * i, 1.0 + i as f32);
        putf(w, UP_AT + 4 * i, 0.5 - i as f32);
        putf(w, SPAWN_AT + 4 * i, 2.0 * i as f32 - 1.0);
        putf(w, 0x0045_326c + 4 * i, 0.5 + i as f32);
    }
    put16(w, g::NO_SURFACE, 0xffff);
    putf(w, 0x0045_dbc0, 1.0);
    putf(w, 0x0045_dbd8, 0.0);
}

/// What one `fc330` case varies.
#[derive(Clone, Copy)]
struct Det {
    early: bool,
    body_flags: u32,
    flag: u32,
    mode: u8,
    game_type: u32,
    gather: bool,
    parent: bool,
    parent_flags: u8,
    parent_stop: u8,
    parent_link: u32,
    keep: u16,
    extra: u32,
    child_same: [bool; 2],
    child_flags: [u32; 2],
    sound: bool,
    attachment: u32,
    effects: bool,
    sweep: f32,
    latch: u8,
    hit: bool,
    surface: u16,
    time_left: f32,
}

impl Det {
    const BASE: Det = Det {
        early: false,
        body_flags: 0,
        flag: 1,
        mode: 1,
        game_type: 0,
        gather: true,
        parent: true,
        parent_flags: 0,
        parent_stop: 0,
        parent_link: NONE,
        keep: 1,
        extra: 2,
        child_same: [true, true],
        child_flags: [0, 0],
        sound: true,
        attachment: 0xe600_0001,
        effects: true,
        sweep: 1.5,
        latch: 0,
        hit: false,
        surface: 0x0033,
        time_left: 0.25,
    };
}

fn det_world(d: &Det) -> Writes {
    let mut w = world(3, NONE, 0, 0, NONE);
    tables(&mut w, d.mode, d.game_type);
    for slot in 2..5 {
        object(&mut w, slot, 3);
    }
    // The definition.
    let e = |v: u32| if d.effects { v } else { NONE };
    put(&mut w, DEF_AT + 0xbc, if d.gather { 8 } else { 0 });
    put16(&mut w, DEF_AT + 0xe4, 0x0007);
    put16(&mut w, DEF_AT + 0xe6, d.keep);
    put(&mut w, DEF_AT + 0xf4, e(0xe700_0001));
    put(&mut w, DEF_AT + 0xfc, e(0xe700_0002));
    put(&mut w, DEF_AT + 0x104, e(0xe700_0003));
    put(&mut w, DEF_AT + 0x10c, e(0xe700_0004));
    put(&mut w, DEF_AT + 0x114, e(0xe700_0005));
    put(&mut w, DEF_AT + 0x11c, e(0xe700_0006));
    put(&mut w, DEF_AT + 0x124, if d.sound { 0xe800_0001 } else { NONE });
    put8(&mut w, DEF_AT + 0x128, 0xc5);
    put(&mut w, DEF_AT + 0x130, e(0xe700_0007));
    putf(&mut w, DEF_AT + 0x134, d.sweep);
    put(&mut w, DEF_AT + 0x158, e(0xe700_0008));
    put(&mut w, DEF_AT + 0x160, e(0xe700_0009));
    // The object.
    let b = body(1);
    put(&mut w, b, TAG);
    put(&mut w, b + 0x14, if d.parent { PARENT } else { NONE });
    put(&mut w, b + 0x10, NONE);
    put(&mut w, b + 0x0c, if d.extra > 0 { CHILD_A } else { NONE });
    put(&mut w, b + 0x12c, d.body_flags | if d.early { 0x1000 } else { 0 });
    putf(&mut w, b + 0x188, 0.75);
    put16(&mut w, b + 0x132, d.surface);
    put8(&mut w, b + 0xc1, d.latch);
    put(&mut w, b + 0x28, 0x1111);
    put(&mut w, b + 0x2c, 0x2222);
    put(&mut w, b + 0x1a8, 0x0abc);
    for i in 0..3u32 {
        putf(&mut w, b + 0x64 + 4 * i, 1.0 + i as f32);
    }
    put(&mut w, b + 0xc4, 0x3333);
    put(&mut w, b + 0xc8, 0x4444);
    put16(&mut w, b + 0xc2, 0x5555);
    // The parent and the siblings.
    let p = body(2);
    put(&mut w, p + 0x10, OBJECT);
    put8(&mut w, p + 0x10a, d.parent_flags);
    put8(&mut w, p + 0xaa, d.parent_stop);
    put(&mut w, p + 0x13c, d.parent_link);
    for (i, (slot, next)) in [(3u32, CHILD_B), (4, NONE)].into_iter().enumerate() {
        let c = body(slot);
        put(&mut w, c, if d.child_same[i] { TAG } else { 0xe3e3_0001 });
        put(&mut w, c + 0x12c, d.child_flags[i]);
        put(&mut w, c + 0x0c, if d.extra > 1 { next } else { NONE });
        putf(&mut w, c + 0x158, 3.0 + i as f32);
        putf(&mut w, c + 0x160, 5.0 + i as f32);
    }
    // What the callees leave in the frame.
    let s = STACK - 0x194;
    for i in 0..3u32 {
        putf(&mut w, s + 0x3c + 4 * i, 10.0 + i as f32);
        putf(&mut w, s + 0x30 + 4 * i, 20.0 + i as f32);
        putf(&mut w, s + 0x1c + 4 * i, 30.0 + i as f32);
        putf(&mut w, s + 0x54 + 4 * i, 40.0 + i as f32);
        putf(&mut w, s + 0x130 + 4 * i, 50.0 + i as f32);
    }
    put16(&mut w, s + 0xa8, 0x0077);
    put(&mut w, s + 0x110, 0x0100);
    put(&mut w, s + 0xa0, 0x66);
    w
}

fn det_stubs(d: &Det) -> Vec<Stub> {
    vec![
        Stub { st0: Some(f80_from_f32(0.625)), ..Stub::new(a::RANDOM, 0, 0, 0) },
        Stub::new(a::WORLD_POSITION, 0, 0, 0),
        Stub::new(a::WORLD_BASIS, 0, 0, 0),
        Stub::new(a::DETACH, 0, 0, 0),
        Stub::new(a::PLACE, 3, 12, 0),
        Stub::new(a::CLEAR_PATH, 1, 4, 0),
        Stub::new(a::COPY_DAMAGE_OWNER, 0, 0, 0),
        Stub::new(a::SOUND_SCALE, 0, 0, 0x3f80_0000),
        Stub::new(a::PLAY_SOUND_AT, 1, 4, 0),
        Stub::new(a::ATTACHED_EFFECT, 0, 0, d.attachment),
        Stub::new(a::UPDATE_EFFECT, 2, 8, 0),
        Stub::new(a::NEW_DAMAGE_PACKET, 1, 4, 0),
        Stub::new(a::DAMAGE_OBJECT, 6, 24, 0),
        Stub::new(a::DAMAGE_AREA, 2, 8, 0),
        Stub::new(a::GROUND_SWEEP, 6, 24, u32::from(d.hit)),
        Stub::new(a::NOTICE, 3, 12, 0),
        Stub::new(a::ROOT_LOCATION, 0, 0, 0),
        Stub::new(a::END_OBJECT, 1, 4, 0),
        Stub::new(a::AI_NOISE, 5, 20, 0),
        Stub::new(a::LOCATION, 0, 0, 0),
        Stub::new(a::MATERIAL_SLOTS, 6, 24, 0),
        Stub::new(a::CHAIN_POINT, 1, 4, 0),
        Stub::new(a::SPAWN, 1, 4, 0),
        Stub::new(a::SOUND_PLAY, 1, 4, 0),
    ]
}

fn detonation_fn(cx: Cx) -> EntryFuture {
    Box::pin(detonation(cx))
}

fn det_check(d: &Det, what: &str) -> bool {
    let w = det_world(d);
    let stubs = det_stubs(d);
    let s = STACK - 0x194;
    let case = Case {
        point: points::PROJECTILE_DETONATE.base,
        writes: &w,
        regs: regs(0x77, 0x5678),
        stack: &[OBJECT, d.flag, d.time_left.to_bits()],
        stubs: &stubs,
        // The frame's locals, but for the word at `+0x48`: retail keeps the
        // object's slot offset (`slot * 12`) there to reload the body by,
        // which no callee reads and the typed kernel holds in a variable.
        watch: &[(s + 0x10, 0x38), (s + 0x4c, 0x148), (body(1), 0x200), (body(2), 0x200), (body(3), 0x200), (body(4), 0x200)],
    };
    check_masked(&format!("fc330 {what}"), &case, &detonation_fn, 0)
}

#[test]
fn the_typed_detonation_matches_the_lifted_one_over_the_object() {
    let cases: [(&str, Det); 14] = [
        ("base", Det::BASE),
        ("done", Det { early: true, ..Det::BASE }),
        ("flag off", Det { flag: 0, ..Det::BASE }),
        ("flagged", Det { body_flags: 0x400, ..Det::BASE }),
        ("flagged, no flag byte", Det { body_flags: 0x400, flag: 0x100, ..Det::BASE }),
        ("spawned", Det { body_flags: 0x200, ..Det::BASE }),
        ("held", Det { body_flags: 0x40, ..Det::BASE }),
        ("mode 4", Det { mode: 4, ..Det::BASE }),
        ("mode 2", Det { mode: 2, ..Det::BASE }),
        ("mode 3", Det { mode: 3, ..Det::BASE }),
        ("no sound", Det { sound: false, ..Det::BASE }),
        ("no attachment", Det { attachment: NONE, ..Det::BASE }),
        ("no effects", Det { effects: false, ..Det::BASE }),
        ("late", Det { time_left: 0.0, ..Det::BASE }),
    ];
    for (what, d) in cases {
        if !det_check(&d, what) {
            return;
        }
    }
}

#[test]
fn the_typed_detonation_matches_the_lifted_one_over_the_sweep() {
    for sweep in [0.0f32, -0.0, 1.5, f32::NAN] {
        for hit in [false, true] {
            for parent in [false, true] {
                for latch in [0u8, 1] {
                    for surface in [0xffffu16, 0x33] {
                        for effects in [true, false] {
                            let d = Det { sweep, hit, parent, latch, surface, effects, gather: false, ..Det::BASE };
                            let what = format!("sweep {sweep} hit {hit} parent {parent} latch {latch} surface {surface:#x} effects {effects}");
                            if !det_check(&d, &what) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_detonation_matches_the_lifted_one_over_the_gathered_children() {
    for keep in [0u16, 1, 2, 3, 0x8000] {
        for extra in [0u32, 1, 2] {
            for child_same in [[true, true], [false, true], [true, false], [false, false]] {
                for child_flags in [[0u32, 0], [0x40, 0], [0, 0x40]] {
                    for (parent_flags, parent_stop, parent_link, game_type) in
                        [(0u8, 0u8, NONE, 0u32), (4, 0, NONE, 0), (0, 1, NONE, 0), (0, 0, 5, 1), (0, 0, 5, 2)]
                    {
                        let d = Det { keep, extra, child_same, child_flags, parent_flags, parent_stop, parent_link, game_type, ..Det::BASE };
                        let what = format!(
                            "keep {keep} extra {extra} same {child_same:?} flags {child_flags:?} parent {parent_flags} {parent_stop} {parent_link:#x} type {game_type}"
                        );
                        if !det_check(&d, &what) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

// fcbc0.

fn spawn_effect_fn(cx: Cx) -> EntryFuture {
    Box::pin(spawn_effect(cx))
}

#[test]
fn the_typed_effect_spawn_matches_the_lifted_one() {
    let t = STACK - detonate::SPAWN_FRAME_BYTES;
    for vector in [0u32, VEC_AT] {
        for (flag_a, flag_b) in [(0u32, 0u32), (1, 0), (0, 1), (0x100, 0x100), (0x1_0001, 0)] {
            for effects in [true, false] {
                let mut w = det_world(&Det { effects, ..Det::BASE });
                for i in 0..3u32 {
                    putf(&mut w, POS_AT + 4 * i, 1.5 + i as f32);
                    putf(&mut w, FWD_AT + 4 * i, -0.5 * i as f32);
                    putf(&mut w, VEC_AT + 4 * i, 9.0 + i as f32);
                }
                let stubs = [Stub::new(a::SPAWN, 1, 4, 0)];
                let case = Case {
                    point: points::PROJECTILE_SPAWN_EFFECT.base,
                    writes: &w,
                    regs: Regs { eax: POS_AT, ecx: FWD_AT, edx: TAG, esi: vector, ..regs(0x77, 0x5678) },
                    stack: &[flag_a, flag_b],
                    stubs: &stubs,
                    watch: &[(t + 8, 0xd0)],
                };
                let name = format!("fcbc0 vector {vector:#x} flags {flag_a:#x} {flag_b:#x} effects {effects}");
                if !check_masked(&name, &case, &spawn_effect_fn, 0) {
                    return;
                }
            }
        }
    }
}

// fcea0.

fn spawn_sounds_fn(cx: Cx) -> EntryFuture {
    Box::pin(spawn_sounds(cx))
}

#[test]
fn the_typed_sound_spawn_matches_the_lifted_one() {
    // `push ebp; and esp, -8; sub esp, 154h`; three saved registers.
    let t = ((STACK - 4) & !7) - detonate::SOUNDS_FRAME_BYTES;
    let slots = [[NONE; 6], [1, 2, 3, 4, 5, 6], [NONE, 2, NONE, 4, NONE, 6], [1, NONE, 3, NONE, 5, NONE]];
    for slot in slots {
        for vector in [0u32, VEC_AT] {
            let mut w = det_world(&Det::BASE);
            for i in 0..3u32 {
                putf(&mut w, POS_AT + 4 * i, 1.5 + i as f32);
                putf(&mut w, FWD_AT + 4 * i, -0.5 * i as f32);
                putf(&mut w, VEC_AT + 4 * i, 9.0 + i as f32);
            }
            // What `fd740` and `11bed0` leave: the six slots, the location.
            for (i, v) in slot.into_iter().enumerate() {
                put(&mut w, t + 0x7c + 4 * i as u32, v);
            }
            put(&mut w, t + 0x10, 0x1234);
            put(&mut w, t + 0x14, 0x5678);
            let stubs = [
                Stub::new(a::LOCATION, 0, 0, 0),
                Stub::new(a::MATERIAL_SLOTS, 6, 24, 0),
                Stub::new(a::CHAIN_POINT, 1, 4, 0),
                Stub::new(a::SPAWN, 1, 4, 0),
                Stub::new(a::SOUND_SCALE, 0, 0, 0x3f00_0000),
                Stub::new(a::SOUND_PLAY, 1, 4, 0),
            ];
            let case = Case {
                point: points::PROJECTILE_SPAWN_SOUNDS.base,
                writes: &w,
                regs: Regs { eax: TAG, ..regs(0x77, 0x5678) },
                stack: &[POS_AT, FWD_AT, vector, 0x3_0005, EXTRA_AT],
                stubs: &stubs,
                watch: &[(t + 0x10, 0x150)],
            };
            let name = format!("fcea0 slots {slot:?} vector {vector:#x}");
            if !check_masked(&name, &case, &spawn_sounds_fn, 0) {
                return;
            }
        }
    }
}
