use super::*;
use runtime::{CpuAbi, Guest, guest::Permissions, runner::HARNESS_EXIT};
use x87::abi as fp;

/// The dot-product epsilons, `0.0` and `1.0`, the globals and the heap.
const REGIONS: [(u32, usize); 4] = [
    (0x41_2000, 0x3000),
    (0x45_d000, 0x1000),
    (0x48_0000, 0x1000),
    (0x60_0000, 0x1_0000),
];
const SP: u32 = 0x60_f000;
const CASES: u32 = 96;

const OBJ: u32 = 0x60_0000;
const A: u32 = 0x60_1000;
const B: u32 = 0x60_1400;
const C: u32 = 0x60_1800;
const D: u32 = 0x60_1c00;
const E: u32 = 0x60_2000;
const ENTITY_A: u32 = 0x60_3000;
const ENTITY_B: u32 = 0x60_3400;
const MOTION_A: u32 = 0x60_3800;
const MOTION_B: u32 = 0x60_3c00;
const VT: u32 = 0x60_4000;
const OWNER: u32 = 0x60_4200;
const WORLD: u32 = 0x60_4400;
const SHAPE: u32 = 0x60_4800;
const MEMORY_MANAGER: u32 = 0x60_4900;
const MEMORY_VT: u32 = 0x60_4a00;
const FS: u32 = 0x60_4c00;
const MANAGER: u32 = 0x60_5000;
const BYTES: u32 = 0x60_6000;
const DATA: u32 = 0x60_7000;
const PROPERTIES: u32 = 0x60_8000;

const INFO: u32 = 0x30_0000;
const REMOVE: u32 = 0x30_0010;
const ADD: u32 = 0x30_0020;
const DELETE: u32 = 0x30_0030;
const NOTIFY: u32 = 0x30_0040;
const ALLOCATE: u32 = 0x30_0050;
const FREE: u32 = 0x30_0060;
const AABB: u32 = 0x30_0070;
const VIRTUALS: [(u32, u32); 8] = [
    (INFO, 4),
    (REMOVE, 8),
    (ADD, 8),
    (DELETE, 4),
    (NOTIFY, 4),
    (ALLOCATE, 8),
    (FREE, 12),
    (AABB, 12),
];

type Put<'a> = &'a mut dyn FnMut(u32, u32);

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 50);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 5985);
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
    mem.map_zeroed(0x60_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    mem.set_u32(SP + 4, A).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: 0x7000_0000,
        ..CpuAbi::default()
    };
    let site = SITES
        .iter()
        .find(|s| s.entry == CONSTRAINT_GET_CINFO)
        .unwrap();
    let fault = (site.run)(site.entry, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, cpu.eip, cpu.esp), (0x7000_000c, 0x31_b970, SP));
}

#[test]
fn a_misaligned_vector_is_a_general_protection_fault() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x60_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    mem.set_u32(SP + 4, A + 4).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: OBJ,
        ..CpuAbi::default()
    };
    let site = SITES.iter().find(|s| s.entry == RAGDOLL_UPDATE).unwrap();
    let transfer = (site.run)(site.entry, &mut cpu, &mut mem).unwrap();
    assert_eq!(transfer, crate::callback_abi::GENERAL_PROTECTION);
    assert_eq!(cpu.eip, 0x31_2a34);
}

fn push_float(cpu: &mut CpuAbi, value: f32) {
    fp::ld_f32(&mut cpu.x87, value.to_bits());
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    match target {
        ATAN2 => push_float(cpu, (k % 7) as f32 * 0.25 - 0.75),
        SET_RADIUS_SQRD => push_float(cpu, k as f32 * 0.5),
        _ => {}
    }
    cpu.eax = match target {
        ALLOCATE => MANAGER,
        KEEP_CONSTRAINT => 0x5500_0000 | (k / 2 % 2),
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    None
}

fn float(put: Put, at: u32, value: f32) {
    put(at, value.to_bits());
}

fn vector(put: Put, at: u32, value: [f32; 4]) {
    for (i, lane) in value.into_iter().enumerate() {
        float(put, at + i as u32 * 4, lane);
    }
}

fn args(put: Put, values: &[u32]) {
    for (i, &value) in values.iter().enumerate() {
        put(SP + 4 + i as u32 * 4, value);
    }
}

fn bytes(put: Put, at: u32, value: impl Fn(u32) -> u8) {
    for word in 0..16 {
        let first = word * 4;
        put(
            at + first,
            u32::from_le_bytes([0, 1, 2, 3].map(|i| value(first + i))),
        );
    }
}

/// Every virtual table and the globals.
fn tables(put: Put) {
    for (slot, target) in [
        (0, DELETE),
        (4, NOTIFY),
        (8, ADD),
        (0xc, REMOVE),
        (0x14, FREE),
        (0x18, AABB),
        (0x28, INFO),
    ] {
        put(VT + slot, target);
    }
    put(0x48_0118, MEMORY_MANAGER);
    put(MEMORY_MANAGER, MEMORY_VT);
    put(MEMORY_VT + 0x10, ALLOCATE);
    put(MEMORY_VT + 0x14, FREE);
    put(OWNER, VT);
    put(WORLD, VT);
    put(SHAPE, VT);
    float(put, 0x45_dbc0, 1.0);
    float(put, 0x45_dbd8, 0.0);
    float(put, 0x41_22dc, 0.01);
    float(put, 0x41_46e4, 1.0e-6);
    put(FS, u32::MAX);
}

/// A rigid transform: three basis columns and a position.
fn motion(put: Put, at: u32, k: u32) {
    let (s, c) = (k as f32 * 0.3).sin_cos();
    vector(put, at + 0x30, [0.0, 0.0, s, c]);
    vector(put, at + 0x80, [c, s, 0.0, 0.0]);
    vector(put, at + 0x90, [-s, c, 0.0, 0.0]);
    vector(put, at + 0xa0, [0.0, 0.0, 1.0, 0.0]);
    vector(put, at + 0xb0, [k as f32, 2.0, -1.0, 0.0]);
}

/// Unit frames and ordered limits, broken one at a time.
fn ragdoll(put: Put, k: u32) {
    let broken = k % 10;
    for (i, at) in [0x30, 0x60, 0x40, 0x70].into_iter().enumerate() {
        let length = if broken == 1 + i as u32 { 2.0 } else { 1.0 };
        let mut frame = [0.0; 4];
        frame[i % 3] = length;
        vector(put, OBJ + at, frame);
    }
    float(put, OBJ + 0x80, if broken == 5 { -2.0 } else { -0.5 });
    for (i, at) in [0x84, 0x8c].into_iter().enumerate() {
        let inverted = broken == 6 + i as u32;
        float(put, OBJ + at, if inverted { 1.0 } else { -1.0 });
        let high = if broken == 8 { -1.0 } else { 0.5 };
        float(put, OBJ + at + 4, high);
    }
}

/// Axes `a`, `b` and `c`, sometimes parallel so a limit row is skipped.
fn limit_axes(put: Put, k: u32) {
    let angle = k as f32 * 0.2 + 0.1;
    let (s, c) = angle.sin_cos();
    let a = [1.0, 0.0, 0.0, 0.0];
    vector(put, A, a);
    vector(put, B, if k % 3 == 1 { a } else { [c, s, 0.0, 0.0] });
    vector(put, C, if k % 4 == 1 { a } else { [c, 0.0, s, 0.0] });
}

/// An array `{data, size, capacity}`, full on odd cases.
fn array(put: Put, at: u32, data: u32, size: u32, k: u32) {
    put(at, data);
    put(at + 4, size);
    put(at + 8, if k % 2 == 1 { 0x8000_0000 | size } else { 32 });
}

fn entity(put: Put, at: u32, refs: u16) {
    put(at, VT);
    put(at + 4, u32::from(refs) << 16);
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    tables(put);
    put(SP, HARNESS_EXIT);
    cpu.fs_base = FS;
    cpu.ecx = OBJ;
    let flag = k % 2;
    match entry {
        0x31_2900 => args(put, &[A]),
        0x31_2a30 | 0x31_2ab0 | 0x31_2d50 | 0x31_2de0 => args(put, &[E]),
        0x31_2b30 => {
            args(put, &[A]);
            float(put, OBJ + 0x94, [0.0, 5.0, f32::NAN, -0.0][k as usize % 4]);
        }
        0x31_2b80 => {
            args(put, &[(k as f32).to_bits()]);
            put(OBJ, VT);
            put(OBJ + 0x14, if k % 4 == 0 { 0 } else { WORLD });
        }
        0x31_2bf0 => {
            args(put, &[A]);
            ragdoll(put, k);
        }
        0x31_2e00 => {
            args(put, &[A, B, C, D, E]);
            limit_axes(put, k);
        }
        0x31_2fe0 => {
            args(put, &[D, E]);
            put(OBJ + 0xc, ENTITY_A);
            put(OBJ + 0x10, ENTITY_B);
            put(ENTITY_A + 0x3c, MOTION_A);
            put(ENTITY_B + 0x3c, MOTION_B);
            motion(put, MOTION_A, k);
            motion(put, MOTION_B, k / 3 + 1);
            for i in 0..3 {
                let mut axis = [0.0; 4];
                axis[i] = 1.0;
                vector(put, OBJ + 0x20 + i as u32 * 0x10, axis);
                vector(put, OBJ + 0x50 + i as u32 * 0x10, axis);
            }
            float(put, OBJ + 0x94, if flag == 0 { 2.0 } else { 0.0 });
        }
        0x31_42c0 | 0x31_bba0 | 0x31_c0d0 => {
            args(put, &[k % 3]);
            put(OBJ + 4, k * 0x0001_0001);
        }
        0x31_4450 | 0x31_4480 | 0x31_47c0 => args(put, &[A]),
        0x31_44b0 | 0x31_4580 => {
            args(put, &[A, ENTITY_A]);
            put(ENTITY_A + 0x3c, MOTION_A);
            motion(put, MOTION_A, k % 5);
            let (s, c) = ((k % 5) as f32 * 0.3).sin_cos();
            let moved = if k % 3 == 1 { 10.0 } else { 0.0 };
            let turned = if k % 3 == 2 { -1.0 } else { 1.0 };
            for offset in [0x10, 0x30] {
                vector(put, OBJ + offset, [(k % 5) as f32 + moved, 2.0, -1.0, 0.0]);
                vector(put, OBJ + offset + 0x10, [0.0, 0.0, s * turned, c * turned]);
            }
            float(put, OBJ + 8, 1.0);
            for (radius, limit) in [(0x50, 0x54), (0x58, 0x5c)] {
                float(put, OBJ + radius, 1.0);
                float(put, OBJ + limit, 0.5);
            }
        }
        0x31_4650 => {
            args(put, &[if flag == 0 { SHAPE } else { 0 }]);
            // The stack box the shape's virtual would fill.
            vector(put, SP - 0x30, [-1.0, -2.0, -(k as f32), 0.0]);
            vector(put, SP - 0x20, [1.0, 2.0, 3.0, 0.0]);
        }
        0x31_4710 => {
            args(put, &[ENTITY_A]);
            put(ENTITY_A + 0xc, SHAPE);
        }
        0x31_8e60 => {
            args(put, &[k % 8]);
            put(OBJ + 8, WORLD);
            put(OBJ + 0x1c, ENTITY_A);
            put(OBJ + 0x20, ENTITY_B);
            put(ENTITY_A + 0x64, k % 2);
            put(ENTITY_B + 0x64, k / 2 % 2);
            put(OBJ + 0xa4, k / 4 % 2);
        }
        0x31_8f10 | 0x31_8f30 => {
            args(put, &[k % 32]);
            put(OBJ + 0x30, BYTES);
            put(OBJ + 0x44, DATA);
            put(OBJ + 0xa0, PROPERTIES);
            bytes(put, BYTES, |i| (i * 7 + k) as u8);
        }
        0x31_8f50 => {
            args(put, &[E]);
            put(OBJ, BYTES);
            put(OBJ + 4, k % 7);
            bytes(
                put,
                BYTES,
                |i| {
                    if (i + k) % 3 == 0 { 0xff } else { i as u8 }
                },
            );
            array(put, E, DATA, k / 2 % 3, k);
        }
        0x31_8fb0 => {
            args(put, &[A, B, 0x1234, C]);
            put(C, D);
            put(D, E);
            put(D + 4, k % 3);
            for i in 0..3 {
                put(E + i * 0x30 + 0x20, (k + i) % 8);
            }
            put(OBJ + 8, WORLD);
            put(OBJ + 0xc, if k % 4 == 0 { 3 } else { 1 });
            put(OBJ + 0x30, BYTES);
            put(OBJ + 0x44, DATA);
            bytes(put, BYTES, |i| i as u8);
            put(A + 0x20, ENTITY_A);
            put(B + 0x20, ENTITY_B);
            put(ENTITY_A + 0x5c, k / 2 % 5);
            put(ENTITY_B + 0x5c, k / 3 % 5);
            put(ENTITY_A + 0x64, k / 4 % 2);
            put(ENTITY_B + 0x64, k / 8 % 2);
        }
        0x31_90a0 => {
            put(OBJ + 0xa4, flag);
            put(OBJ + 8, WORLD);
        }
        0x31_9110 => args(put, &[WORLD, ENTITY_A, ENTITY_B]),
        0x31_91c0 => {
            args(put, &[A, B, C]);
            put(A + 0x20, ENTITY_A);
            put(B + 0x20, ENTITY_B);
            put(OBJ + 8, WORLD);
        }
        0x31_b960 | 0x31_b970 | 0x31_9080 => args(put, &[A]),
        0x31_b990 => {
            cpu.ecx = OBJ + 8;
            put(OBJ + 0x14, if flag == 0 { OWNER } else { 0 });
        }
        0x31_b9c0 => args(put, &[k % 3]),
        0x31_b9e0 => {
            put(OBJ + 0xc, if k % 5 == 0 { 0 } else { ENTITY_A });
            put(OBJ + 0x10, if k % 7 == 0 { 0 } else { ENTITY_B });
            entity(put, ENTITY_A, 1 + (k / 4 % 2) as u16);
            entity(put, ENTITY_B, 1 + (k / 8 % 2) as u16);
        }
        0x31_bac0 | 0x31_bb30 => {
            args(put, &[if k % 3 == 0 { 0 } else { ENTITY_A }]);
            let held = if k % 4 == 0 { 0 } else { ENTITY_B };
            put(OBJ + 0xc, held);
            put(OBJ + 0x10, held);
            entity(put, ENTITY_A, 3);
            entity(put, ENTITY_B, 1 + (k / 8 % 2) as u16);
        }
        0x31_bbd0 => {
            args(put, &[A]);
            put(A, ENTITY_A);
            put(A + 4, ENTITY_B);
        }
        0x31_bc90 => {
            let count = 1 + k % 4;
            args(put, &[k / 4 % count]);
            put(OBJ + 0x14, OWNER);
            put(OBJ + 0x20, BYTES);
            put(OBJ + 0x24, 8);
            // Ids in reverse of their records, then free slots.
            bytes(put, BYTES, |i| {
                if i < count {
                    (count - 1 - i) as u8
                } else {
                    0xff
                }
            });
            put(OBJ + 0x38, count);
            put(OBJ + 0x90, PROPERTIES);
            put(OBJ + 0x94, count);
        }
        0x31_bd90 => {
            args(put, &[A]);
            put(OBJ + 0x94, k % 5);
        }
        0x31_bdf0 => args(put, &[A, B]),
        0x31_be20 => {
            args(put, &[k]);
            array(put, OBJ, BYTES, k / 2 % 6, k);
            bytes(put, BYTES, |i| {
                if k % 4 < 2 && i == k / 4 % 4 {
                    0xff
                } else {
                    i as u8
                }
            });
        }
        0x31_be80 => {
            let points = k % 4;
            let records = points + k / 4 % 3;
            args(put, &[A, B]);
            put(OBJ + 0x14, OWNER);
            array(put, OBJ + 0x20, BYTES, k % 3, k);
            put(OBJ + 0x34, DATA);
            put(OBJ + 0x38, points);
            put(OBJ + 0x3c, if flag == 1 { points } else { 16 });
            put(OBJ + 0x90, PROPERTIES);
            put(OBJ + 0x94, records);
            put(OBJ + 0x98, if k / 2 % 2 == 1 { records } else { 16 });
        }
        0x31_f5e0 => {
            args(put, &[A, B]);
            put(B + 4, C);
        }
        0x32_0290 => {
            args(put, &[A, k % 16, C, B]);
            put(B + 4, DATA);
        }
        0x37_5e68 => put(cpu.ebp - 0x10, if flag == 0 { OBJ } else { 0 }),
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_constraint_method_matches_retail_cpu_memory_and_calls() {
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
