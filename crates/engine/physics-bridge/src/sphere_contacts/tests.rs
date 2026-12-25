use super::*;
use crate::callback_abi::GENERAL_PROTECTION;
use runtime::{CpuAbi, Guest, guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The sign mask, the thread memory global, then the heap.
const REGIONS: [(u32, usize); 3] = [(0x41_2000, 0x1000), (0x48_0000, 0x1000), HEAP];
const FS: u32 = 0x60_0100;
/// Three welded bodies, `{ shape, key, motion }`.
const PARENTS: [u32; 3] = [0x60_1000, 0x60_1100, 0x60_1200];
const SHAPE: u32 = 0x60_1300;
const INPUT: u32 = 0x60_2000;
const START: u32 = 0x60_2100;
const RESULT: u32 = 0x60_3000;
const ARRAY: u32 = 0x60_3100;
const CONTACTS: u32 = 0x60_4000;
const AGENT: u32 = 0x60_5000;
const AGENT_VTABLE: u32 = 0x60_5100;
const MANAGER: u32 = 0x60_5200;
const MANAGER_VTABLE: u32 = 0x60_5300;
const THREAD: u32 = 0x60_6000;
const THREAD_VTABLE: u32 = 0x60_6100;
const STORAGE: u32 = 0x60_6200;
const TABLE: u32 = 0x60_7000;
const BLOCK: u32 = 0x60_a000;
const SP: u32 = 0x60_f000;

const ALLOCATE: u32 = 0x30_0000;
const FREE: u32 = 0x30_0010;
const SPILL: u32 = 0x30_0020;
const REMOVE: u32 = 0x30_0030;
const DELETE: u32 = 0x30_0040;
const VIRTUALS: [(u32, u32); 5] = [
    (ALLOCATE, 8),
    (FREE, 0xc),
    (SPILL, 8),
    (REMOVE, 4),
    (DELETE, 4),
];
const CASES: u32 = 48;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 6073);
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

/// Run one body from `pc` over a heap holding `words`, and expect `#GP` at
/// `fault`.
fn expect_misaligned(entry: u32, pc: u32, mut cpu: CpuAbi, words: &[(u32, u32)], fault: u32) {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    mem.map_zeroed(0x41_2000, 0x1000, Permissions::RW).unwrap();
    for &(at, value) in words {
        mem.set_u32(at, value).unwrap();
    }
    cpu.esp = SP;
    let site = SITES.iter().find(|s| s.entry == entry).unwrap();
    let transfer = (site.run)(pc, &mut cpu, &mut mem).unwrap();
    assert!(matches!(transfer, GENERAL_PROTECTION), "{entry:#x}");
    assert_eq!(cpu.eip, fault, "{entry:#x}");
}

#[test]
fn a_misaligned_cast_input_is_a_general_protection_fault() {
    let cpu = CpuAbi {
        fs_base: FS,
        ..CpuAbi::default()
    };
    expect_misaligned(
        0x2f_0ca0,
        0x2f_0ca0,
        cpu,
        &[(SP + 0xc, INPUT + 4)],
        0x2f_0cc4,
    );
}

#[test]
fn a_misaligned_contact_is_a_general_protection_fault() {
    // Resume after the reversed query with one new contact.
    let cpu = CpuAbi {
        edi: RESULT,
        ..CpuAbi::default()
    };
    let words = [(RESULT, ARRAY), (ARRAY, CONTACTS + 4), (ARRAY + 4, 1)];
    expect_misaligned(0x2f_0da0, 0x2f_0dc5, cpu, &words, 0x2f_0dd4);
}

type Put<'a> = &'a mut dyn FnMut(u32, u32);

fn pick<const N: usize>(values: [u32; N], k: u32) -> u32 {
    values[k as usize % N]
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut write = None;
    cpu.eax = match target {
        ALLOCATE => BLOCK,
        // The reversed queries add contacts.
        0x2f_0100 | 0x2f_1080 | 0x2f_1b80 => {
            write = Some((ARRAY + 4, 2 + k % 3));
            0x5500_0000 | k
        }
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    write
}

/// The thread memory, the welded bodies and the query's input and result.
fn common(k: u32, put: Put) {
    for lane in 0..4 {
        put(0x41_24a0 + lane * 4, 0x8000_0000);
    }
    put(0x48_0118, THREAD);
    put(THREAD, THREAD_VTABLE);
    put(THREAD_VTABLE + 0x10, ALLOCATE);
    put(THREAD_VTABLE + 0x14, FREE);
    put(THREAD_VTABLE + 0x28, SPILL);
    for (i, parent) in PARENTS.into_iter().enumerate() {
        put(parent, SHAPE);
        put(parent + 4, 0x100 * i as u32 + k);
        put(parent + 8, AGENT);
    }
    put(SHAPE + 0xc, AGENT);
    for word in 0..12 {
        put(INPUT + word * 4, (k as f32 - word as f32 * 0.25).to_bits());
    }
    put(RESULT, ARRAY);
    put(ARRAY, CONTACTS);
    put(ARRAY + 4, k % 3);
    for word in 0..8 * 12 {
        put(CONTACTS + word * 4, ((word + k) as f32 * 0.5).to_bits());
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    cpu.fs_base = FS;
    put(FS, u32::MAX);
    put(SP, HARNESS_EXIT);
    common(k, put);
    cpu.ecx = PARENTS[0];
    let start = if k % 2 == 0 { 0 } else { START };
    let mut args = [PARENTS[0], PARENTS[1], INPUT, PARENTS[2], start];
    match entry {
        0x2f_0070 => {
            cpu.ecx = AGENT;
            put(AGENT, AGENT_VTABLE);
            put(AGENT_VTABLE, DELETE);
            put(AGENT + 8, MANAGER);
            put(AGENT + 0xc, pick([0xffff, 1, 0x1_0007], k));
            put(MANAGER, MANAGER_VTABLE);
            put(MANAGER_VTABLE + 8, REMOVE);
        }
        0x2f_0da0 | 0x2f_1a50 | 0x2f_27a0 => args[3] = RESULT,
        0x2f_98a0 => {
            let (a, b) = (k % 3, k / 3 % 4);
            put(
                TABLE + (a * 32 + b) * 4 + 0x18c,
                pick([0x2e_e390, 0x2e_a640], k / 2),
            );
            args[..4].copy_from_slice(&[RESULT + 0x40, TABLE, a, b]);
        }
        0x2f_9b10 | 0x2f_9ef0 => {
            cpu.ecx = STORAGE;
            put(STORAGE, CONTACTS);
            put(STORAGE + 8, pick([4, 0x8000_0000, 0, 16, 0x8000_0004], k));
        }
        0x2f_af50 => {
            cpu.ecx = STORAGE;
            put(STORAGE, CONTACTS);
            put(STORAGE + 8, pick([4, 0x8000_0000, 0, 16], k / 3));
            put(STORAGE + 0xc, BLOCK);
            put(STORAGE + 0x10, pick([0, 1, 2, 5], k));
            put(THREAD + 8, 0x1000);
            put(THREAD + 0xc, BLOCK + 0x100);
            put(THREAD + 0x14, pick([BLOCK, 0, BLOCK + 0x40], k / 4));
        }
        _ => {}
    }
    for (i, arg) in args.into_iter().enumerate() {
        put(SP + 4 + i as u32 * 4, arg);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_sphere_contact_agent_entry_matches_retail_cpu_memory_and_calls() {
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
