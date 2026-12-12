//! `0x002de1b0`, the capsule's ray cast (Halo's pill, vtable `0x00455500`),
//! in Rust (`sim_collision_bridge::mopp::ray::callbacks::capsule_cast_keyed`)
//! against the lifted guest on the IR interpreter, with the nested sphere
//! cast `0x002deda0` and the stack sphere's destructor (`0x000dc370`, whose
//! property-map lookup `0x002d7240` runs on half the end-cap casts). Random
//! capsules and rays, every masked round-to-nearest precision control,
//! MXCSRs with PE clear, FTZ and DAZ and directed rounding, and now and then
//! a NaN, infinite, subnormal, huge or tiny operand or a point capsule. Each
//! case compares the out byte, the hit record (normal, key, fraction;
//! untouched on a miss), the MXCSR and the x87 exception flags.
use super::*;
use sim_collision_bridge::mopp::ray::callbacks::{capsule_cast_keyed, sphere_key};
use sim_core::det::{Fp, X87};

const CAST: u32 = 0x002d_e1b0;
/// Halo's pill vtable, whose `vt[+0x20]` is [`CAST`].
const PILL_VT: u32 = 0x0045_5500;
const SHAPE: u32 = 0x0063_6000;
const INPUT: u32 = 0x0063_6400;
const HIT: u32 = 0x0063_6500;
const OUT: u32 = 0x0063_6600;
/// The property map `[0x0048011c]` points at, and its key table.
const PROPERTY_MAP: u32 = 0x0048_011c;
const MAP: u32 = 0x0063_6700;
const KEYS: u32 = 0x0063_6800;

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

struct Case {
    radius: f32,
    a: [f32; 4],
    b: [f32; 4],
    from: [f32; 4],
    to: [f32; 4],
    /// Unrelated keys in the property map.
    keys: u32,
    control: u16,
    mxcsr: u32,
}

fn point(rng: &mut Rng, w: f32) -> [f32; 4] {
    [value(rng), value(rng), value(rng), w]
}

fn random_case(rng: &mut Rng) -> Case {
    let w = [0.0, 1.0][rng.below(2) as usize];
    let a = point(rng, w);
    let b = match rng.below(8) {
        0 => a,
        1 => [a[0], a[1], a[2] + 1.0e-5, w],
        _ => point(rng, w),
    };
    let radius = match rng.below(24) {
        0 => value(rng),
        _ => (1 + rng.below(16)) as f32 / 8.0,
    };
    let fw = [0.0, 1.0][rng.below(2) as usize];
    let from = point(rng, fw);
    let to = match rng.below(8) {
        // Through the axis's midpoint and on.
        0..=3 => {
            let s = [-1.0, -0.5, -2.0, -3.0][rng.below(4) as usize];
            let m = |k: usize| (a[k] + b[k]) / 2.0;
            std::array::from_fn(|k| if k == 3 { from[3] } else { m(k) + (m(k) - from[k]) * -s })
        }
        4 => from,
        _ => point(rng, from[3]),
    };
    Case {
        radius,
        a,
        b,
        from,
        to,
        keys: if rng.chance(4) { 1 + rng.below(4) } else { 0 },
        control: [0x027f, 0x027f, 0x007f, 0x037f][rng.below(4) as usize],
        mxcsr: [0x1fa0, 0x1fa0, 0x1f80, 0x9fe0, 0x3fa0, 0x5fa0][rng.below(6) as usize],
    }
}

fn setup<'a>(image: &'a [u8], case: &Case) -> (CpuAbi, Ram<'a>) {
    let mut m = fresh(image);
    m.word(SHAPE, PILL_VT);
    m.float(SHAPE + 0x0c, case.radius);
    for k in 0..4u32 {
        m.float(SHAPE + 0x10 + 4 * k, case.a[k as usize]);
        m.float(SHAPE + 0x20 + 4 * k, case.b[k as usize]);
        m.float(INPUT + 4 * k, case.from[k as usize]);
        m.float(INPUT + 0x10 + 4 * k, case.to[k as usize]);
    }
    m.store(HIT, &[0xa5; 0x20]);
    m.store(OUT, &[0x77]);
    // An empty map of sixteen slots, or one holding keys that are not the
    // stack sphere's.
    m.word(PROPERTY_MAP, MAP);
    m.word(MAP + 8, KEYS);
    m.word(MAP + 0x0c, case.keys);
    m.word(MAP + 0x10, 15);
    m.store(KEYS, &[0; 64]);
    for i in 0..case.keys {
        m.word(KEYS + 4 * ((3 + 5 * i) & 15), 0x0010_0000 + 0x40 * i);
    }
    for (k, arg) in [OUT, INPUT, HIT].into_iter().enumerate() {
        m.word(STACK + 4 + 4 * k as u32, arg);
    }
    let mut c = CpuAbi {
        eax: 0x1234_5678,
        ecx: SHAPE,
        edx: 0x2345_6789,
        ebx: 0x4567_89ab,
        esi: 0x1773_5566,
        edi: 0x6257_1918,
        ebp: STACK - 0x80,
        esp: STACK,
        eip: CAST,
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

#[test]
fn capsule_cast_matches_the_guest() {
    with_oracle("capsule cast differential test", |oracle, image| {
        assert_eq!(
            u32::from_le_bytes(image[(PILL_VT + 0x20) as usize..][..4].try_into().unwrap()),
            CAST,
            "the pill's vt[+0x20]"
        );
        const CASES: u32 = 6000;
        let (mut hits, mut misses, mut odd) = (0u32, 0u32, 0u32);
        for n in 0..CASES {
            let mut rng = Rng(0x1319_8a2e_0370_7344 ^ u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let case = random_case(&mut rng);
            let label = format!(
                "case {n}: radius {}, axis {:?} to {:?}, ray {:?} to {:?}, {} keys, control {:#x}, mxcsr {:#x}",
                case.radius, case.a, case.b, case.from, case.to, case.keys, case.control, case.mxcsr
            );
            let (cpu, ram) = setup(image, &case);
            let mut gm = ram.clone();
            let mut gc = ir_cpu(&cpu);
            oracle.run(&mut gc, &mut gm, CAST);
            assert_eq!(gc.gpr[4], STACK + 0x10, "{label}: ret 0xc");

            let mut fp = Fp::guest(case.mxcsr);
            let fpu = X87::new(case.control);
            let hit = capsule_cast_keyed(&ram, &mut fp, &fpu, SHAPE, INPUT, Some(sphere_key(STACK)))
                .unwrap_or_else(|e| panic!("{label}: {e:?}"));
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
            odd += u32::from(
                [case.radius]
                    .iter()
                    .chain(&case.a)
                    .chain(&case.b)
                    .chain(&case.from)
                    .chain(&case.to)
                    .any(|v| !v.is_normal() && *v != 0.0),
            );
        }
        eprintln!("capsule cast: {hits} hits, {misses} misses, {odd} cases with an edge operand, of {CASES}");
        assert!(hits * 10 > CASES && misses * 10 > CASES, "capsule cast: {hits} hits, {misses} misses");
    });
}
