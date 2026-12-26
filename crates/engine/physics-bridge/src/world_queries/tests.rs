use super::*;
use runtime::{guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The allocator global and the heap.
const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), HEAP];
const SP: u32 = 0x60_f000;
const CASES: u32 = 64;

const FS: u32 = 0x60_0100;
/// Every shape, record and table is 16-byte aligned.
const THIS: u32 = 0x60_1000;
const CHILD: u32 = 0x60_1100;
const INNER: u32 = 0x60_1200;
const CHILD_VT: u32 = 0x60_1300;
const ALLOCATOR: u32 = 0x60_1400;
const ALLOCATOR_VT: u32 = 0x60_1500;
const A: u32 = 0x60_2000;
const B: u32 = 0x60_2200;
const C: u32 = 0x60_2400;
const P: u32 = 0x60_2600;
const BLOCK: u32 = 0x60_3000;

const DELETE: u32 = 0x30_0000;
const ALLOCATE: u32 = 0x30_0010;
const PROJECT: u32 = 0x30_0020;
const BOUNDS: u32 = 0x30_0030;
const RAY: u32 = 0x30_0040;
const COLLECT: u32 = 0x30_0050;
const VIRTUALS: [(u32, u32); 6] = [
    (DELETE, 4),
    (ALLOCATE, 8),
    (PROJECT, 4),
    (BOUNDS, 0xc),
    (RAY, 0xc),
    (COLLECT, 0xc),
];

type Put<'a> = &'a mut dyn FnMut(u32, u32);

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let out = cpu.edx;
    cpu.eax = 0x5500_0000 | k;
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    match target {
        ALLOCATE => cpu.eax = if k % 3 == 0 { 0 } else { BLOCK },
        PROJECT => {
            x87::abi::ld_f32(&mut cpu.x87, (0.3 + k as f32).to_bits());
        }
        // The child's ray writes its hit flag first in the result.
        RAY if out >= HEAP.0 && out < SP + 0x200 => return Some((out, k & 1)),
        _ => {}
    }
    None
}

/// Sixteen floats that round when multiplied and summed.
fn floats(at: u32, k: u32, put: Put) {
    for i in 0..16 {
        let value = (i as f32 - 7.0) * 0.3 + (k % 7) as f32 * 0.1 + 1.0 / 3.0;
        put(at + 4 * i, value.to_bits());
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    put(SP, HARNESS_EXIT);
    cpu.fs_base = FS;
    cpu.ecx = THIS;
    put(FS, 0x1234_0000 | k);
    // A count of one reaches zero when dropped.
    let count = [1, 2, 0, 0x8000][(k % 4) as usize] << 16;
    for shape in [CHILD, INNER] {
        put(shape, CHILD_VT);
        put(shape + 4, count);
    }
    for (slot, target) in [
        (0, DELETE),
        (0x18, BOUNDS),
        (0x1c, PROJECT),
        (0x20, RAY),
        (0x24, COLLECT),
    ] {
        put(CHILD_VT + slot, target);
    }
    put(MEMORY, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VT);
    put(ALLOCATOR_VT + 0x10, ALLOCATE);
    floats(THIS + 0x10, k, put);
    floats(THIS + 0x40, k + 1, put);
    put(THIS + 0xc, CHILD);
    for (at, seed) in [(A, 2), (B, 3), (C, 4), (P, 5)] {
        floats(at, k + seed, put);
        floats(at + 0x40, k + seed, put);
    }
    put(SP + 4, A);
    put(SP + 8, B);
    put(SP + 0xc, C);
    put(SP + 0x10, P);
    match entry {
        0x2d_e890 => {
            put(SP + 4, CHILD);
            put(SP + 8, INNER);
        }
        0x2d_eb20 => {
            put(B + 4, 0x7700 + k);
            put(B + 8, P);
        }
        0x2d_ec70 => put(A + 4, CHILD),
        0x2f_e200 => {
            put(A + 4, CHILD);
            put(A + 8, INNER);
        }
        0x2f_e1a0 | 0x2f_e1c0 => put(THIS + 0x10, INNER),
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_shape_query_matches_retail_cpu_memory_and_calls() {
    // Boot's MOPP constructor differential runs the original retain call
    // inline. The call-boundary harness applies to the remaining sites.
    let first_constructor = SITES.partition_point(|site| site.entry < 0x2d_f760);
    let after_constructors = SITES.partition_point(|site| site.entry <= 0x2d_f7d0);
    for sites in [&SITES[..first_constructor], &SITES[after_constructors..]] {
        crate::harness::compare(
            sites,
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
}

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 2107);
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

fn scratch() -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    mem
}

#[test]
fn a_fault_reports_its_instruction() {
    let mut mem = scratch();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: 0x7000_0000,
        ..CpuAbi::default()
    };
    let fault = records::reset_query(0x2d_f670, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, cpu.eip), (0x7000_0044, 0x2d_f672));
}

#[test]
fn a_misaligned_vector_copy_is_a_protection_fault_at_the_load() {
    let mut mem = scratch();
    mem.set_u32(SP + 4, A + 4).unwrap();
    mem.set_u32(A + 8, CHILD).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: THIS,
        ..CpuAbi::default()
    };
    let transfer =
        crate::shape_math::run(records::transform_construct, 0x2d_ec70, &mut cpu, &mut mem)
            .unwrap();
    assert_eq!(transfer, GENERAL_PROTECTION);
    assert_eq!(cpu.eip, 0x2d_ec8d);
}
