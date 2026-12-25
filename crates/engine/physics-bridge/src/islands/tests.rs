use super::*;
use runtime::{guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The allocator global and the heap.
const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), HEAP];
const SP: u32 = 0x60_f000;
const CASES: u32 = 96;

const ISLAND: u32 = 0x60_0000;
const LISTENER: u32 = ISLAND + 0x1c;
const ISLAND_VT: u32 = 0x60_0200;
const OTHER_A: u32 = 0x60_0400;
const OTHER_B: u32 = 0x60_0600;
const ENTITY: u32 = 0x60_0800;
const MOTION: u32 = 0x60_0900;
const MOTION_VT: u32 = 0x60_0a00;
const ALLOCATOR: u32 = 0x60_0b00;
const ALLOCATOR_VT: u32 = 0x60_0c00;
const AGENT: u32 = 0x60_0d00;
const IDLE_AGENT: u32 = 0x60_0d20;
const AGENT_VT: u32 = 0x60_0d40;
const MANAGER: u32 = 0x60_0d60;
const MANAGER_VT: u32 = 0x60_0d80;
const CONSTRAINT: u32 = 0x60_0e00;
const CONSTRAINT_VT: u32 = 0x60_0f00;
const ARRAY: u32 = 0x60_1010;
const INFO: u32 = 0x60_2000;
const BODY_A: u32 = 0x60_3000;
const BODY_B: u32 = 0x60_3100;
const BODY_LOW: u32 = 0x60_3200;
const BODY_HIGH: u32 = 0x60_3300;
const BODY_MID: u32 = 0x60_3400;
const ENTITY_A: u32 = 0x60_3500;
const ENTITY_B: u32 = 0x60_3600;
const SHAPE: u32 = 0x60_3700;
const SHAPE_VT: u32 = 0x60_3780;
const RECORDS: u32 = 0x60_4000;
const WRITTEN: u32 = 0x60_4800;
const WORLD: u32 = 0x60_5000;
const FILTER: u32 = 0x60_5400;
const FILTER_VT: u32 = 0x60_5480;
const INPUT: u32 = 0x60_5600;
const DISPATCHER: u32 = 0x60_6000;
const FACTORY: u32 = 0x60_6800;
const FACTORY_VT: u32 = 0x60_6880;
const FS: u32 = 0x60_7000;
const BROAD_PHASE: u32 = 0x60_7800;
const BUFFER: u32 = 0x60_8000;
const GROWN: u32 = 0x60_9000;
const NEW_PAIRS: u32 = 0x60_a000;
const OTHER_RECORDS: u32 = 0x60_b000;
const FRAME: u32 = 0x60_c100;

const SIZE_OF: u32 = 0x30_0000;
const ADD_MOTION: u32 = 0x30_0010;
const CONSTRAINT_INFO: u32 = 0x30_0020;
const CHANGE_SIZES: u32 = 0x30_0030;
const DELETE: u32 = 0x30_0040;
const CLEANUP: u32 = 0x30_0050;
const RELEASE: u32 = 0x30_0060;
const CREATE_MANAGER: u32 = 0x30_0070;
const SHAPE_TYPE: u32 = 0x30_0080;
const CREATE_AGENT: u32 = 0x30_0090;
const MOTION_TYPE: u32 = 0x30_00a0;
const FILTER_PAIR: u32 = 0x30_00b0;
const FREE: u32 = 0x30_00c0;
const ALLOCATE: u32 = 0x30_00d0;
const STACK_FREE: u32 = 0x30_00e0;
const VIRTUALS: [(u32, u32); 15] = [
    (SIZE_OF, 0),
    (ADD_MOTION, 4),
    (CONSTRAINT_INFO, 4),
    (CHANGE_SIZES, 8),
    (DELETE, 4),
    (CLEANUP, 0),
    (RELEASE, 0),
    (CREATE_MANAGER, 12),
    (SHAPE_TYPE, 0),
    (CREATE_AGENT, 0),
    (MOTION_TYPE, 0),
    (FILTER_PAIR, 12),
    (FREE, 12),
    (ALLOCATE, 8),
    (STACK_FREE, 8),
];

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 20);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3404);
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
    mem.set_u32(SP + 4, 3).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: 0x7000_0000,
        ..CpuAbi::default()
    };
    let fault = sizes::add_motion_size(0x31_5fe0, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, cpu.eip, cpu.esp), (0x7000_0014, 0x31_5fe0, SP));
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let n = k as usize;
    let mut write = None;
    match target {
        // These return the pointer they were handed or leave `eax` alone.
        FILTER_PAIR => write = Some((cpu.eax, k / 2 % 2)),
        PAIR_BUFFER_CTOR => write = Some((cpu.ecx, BUFFER)),
        KEEP_CONSTRAINT => cpu.eax = 0x5500_0000 | (k / 3 % 2),
        CREATE_MANAGER => cpu.eax = MANAGER,
        SHAPE_TYPE => cpu.eax = 1,
        CREATE_AGENT => cpu.eax = [AGENT, IDLE_AGENT, 0][n / 3 % 3],
        MOTION_TYPE => cpu.eax = [6, 1][n / 2 % 2],
        ALLOCATE => cpu.eax = GROWN,
        _ => cpu.eax = 0x5500_0000 | k,
    }
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    write
}

type Put<'a> = &'a mut dyn FnMut(u32, u32);

fn vtables(put: Put) {
    put(ISLAND_VT + 8, CHANGE_SIZES);
    put(ISLAND_VT + 0xc, CHANGE_SIZES);
    put(ISLAND_VT + 0x10, ADD_MOTION);
    put(MOTION, MOTION_VT);
    put(MOTION_VT + 0x14, SIZE_OF);
    put(MOTION_VT + 0x18, MOTION_TYPE);
    put(0x48_0118, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VT);
    put(ALLOCATOR_VT + 0x10, ALLOCATE);
    put(ALLOCATOR_VT + 0x14, FREE);
    put(ALLOCATOR_VT + 0x28, STACK_FREE);
    put(CONSTRAINT, CONSTRAINT_VT);
    put(CONSTRAINT_VT, DELETE);
    put(CONSTRAINT_VT + 0x28, CONSTRAINT_INFO);
    put(AGENT, AGENT_VT);
    put(AGENT + 8, MANAGER);
    put(IDLE_AGENT, AGENT_VT);
    put(IDLE_AGENT + 8, 0);
    put(AGENT_VT + 0x14, CLEANUP);
    put(MANAGER, MANAGER_VT);
    put(MANAGER_VT + 0x10, RELEASE);
}

/// An array `{data, size, capacity}` at `at`, full on odd cases.
fn array(at: u32, data: u32, size: u32, k: u32, put: Put) {
    put(at, data);
    put(at + 4, size);
    put(at + 8, if k % 2 == 1 { 0x8000_0000 | size } else { 8 });
}

/// The removal list: `size` words holding `needle` once, or not at all.
fn list(at: u32, needle: u32, k: u32, put: Put) {
    let size = k % 4;
    put(at, ARRAY);
    put(at + 4, size);
    for i in 0..4 {
        put(ARRAY + i * 4, 0x60_e000 + i * 0x20);
    }
    if size != 0 && k % 5 != 0 {
        put(ARRAY + (k / 4 % size) * 4, needle);
    }
}

/// Bodies whose handles sort low, a, mid, b, high.
fn bodies(put: Put) {
    for (body, key) in [
        (BODY_LOW, 5),
        (BODY_A, 10),
        (BODY_MID, 15),
        (BODY_B, 20),
        (BODY_HIGH, 30),
    ] {
        put(body, SHAPE);
        put(body + 0x14, key);
    }
    put(SHAPE, SHAPE_VT);
    put(SHAPE_VT + 0x14, SHAPE_TYPE);
    put(BODY_A + 0x20, ENTITY_A);
    put(BODY_B + 0x20, ENTITY_B);
}

const A: u32 = BODY_A + 0x10;
const B: u32 = BODY_B + 0x10;

fn record(at: u32, a: u32, b: u32, agent: u32, put: Put) {
    put(at, a);
    put(at + 4, b);
    put(at + 8, agent);
    put(at + 12, a ^ b);
}

/// The step's sorted records, with cursor, end and write position.
fn records(list: &[(u32, u32, u32)], put: Put) {
    for (i, &(a, b, agent)) in list.iter().enumerate() {
        record(RECORDS + i as u32 * 16, a, b, agent, put);
    }
    put(LISTENER + 0x80, RECORDS);
    put(LISTENER + 0x84, RECORDS + list.len() as u32 * 16);
    put(LISTENER + 0x88, WRITTEN);
}

fn removal(k: u32, put: Put) {
    bodies(put);
    let low = BODY_LOW + 0x10;
    let mid = BODY_MID + 0x10;
    let high = BODY_HIGH + 0x10;
    let agent = [AGENT, 0][(k / 6 % 2) as usize];
    let variant = k % 6;
    match variant {
        0 => {
            let found = (A, B, agent);
            let before = [(low, B, 0), (A, mid, 0)];
            let skip = (k / 12 % 3) as usize;
            let mut all = before[..skip].to_vec();
            all.push(found);
            all.push((high, B, 0));
            records(&all, put);
        }
        _ => match k / 6 % 4 {
            0 => records(&[], put),
            1 => records(&[(low, B, 0)], put),
            2 => records(&[(low, B, 0), (A, high, 0)], put),
            _ => records(&[(high, B, 0)], put),
        },
    }
    let island_a = if variant == 4 { ISLAND } else { OTHER_A };
    put(ENTITY_A + 0x44, island_a);
    put(ENTITY_B + 0x44, OTHER_B);
    for (i, island) in [ISLAND, OTHER_A, OTHER_B].into_iter().enumerate() {
        let pairs = NEW_PAIRS + i as u32 * 0x100;
        put(island + 0x74, pairs);
        put(island + 0x78, 3);
        for (j, (a, b)) in [(low, B), (A, mid), (high, high)].into_iter().enumerate() {
            put(pairs + j as u32 * 8, a);
            put(pairs + j as u32 * 8 + 4, b);
        }
        let held = match variant {
            1 => island == island_a,
            2 => island == OTHER_B,
            _ => false,
        };
        if held {
            let slot = pairs + (k / 6 % 3) * 8;
            put(slot, A);
            put(slot + 4, B);
        }
    }
    // The other island's record list, which holds the pair in variants 3 and 4.
    let holder = if island_a == ISLAND {
        OTHER_B
    } else {
        island_a
    };
    let size = k / 6 % 4;
    put(holder + 0x68, OTHER_RECORDS);
    put(holder + 0x6c, size);
    for i in 0..4 {
        record(OTHER_RECORDS + i * 16, low, B, 0, put);
    }
    if size != 0 && (variant == 3 || variant == 4) {
        let agent = [AGENT, 0][(k / 24 % 2) as usize];
        record(OTHER_RECORDS + (k / 12 % size) * 16, A, B, agent, put);
    }
}

fn addition(k: u32, put: Put) {
    bodies(put);
    let low = BODY_LOW + 0x10;
    let mid = BODY_MID + 0x10;
    let high = BODY_HIGH + 0x10;
    match k % 8 {
        0 => records(&[], put),
        1 => records(&[(low, B, 0), (A, mid, 0)], put),
        2 => records(&[(low, B, 0), (A, B, AGENT)], put),
        3 => records(&[(high, B, 0)], put),
        4 => records(&[(A, high, 0)], put),
        _ => records(&[(low, B, 0)], put),
    }
    put(LISTENER + 0x50, u32::from(k % 16 != 10));
    put(LISTENER + 4, WORLD);
    put(LISTENER + 0x7c, INPUT);
    put(INPUT, DISPATCHER);
    put(WORLD + 0x250, FILTER);
    put(FILTER, FILTER_VT);
    put(FILTER_VT + 4, FILTER_PAIR);
    // Types 1 and 2 pick the factory; the shape types pick the agent.
    put(DISPATCHER + 0xc + (2 + 8) * 4, FACTORY);
    put(FACTORY, FACTORY_VT);
    put(FACTORY_VT + 4, CREATE_MANAGER);
    put(DISPATCHER + 0x18c + 33 * 4, CREATE_AGENT);
    let (island_a, island_b) = match k / 8 % 3 {
        0 => (ISLAND, ISLAND),
        1 => (ISLAND, OTHER_B),
        _ => (OTHER_A, OTHER_B),
    };
    for (entity, island, kind, fixed) in [
        (ENTITY_A, island_a, 1, k / 24 % 4 == 1),
        (ENTITY_B, island_b, 2, k / 24 % 4 == 2),
    ] {
        put(entity + 0x3c, MOTION);
        put(entity + 0x40, u32::from(fixed));
        put(entity + 0x44, island);
        put(entity + 0x48, kind);
    }
    for island in [ISLAND, OTHER_A, OTHER_B] {
        put(island + 0x24, [u32::MAX, 0][(k / 3 % 2) as usize]);
        put(island + 0x28, u32::from(k / 5 % 2 == 0) << 8);
        put(island + 0x30, u32::from(k % 7 != 3));
    }
}

fn step(k: u32, cpu: &mut CpuAbi, put: Put) {
    let (added, removed) = match k % 4 {
        0 => (0, 0),
        1 => (0, 2),
        _ => (k % 3 + 1, k % 2),
    };
    cpu.ecx = ISLAND;
    for (i, value) in [NEW_PAIRS, added, OTHER_RECORDS, removed]
        .into_iter()
        .enumerate()
    {
        put(SP + 4 + i as u32 * 4, value);
    }
    put(ISLAND + 0x20, WORLD);
    put(WORLD + 0xcc, 0x1234);
    put(WORLD + 0xd0, [0, FILTER][(k / 4 % 2) as usize]);
    put(WORLD + 0x138, BROAD_PHASE);
    put(ISLAND + 0x68, RECORDS);
    put(ISLAND + 0x6c, k / 8 % 4);
    put(ISLAND + 0x70, [8, 0, 0x8000_0000][(k % 3) as usize]);
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    put(SP, HARNESS_EXIT);
    cpu.fs_base = FS;
    vtables(put);
    put(ISLAND, ISLAND_VT);
    match entry {
        0x31_5f60 | 0x31_5fb0 => {
            cpu.ecx = ISLAND;
            put(SP + 8, INFO);
        }
        0x31_5fe0 | 0x31_5ff0 | 0x31_71a0 => cpu.ecx = ISLAND,
        0x31_6000 => {
            let size = k % 4 + 1;
            cpu.ecx = ISLAND;
            put(SP + 4, ENTITY);
            put(ISLAND + 0x3c, ARRAY);
            put(ISLAND + 0x40, size);
            for i in 0..size {
                put(ARRAY + i * 4, ENTITY + 0x1000 + i * 0x80);
            }
            let index = k / 4 % size;
            put(ARRAY + index * 4, ENTITY);
            put(ENTITY + 0x58, index);
            put(ENTITY + 0x3c, MOTION);
        }
        0x31_6060 => {
            cpu.ecx = ISLAND;
            put(SP + 4, CONSTRAINT);
            put(CONSTRAINT + 4, (1 + u32::from(k % 3 != 0)) << 16);
            list(ISLAND + 0x58, CONSTRAINT, k, put);
        }
        0x31_6110 => {
            cpu.ecx = LISTENER;
            put(SP + 4, INFO);
            put(INFO, A);
            put(INFO + 4, B);
            removal(k, put);
        }
        0x31_69c0 => {
            cpu.ecx = ISLAND;
            put(SP + 4, CONSTRAINT);
            list(ISLAND + 0x4c, CONSTRAINT, k, put);
        }
        0x31_6c50 => {
            cpu.ecx = ISLAND;
            put(SP + 4, INFO);
            array(ISLAND + 0x74, ARRAY, k % 5, k, put);
        }
        0x31_6c90 => {
            cpu.ecx = ISLAND;
            put(SP + 4, ENTITY);
            put(ENTITY + 0x3c, MOTION);
            array(ISLAND + 0x3c, ARRAY, k % 5, k, put);
        }
        0x31_6cf0 => {
            cpu.ecx = ISLAND;
            put(SP + 4, CONSTRAINT);
            let references = [0, 1, 0xf, 0x7fff, 0xffff][(k % 5) as usize];
            put(CONSTRAINT + 4, references << 16);
            array(ISLAND + 0x58, ARRAY, k % 5, k, put);
        }
        0x31_6d60 => {
            cpu.ecx = ISLAND;
            put(SP + 4, CONSTRAINT);
            array(ISLAND + 0x4c, ARRAY, k % 5, k, put);
        }
        0x31_6da0 => {
            cpu.ecx = INFO;
            put(INFO, ARRAY);
            put(INFO + 8, [0, 3, 0x8000_0003][(k % 3) as usize]);
        }
        0x31_6dd0 => {
            cpu.ecx = LISTENER;
            put(SP + 4, INFO);
            put(INFO, A);
            put(INFO + 4, B);
            addition(k, put);
        }
        0x31_7100 => {
            cpu.ecx = INFO;
            put(INFO + 8, [4, 0x8000_0004][(k % 2) as usize]);
            put(INFO + 0xc, ARRAY);
            put(INFO + 0x10, k / 2 % 4);
            put(ALLOCATOR + 8, 0x1000);
            put(ALLOCATOR + 0xc, 0x2000);
            put(ALLOCATOR + 0x14, [ARRAY, 0, GROWN][(k / 8 % 3) as usize]);
        }
        0x31_7280 => {
            cpu.ecx = ISLAND;
            for (i, offset) in [0x94, 0x88, 0x7c, 0x70, 0x60, 0x54, 0x44]
                .into_iter()
                .enumerate()
            {
                // Each array is released on some cases and spilled on others.
                let spilled = (k.wrapping_mul(37) >> i) & 1;
                put(ISLAND + offset, spilled << 31 | (k % 5));
            }
        }
        0x31_73f0 => step(k, cpu, put),
        0x31_7fe0 => {
            cpu.ecx = ISLAND;
            put(SP + 4, k % 4);
        }
        0x37_5cc8 => {
            cpu.ebp = FRAME;
            put(FRAME - 0x10, [0, ISLAND][(k % 2) as usize]);
        }
        _ => unreachable!("{entry:#x} has no fixture"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_island_method_matches_retail_cpu_memory_and_calls() {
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
