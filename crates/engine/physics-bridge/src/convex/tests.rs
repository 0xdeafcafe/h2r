use super::*;
use crate::callback_abi::GENERAL_PROTECTION;
use runtime::{CpuAbi, Guest, guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The image constants and the allocator global, then the heap.
const REGIONS: [(u32, usize); 4] = [
    (0x45_d000, 0x1000),
    (0x46_1000, 0x1000),
    (0x48_0000, 0x1000),
    HEAP,
];
const FS: u32 = 0x60_0100;
const SHAPE: u32 = 0x60_1000;
const CHILD: u32 = 0x60_2000;
const RECORD: u32 = 0x60_3000;
const OUT: u32 = 0x60_4000;
const VTABLE: u32 = 0x60_5000;
const COLLECTOR_VTABLE: u32 = 0x60_5100;
const ALLOCATOR: u32 = 0x60_6000;
const ALLOCATOR_VTABLE: u32 = 0x60_6100;
const FLAG: u32 = 0x60_6200;
const CONTEXT: u32 = 0x60_6300;
const BODY: u32 = 0x60_6400;
const MOTION: u32 = 0x60_6600;
const BLOCKS: u32 = 0x60_7000;
const PLANES: u32 = 0x60_8000;
const SOURCE: u32 = 0x60_9000;
const DATA: u32 = 0x60_a000;
const VECTORS: u32 = 0x60_b000;
const IDS: u32 = 0x60_c000;
const SP: u32 = 0x60_f000;

const DELETE: u32 = 0x30_0000;
const BOUNDS: u32 = 0x30_0010;
const CAST: u32 = 0x30_0020;
const COLLECT: u32 = 0x30_0030;
const SPHERE_INFO: u32 = 0x30_0040;
const SPHERES: u32 = 0x30_0050;
const SUPPORT: u32 = 0x30_0060;
const CONVERT: u32 = 0x30_0070;
const FIRST: u32 = 0x30_0080;
const WELDER: u32 = 0x30_0090;
const ADD_HIT: u32 = 0x30_00a0;
const ALLOCATE: u32 = 0x30_00b0;
const FREE: u32 = 0x30_00c0;
const VIRTUALS: [(u32, u32); 13] = [
    (DELETE, 4),
    (BOUNDS, 12),
    (CAST, 12),
    (COLLECT, 12),
    (SPHERE_INFO, 4),
    (SPHERES, 4),
    (SUPPORT, 8),
    (CONVERT, 12),
    (FIRST, 4),
    (WELDER, 4),
    (ADD_HIT, 8),
    (ALLOCATE, 8),
    (FREE, 12),
];
const CASES: u32 = 72;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3867);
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
fn expect_misaligned(entry: u32, ecx: u32, words: &[(u32, u32)], pc: u32) {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    for &(at, value) in words {
        mem.set_u32(at, value).unwrap();
    }
    let mut cpu = CpuAbi {
        esp: SP,
        ecx,
        ..CpuAbi::default()
    };
    let site = SITES.iter().find(|s| s.entry == entry).unwrap();
    let transfer = (site.run)(entry, &mut cpu, &mut mem).unwrap();
    assert!(matches!(transfer, GENERAL_PROTECTION), "{entry:#x}");
    assert_eq!(cpu.eip, pc, "{entry:#x}");
}

#[test]
fn a_misaligned_vector_load_is_a_general_protection_fault() {
    // The ray cast loads the ray's ends from its second argument.
    let words = [(SHAPE + 0xd8, 6), (SP + 8, VECTORS + 4), (SP + 0xc, OUT)];
    expect_misaligned(0x2f_d5c0, SHAPE, &words, 0x2f_d5ed);
}

#[test]
fn a_misaligned_vector_store_is_a_general_protection_fault() {
    // One vertex, written as a sphere to the buffer argument.
    let words = [(SHAPE + 0x30, BLOCKS), (SHAPE + 0xd0, 1), (SP + 4, OUT + 4)];
    expect_misaligned(0x2f_d730, SHAPE, &words, 0x2f_d83a);
}

/// A small float, in quarters between -2 and 2, so that ties happen.
fn small(seed: u32) -> u32 {
    let hash = seed.wrapping_mul(0x9e37_79b9).rotate_left(11) >> 7;
    (((hash % 17) as i32 - 8) as f32 * 0.25).to_bits()
}

fn pick<const N: usize>(values: [u32; N], k: u32) -> u32 {
    values[k as usize % N]
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut write = None;
    cpu.eax = match target {
        // Whether the dropped reference leaves the object alive, in AL.
        0x27_9740 => 0x100 | (k / 2) % 2,
        CAST => {
            write = Some((FLAG, k % 2));
            FLAG
        }
        ALLOCATE => DATA + 0x800,
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    write
}

/// Four blocks of vertices, `x y z` in lanes.
fn blocks(k: u32, put: &mut dyn FnMut(u32, u32)) {
    for word in 0..8 * 12 {
        put(BLOCKS + word * 4, small(k * 131 + word));
    }
}

fn vector(at: u32, seed: u32, put: &mut dyn FnMut(u32, u32)) {
    for lane in 0..4 {
        put(at + lane * 4, small(seed * 5 + lane));
    }
}

/// The unit cube, and a ray that enters, starts inside or misses it.
fn ray(k: u32, put: &mut dyn FnMut(u32, u32)) {
    for plane in 0..6 {
        let mut words = [0.0f32, 0.0, 0.0, -1.0];
        words[plane as usize / 2] = if plane % 2 == 0 { 1.0 } else { -1.0 };
        for (lane, word) in words.iter().enumerate() {
            put(PLANES + plane * 16 + lane as u32 * 4, word.to_bits());
        }
    }
    let ends: [[f32; 3]; 2] = match k % 6 {
        0 => [[-3.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
        1 => [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0]],
        2 => [[-3.0, 2.0, 0.0], [3.0, 2.0, 0.0]],
        3 => [[0.5, 3.0, 0.25], [-0.5, -3.0, 0.0]],
        4 => [[-3.0, -3.0, -3.0], [-2.0, -2.0, -2.0]],
        _ => [[2.0, 2.0, 0.0], [0.0, 0.0, 0.0]],
    };
    for (end, words) in ends.iter().enumerate() {
        for (lane, word) in words.iter().enumerate() {
            put(VECTORS + end as u32 * 16 + lane as u32 * 4, word.to_bits());
        }
        put(VECTORS + end as u32 * 16 + 12, 1.0f32.to_bits());
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    cpu.x87.control = 0x37f;
    cpu.fs_base = FS;
    cpu.ecx = SHAPE;
    put(FS, u32::MAX);
    put(SP, HARNESS_EXIT);
    put(0x45_dbd8, 0);
    put(0x45_dbf0, 0.05f32.to_bits());
    put(0x46_1eec, 0.05f32.to_bits());
    put(0x48_0118, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VTABLE);
    put(ALLOCATOR_VTABLE + 0x10, ALLOCATE);
    put(ALLOCATOR_VTABLE + 0x14, FREE);
    for (offset, target) in [
        (0, DELETE),
        (0x18, BOUNDS),
        (0x20, CAST),
        (0x24, COLLECT),
        (0x28, SPHERE_INFO),
        (0x2c, SPHERES),
        (0x30, SUPPORT),
        (0x34, CONVERT),
        (0x38, FIRST),
    ] {
        put(VTABLE + offset, target);
    }
    put(COLLECTOR_VTABLE, ADD_HIT);
    put(SHAPE, VTABLE);
    put(CHILD, VTABLE);
    put(SHAPE + 0xc, small(k + 3));

    let (mut first, mut second, mut third) = (RECORD, OUT, VECTORS);
    match entry {
        0x2d_bc40 => {
            put(SHAPE + 0x30, CHILD);
            // The class size, below a count of one or two.
            put(CHILD + 4, (1 + k % 2) << 16 | 0x20);
        }
        0x2d_bcc0 => put(SHAPE + 0x30, CHILD),
        0x2d_bcf0 => {
            vector(RECORD + 0xc, k, put);
            first = RECORD;
        }
        0x2d_bd30 | 0x2d_bef0 | 0x2d_bf00 => put(SHAPE + 0x30, CHILD),
        0x2d_bd40 => {
            put(SHAPE + 0x30, CHILD);
            vector(SHAPE + 0x10, k, put);
            vector(VECTORS, k + 1, put);
            vector(OUT, k + 2, put);
            first = VECTORS;
        }
        0x2d_bdb0 => {
            put(SHAPE + 0x30, CHILD);
            vector(SHAPE + 0x10, k, put);
            for n in 0..6 {
                vector(OUT + n * 16, k + n, put);
            }
            (first, second, third) = (IDS, pick([0, 1, 3, 6], k), OUT);
        }
        0x2d_be10 => {
            put(SHAPE + 0x30, CHILD);
            put(SHAPE + 0x34, if k % 3 == 0 { 0 } else { CONTEXT });
            put(CONTEXT + 8, if k % 3 == 1 { 0 } else { BODY });
            put(CONTEXT + 0x3c, MOTION);
            put(BODY + 0x150, small(k + 9));
            vector(MOTION + 0x40, k, put);
            vector(OUT, k + 1, put);
            vector(OUT + 16, k + 2, put);
            (second, third) = (small(k), OUT);
        }
        0x2d_be90 => put(SHAPE + 0x30, CHILD),
        0x2d_beb0 => {
            put(SHAPE + 0x30, CHILD);
            second = RECORD;
        }
        0x2d_bf10 => {
            put(RECORD + 8, CHILD);
            put(RECORD + 0xc, small(k));
            put(RECORD + 0x10, small(k + 1));
            put(CHILD + 4, pick([0x0001_0020, 0x7fff_0020, 0xffff_0020], k));
        }
        0x2d_bfc0 => {
            put(CHILD + 4, pick([0x0001_0020, 0x7fff_0020, 0xffff_0020], k));
            put(CHILD + 0xc, small(k));
            (first, second, third) = (CHILD, CONTEXT, small(k + 7));
        }
        0x2d_f0b0 => {
            vector(VECTORS, k, put);
            first = VECTORS;
        }
        0x2d_f110 => {
            put(RECORD + 8, OUT);
            for column in 0..3 {
                vector(OUT + 0x20 + column * 16, k + column, put);
            }
            put(CONTEXT, COLLECTOR_VTABLE);
            (second, third) = (RECORD, CONTEXT);
        }
        0x2d_f5d0 => {
            put(SHAPE + 0xc, CHILD);
            put(VTABLE + 0x18, WELDER);
        }
        0x2f_c080 => put(SHAPE + 0xc, CHILD),
        0x2f_c0a0 => {
            put(SHAPE + 0xc, CHILD);
            second = RECORD;
        }
        0x2f_d230 => {
            blocks(k, put);
            put(SHAPE + 0x30, BLOCKS);
            first = OUT;
        }
        0x2f_d260 => {
            blocks(k, put);
            put(SHAPE + 0x30, BLOCKS);
            put(SHAPE + 0x34, pick([0, 1, 2, 4, 7], k));
            vector(VECTORS, k + 17, put);
            (first, second) = (VECTORS, OUT);
        }
        0x2f_d430 => {
            blocks(k, put);
            put(SHAPE + 0x30, BLOCKS);
            for pair in 0..8 {
                let id = |n: u32| (n * 7 + k) % 32;
                put(IDS + pair * 4, id(pair * 2) | id(pair * 2 + 1) << 16);
            }
            (first, second, third) = (IDS, pick([0, 1, 3, 4, 5, 8, 9, 13], k), OUT);
        }
        0x2f_d5c0 => {
            ray(k, put);
            put(SHAPE + 0xd4, PLANES);
            put(SHAPE + 0xd8, if k % 12 == 11 { 0 } else { 6 });
            put(
                OUT + 0x14,
                pick([1.0f32.to_bits(), 0.25f32.to_bits()], k / 6),
            );
            (first, second, third) = (FLAG, VECTORS, OUT);
        }
        0x2f_d730 => {
            blocks(k, put);
            put(SHAPE + 0x30, BLOCKS);
            put(SHAPE + 0xd0, pick([0, 1, 2, 3, 4, 5, 6, 7, 8, 13], k));
            first = OUT;
        }
        0x2f_d8a0 => (first, second, third) = (VECTORS, small(k), OUT),
        0x2f_d8d0 => {
            blocks(k, put);
            put(SHAPE + 0x30, BLOCKS);
            put(SHAPE + 0xd0, pick([0, 1, 5, 9], k / 3));
            put(SHAPE + 0xd4, PLANES);
            put(SHAPE + 0xd8, pick([0, 1, 4, 6], k));
            for plane in 0..6 {
                vector(PLANES + plane * 16, k + plane, put);
            }
            put(RECORD + 8, DATA);
            put(RECORD + 0x10, pick([2, 64, 0x8000_0000], k / 2));
            put(RECORD + 0x14, DATA + 0x400);
            put(RECORD + 0x1c, pick([2, 0x8000_0000, 64], k));
        }
        0x2f_daa0 => {
            for word in 0..17 * 4 {
                put(SOURCE + word * 4, small(k + word));
            }
            put(SHAPE + 0x30, BLOCKS);
            put(SHAPE + 0x38, pick([0x8000_0000, 1, 64], k));
            let count = pick([0, 1, 3, 4, 5, 8, 11, 13, 17], k);
            (first, second, third) = (SOURCE, pick([12, 16], k / 9), count);
        }
        _ => {}
    }
    put(SP + 4, first);
    put(SP + 8, second);
    put(SP + 0xc, third);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_convex_shape_method_matches_retail_cpu_memory_and_calls() {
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
