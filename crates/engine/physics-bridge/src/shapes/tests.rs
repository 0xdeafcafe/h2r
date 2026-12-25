use super::*;
use crate::callback_abi::GENERAL_PROTECTION;
use runtime::{CpuAbi, Guest, guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The image constants, then the heap.
const REGIONS: [(u32, usize); 4] = [
    (0x41_2000, 0x2000),
    (0x45_5000, 0x1000),
    (0x45_d000, 0x1000),
    HEAP,
];
const FS: u32 = 0x60_0100;
const SHAPE: u32 = 0x60_1000;
const RECORD: u32 = 0x60_3000;
const OUT: u32 = 0x60_4000;
const VTABLE: u32 = 0x60_5000;
const COLLECTOR_VTABLE: u32 = 0x60_5100;
const FLAG: u32 = 0x60_6200;
const CONTEXT: u32 = 0x60_6300;
const COLLECTOR: u32 = 0x60_6400;
const MOTION: u32 = 0x60_6600;
const DATA: u32 = 0x60_a000;
const VECTORS: u32 = 0x60_b000;
const IDS: u32 = 0x60_c000;
const SP: u32 = 0x60_f000;
/// The capsule cast's stack pointer once its frame is set up.
const CAPSULE_FRAME: u32 = 0x60_ef20;

const CAST: u32 = 0x30_0000;
const ADD_HIT: u32 = 0x30_0010;
const VIRTUALS: [(u32, u32); 2] = [(CAST, 0xc), (ADD_HIT, 8)];
const CASES: u32 = 240;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 6585);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc < end));
    }
}

/// Run one body from its entry over a heap holding `words`, and expect `#GP`
/// at `pc`.
fn expect_misaligned(entry: u32, words: &[(u32, u32)], pc: u32) {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    for &(at, value) in words {
        mem.set_u32(at, value).unwrap();
    }
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: SHAPE,
        ..CpuAbi::default()
    };
    let site = SITES.iter().find(|s| s.entry == entry).unwrap();
    let transfer = (site.run)(entry, &mut cpu, &mut mem).unwrap();
    assert!(matches!(transfer, GENERAL_PROTECTION), "{entry:#x}");
    assert_eq!(cpu.eip, pc, "{entry:#x}");
}

#[test]
fn a_misaligned_vector_load_is_a_general_protection_fault() {
    // The capsule loads its first end from its first argument.
    expect_misaligned(0x2d_e0a0, &[(SP + 4, VECTORS + 4)], 0x2d_e0c4);
}

#[test]
fn a_misaligned_vector_store_is_a_general_protection_fault() {
    // The sphere writes its collision sphere to its argument.
    expect_misaligned(0x2d_efb0, &[(SP + 4, OUT + 4)], 0x2d_efde);
}

type Put<'a> = &'a mut dyn FnMut(u32, u32);

/// A small float, in quarters between -2 and 2, so that ties happen.
fn small(seed: u32) -> u32 {
    let hash = seed.wrapping_mul(0x9e37_79b9).rotate_left(11) >> 7;
    (((hash % 17) as i32 - 8) as f32 * 0.25).to_bits()
}

fn pick<const N: usize>(values: [u32; N], k: u32) -> u32 {
    values[k as usize % N]
}

fn floats(at: u32, values: &[f32], put: Put) {
    for (i, value) in values.iter().enumerate() {
        put(at + i as u32 * 4, value.to_bits());
    }
}

/// The image constants the bodies read.
fn constants(put: Put) {
    for lane in 0..4 {
        put(0x41_2420 + lane * 4, 1.0f32.to_bits());
        put(0x41_24a0 + lane * 4, 0x8000_0000);
        put(0x45_5940 + lane * 4, 0x7fff_ffff);
    }
    // The eight corners' signs, twice.
    for corner in 0..8 {
        let sign = |bit: u32| if corner >> bit & 1 != 0 { -1.0 } else { 1.0 };
        let words = [sign(0), sign(1), sign(2), 0.0];
        floats(0x41_3460 + corner * 16, &words, put);
        floats(0x41_34e0 + corner * 16, &words, put);
    }
    for (at, value) in [
        (0x41_240c, 1e-7f32),
        (0x41_2430, 1e-6),
        (0x45_dbbc, 0.5),
        (0x45_dbc0, 1.0),
        (0x45_dbcc, -1.0),
        (0x45_dbd8, 0.0),
        (0x45_dc10, 4.0),
        (0x45_dd4c, 1e-6),
        (0x45_ddfc, -1e-3),
    ] {
        put(at, value.to_bits());
    }
}

/// A ray that enters, starts inside or misses a unit shape, and the fraction
/// already held by the hit.
fn ray(k: u32, put: Put) {
    let ends: [[f32; 4]; 2] = match k % 8 {
        0 => [[-3.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]],
        1 => [[0.0, 0.0, 0.0, 1.0], [3.0, 0.0, 0.0, 1.0]],
        2 => [[-3.0, 2.0, 0.0, 1.0], [3.0, 2.0, 0.0, 1.0]],
        3 => [[0.5, 3.0, 0.25, 1.0], [-0.5, -3.0, 0.0, 1.0]],
        4 => [[-3.0, -3.0, -3.0, 1.0], [-2.0, -2.0, -2.0, 1.0]],
        5 => [[2.0, 2.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]],
        6 => [[0.25, 0.0, 3.0, 1.0], [0.25, 0.0, -3.0, 1.0]],
        _ => [[-3.0, -0.5, 0.5, 1.0], [3.0, 0.5, -0.5, 1.0]],
    };
    floats(VECTORS, &ends[0], put);
    floats(VECTORS + 16, &ends[1], put);
    put(
        OUT + 0x14,
        pick([1.0f32.to_bits(), 0.25f32.to_bits()], k / 8),
    );
}

/// A triangle in the plane `z = 0` and a ray across, beside or along it.
fn triangle(k: u32, put: Put) {
    floats(SHAPE + 0x10, &[-1.0, -1.0, 0.0, 0.0], put);
    floats(SHAPE + 0x20, &[1.0, -1.0, 0.0, 0.0], put);
    floats(SHAPE + 0x30, &[0.0, 1.0, 0.0, 0.0], put);
    let at = |i: u32| (i % 7) as f32 * 0.5 - 1.5;
    let (x, y) = (at(k), at(k / 7));
    let [from, to] =
        [[-1.0, 1.0], [1.0, -1.0], [0.0, 1.0], [1.0, 0.0], [1.0, 2.0]][(k / 3 % 5) as usize];
    floats(VECTORS, &[x, y, from, 1.0], put);
    floats(VECTORS + 16, &[x, y, to, 1.0], put);
    put(
        OUT + 0x14,
        pick([1.0f32.to_bits(), 0.25f32.to_bits()], k / 8),
    );
}

/// A capsule along x, a ray towards it, and what its callees would have left
/// on the stack.
fn capsule(k: u32, put: Put) {
    put(SHAPE + 0xc, 0.5f32.to_bits());
    floats(SHAPE + 0x10, &[-1.0, 0.0, 0.0, 0.5], put);
    floats(SHAPE + 0x20, &[1.0, 0.0, 0.0, 0.5], put);
    let x = [-2.0f32, -1.25, -0.5, 0.0, 0.5, 1.25, 2.0][(k % 7) as usize];
    let y = [3.0f32, -3.0, 0.25][(k / 7 % 3) as usize];
    floats(VECTORS, &[x, y, 0.0, 1.0], put);
    floats(VECTORS + 16, &[x, -y, 0.0, 1.0], put);
    // The axis point nearest the start, and the ray's nearest parameter.
    floats(
        CAPSULE_FRAME + 0x30,
        &[x.clamp(-1.0, 1.0), 0.0, 0.0, 1.0],
        put,
    );
    floats(CAPSULE_FRAME + 0x18, &[(k / 3 % 6) as f32 * 0.25], put);
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut write = None;
    cpu.eax = match target {
        CAST => {
            write = Some((FLAG, k % 2));
            FLAG
        }
        // The squared distance between the ray and the capsule's axis.
        0x2d_ddf0 => {
            let distance = if k % 4 == 3 { 4.0f32 } else { 0.0 };
            write = Some((cpu.esp.wrapping_add(0x3c), distance.to_bits()));
            0x5500_0000 | k
        }
        // Growing the record's array raises its capacity.
        0x2d_91d0 => {
            write = Some((RECORD + 0xc, 64));
            0x5500_0000 | k
        }
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    write
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    cpu.x87.control = 0x37f;
    cpu.fs_base = FS;
    cpu.ecx = SHAPE;
    put(FS, u32::MAX);
    put(SP, HARNESS_EXIT);
    constants(put);
    for (i, at) in [SHAPE, RECORD, VECTORS, DATA].into_iter().enumerate() {
        for word in 0..0x24 {
            put(at + word * 4, small(k * 41 + i as u32 * 97 + word));
        }
    }

    let mut args = [RECORD, OUT, VECTORS, DATA, 0, 0, 0, 0, 0];
    match entry {
        0x2d_dd30 | 0x2f_cfd0 | 0x2f_e450 | 0x2d_ecf0 => args[..2].copy_from_slice(&[VECTORS, OUT]),
        0x2d_ddf0 => {
            // Every fourth pair of lines is parallel.
            let v = if k % 4 == 0 {
                VECTORS + 16
            } else {
                VECTORS + 48
            };
            args = [
                VECTORS,
                VECTORS + 16,
                VECTORS + 32,
                v,
                RECORD,
                RECORD + 4,
                RECORD + 8,
                OUT,
                OUT + 16,
            ];
        }
        0x2d_dfc0 => args[..4].copy_from_slice(&[VECTORS, VECTORS + 16, VECTORS + 32, OUT]),
        0x2d_e0a0 => args[..3].copy_from_slice(&[VECTORS, VECTORS + 16, small(k)]),
        0x2d_e0f0 | 0x2d_ed60 | 0x2f_cba0 | 0x2f_e420 => {
            args[..3].copy_from_slice(&[VECTORS, small(k), OUT]);
        }
        0x2f_c890 => {
            put(SHAPE + 0xc, pick([0, 1, 2, 3, 5, 7], k));
            args[..3].copy_from_slice(&[VECTORS, small(k), OUT]);
        }
        0x2d_e1b0 => {
            capsule(k, put);
            args[..3].copy_from_slice(&[FLAG, VECTORS, OUT]);
        }
        0x2d_ed10 => args[..3].copy_from_slice(&[IDS, k % 9, OUT]),
        0x2d_ed40 | 0x2d_efb0 | 0x2f_cc40 | 0x2f_e4f0 => args[0] = OUT,
        0x2d_eda0 | 0x2f_e550 => {
            ray(k, put);
            put(SHAPE + 0xc, 1.0f32.to_bits());
            floats(SHAPE + 0x10, &[1.0, 1.0, 1.0, 0.0], put);
            args[..3].copy_from_slice(&[FLAG, VECTORS, OUT]);
        }
        0x2d_ef90 => args[0] = small(k),
        0x2f_c670 => {
            ray(k, put);
            put(SHAPE + 0xc, pick([0, 1, 2, 3, 5, 7], k / 8));
            for n in 0..7 {
                let x = n as f32 * 0.5 - 1.0;
                floats(SHAPE + 0x10 + n * 16, &[x, 0.0, 0.0, 0.75], put);
            }
            args[..3].copy_from_slice(&[FLAG, VECTORS, OUT]);
        }
        0x2f_c820 => {
            put(SHAPE + 0xc, pick([0, 1, 2, 3, 5], k));
            put(RECORD + 4, DATA);
            put(RECORD + 8, 0);
            put(RECORD + 0xc, pick([0, 1, 2, 64], k / 5));
        }
        0x2f_c980 => {
            put(SHAPE, VTABLE);
            put(VTABLE + 0x20, CAST);
            put(COLLECTOR, COLLECTOR_VTABLE);
            put(COLLECTOR + 4, small(k));
            put(COLLECTOR_VTABLE, ADD_HIT);
            put(CONTEXT + 8, MOTION);
            for word in 0..0x14 {
                put(MOTION + word * 4, small(k + word));
            }
            args[..3].copy_from_slice(&[VECTORS, CONTEXT, COLLECTOR]);
        }
        0x2f_ca10 => {
            put(RECORD + 4, DATA);
            put(RECORD + 8, pick([0, 1, 2, 5, 7, u32::MAX], k));
        }
        0x2f_cc80 => {
            triangle(k, put);
            args[..3].copy_from_slice(&[FLAG, VECTORS, OUT]);
        }
        0x2f_e350 => args[..4].copy_from_slice(&[VECTORS, VECTORS + 64, small(k), OUT]),
        0x2f_e490 => {
            for pair in 0..4 {
                let id = |n: u32| (n * 3 + k) % 8;
                put(IDS + pair * 4, id(pair * 2) | id(pair * 2 + 1) << 16);
            }
            args[..3].copy_from_slice(&[IDS, k % 9, OUT]);
        }
        _ => {}
    }
    for (i, arg) in args.into_iter().enumerate() {
        put(SP + 4 + i as u32 * 4, arg);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_primitive_shape_method_matches_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: CASES,
            world,
            answer,
        },
    );
}
