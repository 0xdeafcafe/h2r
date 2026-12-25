use super::*;
use runtime::{guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The allocator global and the heap.
const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), HEAP];
const SP: u32 = 0x60_f000;
const CASES: u32 = 384;

const WORLD: u32 = 0x60_0000;
const FIXED: u32 = 0x60_0400;
const ISLAND_A: u32 = 0x60_0600;
const ISLAND_B: u32 = 0x60_0800;
const ISLAND_C: u32 = 0x60_0a00;
const ENTITY_A: u32 = 0x60_0c00;
const ENTITY_B: u32 = 0x60_0d00;
const CONSTRAINT: u32 = 0x60_0e00;
const OBJECT: u32 = 0x60_0f00;
const ISLAND_VT: u32 = 0x60_1100;
const OBJECT_VT: u32 = 0x60_1140;
const RESULT: u32 = 0x60_1180;
const ALLOCATOR: u32 = 0x60_1200;
const ALLOCATOR_VT: u32 = 0x60_1280;
const AGENT: u32 = 0x60_1300;
const AGENT_VT: u32 = 0x60_1340;
const MANAGER: u32 = 0x60_1380;
const MANAGER_VT: u32 = 0x60_13c0;
const FS: u32 = 0x60_1400;
const BUFFER: u32 = 0x60_1500;
const BLOCK: u32 = 0x60_1600;
const GROWN: u32 = 0x60_1800;
const ACTIVE: u32 = 0x60_1c00;
const INACTIVE: u32 = 0x60_1d00;
const ARRAY: u32 = 0x60_2000;
/// Released objects, 100h apart.
const RELEASED: u32 = 0x60_3000;
/// A merged island's members, 40h apart.
const MEMBERS: u32 = 0x60_4000;
const KEYS: u32 = 0x60_5000;
const SOURCE: u32 = 0x60_5100;
const DEST: u32 = 0x60_5120;
const SOURCE_DATA: u32 = 0x60_6000;
const DEST_DATA: u32 = 0x60_6400;
const SCRATCH: u32 = 0x60_6800;

const OWNER_REMOVED: u32 = 0x30_0000;
const ALLOCATE: u32 = 0x30_0010;
const STACK_FREE: u32 = 0x30_0020;
const FREE: u32 = 0x30_0030;
const RELEASE_AGENT: u32 = 0x30_0040;
const RELEASE_MANAGER: u32 = 0x30_0050;
const DELETE: u32 = 0x30_0060;
const OBJECT_ALLOCATE: u32 = 0x30_0070;
const VIRTUALS: [(u32, u32); 8] = [
    (OWNER_REMOVED, 4),
    (ALLOCATE, 4),
    (STACK_FREE, 8),
    (FREE, 12),
    (RELEASE_AGENT, 0),
    (RELEASE_MANAGER, 0),
    (DELETE, 4),
    (OBJECT_ALLOCATE, 8),
];

type Put<'a> = &'a mut dyn FnMut(u32, u32);

fn pick<const N: usize>(values: [u32; N], k: u32) -> u32 {
    values[k as usize % N]
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    cpu.eax = match target {
        KEEP_OBJECT => 0x5500_0000 | (k / 7 % 2),
        ALLOCATE => GROWN,
        OBJECT_ALLOCATE => OBJECT,
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    None
}

/// An array `{data, size, capacity}`.
fn array(at: u32, data: u32, size: u32, capacity: u32, put: Put) {
    put(at, data);
    put(at + 4, size);
    put(at + 8, capacity);
}

/// An array to append to, full when `full` is set.
fn growing(at: u32, data: u32, size: u32, full: bool, put: Put) {
    let capacity = if full { 0x8000_0000 | size } else { 8 };
    array(at, data, size, capacity, put);
}

fn vtables(put: Put) {
    for island in [FIXED, ISLAND_A, ISLAND_B, ISLAND_C] {
        put(island, ISLAND_VT);
    }
    put(ISLAND_VT, DELETE);
    put(ISLAND_VT + 4, OWNER_REMOVED);
    put(OBJECT_VT, DELETE);
    put(MEMORY, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VT);
    put(ALLOCATOR_VT + 0x10, OBJECT_ALLOCATE);
    put(ALLOCATOR_VT + 0x14, FREE);
    put(ALLOCATOR_VT + 0x24, ALLOCATE);
    put(ALLOCATOR_VT + 0x28, STACK_FREE);
    put(AGENT, AGENT_VT);
    put(AGENT + 8, MANAGER);
    put(AGENT_VT + 0x14, RELEASE_AGENT);
    put(MANAGER, MANAGER_VT);
    put(MANAGER_VT + 0x10, RELEASE_MANAGER);
}

/// An entity's three arrays, with empty slots chosen by the case.
fn entity_arrays(k: u32, put: Put) {
    for (i, offset) in [0x7c, 0x88, 0x94].into_iter().enumerate() {
        let data = ARRAY + i as u32 * 0x40;
        let count = pick([0, 1, 2, 3, 5, u32::MAX], k);
        let capacity = pick([8, 0, 1, 0x8000_0000], k / 6);
        array(OBJECT + offset, data, count, capacity, put);
        for slot in 0..5 {
            let empty = (k / 3 + i as u32 * 5) >> slot & 1 != 0;
            put(data + slot * 4, if empty { 0 } else { 0x1234_0000 | slot });
        }
    }
}

/// The island at `index` of the array at `data`, the other slots filled.
fn island_list(data: u32, island: u32, index: u32, count: u32, put: Put) {
    for i in 0..count {
        let other = if i % 2 == 0 { ISLAND_C } else { FIXED };
        put(data + i * 4, if i == index { island } else { other });
    }
    put(island + 0x24, index);
}

fn remove_from_world(k: u32, put: Put) {
    put(SP + 4, ENTITY_A);
    put(ENTITY_A + 0x44, ISLAND_A);
    put(ISLAND_A + 0x40, u32::from(k / 3 % 4 == 3));
    put(ISLAND_A + 0x28, (k / 2 % 2) << 8);
    let count = 1 + k % 3;
    let index = k / 3 % count;
    let list = if k / 2 % 2 == 0 { INACTIVE } else { ACTIVE };
    array(WORLD + 0x14, INACTIVE, count, 8, put);
    array(WORLD + 8, ACTIVE, count, 8, put);
    island_list(list, ISLAND_A, index, count, put);
    if k % 5 == 0 {
        put(ISLAND_A + 0x24, u32::MAX);
    }
    let queued = pick([0, 1, 2, 3, u32::MAX], k / 4);
    array(WORLD + 0x114, ARRAY, queued, 8, put);
    for i in 0..3 {
        let object = RELEASED + i * 0x100;
        put(ARRAY + i * 4, object);
        put(object, OBJECT_VT);
        put(object + 4, pick([1, 2, 0, 1], k / 5 + i) << 16);
    }
}

fn remove_entity(k: u32, put: Put) {
    put(SP + 4, RESULT);
    put(SP + 8, ENTITY_A);
    put(WORLD + 0x12c, pick([1, 0, 2, 0], k));
    growing(WORLD + 0xf0, ARRAY, k / 4 % 4, k / 16 % 2 == 1, put);
    put(WORLD + 0x24, pick([0, 1, u32::MAX], k / 2));
    put(ENTITY_A, OBJECT_VT);
    put(ENTITY_A + 4, pick([1, 2, 0x8000, 1], k / 3) << 16);
}

/// The islands `merge` moves members between.
fn merge_islands(k: u32, put: Put) {
    put(SP + 4, ISLAND_A);
    put(SP + 8, if k % 11 == 0 { ISLAND_A } else { ISLAND_B });
    for (side, island) in [ISLAND_A, ISLAND_B].into_iter().enumerate() {
        let side = side as u32;
        let flags = (k >> (side + 2) & 1) | (k >> side & 1) << 8;
        put(island + 0x28, flags);
        put(island + 0xac, (k >> (side + 4) & 1) << 16);
        for (i, offset) in [0x3c, 0x4c, 0x58, 0x74].into_iter().enumerate() {
            let i = i as u32;
            let data = ARRAY + (side * 4 + i) * 0x80;
            let size = (k / (1 + i) + side) % 4;
            let capacity = pick([16, 0, size], k / 5 + i);
            array(island + offset, data, size, capacity, put);
            for slot in 0..4 {
                let member = MEMBERS + (side * 16 + i * 4 + slot) * 0x60;
                if i < 3 {
                    put(data + slot * 4, member);
                }
            }
        }
    }
    let count = 2 + k / 7 % 2;
    array(WORLD + 8, ACTIVE, count, 8, put);
    island_list(ACTIVE, ISLAND_B, k / 3 % count, count, put);
}

/// Writes the records of the pairs set in `chosen`, in key order, and returns
/// their count.
fn records(data: u32, chosen: u32, value: u32, put: Put) -> u32 {
    let mut count = 0;
    for pair in (0..9).filter(|pair| chosen >> pair & 1 != 0) {
        let at = data + count * 0x10;
        put(at, KEYS + (pair / 3) * 8);
        put(at + 4, KEYS + (pair % 3) * 8);
        put(at + 8, AGENT);
        put(at + 12, value + pair);
        count += 1;
    }
    count
}

fn merge_pairs(k: u32, cpu: &mut CpuAbi, put: Put) {
    cpu.esi = DEST;
    put(SP + 4, SOURCE);
    for key in 0..3 {
        put(KEYS + key * 8 + 4, [1, 2, 0x8000_0000][key as usize]);
    }
    let mix = k.wrapping_mul(0x9e37_79b9);
    let dest = if k % 7 == 0 { 0 } else { mix >> 5 & 0x1ff };
    let source = if k % 5 == 0 { 0 } else { mix >> 17 & 0x1ff };
    let dest = records(DEST_DATA, dest, 0x100, put);
    let source = records(SOURCE_DATA, source, 0x200, put);
    array(DEST, DEST_DATA, dest, pick([32, 0, dest], k / 2), put);
    array(SOURCE, SOURCE_DATA, source, 32, put);
    // The buffer's constructor is a callee: its data and capacity are already
    // where the body looks for them.
    put(SP - 0x20, SCRATCH);
    put(SP - 0x18, pick([16, 0, 1], k / 3));
}

/// An object's property list and the construction info exchanged with it.
fn properties(entry: u32, k: u32, put: Put) {
    let count = pick([0, 1, 3, 4], k);
    put(OBJECT + 0x24, k % 5);
    put(OBJECT + 0x28, pick([0, 7], k / 2));
    array(OBJECT + 0x30, ARRAY, count, 8, put);
    for i in 0..4 {
        put(ARRAY + i * 8, 0x10 + i);
        put(ARRAY + i * 8 + 4, 0x2000 + i);
        put(BLOCK + i * 8, 0x30 + i);
        put(BLOCK + i * 8 + 4, 0x4000 + i);
    }
    match entry {
        0x31_23a0 => {
            put(SP + 4, RESULT);
            put(SP + 8, 0x10 + k / 4 % 5);
        }
        0x31_2430 => {
            put(SP + 4, BUFFER);
            let capacity = pick([8, 0, 0x8000_0001], k / 4);
            array(BUFFER + 0xc, BLOCK + 0x100, k / 12 % 3, capacity, put);
        }
        0x31_24c0 => {
            put(SP + 4, BUFFER);
            put(BUFFER, pick([0, 7], k / 3));
            put(BUFFER + 0xc, BLOCK);
            put(BUFFER + 0x10, pick([0, 1, 3, 4, u32::MAX], k / 4));
            put(OBJECT + 0x38, pick([8, 0, 2], k / 5));
        }
        _ => {
            put(SP + 4, 0x10 + k / 4 % 6);
            put(SP + 8, 0x5000 + k);
            growing(OBJECT + 0x30, ARRAY, count, k / 24 % 2 == 1, put);
        }
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    put(SP, HARNESS_EXIT);
    cpu.fs_base = FS;
    cpu.ecx = WORLD;
    vtables(put);
    match entry {
        0x30_ca30 => {
            put(SP + 4, RESULT);
            put(SP + 8, CONSTRAINT);
            put(WORLD + 0x12c, pick([1, 0, 2, 0], k));
            growing(WORLD + 0xfc, ARRAY, k / 4 % 4, k / 16 % 2 == 1, put);
            put(
                CONSTRAINT + 4,
                pick([0, 1, 0xf, 0x7fff, 0xffff], k / 3) << 16,
            );
            put(CONSTRAINT + 0xc, ENTITY_A);
            put(CONSTRAINT + 0x10, ENTITY_B);
            put(ENTITY_A + 0x44, ISLAND_A);
            put(ENTITY_B + 0x44, ISLAND_B);
            put(ISLAND_A + 0x24, pick([u32::MAX, 2], k / 2));
        }
        0x30_ccd0 => {
            put(SP + 4, ISLAND_A);
            growing(WORLD + 8, ARRAY, k % 4, k / 4 % 2 == 1, put);
            let count = 1 + k / 8 % 3;
            array(WORLD + 0x14, INACTIVE, count, 8, put);
            island_list(INACTIVE, ISLAND_A, k / 2 % count, count, put);
        }
        0x30_cd50 => {
            put(SP + 4, OBJECT);
            put(OBJECT + 4, pick([0, 1, 0xf, 0x7fff, 0xffff], k) << 16);
            growing(WORLD + 0x114, ARRAY, k / 5 % 4, k / 2 % 2 == 1, put);
        }
        0x30_d160 => {
            put(SP + 4, ISLAND_A);
            put(SP + 8, ISLAND_B);
            let size = k % 4;
            let capacity = pick([8, size, 0, 0x8000_0001], k / 4);
            array(WORLD + 0x20, ARRAY, size, capacity, put);
        }
        0x30_d2b0 => {
            put(SP + 4, CONSTRAINT);
            put(CONSTRAINT + 0xc, ENTITY_A);
            put(CONSTRAINT + 0x10, ENTITY_B);
            let (a, b) = [
                (FIXED, ISLAND_B),
                (ISLAND_A, FIXED),
                (ISLAND_A, ISLAND_A),
                (ISLAND_A, ISLAND_B),
            ][(k % 4) as usize];
            put(ENTITY_A + 0x44, a);
            put(ENTITY_B + 0x44, b);
            put(WORLD + 0x2c, FIXED);
            for island in [FIXED, ISLAND_A, ISLAND_B] {
                put(island + 0x28, (k / 4 % 2) << 8);
            }
        }
        0x30_d320 | 0x30_d390 | 0x30_d400 => {
            cpu.ecx = OBJECT;
            entity_arrays(k, put);
        }
        0x30_d870 | 0x30_d9a0 => {
            cpu.ecx = BUFFER;
            put(SP + 4, pick([0, 1, 3, 0x40], k));
            put(ALLOCATOR + 8, BLOCK);
            put(ALLOCATOR + 0xc, pick([0, 0x10, 0x30, 0x1000], k / 4));
        }
        0x30_d900 | 0x30_da30 => {
            cpu.ecx = BUFFER;
            put(BUFFER, GROWN);
            put(BUFFER + 8, pick([4, 0x8000_0004, 0], k));
            put(BUFFER + 0xc, BLOCK);
            put(BUFFER + 0x10, pick([0, 1, 4], k / 3));
            put(ALLOCATOR + 8, BLOCK + 0x100);
            put(ALLOCATOR + 0xc, 0x2000);
            put(ALLOCATOR + 0x14, pick([BLOCK, 0, GROWN], k / 9));
        }
        0x30_dc80 => {
            cpu.ecx = BUFFER;
            put(BUFFER + 8, BLOCK);
            put(BUFFER + 0x10, pick([3, 0x8000_0003, 0], k));
        }
        0x30_d130 => {
            cpu.ecx = BUFFER;
            put(BUFFER, BLOCK);
            put(BUFFER + 8, pick([3, 0x8000_0003, 0], k));
        }
        0x30_d250 => {
            cpu.ecx = OBJECT;
            put(SP + 4, pick([0, 1, 2, 3], k));
            put(OBJECT + 4, k % 3 * 0x1_0040);
        }
        0x31_1120 | 0x31_8950 => {
            put(SP + 4, OBJECT);
            put(OBJECT + 4, k % 3 * 0x1_0040);
        }
        0x31_1140 => put(SP + 4, BUFFER),
        0x31_11d0 => cpu.ecx = BUFFER,
        0x31_23a0 | 0x31_2430 | 0x31_24c0 | 0x31_2530 => {
            cpu.ecx = OBJECT;
            properties(entry, k, put);
        }
        0x31_2590 => {
            cpu.ecx = OBJECT;
            put(SP + 4, BUFFER);
            put(BUFFER + 4, pick([0, ENTITY_A], k));
            put(BUFFER + 8, pick([0, 1, 0x7f, 0x80, 0xff], k / 2));
            put(ENTITY_A + 4, pick([0, 1, 0x7fff, 0xffff], k / 3) << 16);
        }
        0x30_e2c0 => remove_from_world(k, put),
        0x30_ed40 => merge_pairs(k, cpu, put),
        0x30_f030 => merge_islands(k, put),
        0x30_f800 => remove_entity(k, put),
        _ => unreachable!("{entry:#x} has no fixture"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_world_method_matches_retail_cpu_memory_and_calls() {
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

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 4334);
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

#[test]
fn a_fault_reports_its_instruction() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: 0x7000_0000,
        ..CpuAbi::default()
    };
    let fault = constraints::request_merge(0x30_d160, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, cpu.eip), (0x7000_0024, 0x30_d164));
}
