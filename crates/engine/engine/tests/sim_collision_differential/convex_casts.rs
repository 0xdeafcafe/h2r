//! The convex primitives' ray casts in Rust
//! (`sim_collision_bridge::mopp::ray::callbacks`) against the lifted guest on
//! the IR interpreter: the sphere `0x002deda0`, the box `0x002fe550` and
//! the triangle `0x002fcc80` (each through Havok's or Halo's `phmo`
//! vtable), and `hkConvexSweepShape`'s `0x002dbe90` over any of them
//! (`convex_cast`). Random shapes and rays, every masked round-to-nearest
//! precision control, MXCSRs with PE clear, FTZ and DAZ and directed
//! rounding, and now and then a NaN, infinite, subnormal, huge or tiny
//! operand. Each case compares the out byte, the hit record (normal, key,
//! fraction; untouched on a miss), the MXCSR and the x87 exception flags.
use super::*;
use sim_collision_bridge::mopp::ray::callbacks::{Hit, box_cast, convex_cast, sphere_cast, triangle_cast};
use sim_collision::mopp::ray::Precision;
use sim_core::det::{Fp, X87};

const SHAPE: u32 = 0x0063_6000;
const SWEEP: u32 = 0x0063_6100;
const INPUT: u32 = 0x0063_6400;
const HIT: u32 = 0x0063_6500;
const OUT: u32 = 0x0063_6600;
const SWEEP_VT: u32 = 0x0041_22f0;
const SWEEP_CAST: u32 = 0x002d_be90;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Sphere,
    Box,
    Triangle,
}

impl Kind {
    fn cast(self) -> u32 {
        match self {
            Kind::Sphere => 0x002d_eda0,
            Kind::Box => 0x002f_e550,
            Kind::Triangle => 0x002f_cc80,
        }
    }

    /// Havok's vtable and Halo's `phmo` subclass's.
    fn vtables(self) -> [u32; 2] {
        match self {
            Kind::Sphere => [0x0045_5418, 0x0045_54c0],
            Kind::Box => [0x0045_5d88, 0x0045_5ef0],
            Kind::Triangle => [0x0045_5e78, 0x0045_6048],
        }
    }
}

/// Mostly eighths in `[-4, 4]`, sometimes an edge operand.
fn value(rng: &mut Rng) -> f32 {
    match rng.below(128) {
        0 => f32::NAN,
        1 => f32::INFINITY,
        2 => f32::NEG_INFINITY,
        3 => f32::from_bits((rng.next() & 0x807f_ffff) | 1),
        4 => 3.0e38,
        5 => 1.0e-30,
        6 => -0.0,
        7 => f32::from_bits(0x3f80_0000 + rng.below(0x100)),
        _ => (rng.below(65) as f32 - 32.0) / 8.0,
    }
}

fn positive(rng: &mut Rng) -> f32 {
    if rng.chance(24) { value(rng) } else { (1 + rng.below(16)) as f32 / 8.0 }
}

struct Case {
    kind: Kind,
    vt: u32,
    sweep: bool,
    /// The sphere's radius in `[0]`, the box's half extents, or the
    /// triangle's three vertices.
    shape: [[f32; 4]; 3],
    from: [f32; 4],
    to: [f32; 4],
    fraction: f32,
    control: u16,
    mxcsr: u32,
}

fn random_case(rng: &mut Rng, kind: Kind) -> Case {
    let w = |rng: &mut Rng| [0.0, 1.0][rng.below(2) as usize];
    let shape = match kind {
        Kind::Sphere => [[positive(rng), 0.0, 0.0, 0.0]; 3],
        Kind::Box => {
            let hw = if rng.chance(8) { value(rng) } else { 0.0 };
            [[positive(rng), positive(rng), positive(rng), hw]; 3]
        }
        Kind::Triangle => {
            let tw = w(rng);
            std::array::from_fn(|_| [value(rng), value(rng), value(rng), tw])
        }
    };
    // The point rays aim through: the origin, or the triangle's centroid.
    let centre: [f32; 3] = match kind {
        Kind::Triangle => std::array::from_fn(|k| (shape[0][k] + shape[1][k] + shape[2][k]) / 3.0),
        _ => [0.0; 3],
    };
    let fw = w(rng);
    let from = [value(rng), value(rng), value(rng), fw];
    let to = match rng.below(8) {
        0..=3 => {
            let s = [-1.0, -0.5, -2.0, -0.25][rng.below(4) as usize];
            std::array::from_fn(|k| if k == 3 { fw } else { centre[k] + (from[k] - centre[k]) * s })
        }
        4 => from,
        _ => [value(rng), value(rng), value(rng), fw],
    };
    Case {
        kind,
        vt: kind.vtables()[rng.below(2) as usize],
        sweep: rng.chance(4),
        shape,
        from,
        to,
        fraction: match rng.below(8) {
            0 => 0.5,
            1 => 0.0,
            2 => (1 + rng.below(15)) as f32 / 16.0,
            3 if rng.chance(4) => f32::NAN,
            _ => 1.0,
        },
        control: [0x027f, 0x027f, 0x007f, 0x037f][rng.below(4) as usize],
        mxcsr: [0x1fa0, 0x1fa0, 0x1f80, 0x9fe0, 0x3fa0, 0x5fa0][rng.below(6) as usize],
    }
}

fn setup<'a>(image: &'a [u8], case: &Case) -> (CpuAbi, Ram<'a>) {
    let mut m = fresh(image);
    m.word(SHAPE, case.vt);
    match case.kind {
        Kind::Sphere => m.float(SHAPE + 0x0c, case.shape[0][0]),
        Kind::Box => {
            for k in 0..4u32 {
                m.float(SHAPE + 0x10 + 4 * k, case.shape[0][k as usize]);
            }
        }
        Kind::Triangle => {
            for (i, v) in case.shape.iter().enumerate() {
                for k in 0..4u32 {
                    m.float(SHAPE + 0x10 * (i as u32 + 1) + 4 * k, v[k as usize]);
                }
            }
        }
    }
    m.word(SWEEP, SWEEP_VT);
    m.word(SWEEP + 0x30, SHAPE);
    for k in 0..4u32 {
        m.float(INPUT + 4 * k, case.from[k as usize]);
        m.float(INPUT + 0x10 + 4 * k, case.to[k as usize]);
    }
    m.store(HIT, &[0xa5; 0x20]);
    m.float(HIT + 0x14, case.fraction);
    m.store(OUT, &[0x77]);
    for (k, arg) in [OUT, INPUT, HIT].into_iter().enumerate() {
        m.word(STACK + 4 + 4 * k as u32, arg);
    }
    let mut c = CpuAbi {
        eax: 0x1234_5678,
        ecx: if case.sweep { SWEEP } else { SHAPE },
        edx: 0x2345_6789,
        ebx: 0x4567_89ab,
        esi: 0x1773_5566,
        edi: 0x6257_1918,
        ebp: STACK - 0x80,
        esp: STACK,
        eip: if case.sweep { SWEEP_CAST } else { case.kind.cast() },
        eflags: 0x293,
        mxcsr: case.mxcsr,
        ..CpuAbi::default()
    };
    (c.x87.control, c.x87.status, c.x87.tag) = (case.control, 0, 0xffff);
    (c, m)
}

fn bytes(m: &Ram<'_>, at: u32, n: usize) -> Vec<u8> {
    let mut b = vec![0; n];
    m.read(at, &mut b).unwrap();
    b
}

fn port(ram: &Ram<'_>, fp: &mut Fp, fpu: &X87, case: &Case) -> Result<Option<Hit>, String> {
    let fraction = case.fraction.to_bits();
    let hit = if case.sweep {
        let precision = Precision::from_control(case.control).unwrap();
        convex_cast(ram, fp, fpu, precision, SWEEP, INPUT, fraction, STACK)
    } else {
        match case.kind {
            Kind::Sphere => sphere_cast(ram, fp, fpu, SHAPE, INPUT),
            Kind::Box => box_cast(ram, fp, fpu, SHAPE, INPUT, fraction),
            Kind::Triangle => triangle_cast(ram, fp, fpu, SHAPE, INPUT, fraction),
        }
    };
    hit.map_err(|e| format!("{e:?}: {}", sim_collision::take_data_cause().unwrap_or_default()))
}

fn differential(kind: Kind, seed: u64) {
    with_oracle("convex cast differential test", |oracle, image| {
        for vt in kind.vtables() {
            assert_eq!(
                u32::from_le_bytes(image[(vt + 0x20) as usize..][..4].try_into().unwrap()),
                kind.cast(),
                "{kind:?}: vtable {vt:#x}'s vt[+0x20]"
            );
        }
        assert_eq!(u32::from_le_bytes(image[(SWEEP_VT + 0x20) as usize..][..4].try_into().unwrap()), SWEEP_CAST);
        const CASES: u32 = 6000;
        let (mut hits, mut misses, mut odd, mut swept, mut refused) = (0u32, 0u32, 0u32, 0u32, 0u32);
        for n in 0..CASES {
            let mut rng = Rng(seed ^ u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let case = random_case(&mut rng, kind);
            let label = format!(
                "{kind:?} case {n}: vt {:#x}, sweep {}, shape {:?}, {:?} to {:?}, fraction {}, control {:#x}, mxcsr {:#x}",
                case.vt, case.sweep, case.shape, case.from, case.to, case.fraction, case.control, case.mxcsr
            );
            let (cpu, ram) = setup(image, &case);
            let mut gm = ram.clone();
            let mut gc = ir_cpu(&cpu);
            oracle.run(&mut gc, &mut gm, cpu.eip);
            assert_eq!(gc.gpr[4], STACK + 0x10, "{label}: ret 0xc");

            let mut fp = Fp::guest(case.mxcsr);
            let fpu = X87::new(case.control);
            let hit = match port(&ram, &mut fp, &fpu, &case) {
                Ok(hit) => hit,
                // A box crossing that is NaN never enters, and retail hands
                // on the normal its stack held: a hit at fraction 0, key -1.
                Err(why) if kind == Kind::Box && why.contains("from no face") => {
                    assert_eq!(bytes(&gm, OUT, 1), [1], "{label}: {why}");
                    assert_eq!(bytes(&gm, HIT + 0x10, 8), [0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0], "{label}: {why}");
                    refused += 1;
                    continue;
                }
                Err(why) => panic!("{label}: {why}"),
            };
            assert!(fp.exact(), "{label}: the SSE model refused");
            assert_eq!(fp.mxcsr(), Some(gc.mxcsr), "{label}: MXCSR");
            assert_eq!(fpu.flags(), gc.x87.status & 0x3f, "{label}: x87 flags");
            let mut want = bytes(&ram, HIT, 0x18);
            match hit {
                Some(h) => {
                    hits += 1;
                    for (k, w) in h.normal.into_iter().chain([h.key, h.fraction]).enumerate() {
                        want[4 * k..4 * k + 4].copy_from_slice(&w.to_le_bytes());
                    }
                }
                None => misses += 1,
            }
            assert_eq!(bytes(&gm, OUT, 1), [u8::from(hit.is_some())], "{label}: out byte");
            assert_eq!(bytes(&gm, HIT, 0x18), want, "{label}: hit record");
            swept += u32::from(case.sweep);
            odd += u32::from(
                case.shape.iter().flatten().chain(&case.from).chain(&case.to).any(|v| !v.is_normal() && *v != 0.0),
            );
        }
        eprintln!(
            "{kind:?} cast: {hits} hits, {misses} misses, {refused} refused, {odd} with an edge operand, {swept} through the sweep, of {CASES}"
        );
        assert!(refused * 100 < CASES, "{kind:?} cast: {refused} refused");        assert!(hits * 10 > CASES && misses * 10 > CASES, "{kind:?} cast: {hits} hits, {misses} misses");
    });
}

#[test]
fn sphere_cast_matches_the_guest() {
    differential(Kind::Sphere, 0x452821e6_38d01377);
}

#[test]
fn box_cast_matches_the_guest() {
    differential(Kind::Box, 0xbe5466cf_34e90c6c);
}

#[test]
fn triangle_cast_matches_the_guest() {
    differential(Kind::Triangle, 0xc0ac29b7_c97c50dd);
}
