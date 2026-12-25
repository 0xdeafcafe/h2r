use super::*;
use crate::callback_abi::{GENERAL_PROTECTION, READ_TSC};
use runtime::{CpuAbi, Guest, guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The sign masks, the magnitude masks, zero, the monitor stream and the
/// heap.
const REGIONS: [(u32, usize); 5] = [
    (0x41_2000, 0x1000),
    (0x45_5000, 0x1000),
    (0x45_d000, 0x1000),
    (0x48_0000, 0x1000),
    HEAP,
];
const BODY_A: u32 = 0x60_1000;
const BODY_B: u32 = 0x60_1100;
const SPHERE: u32 = 0x60_1200;
const SHAPE: u32 = 0x60_1300;
const MOTION_A: u32 = 0x60_2000;
const MOTION_B: u32 = 0x60_2200;
const INPUT: u32 = 0x60_2400;
const RESULT: u32 = 0x60_3000;
const ARRAY: u32 = 0x60_3100;
const CONTACTS: u32 = 0x60_4000;
const AGENT: u32 = 0x60_5000;
const MANAGER: u32 = 0x60_5200;
const MANAGER_VTABLE: u32 = 0x60_5300;
const COLLECTOR: u32 = 0x60_5400;
const COLLECTOR_VTABLE: u32 = 0x60_5500;
const SP: u32 = 0x60_f000;

const ADD_CONTACT: u32 = 0x30_0000;
const REMOVE: u32 = 0x30_0010;
const ADD_POINT: u32 = 0x30_0020;
const ADD_PAIR: u32 = 0x30_0030;
const VIRTUALS: [(u32, u32); 4] = [
    (ADD_CONTACT, 0x10),
    (REMOVE, 4),
    (ADD_POINT, 4),
    (ADD_PAIR, 8),
];
/// The 48 geometries with the monitor stream off, then with room for both
/// records, then with room for the opening one only.
const CASES: u32 = 3 * 48;
const CURSOR: u32 = 0x60_8000;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 6792);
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

fn memory(words: &[(u32, u32)]) -> Guest {
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len as u32, Permissions::RW).unwrap();
    }
    for &(at, value) in words {
        mem.set_u32(at, value).unwrap();
    }
    mem
}

fn run(entry: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> runtime::TransferAbi {
    let site = SITES.iter().find(|s| s.entry == entry).unwrap();
    (site.run)(entry, cpu, mem).unwrap()
}

/// Each body with the `rdtsc` of its opening and closing records.
const RECORDS: [(u32, u32, u32); 13] = [
    (0x2f_0100, 0x2f_0125, 0x2f_0430),
    (0x2f_0450, 0x2f_0473, 0x2f_06de),
    (0x2f_0700, 0x2f_0723, 0x2f_098e),
    (0x2f_09b0, 0x2f_09d0, 0x2f_0ad8),
    (0x2f_1080, 0x2f_10a5, 0x2f_124d),
    (0x2f_1270, 0x2f_1298, 0x2f_13c0),
    (0x2f_13e0, 0x2f_1403, 0x2f_1540),
    (0x2f_1560, 0x2f_1581, 0x2f_1663),
    (0x2f_1690, 0x2f_16b0, 0x2f_17a4),
    (0x2f_1b80, 0x2f_1ba5, 0x2f_1e7f),
    (0x2f_1ea0, 0x2f_1ec0, 0x2f_210c),
    (0x2f_2130, 0x2f_2150, 0x2f_239c),
    (0x2f_23c0, 0x2f_23e0, 0x2f_24e2),
];

#[test]
fn every_record_yields_at_its_rdtsc_and_commits_after_it() {
    const TIME: u32 = 0x1234_5678;
    for (entry, open, close) in RECORDS {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        // The closing record follows the last call's return.
        let last = *site.resumes.last().unwrap();
        for (pc, rdtsc) in [(entry, open), (last, close)] {
            let mut mem = memory(&[(0x48_0154, CURSOR), (0x48_0158, CURSOR + 0x100)]);
            let mut cpu = CpuAbi {
                esp: SP,
                ebp: SP + 0x100,
                ebx: AGENT,
                esi: AGENT,
                ..CpuAbi::default()
            };
            let transfer = (site.run)(pc, &mut cpu, &mut mem).unwrap();
            assert!(matches!(transfer, READ_TSC), "{pc:#x}");
            assert_eq!(cpu.eip, rdtsc, "{pc:#x}");
            assert_eq!(mem.u32(0x48_0154).unwrap(), CURSOR, "{pc:#x}");

            cpu.eax = TIME;
            cpu.edx = 1;
            // The body runs on past the record, here into empty memory.
            let _ = (site.run)(rdtsc + 2, &mut cpu, &mut mem);
            assert_eq!(mem.u32(CURSOR + 4).unwrap(), TIME, "{pc:#x}");
            assert_eq!(mem.u32(0x48_0154).unwrap(), CURSOR + 0xc, "{pc:#x}");
        }
    }
}

#[test]
fn a_misaligned_motion_is_a_general_protection_fault() {
    let mut mem = memory(&[
        (SP + 4, BODY_A),
        (SP + 8, BODY_B),
        (BODY_A, SPHERE),
        (BODY_A + 8, MOTION_A),
        (BODY_B, SHAPE),
        (BODY_B + 8, MOTION_B + 4),
    ]);
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    let transfer = run(0x2f_09b0, &mut cpu, &mut mem);
    assert!(matches!(transfer, GENERAL_PROTECTION));
    assert_eq!(cpu.eip, 0x2f_0a13);
}

type Put<'a> = &'a mut dyn FnMut(u32, u32);

fn vector(put: Put, at: u32, value: [f32; 4]) {
    for (lane, value) in (0..).zip(value) {
        put(at + lane * 4, value.to_bits());
    }
}

/// Where each body leaves ESP after its three pushes.
fn frame_of(entry: u32) -> u32 {
    let locals = match entry {
        0x2f_0100 => 0x54,
        0x2f_0450 | 0x2f_0700 => 0x84,
        0x2f_09b0 | 0x2f_1560 | 0x2f_1b80 => 0x34,
        0x2f_1270 => 0x94,
        0x2f_13e0 => 0xa4,
        0x2f_1690 => 0x44,
        0x2f_23c0 => 0x24,
        _ => 0x64,
    };
    ((SP - 4) & !0xf) - locals - 12
}

/// The callees write nothing the bodies read, so their results are placed
/// where they would leave them, before the body runs.
fn geometry(entry: u32, k: u32, put: Put) {
    let frame = frame_of(entry);
    let side = if k / 6 % 2 == 0 { 1.0 } else { -1.0 };
    match entry {
        0x2f_0100..=0x2f_09b0 => {
            // On the axis, near it and far from it.
            let point = [
                [1.0, 2.0, 3.0, 0.0],
                [1.5, 2.0, 3.0, 0.0],
                [100.0, 2.0, 3.0, 0.0],
                [1.0, 2.5, 3.0, 0.0],
            ][k as usize % 4];
            let out = if entry == 0x2f_09b0 { 0x10 } else { 0x30 };
            vector(put, frame + out, point);
            // Every order of the axis's three magnitudes.
            let axis = [
                [1.0, 2.0, 3.0],
                [1.0, -3.0, 2.0],
                [2.0, 1.0, -3.0],
                [-2.0, 3.0, 1.0],
                [3.0, 1.0, 2.0],
                [3.0, -2.0, 1.0],
            ][k as usize / 4 % 6];
            vector(put, SHAPE + 0x10, [0.0; 4]);
            vector(put, SHAPE + 0x20, [axis[0], axis[1], axis[2], 0.0]);
        }
        0x2f_1080..=0x2f_1690 => {
            let out = match entry {
                0x2f_1080 | 0x2f_1560 => 0x20,
                0x2f_1270 => 0x50,
                0x2f_13e0 => 0x60,
                _ => 0x30,
            };
            vector(put, frame + out, [1.0, 0.0, 0.0, 0.0]);
            let distance: f32 = if k % 2 == 0 { 0.25 } else { 5.0 };
            put(frame + out + 0x10, distance.to_bits());
            for vertex in 0..3 {
                let at = SHAPE + 0x10 + vertex * 0x10;
                vector(put, at, [vertex as f32, 1.0, 2.0, 0.0]);
            }
        }
        _ => {
            // Outside far and near, then inside nearest each face.
            let point = [
                [10.0, 0.0, 0.0],
                [1.5, 0.0, 0.0],
                [0.9, 0.0, 0.0],
                [0.0, 1.9, 0.0],
                [0.0, 0.0, 2.9],
                [0.9, 1.9, 0.5],
            ][k as usize % 6];
            let point = [point[0] * side, point[1] * side, point[2] * side, 0.0];
            let out = if entry == 0x2f_23c0 { 0x20 } else { 0x30 };
            vector(put, frame + out, point);
            vector(put, SHAPE + 0x10, [1.0, 2.0, 3.0, 0.0]);
        }
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    for lane in 0..4 {
        put(0x41_24a0 + lane * 4, 0x8000_0000);
        put(0x45_5940 + lane * 4, 0x7fff_ffff);
    }
    put(0x45_dbd8, 0);
    let (head, end) = match k / 48 {
        0 => (0, 0),
        1 => (CURSOR, CURSOR + 0x100),
        _ => (CURSOR, CURSOR + 0xc),
    };
    put(0x48_0154, head);
    put(0x48_0158, end);

    for (body, shape, motion) in [(BODY_A, SPHERE, MOTION_A), (BODY_B, SHAPE, MOTION_B)] {
        put(body, shape);
        put(body + 8, motion);
    }
    put(SPHERE + 0xc, 0.5f32.to_bits());
    put(SHAPE + 0xc, 0.5f32.to_bits());
    for (column, axis) in (0..).zip([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]) {
        let at = MOTION_B + 0x20 + column * 0x10;
        vector(put, at, [axis[0], axis[1], axis[2], 0.0]);
    }
    vector(put, MOTION_B + 0x50, [0.0; 4]);
    let centre = match entry {
        0x2f_23c0 if k % 2 == 0 => [1.0, 0.0, 0.0, 0.0],
        _ => [1.0, 2.0, 3.0, 0.0],
    };
    vector(put, MOTION_A + 0x50, centre);
    put(INPUT + 8, 0.1f32.to_bits());

    let process = matches!(entry, 0x2f_0100 | 0x2f_1080 | 0x2f_1b80);
    let pair = matches!(entry, 0x2f_09b0 | 0x2f_1560 | 0x2f_1690 | 0x2f_23c0);
    put(COLLECTOR, COLLECTOR_VTABLE);
    put(
        COLLECTOR_VTABLE + 4,
        if pair { ADD_PAIR } else { ADD_POINT },
    );
    put(RESULT, ARRAY);
    put(ARRAY, CONTACTS);
    let count = k % 3;
    put(ARRAY + 4, count);
    // Full on the odd cases, so the array grows.
    put(ARRAY + 8, if k % 2 == 0 { 8 } else { 0x8000_0000 | count });
    put(AGENT + 8, MANAGER);
    put(MANAGER, MANAGER_VTABLE);
    put(MANAGER_VTABLE + 4, ADD_CONTACT);
    put(MANAGER_VTABLE + 8, REMOVE);
    let has_point = match entry {
        0x2f_0100 => k / 4 % 2 == 0,
        0x2f_1080 => k / 2 % 2 == 0,
        _ => k / 6 % 2 == 0,
    };
    put(AGENT + 0xc, if has_point { 7 } else { 0xffff });

    cpu.ecx = AGENT;
    put(SP, HARNESS_EXIT);
    let last = if process { RESULT } else { COLLECTOR };
    for (i, arg) in [BODY_A, BODY_B, INPUT, last].into_iter().enumerate() {
        put(SP + 4 + i as u32 * 4, arg);
    }
    geometry(entry, k, put);
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    cpu.eax = match target {
        ADD_CONTACT if k / 8 % 2 == 0 => 0x1234,
        ADD_CONTACT => 0xffff,
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    None
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_sphere_geometry_entry_matches_retail_cpu_memory_and_calls() {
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
