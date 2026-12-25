use super::*;
use crate::callback_abi::GENERAL_PROTECTION;
use crate::harness::{Fixture, compare};
use runtime::{guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The memory manager global and the heap.
const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), HEAP];
const FS: u32 = 0x60_0100;
const THIS: u32 = 0x60_1000;
const OTHER: u32 = 0x60_2000;
const TABLE: u32 = 0x60_3000;
const BODY: u32 = 0x60_4000;
const PEER: u32 = 0x60_4100;
const PARENTS: [u32; 2] = [0x60_4200, 0x60_4300];
const DATA: u32 = 0x60_5000;
const SHAPES: u32 = 0x60_6000;
const INFOS: u32 = 0x60_6100;
const OBJECTS: u32 = 0x60_6200;
const INPUT: u32 = 0x60_6400;
const DISPATCH: u32 = 0x60_6500;
const COLLECTION: u32 = 0x60_6800;
const SHAPE_VTABLE: u32 = 0x60_6900;
const CLASS_VTABLE: u32 = 0x60_6a00;
const ALLOCATOR: u32 = 0x60_6b00;
const ALLOCATOR_VTABLE: u32 = 0x60_6c00;
const CHAIN: [u32; 3] = [0x60_7000, 0x60_7100, 0x60_7200];
const OUT: u32 = 0x60_9000;
const NEW: u32 = 0x60_a000;
const SP: u32 = 0x60_f000;
/// Where the list shape's `calcAabb` keeps a child's box below `SP`.
const CHILD_BOX: u32 = 0x60_efd0;

const DELETE: u32 = 0x30_0000;
const SHAPE_TYPE: u32 = 0x30_0010;
const AABB: u32 = 0x30_0020;
const CHILD_INFO: u32 = 0x30_0030;
const GET_CLASS: u32 = 0x30_0040;
const GET_ENUM: u32 = 0x30_0050;
const NUM_ENUMS: u32 = 0x30_0060;
const GET_MEMBER: u32 = 0x30_0070;
const NUM_MEMBERS: u32 = 0x30_0080;
const ALLOCATE: u32 = 0x30_0090;
const FREE: u32 = 0x30_00a0;
const VIRTUALS: [(u32, u32); 11] = [
    (DELETE, 4),
    (SHAPE_TYPE, 0),
    (AABB, 12),
    (CHILD_INFO, 4),
    (GET_CLASS, 0),
    (GET_ENUM, 4),
    (NUM_ENUMS, 0),
    (GET_MEMBER, 4),
    (NUM_MEMBERS, 0),
    (ALLOCATE, 8),
    (FREE, 12),
];
const CASES: u32 = 240;

type Put<'a> = &'a mut dyn FnMut(u32, u32);

fn mix(a: u32, b: u32) -> u32 {
    (a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b)).rotate_left(13) >> 3
}

/// One of three systems, the first being none, over a layer.
fn info(seed: u32) -> u32 {
    (seed % 3) << 16 | mix(seed, 1) % 32
}

/// A small float, in quarters between -2 and 2, so that ties happen.
fn small(seed: u32) -> u32 {
    (((mix(seed, 2) % 17) as i32 - 8) as f32 * 0.25).to_bits()
}

fn arguments(put: Put, words: &[u32]) {
    for (n, &word) in (1..).zip(words) {
        put(SP + 4 * n, word);
    }
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut write = None;
    cpu.eax = match target {
        // The collection's answer differs from a parent shape's.
        CHILD_INFO => info(k / 2 + u32::from(cpu.ecx == COLLECTION)),
        SHAPE_TYPE => (k / 2 + (cpu.ecx >> 8)) % 4,
        NUM_ENUMS | NUM_MEMBERS => k % 4,
        GET_CLASS => [0, THIS, CHAIN[0], CHAIN[2], CHAIN[1]][k as usize % 5],
        AABB => {
            write = Some((CHILD_BOX + 4 * (k % 8), small(k)));
            0x5500_0000 | k
        }
        ALLOCATE => NEW,
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    write
}

/// A table with at least one empty slot, then the arguments of each method.
fn pointer_map_world(entry: u32, k: u32, put: Put) {
    let mask = [3, 7, 15, 7][k as usize % 4];
    let hole = k / 3 % (mask + 1);
    let mut taken = (hole + 1 + k / 5) % (mask + 1);
    if taken == hole {
        taken = (hole + 1) % (mask + 1);
    }
    let key = |slot: u32| 0x10 * (mix(k, slot) % 61 + 1);
    for slot in 0..=mask {
        let empty = slot == hole || (slot != taken && mix(slot, k) % 5 == 0);
        put(TABLE + 4 * slot, if empty { 0 } else { key(slot) });
        put(TABLE + 4 * (mask + 1 + slot), mix(slot, k + 1));
    }
    let iterates = matches!(entry, 0x2d_9240 | 0x2d_92a0 | 0x2d_94d0);
    put(THIS, TABLE);
    put(THIS + 4, if k % 3 == 0 { mask } else { k % 2 });
    put(
        THIS + 8,
        if iterates && k % 16 == 5 {
            u32::MAX
        } else {
            mask
        },
    );
    let sought = if k % 2 == 0 {
        key(taken)
    } else {
        0x1234_0000 + 16 * k
    };
    let index = (k / 4 % (mask + 4)).wrapping_sub(1);
    match entry {
        0x2d_9260 | 0x2d_9280 => arguments(put, &[k % (mask + 1), mix(k, 3)]),
        0x2d_92a0 => arguments(put, &[index]),
        0x2d_92d0 => arguments(put, &[OUT, index]),
        0x2d_92f0 | 0x2d_9370 => arguments(put, &[sought, mix(k, 4)]),
        0x2d_93b0 => arguments(put, &[taken]),
        0x2d_94d0 => arguments(put, &[8 << (k % 3)]),
        _ => {}
    }
}

fn class_world(entry: u32, k: u32, put: Put) {
    let parent = if k % 2 == 0 { CHAIN[0] } else { 0 };
    put(THIS + 8, TABLE);
    put(THIS + 0xc, parent);
    put(THIS + 0x18, DATA);
    put(THIS + 0x1c, k % 3);
    put(THIS + 0x20, SHAPES);
    put(THIS + 0x24, k % 5);
    for class in CHAIN {
        put(class, CLASS_VTABLE);
    }
    put(CHAIN[0] + 0xc, CHAIN[1]);
    put(CHAIN[1] + 0xc, if k % 3 == 0 { THIS } else { 0 });
    put(CHAIN[2] + 0xc, 0);
    put(OTHER, CLASS_VTABLE);
    match entry {
        0x2d_9570 | 0x2d_96c0 => {
            // Alias the output with the source in both directions. The copy
            // order is visible when only part of the two records overlaps.
            let record = [OTHER, THIS, THIS + 4, THIS - 4][(k % 4) as usize];
            arguments(put, &[record]);
        }
        0x2d_95a0 => arguments(put, &[OUT, k % 64]),
        // Without a parent a negative index would follow a null pointer.
        0x2d_95e0 | 0x2d_9650 => {
            let index = if parent == 0 {
                k / 2 % 8
            } else {
                (k / 2 % 8).wrapping_sub(1)
            };
            arguments(put, &[index]);
        }
        0x2d_9710 => arguments(put, &[OUT, OTHER]),
        _ => {}
    }
}

fn filter_world(entry: u32, k: u32, put: Put) {
    let (a, b) = (info(k), info(k / 3 + 1));
    put(BODY + 0x1c, a);
    put(BODY + 0x24, a);
    put(PEER + 0x1c, b);
    put(PEER + 0x24, b);
    match entry {
        0x2d_f840 | 0x2d_f870 | 0x2d_fb30 => arguments(put, &[OTHER]),
        0x2d_f8a0 => arguments(put, &[OUT, a, b]),
        0x2d_f8f0 => {
            put(BODY + 0x20, info(k / 5));
            arguments(put, &[OUT, BODY, COLLECTION, k % 7]);
        }
        0x2d_f950 => arguments(put, &[mix(k, 5), mix(k, 6)]),
        0x2d_f990 => arguments(put, &[k % 32, k / 4 % 32]),
        0x2d_f9d0 | 0x2d_fae0 => arguments(put, &[OUT, BODY, PEER]),
        0x2d_fa20 => hit_world(k, put),
        _ => {}
    }
}

/// A hit body that is a root or a child, under one or two parents.
fn hit_world(k: u32, put: Put) {
    let root = k % 4 < 2;
    put(BODY + 4, if root { u32::MAX } else { k % 6 });
    put(BODY + 0xc, if root && k % 4 == 0 { 0 } else { PARENTS[0] });
    put(
        PARENTS[0] + 0xc,
        if k / 4 % 2 == 0 { PARENTS[1] } else { 0 },
    );
    put(PARENTS[1] + 0xc, 0);
    for (n, parent) in (0..).zip(PARENTS) {
        let shape = OBJECTS + 0x100 * n;
        put(parent, shape);
        put(shape, SHAPE_VTABLE);
        put(parent + 0x1c, info(k / 2 + n));
    }
    put(INPUT, DISPATCH);
    for kind in 0..4 {
        let collection = if (kind + k / 3) % 3 == 0 { 4 } else { 0 };
        put(DISPATCH + 0x10c + 4 * kind, collection);
    }
    arguments(put, &[OUT, INPUT, BODY, 0, COLLECTION, k % 7]);
}

fn list_world(entry: u32, k: u32, put: Put) {
    let size = match entry {
        0x2f_c120 => 1 + k % 4,
        0x2f_c200 | 0x2f_c420 => k % 6,
        _ => 3 + k % 2,
    };
    let count = k / 2 % 6;
    put(THIS + 0xc, DATA);
    put(THIS + 0x10, size);
    let flags = if k / 2 % 2 == 0 { 0x8000_0000 } else { 0 };
    put(THIS + 0x14, flags | [0, 2, 8][k as usize % 3]);
    for n in 0..6 {
        let shape = OBJECTS + 0x40 * n;
        put(DATA + 8 * n, shape);
        put(shape, SHAPE_VTABLE);
        // The reference count above the memory size.
        put(shape + 4, (1 + mix(k, n) % 2) << 16 | 0x10);
        let null = mix(n, k) % 4 == 0;
        put(SHAPES + 4 * n, if null { 0 } else { shape });
    }
    match entry {
        0x2f_c0e0 => {
            put(OTHER + 0x10, INFOS);
            put(OTHER + 0x14, size + k / 3 % 2);
            arguments(put, &[OTHER]);
        }
        0x2f_c120 => arguments(put, &[TABLE, small(k), OUT]),
        0x2f_c1b0 | 0x2f_c1d0 | 0x2f_c1e0 | 0x2f_c1f0 => arguments(put, &[k % 5, 0]),
        0x2f_c200 => {
            put(OTHER + 4, SHAPES);
            put(OTHER + 0xc, [0, 1, 8][k as usize / 6 % 3]);
            put(OTHER + 0x10, INFOS);
            put(OTHER + 0x18, 0x8000_0000 | [0, 2, 8][k as usize / 18 % 3]);
            arguments(put, &[OTHER]);
        }
        0x2f_c2a0 | 0x2f_c320 => {
            let infos = if k % 2 == 0 { INFOS } else { 0 };
            arguments(put, &[SHAPES, count, infos]);
        }
        0x2f_c390 => {
            put(OTHER + 4, SHAPES);
            put(OTHER + 8, count);
            put(OTHER + 0x10, INFOS);
            put(OTHER + 0x14, count + k % 2);
            arguments(put, &[OTHER]);
        }
        0x2f_c420 => {
            let mem_size = if k / 3 % 2 == 0 { 0x8010 } else { 0x10 };
            put(THIS + 4, 7 << 16 | mem_size);
        }
        _ => {}
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    cpu.x87.control = 0x37f;
    cpu.fs_base = FS;
    cpu.ecx = THIS;
    put(FS, u32::MAX);
    put(SP, HARNESS_EXIT);
    put(MEMORY, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VTABLE);
    put(ALLOCATOR_VTABLE + 0x10, ALLOCATE);
    put(ALLOCATOR_VTABLE + 0x14, FREE);
    for (offset, target) in [
        (0, DELETE),
        (0x14, SHAPE_TYPE),
        (0x18, AABB),
        (0x38, CHILD_INFO),
    ] {
        put(SHAPE_VTABLE + offset, target);
    }
    for (offset, target) in [
        (0xc, GET_CLASS),
        (0x18, GET_ENUM),
        (0x1c, NUM_ENUMS),
        (0x20, GET_MEMBER),
        (0x24, NUM_MEMBERS),
    ] {
        put(CLASS_VTABLE + offset, target);
    }
    put(COLLECTION, SHAPE_VTABLE);
    match entry {
        0x2d_9240..0x2d_9570 => pointer_map_world(entry, k, put),
        0x2d_9570..0x2d_f840 => class_world(entry, k, put),
        0x2d_f840..0x2f_c0e0 => filter_world(entry, k, put),
        _ => list_world(entry, k, put),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_containers_and_reflection_match_retail() {
    compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: CASES,
            world,
            answer,
        },
    );
}

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3134);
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

/// Run one body from `pc` over a heap holding `words`.
fn run(entry: u32, pc: u32, mut cpu: CpuAbi, words: &[(u32, u32)]) -> (TransferAbi, u32) {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    for &(at, value) in words {
        mem.set_u32(at, value).unwrap();
    }
    let site = SITES.iter().find(|s| s.entry == entry).unwrap();
    let transfer = (site.run)(pc, &mut cpu, &mut mem).unwrap();
    (transfer, cpu.eip)
}

fn at(ecx: u32) -> CpuAbi {
    CpuAbi {
        esp: SP,
        ecx,
        ..CpuAbi::default()
    }
}

/// A one-slot table holding another key, so no probe ends.
const FULL: [(u32, u32); 3] = [(THIS, TABLE), (TABLE, 0x20), (SP + 4, 0x40)];

#[test]
fn a_full_table_stops_a_search() {
    let (transfer, _) = run(0x2d_9370, 0x2d_9370, at(THIS), &FULL);
    assert!(matches!(transfer, HUNG));
}

#[test]
fn a_cyclic_parent_chain_stops() {
    let cpu = CpuAbi {
        eax: CHAIN[0],
        esi: THIS,
        ..at(0)
    };
    let words = [(CHAIN[0] + 0xc, CHAIN[0])];
    let (transfer, _) = run(0x2d_9710, 0x2d_971c, cpu, &words);
    assert!(matches!(transfer, HUNG));
}

#[test]
fn a_misaligned_box_is_a_general_protection_fault() {
    let cpu = CpuAbi {
        esi: OUT + 4,
        ..at(0)
    };
    let (transfer, pc) = run(0x2f_c120, 0x2f_c168, cpu, &[]);
    assert!(matches!(transfer, GENERAL_PROTECTION));
    assert_eq!(pc, 0x2f_c16d);
}

#[test]
fn a_fault_reading_the_parent_count_does_not_restore_the_saved_register() {
    let mut m = Guest::new();
    m.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    m.set_u32(THIS + 12, OTHER).unwrap();
    m.set_u32(OTHER, 0x70_0000).unwrap();
    let mut c = CpuAbi {
        ecx: THIS,
        esp: SP,
        esi: 0x1234,
        ..CpuAbi::default()
    };
    let fault = class::num_members(0x2d_9690, &mut c, &mut m).unwrap_err();
    assert_eq!(fault.addr, 0x70_0024);
    assert_eq!(c.eip, 0x2d_969e);
    assert_eq!((c.esi, c.ecx, c.esp), (THIS, OTHER, SP - 4));
    assert_eq!(m.u32(c.esp).unwrap(), 0x1234);
}
