//! `e4d90` and `188180` ([`sim_objects::biped::impact`]) against the lifted
//! bodies on one memory (`crate::lifted_diff`; needs `H2_XBE`, else each
//! test passes without running). Every guest callee is a stub; what a
//! callee would leave in the frame (the marker block, the positions, the
//! effect handles) is written into it first, on both sides, or by the
//! stubs' effects. The frames are compared where retail's locals lie.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};
use guest_layout::points;
use sim_objects::biped::impact::{self, EFFECTS_FRAME_BYTES, FALL_FRAME_BYTES, callee as a, global as g};

use crate::lifted_diff::{Answer, Case, STACK, Stub, check_masked};
use crate::sim_damage_appliers::callees::Rt;

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const DEF2: u32 = 0x0064_2800;
const NAMES: u32 = 0x0064_2c00;
const VEC1: u32 = 0x0064_3000;
const VEC2: u32 = 0x0064_3010;
const SOUND_AT: u32 = 0x0064_3020;
const POS: u32 = 0x0064_3030;
const OFFSET: u32 = 0x0064_3040;
const ROOT_REC: u32 = 0x0064_3100;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;
const TAG2: u32 = 0xe3e3_000a;
const NONE: u32 = u32::MAX;

type Writes = Vec<(u32, Vec<u8>)>;

fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn putf(w: &mut Writes, at: u32, v: f32) {
    put(w, at, v.to_bits());
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

async fn fall_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, kind, weight) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    impact::fall_impact(&mut rt, e.esp, e.edx, object, kind, weight).await;
    Ok(Ret::new(e.eax, 12))
}

fn fall_fn(cx: Cx) -> EntryFuture {
    Box::pin(fall_entry(cx))
}

async fn effects_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut args = [0u32; 8];
    for (i, a) in args.iter_mut().enumerate() {
        *a = cx.arg(i as u32)?;
    }
    let mut rt = Rt::new(&cx, e.esp);
    impact::impact_effects(&mut rt, e.esp, e.eax, e.ecx, args).await;
    Ok(Ret::new(e.eax, 32))
}

fn effects_fn(cx: Cx) -> EntryFuture {
    Box::pin(effects_entry(cx))
}

fn regs() -> Regs {
    Regs { eax: 0x77, ecx: 0x1234, edx: 2, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

fn answers(v: &[u32]) -> &'static [Answer] {
    Box::leak(v.iter().map(|&eax| Answer { eax, effect: None }).collect::<Vec<_>>().into_boxed_slice())
}

/// What one `e4d90` case varies.
#[derive(Clone)]
struct Fall {
    slot: u32,
    state: u8,
    effect: u32,
    count: u32,
    /// The marker lookup's `ax`.
    found: u32,
    flags: u8,
    parent: u32,
    tag_count: u32,
    swept: u32,
    leaf: u32,
    floats: [f32; 3],
}

impl Fall {
    fn base() -> Fall {
        Fall { slot: 2, state: 1, effect: 0x55, count: 4, found: 1, flags: 0, parent: NONE, tag_count: 2, swept: 1, leaf: 1, floats: [0.5, -0.25, 2.0] }
    }
}

fn fall_world(f: &Fall) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, BODY, TAG);
    w.push((BODY + 0x3dc, vec![f.state]));
    w.push((BODY + 0xc0, vec![f.flags]));
    put16(&mut w, BODY + 0x44c, 0x1234);
    put(&mut w, BODY + 0x14, f.parent);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    put(&mut w, TAGS + ((TAG2 & 0xffff) << 4) + 8, DEF2);
    put(&mut w, DEF + 0x58, f.effect);
    put(&mut w, DEF + 0x2f8, f.count);
    put(&mut w, DEF + 0x2fc, NAMES);
    put(&mut w, DEF + 0x38, TAG2);
    w.push((DEF + 0x1a, vec![0x42]));
    put(&mut w, DEF2 + 0x78, f.tag_count);
    for i in 0..8u32 {
        put(&mut w, NAMES + 4 * i, 0x0600_0000 + i);
    }
    putf(&mut w, g::K_LIFT, 0.125);
    putf(&mut w, g::K_OFFSET, 0.5);
    put(&mut w, g::OFFSET_VECTOR, VEC1);
    put(&mut w, g::FORWARD_VECTOR, VEC2);
    for i in 0..3u32 {
        putf(&mut w, VEC1 + 4 * i, f.floats[i as usize]);
        putf(&mut w, VEC2 + 4 * i, 1.0 - f.floats[i as usize]);
        putf(&mut w, ROOT_REC + 0x28 + 4 * i, 3.0 + i as f32);
    }
    // What the callees leave in the frame: the marker block's position,
    // the world position and its tail.
    let t = STACK - FALL_FRAME_BYTES;
    for i in 0..3u32 {
        putf(&mut w, t + 0x94 + 4 * i, 10.0 + i as f32);
        putf(&mut w, t + 0x10 + 4 * i, 20.0 + i as f32);
        putf(&mut w, t + 0x24 + 4 * i, 30.0 + i as f32);
    }
    put(&mut w, t + 0x1c, 0xdead_0000);
    put(&mut w, t + 0x58, 0xbeef_0000);
    w
}

fn check_fall(f: &Fall, what: &str) -> bool {
    let t = STACK - FALL_FRAME_BYTES;
    let w = fall_world(f);
    let stubs = [
        Stub { script: answers(&[f.found]), ..Stub::new(a::MARKER, 3, 12, 0) },
        Stub::new(a::WORLD_POSITION, 0, 0, 0),
        Stub::new(a::ROOT, 1, 4, ROOT_REC),
        Stub::new(a::LEAF, 1, 4, f.leaf),
        Stub::new(a::SWEEP, 6, 0x18, f.swept),
        Stub::new(a::EFFECTS, 8, 0x20, 0),
    ];
    let case = Case {
        point: 0x000e_4d90,
        writes: &w,
        regs: Regs { edx: f.slot, ..regs() },
        stack: &[OBJECT, 3, 0x3f80_0000],
        stubs: &stubs,
        watch: &[(t + 0x10, 0x94)],
    };
    check_masked(&format!("e4d90 {what}"), &case, &fall_fn, 0)
}

#[test]
fn the_typed_e4d90_matches_the_lifted_one_over_the_gates() {
    for state in [0u8, 1, 2] {
        for effect in [NONE, 0x55] {
            for slot in [0u32, 2, 4, 5, NONE] {
                for found in [0u32, 1, 0x1_0000, 0x1_0001] {
                    let f = Fall { state, effect, slot, found, ..Fall::base() };
                    if !check_fall(&f, &format!("state {state} effect {effect:#x} slot {slot:#x} found {found:#x}")) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_e4d90_matches_the_lifted_one_over_the_leaf_and_the_sweep() {
    for flags in [0u8, 0x40, 0xff, 0xbf] {
        for parent in [NONE, 0x1234] {
            for tag_count in [0u32, 1, 2, 0xffff_ffff] {
                for (swept, leaf) in [(0u32, 0u32), (1, 1), (0x100, 0x100), (1, 0)] {
                    for floats in [[0.5f32, -0.25, 2.0], [0.0, 0.0, 0.0], [f32::NAN, 1.0, 1.0]] {
                        let f = Fall { flags, parent, tag_count, swept, leaf, floats, ..Fall::base() };
                        if !check_fall(&f, &format!("flags {flags:#x} parent {parent:#x} count {tag_count:#x} swept {swept:#x} leaf {leaf:#x} floats {floats:?}")) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

fn check_effects(handles: [(u32, u32); 2], scale: u32, forward: u32, what: &str) -> bool {
    let t = STACK - EFFECTS_FRAME_BYTES;
    let mut w = Writes::new();
    putf(&mut w, g::K_SPREAD, 0.25);
    put16(&mut w, g::NO_SURFACE, 0xffff);
    put(&mut w, g::SOUND_VECTOR, SOUND_AT);
    for i in 0..3u32 {
        putf(&mut w, SOUND_AT + 4 * i, 5.0 + i as f32);
        putf(&mut w, POS + 4 * i, 1.0 + i as f32);
        putf(&mut w, 0x0064_3060 + 4 * i, 0.5 * (i as f32 + 1.0));
    }
    put(&mut w, OFFSET, 0x1111);
    put(&mut w, OFFSET + 4, 0x2222);
    let stubs = [
        Stub { effect: Some((t + handles[0].0, handles[0].1)), second: Some((t + handles[1].0, handles[1].1)), ..Stub::new(a::EFFECT_HANDLES, 12, 0x30, 0) },
        Stub::new(a::CHAIN_POINT, 3, 12, 0),
        Stub::new(a::SOUND_SCALE, 0, 0, scale),
        Stub::new(a::SOUND, 3, 12, 0),
    ];
    let case = Case {
        point: 0x0018_8180,
        writes: &w,
        regs: Regs { eax: POS, ecx: 0x0064_3060, ..regs() },
        stack: &[0x77, OBJECT, 3, 0x42, 0x1234, forward, OFFSET, 0x3f80_0000],
        stubs: &stubs,
        watch: &[(t + 0x10, 0x48)],
    };
    check_masked(&format!("188180 {what}"), &case, &effects_fn, 0)
}

#[test]
fn the_typed_188180_matches_the_lifted_one() {
    // The handles `1883e0` leaves: cells `+10`, `+14`, `+18` are effects,
    // `+28`, `+2c`, `+30` sounds.
    for (a0, a1) in [(0x10u32, 0x28u32), (0x14, 0x2c), (0x18, 0x30), (0x10, 0x14), (0x28, 0x2c)] {
        for h in [0u32, 0x55, 0xe400_0001] {
            for scale in [0u32, 0x3f80_0000, 0x7fc0_0000] {
                for forward in [0u32, 0x0064_3000] {
                    if !check_effects([(a0, h), (a1, h + 1)], scale, forward, &format!("cells {a0:#x} {a1:#x} handle {h:#x} scale {scale:#x} forward {forward:#x}")) {
                        return;
                    }
                }
            }
        }
    }
}
