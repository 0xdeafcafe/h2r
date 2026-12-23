//! `f6060` and `f62f0` ([`sim_objects::vehicle_effects`]) against the lifted
//! bodies on one memory (`crate::lifted_diff`; needs `H2_XBE`, else each
//! test passes without running). Every guest callee is a stub; what a
//! callee would leave in the frame (the marker rows, the cone direction,
//! the sweep's record, the chain point's normal) is written into it first,
//! on both sides. The frames are compared where retail's locals lie; the
//! saved registers and the arguments pushed below are not the kernel's to
//! write.

use super::*;
use crate::lifted_diff::{Answer, Case, STACK, Stub, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};
use sim_objects::vehicle_effects::{TYPE3_FRAME_BYTES, TYPE4_FRAME_BYTES, callee as a, global as g};

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const SEED_OWNER: u32 = 0x0064_2c00;
const BASIS_AT: u32 = 0x0064_2c40;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;
const EFFECT: u32 = 0xe100_0044;
const NONE: u32 = u32::MAX;

#[test]
fn chain_point_passes_the_surface_normal_by_address() {
    let position = [1., 2., 3.];
    let ray = [0.6, 0., -0.8];
    let normal = [0., 0., 1.];
    let (words, call) = effect_chain(0x4000, 0x4100, position, ray, normal);
    assert_eq!(call.target, a::CHAIN_POINT);
    assert_eq!(call.eax, Some(0x4000));
    assert_eq!(call.ecx, Some(0x4100));
    assert_eq!(call.edx, Some(0x410c));
    assert_eq!(call.args, [0x4118]);
    assert_eq!(words.map(|v| v.map(f32::from_bits)), [position, ray, normal]);
}

type Writes = Vec<(u32, Vec<u8>)>;

fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn putf(w: &mut Writes, at: u32, v: f32) {
    put(w, at, v.to_bits());
}

async fn type3_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    vehicle_effects::type3(&mut rt, e.esp, object).await;
    Ok(Ret::new(e.eax, 4))
}

async fn type4_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    vehicle_effects::type4(&mut rt, e.esp, object).await;
    Ok(Ret::new(e.eax, 4))
}

fn type3_fn(cx: Cx) -> EntryFuture {
    Box::pin(type3_entry(cx))
}

fn type4_fn(cx: Cx) -> EntryFuture {
    Box::pin(type4_entry(cx))
}

/// What one case varies.
#[derive(Clone)]
struct Fx {
    /// The definition's `+2a0`.
    effect: u32,
    /// The debug byte `f62f0` tests.
    enabled: u8,
    /// The body's `+25c`, `+370` and `+374`.
    speed: f32,
    rates: [f32; 2],
    /// What the lookups answer in `eax`, first and second.
    counts: [u32; 2],
    /// What the sweeps answer in `eax`, call by call.
    sweeps: Vec<u32>,
    /// The sweep record's fraction, and the cone's direction, the axis
    /// of the rows and the chain point's normal.
    fraction: f32,
    cone: [f32; 3],
    axis: f32,
    normal: [f32; 3],
}

impl Fx {
    fn base() -> Fx {
        Fx {
            effect: EFFECT,
            enabled: 1,
            speed: 2.5,
            rates: [0.75, 1.5],
            counts: [2, 1],
            sweeps: vec![1, 1, 1],
            fraction: 0.25,
            cone: [0.5, -0.25, 0.75],
            axis: -0.5,
            normal: [0.25, 0.5, -0.75],
        }
    }
}

/// The frame's base `t` of each function (retail's `ESP` after its saved
/// registers) for the harness's entry stack.
fn base(frame: u32) -> u32 {
    ((STACK - 4) & !7) - frame
}

/// The tables, constants and pointers both functions read.
fn world(f: &Fx) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    let header = DATA_PTR + 12;
    put(&mut w, header + 8, BODY);
    put(&mut w, BODY, TAG);
    putf(&mut w, BODY + 0x25c, f.speed);
    putf(&mut w, BODY + 0x370, f.rates[0]);
    putf(&mut w, BODY + 0x374, f.rates[1]);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    put(&mut w, DEF + 0x2a0, f.effect);
    put(&mut w, g::RANDOM_STATE, SEED_OWNER);
    put(&mut w, g::FALLBACK_DIRECTION, BASIS_AT);
    w.push((g::ENABLED, vec![f.enabled]));
    putf(&mut w, 0x0045_dbc0, 1.0);
    putf(&mut w, 0x0045_dbd8, 0.0);
    putf(&mut w, g::RATE_SCALE, 0.5);
    putf(&mut w, g::RATE_OFFSET, 2.0);
    putf(&mut w, g::MEAN_SCALE, 0.25);
    w
}

/// The rows of a marker block at `rows`: each row's direction (`+3c`) and
/// position (`+60`).
fn rows(w: &mut Writes, rows: u32, axis: f32) {
    for k in 0..6u32 {
        let r = rows + 0x70 * k;
        for j in 0..3u32 {
            putf(w, r + 0x3c + 4 * j, if j == 2 { axis + 0.125 * k as f32 } else { 0.5 * (j + k) as f32 });
            putf(w, r + 0x60 + 4 * j, 4.0 + 1.5 * j as f32 - k as f32);
        }
    }
}

fn answers(eax: &[u32]) -> &'static [Answer] {
    Box::leak(eax.iter().map(|&eax| Answer { eax, effect: None }).collect::<Vec<_>>().into_boxed_slice())
}

fn stubs(f: &Fx, lookups: &[u32]) -> Vec<Stub> {
    vec![
        Stub { script: answers(lookups), ..Stub::new(a::FIND_MARKERS, 3, 12, 0) },
        Stub { script: answers(&f.sweeps), ..Stub::new(a::SWEEP, 6, 0x18, 0) },
        Stub::new(a::CONE, 2, 8, 0),
        Stub::new(a::NORMALISE, 0, 0, 0),
        Stub::new(a::CHAIN_POINT, 1, 4, 0),
        Stub::new(a::SPAWN, 1, 4, 0),
    ]
}

fn regs() -> Regs {
    Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

fn check3(f: &Fx, what: &str) -> bool {
    let t = base(TYPE3_FRAME_BYTES);
    let l = |o: u32| t + o;
    let mut w = world(f);
    rows(&mut w, l(0x1b0), f.axis);
    for (i, v) in f.cone.iter().enumerate() {
        putf(&mut w, l(0x18 + 4 * i as u32), *v);
    }
    putf(&mut w, l(0xac), f.fraction);
    for i in 0..3u32 {
        putf(&mut w, l(0xb0 + 4 * i), 3.0 - i as f32);
    }
    let stubs = stubs(f, &f.counts);
    let case = Case {
        point: 0x000f_6060,
        writes: &w,
        regs: regs(),
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &[(t + 12, TYPE3_FRAME_BYTES - 12)],
    };
    check_masked(&format!("f6060 {what}"), &case, &type3_fn, 0)
}

fn check4(f: &Fx, what: &str) -> bool {
    let t = base(TYPE4_FRAME_BYTES);
    let l = |o: u32| t + o;
    let mut w = world(f);
    rows(&mut w, l(0x1d8), f.axis);
    for (i, v) in f.cone.iter().enumerate() {
        putf(&mut w, l(0x24 + 4 * i as u32), *v);
    }
    putf(&mut w, l(0xb4), f.fraction);
    for i in 0..3u32 {
        putf(&mut w, l(0xb8 + 4 * i), 3.0 - i as f32);
        putf(&mut w, l(0xd8 + 4 * i), f.normal[i as usize]);
    }
    let stubs = stubs(f, &f.counts[..1]);
    let case = Case {
        point: 0x000f_62f0,
        writes: &w,
        regs: regs(),
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &[(t + 12, TYPE4_FRAME_BYTES - 12)],
    };
    check_masked(&format!("f62f0 {what}"), &case, &type4_fn, 0)
}

#[test]
fn the_typed_f6060_matches_the_lifted_one_over_the_lookups() {
    for effect in [NONE, EFFECT] {
        for counts in [[0u32, 0], [1, 0], [0, 2], [2, 1], [1, 3], [0xffff, 2], [0xffff, 0xfffe], [0x1_0002, 1], [0x10, 0x10], [3, 0x1_ffff]] {
            let f = Fx { effect, counts, sweeps: vec![1, 0, 1, 1, 1], ..Fx::base() };
            if !check3(&f, &format!("effect {effect:#x} counts {counts:x?}")) {
                return;
            }
        }
    }
}

#[test]
fn the_typed_f6060_matches_the_lifted_one_over_the_sweeps() {
    let reals = [0.0f32, 0.25, 1.0, -1.0, 8.0, f32::NAN, 1e-30];
    for sweeps in [vec![0u32], vec![1], vec![0x100], vec![0xff01], vec![1, 0, 0x100, 1], vec![0, 0, 0, 0]] {
        for fraction in reals {
            for rates in [[0.75f32, 1.5], [-1.0, 0.0], [f32::NAN, 2.0]] {
                let f = Fx { sweeps: sweeps.clone(), fraction, rates, counts: [2, 2], ..Fx::base() };
                if !check3(&f, &format!("sweeps {sweeps:x?} fraction {fraction} rates {rates:?}")) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_typed_f62f0_matches_the_lifted_one_over_the_gates() {
    for enabled in [0u8, 1, 0xff] {
        for effect in [NONE, EFFECT] {
            for speed in [0.0f32, -1.0, 2.5, f32::NAN] {
                let f = Fx { enabled, effect, speed, counts: [2, 0], ..Fx::base() };
                if !check4(&f, &format!("enabled {enabled} effect {effect:#x} speed {speed}")) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_typed_f62f0_matches_the_lifted_one_over_the_rows() {
    for counts in [[0u32, 0], [1, 0], [3, 0], [0xffff, 0], [0x8000, 0], [0x1_0002, 0], [5, 0]] {
        let f = Fx { counts, sweeps: vec![1, 0, 1, 0x100, 1], ..Fx::base() };
        if !check4(&f, &format!("counts {counts:x?}")) {
            return;
        }
    }
}

#[test]
fn the_typed_f62f0_matches_the_lifted_one_over_the_intensity() {
    let reals = [0.0f32, 0.25, 0.5, 1.0, 1.5, -0.5, f32::NAN];
    for fraction in reals {
        for axis in [-0.5f32, -2.0, 0.0, 0.75, f32::NAN] {
            for speed in [0.5f32, 2.0, 1e30] {
                let f = Fx { fraction, axis, speed, counts: [2, 0], sweeps: vec![1, 1], ..Fx::base() };
                if !check4(&f, &format!("fraction {fraction} axis {axis} speed {speed}")) {
                    return;
                }
            }
        }
    }
}
