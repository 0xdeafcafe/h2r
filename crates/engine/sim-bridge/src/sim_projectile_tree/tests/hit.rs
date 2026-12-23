//! `faa60` against the lifted body: every guest callee is a stub, and what a
//! callee would leave behind (the damage packet's surface and lift, the two
//! effect arrays) is written by the stub on both sides. The frame is
//! compared where retail's locals lie (`s + 10 .. s + 228`), with the two
//! bodies, the velocity, the point out, the velocity argument and the
//! generator's state.
//!
//! The first jump table (the row's word, `0xfbd04`) and the second (the
//! final word, `0xfbd20`) are each run over every word `0..=6` and the words
//! outside (`7`, `0x8000`, `0xffff`, `0x100`), for each record kind.

use super::ends::{DEF_AT, NONE, SEED_AT, TABLE_AT, TAG, object, put16, putf, tables};
use super::*;
use crate::lifted_diff::STACK;
use sim_objects::projectile_hit as strike;
use strike::{callee as a, global as g};

const REC_AT: u32 = 0x0063_3000;
const ROW_AT: u32 = 0x0063_3100;
const VEL_AT: u32 = 0x0063_3200;
const VARG_AT: u32 = 0x0063_3210;
const OUT_AT: u32 = 0x0063_3220;
const ODEF_AT: u32 = 0x0063_3800;
const LDEF_AT: u32 = 0x0063_3c00;
const LDATA_AT: u32 = 0x0063_3e00;
const OTHER_TAG: u32 = 0xe3e3_0012;
const LINK_TAG: u32 = 0xe3e3_0013;
const OBJECT2: u32 = 0xe200_0002;

/// What one `faa60` case varies.
#[derive(Clone)]
struct Hc {
    mode: u8,
    count: u32,
    // The record.
    kind: u32,
    hit_kind: u8,
    hit: u32,
    normal: [f32; 3],
    rec_flags: u8,
    material: u16,
    // The velocity and the velocity argument.
    vel: [f32; 3],
    varg: [f32; 3],
    // The definition.
    def_flags: u32,
    raise: f32,
    speed_min: f32,
    impact: u32,
    surface_effect: u32,
    notice: u32,
    // The body.
    body_flags: u32,
    word4: u32,
    strength: f32,
    falloff: [f32; 2],
    state: u16,
    owner: u32,
    link_d4: u32,
    // The object hit.
    power: f32,
    other_flags: u8,
    other_d4: u32,
    linked: bool,
    link_count: u32,
    // The row.
    chance: f32,
    words: [u16; 2],
    flags16: u16,
    ang: [f32; 2],
    spd: [f32; 2],
    mode_word: u16,
    cone: f32,
    spread: f32,
    damp: f32,
    tangent: f32,
    keep: f32,
    // What the stubs answer.
    angle: f32,
    length: f32,
    known: u32,
    set_b: Option<(u32, u32)>,
    set_a: Option<(u32, u32)>,
    seed: u32,
}

impl Hc {
    fn base() -> Hc {
        Hc {
            mode: 1,
            count: 1,
            kind: 4,
            hit_kind: 5,
            hit: OBJECT2,
            normal: [0.0, 0.0, -1.0],
            rec_flags: 8,
            material: 0x0033,
            vel: [1.0, 2.0, 3.0],
            varg: [0.5, -1.0, 2.0],
            def_flags: 0x30,
            raise: 0.0,
            speed_min: 0.5,
            impact: 0xe700_0001,
            surface_effect: 0xe700_0002,
            notice: 0xe700_0003,
            body_flags: 0,
            word4: 0,
            strength: 0.75,
            falloff: [0.1, 4.0],
            state: 0,
            owner: NONE,
            link_d4: NONE,
            power: 2.0,
            other_flags: 0,
            other_d4: NONE,
            linked: true,
            link_count: 1,
            chance: 1.0,
            words: [3, 2],
            flags16: 0,
            ang: [0.0, 0.0],
            spd: [0.0, 0.0],
            mode_word: 0,
            cone: 0.0,
            spread: 0.0,
            damp: 0.25,
            tangent: 0.5,
            keep: 0.125,
            angle: 0.75,
            length: 0.5,
            known: 1,
            set_b: None,
            set_a: None,
            seed: 0x1234_5678,
        }
    }

    /// The row's response word is `word`, whichever way the chance goes.
    fn word(mut self, word: u16) -> Hc {
        self.words = [word, word];
        self
    }
}

fn put3(w: &mut Writes, at: u32, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        putf(w, at + 4 * i as u32, x);
    }
}

fn hit_world(c: &Hc) -> Writes {
    let mut w = world(3, NONE, 0, 0, NONE);
    tables(&mut w, c.mode, 0);
    object(&mut w, 2, c.hit_kind);
    // The image's constants the typed side reads.
    putf(&mut w, 0x0045_dbdc, f32::from_bits(0x38d1_b717));
    putf(&mut w, g::RANDOM_SCALE, 1.0 / 65536.0);
    putf(&mut w, g::NEGATIVE_FIX, 4294967296.0);
    putf(&mut w, g::ANGLE_BIAS, 0.5);
    putf(&mut w, g::PUSH_OUT, 0.01);
    putf(&mut w, g::SPEED_LIMIT, 4.0);
    putf(&mut w, g::LIFT_LIMIT, 0.5);
    putf(&mut w, g::INTENSITY_SCALE, 2.0);
    putf(&mut w, g::DOT_LIMIT, 0.1);
    put(&mut w, SEED_AT, c.seed);
    put(&mut w, strike::global::RANDOM_STATE, SEED_AT);
    // The tags.
    put(&mut w, TABLE_AT + ((OTHER_TAG & 0xffff) << 4) + 8, ODEF_AT);
    put(&mut w, TABLE_AT + ((LINK_TAG & 0xffff) << 4) + 8, LDEF_AT);
    put(&mut w, ODEF_AT + 0x38, if c.linked { LINK_TAG } else { NONE });
    put(&mut w, LDEF_AT + 0x60, c.link_count);
    put(&mut w, LDEF_AT + 0x64, LDATA_AT);
    put16(&mut w, LDATA_AT + 0xcc, 0x0066);
    // The definition.
    put(&mut w, DEF_AT + 0xbc, c.def_flags);
    putf(&mut w, DEF_AT + 0xd8, c.raise);
    putf(&mut w, DEF_AT + 0xdc, c.speed_min);
    put(&mut w, DEF_AT + 0xec, c.notice);
    put8(&mut w, DEF_AT + 0x128, 0xc5);
    put(&mut w, DEF_AT + 0x144, c.surface_effect);
    put(&mut w, DEF_AT + 0x14c, c.impact);
    // The projectile.
    let b = body(1);
    put(&mut w, b, TAG);
    put(&mut w, b + 4, c.word4);
    put3(&mut w, b + 0x64, [0.5, 1.0, 1.5]);
    putf(&mut w, b + 0x168, c.falloff[0]);
    putf(&mut w, b + 0x170, c.falloff[1]);
    putf(&mut w, b + 0x188, c.strength);
    put16(&mut w, b + 0x1a8, 0x0abc);
    put(&mut w, b + 0xb8, c.owner);
    put(&mut w, b + 0xc4, 0x3333);
    put(&mut w, b + 0xc8, 0x4444);
    put16(&mut w, b + 0xc2, 0x5555);
    put(&mut w, b + 0xd4, c.link_d4);
    put(&mut w, b + 0x12c, c.body_flags);
    put16(&mut w, b + 0x130, c.state);
    // The object hit.
    let o = body(2);
    put(&mut w, o, OTHER_TAG);
    putf(&mut w, o + 0xf0, c.power);
    put8(&mut w, o + 0x10a, c.other_flags);
    put(&mut w, o + 0xd4, c.other_d4);
    // The record.
    put(&mut w, REC_AT, c.kind);
    put3(&mut w, REC_AT + 8, [1.0, 2.0, 3.0]);
    put(&mut w, REC_AT + 0x1c, 0x0a0a);
    put(&mut w, REC_AT + 0x20, 0x0b0b);
    put16(&mut w, REC_AT + 0x24, c.material);
    put3(&mut w, REC_AT + 0x28, c.normal);
    put(&mut w, REC_AT + 0x3c, 0x3c3c);
    put(&mut w, REC_AT + 0x40, c.hit);
    put16(&mut w, REC_AT + 0x44, 0x0044);
    put16(&mut w, REC_AT + 0x46, 0x0046);
    put(&mut w, REC_AT + 0x50, 0x5050);
    put8(&mut w, REC_AT + 0x58, c.rec_flags);
    put8(&mut w, REC_AT + 0x59, 0x59);
    put16(&mut w, REC_AT + 0x5a, 0x005a);
    // The row.
    put16(&mut w, ROW_AT + 0x02, c.words[0]);
    put16(&mut w, ROW_AT + 0x14, c.words[1]);
    put16(&mut w, ROW_AT + 0x16, c.flags16);
    putf(&mut w, ROW_AT + 0x18, c.chance);
    putf(&mut w, ROW_AT + 0x1c, c.ang[0]);
    putf(&mut w, ROW_AT + 0x20, c.ang[1]);
    putf(&mut w, ROW_AT + 0x24, c.spd[0]);
    putf(&mut w, ROW_AT + 0x28, c.spd[1]);
    put16(&mut w, ROW_AT + 0x34, c.mode_word);
    putf(&mut w, ROW_AT + 0x38, c.cone);
    putf(&mut w, ROW_AT + 0x3c, c.spread);
    putf(&mut w, ROW_AT + 0x48, c.damp);
    putf(&mut w, ROW_AT + 0x50, c.tangent);
    putf(&mut w, ROW_AT + 0x54, c.keep);
    // The vectors.
    put3(&mut w, VEL_AT, c.vel);
    put3(&mut w, VARG_AT, c.varg);
    put3(&mut w, OUT_AT, [9.0, 8.0, 7.0]);
    // What the callees leave in the frame: the packet's flags.
    let s = STACK - strike::FRAME_BYTES;
    put(&mut w, s + 0x64, 0x0100);
    w
}

fn hit_stubs(c: &Hc) -> Vec<Stub> {
    let s = STACK - strike::FRAME_BYTES;
    vec![
        Stub::new(a::MATERIAL_RESPONSE, 2, 8, ROW_AT),
        Stub::new(a::MATERIAL_KNOWN, 1, 4, c.known),
        Stub { xmm0: c.angle.to_bits(), ..Stub::new(a::ANGLE, 0, 0, 0) },
        Stub {
            effect: c.set_b.map(|(i, v)| (s + 0xf4 + 4 * i, v)),
            second: c.set_a.map(|(j, v)| (s + 0xe8 + 4 * j, v)),
            ..Stub::new(a::EFFECT_SET, 7, 28, 0)
        },
        Stub::new(a::FLIP, 0, 0, 0),
        Stub::new(a::CLOSE, 4, 16, 0),
        Stub::new(a::SURFACE_DAMAGE, 3, 12, 0),
        Stub::new(a::FACE, 0, 0, 0),
        Stub::new(a::NOTICE, 3, 12, 0),
        Stub { xmm0: c.length.to_bits(), ..Stub::new(a::NORMALIZE, 0, 0, 0) },
        Stub::new(a::CONE, 2, 8, 0),
        Stub::new(a::REPLICA, 1, 4, 0),
        Stub::new(a::RAISE_STATE, 0, 0, 0),
        Stub::new(a::NEW_DAMAGE_PACKET, 1, 4, 0),
        Stub {
            effect: Some((s + 0xdc, 0x0000_0033)),
            second: Some((s + 0xd8, 0.625f32.to_bits())),
            ..Stub::new(a::DAMAGE_OBJECT, 6, 24, 0)
        },
        Stub::new(a::COPY_DAMAGE_OWNER, 0, 0, 0),
        Stub::new(a::SOUND_SCALE, 0, 0, 0x3f80_0000),
        Stub::new(a::SPAWN, 1, 4, 0),
        Stub::new(a::SOUND_PLAY, 1, 4, 0),
        Stub::new(a::CHAIN_POINT, 1, 4, 0),
    ]
}

fn hit_fn(cx: Cx) -> EntryFuture {
    Box::pin(projectile_hit(cx))
}

fn run(c: &Hc, what: &str) -> bool {
    let w = hit_world(c);
    let stubs = hit_stubs(c);
    let s = STACK - strike::FRAME_BYTES;
    let case = Case {
        point: points::PROJECTILE_IMPACT.base,
        writes: &w,
        regs: Regs { eax: VEL_AT, ..regs(0x77, 0x5678) },
        stack: &[OBJECT, REC_AT, OUT_AT, VARG_AT, c.count],
        stubs: &stubs,
        watch: &[(s + 0x10, 0x218), (body(1), 0x200), (body(2), 0x200), (VEL_AT, 12), (VARG_AT, 12), (OUT_AT, 12), (SEED_AT, 4)],
    };
    check_masked(&format!("faa60 {what}"), &case, &hit_fn, 0)
}

/// Every word of both jump tables and past them, for each record kind: the
/// effect arrays are filled so the spawns, the sounds and the notice run.
#[test]
fn the_typed_hit_matches_the_lifted_one_over_both_jump_tables() {
    for word in [0u16, 1, 2, 3, 4, 5, 6, 7, 0x0100, 0x8000, 0xffff] {
        for kind in [4u32, 1, 3, 2, 0] {
            for (chance, tail) in [(1.0f32, false), (0.0, false), (0.5, true)] {
                let mut c = Hc::base().word(word);
                c.kind = kind;
                c.chance = chance;
                c.set_b = Some((1, 0xe900_0001));
                c.set_a = Some((2, 0xe910_0001));
                if tail {
                    c.words = [word, 5 - word.min(5)];
                }
                if !run(&c, &format!("word {word:#x} kind {kind} chance {chance}")) {
                    return;
                }
            }
        }
    }
}

/// The effect arrays, the dot's limit, the surface and the modes.
#[test]
fn the_typed_hit_matches_the_lifted_one_over_the_effects() {
    let sets = [None, Some((0u32, 0xe900_0001u32)), Some((1, 0xe900_0002)), Some((2, 0xe900_0003))];
    for set_b in sets {
        for set_a in sets {
            for normal in [[0.0f32, 0.0, -1.0], [0.0, 0.0, 1.0]] {
                for (surface_effect, material) in [(NONE, 0x0033u16), (0xe700_0002, 0xffff), (0xe700_0002, 0x0033)] {
                    for mode in [1u8, 4] {
                        for body_flags in [0u32, 0x10, 0x20] {
                            for word in [0u16, 1, 3] {
                                let mut c = Hc::base().word(word);
                                c.set_b = set_b;
                                c.set_a = set_a;
                                c.normal = normal;
                                c.surface_effect = surface_effect;
                                c.material = material;
                                c.mode = mode;
                                c.body_flags = body_flags;
                                c.link_d4 = if mode == 4 { 5 } else { NONE };
                                let what = format!("effects {set_b:?} {set_a:?} normal {normal:?} surface {surface_effect:#x} {material:#x} mode {mode} flags {body_flags:#x} word {word}");
                                if !run(&c, &what) {
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Whether the row accepts: the chance, the ranges, the unit flags.
#[test]
fn the_typed_hit_matches_the_lifted_one_over_the_acceptance() {
    for chance in [0.0f32, 0.5, 1.0, 2.0, f32::NAN] {
        for seed in [0u32, 0x7fff_0000, 0xffff_ffff] {
            for flags16 in [0u16, 1, 2, 3] {
                for hit_kind in [0u8, 5] {
                    for kind in [4u32, 1] {
                        let mut c = Hc::base();
                        c.chance = chance;
                        c.seed = seed;
                        c.flags16 = flags16;
                        c.hit_kind = hit_kind;
                        c.kind = kind;
                        c.words = [3, 6];
                        if !run(&c, &format!("accept chance {chance} seed {seed:#x} flags {flags16} hit kind {hit_kind} kind {kind}")) {
                            return;
                        }
                    }
                }
            }
        }
    }
    for ang in [[0.0f32, 0.0], [0.0, 1.0], [1.0, 0.5], [-1.0, 1.0], [f32::NAN, 1.0]] {
        for angle in [0.75f32, 5.0, f32::NAN] {
            for spd in [[0.0f32, 0.0], [0.0, 2.0], [4.0, 5.0], [1.0, f32::NAN]] {
                for cone in [0.0f32, 0.5] {
                    let mut c = Hc::base();
                    c.ang = ang;
                    c.angle = angle;
                    c.spd = spd;
                    c.cone = cone;
                    c.words = [3, 6];
                    if !run(&c, &format!("accept ranges {ang:?} angle {angle} speed {spd:?} cone {cone}")) {
                        return;
                    }
                }
            }
        }
    }
}

/// The stun mark and the packets, by mode and count.
#[test]
fn the_typed_hit_matches_the_lifted_one_over_the_damage() {
    for mode in [1u8, 2, 4, 5] {
        for count in [1u32, 2] {
            for kind in [4u32, 1, 3, 2, 0] {
                for def_flags in [0x30u32, 0x10, 0x20] {
                    for body_flags in [0u32, 0x2000] {
                        for other_d4 in [NONE, 5] {
                            for hit in [OBJECT2, NONE] {
                                for impact in [0xe700_0001u32, NONE] {
                                    let mut c = Hc::base();
                                    c.mode = mode;
                                    c.count = count;
                                    c.kind = kind;
                                    c.def_flags = def_flags;
                                    c.body_flags = body_flags;
                                    c.other_d4 = other_d4;
                                    c.hit = hit;
                                    c.impact = impact;
                                    c.link_d4 = other_d4;
                                    let what = format!(
                                        "damage mode {mode} count {count} kind {kind} def {def_flags:#x} body {body_flags:#x} d4 {other_d4:#x} hit {hit:#x} impact {impact:#x}"
                                    );
                                    if !run(&c, &what) {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Mode 4 takes the surface and the lift from the object hit.
    for power in [2.0f32, 0.0, f32::NAN, -1.0] {
        for other_flags in [0u8, 4] {
            for owner in [NONE, OBJECT2] {
                for linked in [true, false] {
                    for link_count in [1u32, 0, u32::MAX] {
                        let mut c = Hc::base();
                        c.mode = 4;
                        c.power = power;
                        c.other_flags = other_flags;
                        c.linked = linked;
                        c.link_count = link_count;
                        c.link_d4 = 5;
                        // The body's `+c8` is the marker; the owner of the
                        // hit is the body's `+b8`.
                        c.owner = owner;
                        let what = format!("mode 4 power {power} flags {other_flags} owner {owner:#x} linked {linked} count {link_count:#x}");
                        if !run(&c, &what) {
                            return;
                        }
                    }
                }
            }
        }
    }
    // The packet's surface and the distance fade.
    for known in [0u32, 1] {
        for falloff in [[0.1f32, 4.0], [0.0, 0.0], [1.0, 0.5], [0.1, f32::NAN]] {
            for strength in [0.75f32, 2.0, -1.0, f32::NAN] {
                let mut c = Hc::base();
                c.known = known;
                c.falloff = falloff;
                c.strength = strength;
                if !run(&c, &format!("packet known {known} falloff {falloff:?} strength {strength}")) {
                    return;
                }
            }
        }
    }
}

/// The response: the reflection, the spreads, the clamps, the rest.
#[test]
fn the_typed_hit_matches_the_lifted_one_over_the_response() {
    for word in [4u16, 5, 2, 3, 1] {
        for kind in [4u32, 2, 1] {
            for normal in [[0.0f32, 0.0, -1.0], [0.0, 0.0, 1.0], [0.6, 0.0, 0.8]] {
                for vel in [[1.0f32, 2.0, 3.0], [0.1, 0.1, 0.1], [0.0, 0.0, 0.0], [0.01, 0.0, 0.01]] {
                    for (cone, spread, length) in [(0.0f32, 0.0f32, 0.5f32), (0.5, 0.3, 0.5), (0.0, 0.3, 0.0), (0.0, 0.3, f32::NAN)] {
                        let mut c = Hc::base().word(word);
                        c.kind = kind;
                        c.normal = normal;
                        c.vel = vel;
                        c.cone = cone;
                        c.spread = spread;
                        c.length = length;
                        c.words = [word, word];
                        let what = format!("response word {word} kind {kind} normal {normal:?} vel {vel:?} cone {cone} spread {spread} length {length}");
                        if !run(&c, &what) {
                            return;
                        }
                    }
                }
            }
        }
    }
    // The rest: the owner, the hit, the raise, the state and the intensity.
    for hit in [NONE, OBJECT2, 0xe200_0003] {
        for owner in [NONE, OBJECT2] {
            for raise in [0.0f32, 1.0, -0.0] {
                for state in [0u16, 1, 2, 0xffff] {
                    for speed_min in [0.5f32, 5.0] {
                        for mode_word in [0u16, 1, 2] {
                            let mut c = Hc::base().word(2);
                            c.normal = [0.0, 0.0, 1.0];
                            c.vel = [0.1, 0.1, 0.1];
                            c.damp = 0.5;
                            c.hit = hit;
                            c.owner = owner;
                            c.raise = raise;
                            c.state = state;
                            c.speed_min = speed_min;
                            c.mode_word = mode_word;
                            let what = format!("rest hit {hit:#x} owner {owner:#x} raise {raise} state {state:#x} least {speed_min} intensity {mode_word}");
                            if !run(&c, &what) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}
