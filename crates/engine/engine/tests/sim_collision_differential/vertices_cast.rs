//! `0x002fd5c0`, the convex vertices shape's ray cast (a `phmo`
//! polyhedron's, vtable `0x00456008`), in Rust
//! (`sim_collision_bridge::mopp::ray::callbacks::vertices_cast`) against the
//! lifted guest on the IR interpreter. Random plane sets and rays, every
//! masked round-to-nearest precision control, MXCSRs with PE clear, FTZ and
//! DAZ and directed rounding, and now and then a NaN, infinite, subnormal,
//! huge or tiny operand. Each case compares the out byte, the hit record
//! (normal, key, fraction; untouched on a miss), the MXCSR and the x87
//! exception flags.
use super::*;
use sim_collision_bridge::mopp::ray::callbacks::vertices_cast;
use sim_core::det::{Fp, X87};

const CAST: u32 = 0x002f_d5c0;
/// Halo's polyhedron vtable, whose `vt[+0x20]` is [`CAST`].
const POLYHEDRON_VT: u32 = 0x0045_6008;
const SHAPE: u32 = 0x0063_6000;
const PLANES: u32 = 0x0063_6100;
const INPUT: u32 = 0x0063_6400;
const HIT: u32 = 0x0063_6500;
const OUT: u32 = 0x0063_6600;
const MAX_PLANES: u32 = 24;

/// Mostly eighths in `[-4, 4]`, sometimes an edge operand.
fn value(rng: &mut Rng) -> f32 {
    match rng.below(96) {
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
    planes: Vec<[f32; 4]>,
    from: [f32; 4],
    to: [f32; 4],
    fraction: f32,
    control: u16,
    mxcsr: u32,
}

fn random_case(rng: &mut Rng) -> Case {
    let count = match rng.below(16) {
        0 => 0,
        1 => 1 + rng.below(MAX_PLANES),
        _ => 4 + rng.below(9),
    };
    let planes = (0..count)
        .map(|_| {
            let n = [(); 3].map(|_| (rng.below(17) as f32 - 8.0) / 8.0);
            let d = if rng.chance(24) { value(rng) } else { -(1.0 + rng.below(16) as f32 / 8.0) };
            [n[0], n[1], n[2], d]
        })
        .collect();
    let from: [f32; 4] = std::array::from_fn(|k| if k == 3 { [0.0, 1.0][rng.below(2) as usize] } else { value(rng) });
    let to = match rng.below(8) {
        // Through the origin, where the planes' cell is.
        0..=3 => {
            let s = [-1.0, -0.5, -2.0, -0.25][rng.below(4) as usize];
            [from[0] * s, from[1] * s, from[2] * s, from[3]]
        }
        4 => from,
        _ => std::array::from_fn(|k| if k == 3 { from[3] } else { value(rng) }),
    };
    Case {
        planes,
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
    m.word(SHAPE, POLYHEDRON_VT);
    m.word(SHAPE + 0xd4, PLANES);
    m.word(SHAPE + 0xd8, case.planes.len() as u32);
    for (i, p) in case.planes.iter().enumerate() {
        for (k, &v) in p.iter().enumerate() {
            m.float(PLANES + 16 * i as u32 + 4 * k as u32, v);
        }
    }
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
fn vertices_cast_matches_the_guest() {
    with_oracle("convex vertices cast differential test", |oracle, image| {
        assert_eq!(
            u32::from_le_bytes(image[(POLYHEDRON_VT + 0x20) as usize..][..4].try_into().unwrap()),
            CAST,
            "the polyhedron's vt[+0x20]"
        );
        const CASES: u32 = 6000;
        let (mut hits, mut misses, mut odd) = (0u32, 0u32, 0u32);
        for n in 0..CASES {
            let mut rng = Rng(0x243f_6a88_85a3_08d3 ^ u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let case = random_case(&mut rng);
            let label = format!(
                "case {n}: {} planes, {:?} to {:?}, fraction {}, control {:#x}, mxcsr {:#x}",
                case.planes.len(),
                case.from,
                case.to,
                case.fraction,
                case.control,
                case.mxcsr
            );
            let (cpu, ram) = setup(image, &case);
            let mut gm = ram.clone();
            let mut gc = ir_cpu(&cpu);
            oracle.run(&mut gc, &mut gm, CAST);
            assert_eq!(gc.gpr[4], STACK + 0x10, "{label}: ret 0xc");

            let mut fp = Fp::guest(case.mxcsr);
            let fpu = X87::new(case.control);
            let hit = vertices_cast(&ram, &mut fp, &fpu, SHAPE, INPUT, case.fraction.to_bits())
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
            odd += u32::from(case.planes.iter().flatten().chain(&case.from).chain(&case.to).any(|v| !v.is_normal() && *v != 0.0));
        }
        eprintln!("vertices cast: {hits} hits, {misses} misses, {odd} cases with an edge operand, of {CASES}");
        assert!(hits * 10 > CASES && misses * 10 > CASES, "vertices cast: {hits} hits, {misses} misses");
    });
}
