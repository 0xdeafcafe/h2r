use super::*;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const REGIONS: [(u32, usize); 4] = [
    (0x41_2000, 0x1000),
    (0x41_4000, 0x1000),
    (0x45_d000, 0x1000),
    (0x60_0000, 0x2000),
];
const SP: u32 = 0x60_1e0c;
const BODY: u32 = 0x60_0100;
const CINFO: u32 = 0x60_0200;
const ENTITY_A: u32 = 0x60_0300;
const ENTITY_B: u32 = 0x60_0400;
const MOTION_A: u32 = 0x60_0500;
const MOTION_B: u32 = 0x60_0700;
const QUERY_IN: u32 = 0x60_0900;
const QUERY_OUT: u32 = 0x60_0a00;
const BOOL: u32 = 0x60_0b00;
const ALT_TABLE: u32 = 0x60_0c00;
const FS: u32 = 0x60_0d00;
const ALT_VALIDATE: u32 = 0x30_0000;
const VIRTUALS: [(u32, u32); 2] = [(VALID, 4), (ALT_VALIDATE, 4)];

type Put<'a> = &'a mut dyn FnMut(u32, u32);

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 1036);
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

fn vector(put: Put, at: u32, values: [f32; 4]) {
    for (i, value) in values.into_iter().enumerate() {
        put(at + i as u32 * 4, value.to_bits());
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    cpu.ecx = BODY;
    cpu.fs_base = FS;
    cpu.x87.control = 0x037f | ((k % 4) as u16) << 10;
    cpu.mxcsr = 0x1f80 | (k % 4) << 13;
    put(FS, 0x60_1f00);
    put(SP, HARNESS_EXIT);
    put(SP + 4, if entry == VALID { BOOL } else { CINFO });
    put(0x41_22dc, 0.01f32.to_bits());
    put(0x45_dbc0, 1.0f32.to_bits());
    for lane in 0..4 {
        put(0x41_24a0 + lane * 4, 0x8000_0000);
    }
    put(HINGE_VTABLE + 28, VALID);
    put(ALT_TABLE + 28, ALT_VALIDATE);
    put(BODY, if k % 2 == 0 { HINGE_VTABLE } else { ALT_TABLE });
    put(BODY + 12, ENTITY_A);
    put(BODY + 16, ENTITY_B);
    put(ENTITY_A + 60, MOTION_A);
    put(ENTITY_B + 60, MOTION_B);
    let pivot_a = [1.0, -0.5, 0.25, 0.0];
    let pivot_b = [-1.0, 0.25, -0.5, 0.0];
    let mut axis_a = [1.0, 0.0, 0.0, 0.0];
    let mut perpend_a = [0.0, 1.0, 0.0, 0.0];
    let mut axis_b = [0.0, 0.0, 1.0, 0.0];
    if entry == VALID {
        match k % 6 {
            1 => perpend_a[0] = 0.5,
            2 => axis_a[0] = 0.5,
            3 => perpend_a[1] = 0.5,
            4 => axis_b[2] = 0.5,
            5 => axis_b[2] = f32::NAN,
            _ => {}
        }
    }
    for (offset, value) in [
        (32, pivot_a),
        (48, axis_a),
        (64, perpend_a),
        (80, pivot_b),
        (96, axis_b),
    ] {
        vector(put, BODY + offset, value);
    }
    for (offset, value) in [
        (16, pivot_a),
        (32, pivot_b),
        (48, axis_b),
        (64, axis_a),
        (80, perpend_a),
    ] {
        vector(put, CINFO + offset, value);
    }
    for (motion, x, y, z, t) in [
        (
            MOTION_A,
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [1.25, -0.5, 0.25, 0.0],
        ),
        (
            MOTION_B,
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.5, 1.25, -0.75, 0.0],
        ),
    ] {
        for (i, column) in [x, y, z, t].into_iter().enumerate() {
            vector(put, motion + 0x80 + i as u32 * 16, column);
        }
    }
    if entry == 0x31_3ef0 {
        put(SP + 4, QUERY_IN);
        put(SP + 8, QUERY_OUT);
    }
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let dst = cpu.ecx;
    cpu.eax = 0x1010_0000 | k;
    cpu.ecx = 0x2020_0000 | k;
    cpu.edx = 0x3030_0000 | k;
    match target {
        BASE_CINFO | BASE_CONSTRUCT => Some((dst, 0x4abc_0000 | k)),
        BASE_GET => Some((CINFO, 0x4def_0000 | k)),
        BASE_UPDATE => Some((BODY + 24, k)),
        VALID | ALT_VALIDATE => Some((SP + 4, CINFO | (k % 2))),
        BUILD_HEADER | BUILD_ANGULAR | BUILD_POINTS => Some((QUERY_OUT, target)),
        _ => panic!("unexpected hinge callee {target:#x}"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn hinge_callbacks_match_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: 12,
            world,
            answer,
        },
    );
}
