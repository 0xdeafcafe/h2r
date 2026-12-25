use super::*;
use runtime::{CpuAbi, runner::HARNESS_EXIT};
use x87::abi as fp;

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
const FS: u32 = 0x60_0c00;
const ALT_TABLE: u32 = 0x60_0d00;
const ALT_VALIDATE: u32 = 0x30_0000;
const VIRTUALS: [(u32, u32); 2] = [(VALID, 4), (ALT_VALIDATE, 4)];

type Put<'a> = &'a mut dyn FnMut(u32, u32);

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 1737);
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

fn constants(put: Put) {
    let image = crate::harness::image();
    for (at, words) in [
        (0x41_22dc, 1),
        (TURN, 1),
        (0x41_24a0, 4),
        (0x41_485c, 1),
        (0x45_dbc0, 1),
        (ZERO, 1),
    ] {
        let bytes = image.xbe.bytes_at(at, words * 4).unwrap();
        for (i, word) in bytes.chunks_exact(4).enumerate() {
            put(
                at + i as u32 * 4,
                u32::from_le_bytes(word.try_into().unwrap()),
            );
        }
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    cpu.ecx = BODY;
    cpu.fs_base = FS;
    cpu.x87.control = 0x037f | ((k % 4) as u16) << 10;
    cpu.mxcsr = 0x1f80 | (k % 4) << 13;
    constants(put);
    put(FS, 0x60_1f00);
    put(SP, HARNESS_EXIT);
    put(SP + 4, if entry == VALID { BOOL } else { CINFO });
    put(VTABLE + 28, VALID);
    put(ALT_TABLE + 28, ALT_VALIDATE);
    put(BODY, if k % 2 == 0 { VTABLE } else { ALT_TABLE });
    put(BODY + 12, ENTITY_A);
    put(BODY + 16, ENTITY_B);
    put(ENTITY_A + 60, MOTION_A);
    put(ENTITY_B + 60, MOTION_B);

    let pivot_a = [1.0, -0.5, 0.25, 0.0];
    let mut axis_a = [1.0, 0.0, 0.0, 0.0];
    let mut perp_a = [0.0, 1.0, 0.0, 0.0];
    let mut base_a = [0.0, 0.0, 1.0, 0.0];
    let pivot_b = [-1.0, 0.25, -0.5, 0.0];
    let mut axis_b = [1.0, 0.0, 0.0, 0.0];
    let mut base_b = [0.0, 1.0, 0.0, 0.0];
    let mut limits: [f32; 2] = [-1.0, 1.0];
    if entry == VALID {
        match k % 12 {
            1 => base_a[1] = 0.5,
            2 => base_b[0] = 0.5,
            3 => perp_a[1] = 0.5,
            4 => base_a[2] = 0.5,
            5 => axis_b[0] = 0.5,
            6 => axis_a[0] = 0.5,
            7 => limits = [-2.0, -0.5],
            8 => limits = [0.5, 1.25],
            9 => limits = [-4.0, 4.0],
            10 => limits = [1.0, 7.5],
            11 => limits[0] = f32::NAN,
            _ => {}
        }
    }
    for ((record, body), values) in FRAME_FIELDS
        .into_iter()
        .zip([pivot_a, axis_a, perp_a, base_a, pivot_b, axis_b, base_b])
    {
        vector(put, BODY + body, values);
        vector(put, CINFO + record, values);
    }
    let friction = [0.0f32, 0.75, -0.5, f32::NAN][k as usize % 4];
    for (base, offset) in [(BODY, 200), (CINFO, 128)] {
        put(base + offset, limits[0].to_bits());
        put(base + offset + 4, limits[1].to_bits());
        put(base + offset + 8, friction.to_bits());
    }
    let last = [10.0f32, -10.0, 0.0][k as usize % 3];
    put(BODY + 212, last.to_bits());

    let columns_a = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [1.0, -0.5, 0.25, 0.0],
    ];
    let columns_b = [
        [0.0, 1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.25, -0.5, 1.0, 0.0],
    ];
    for (motion, columns) in [(MOTION_A, columns_a), (MOTION_B, columns_b)] {
        for (i, column) in columns.into_iter().enumerate() {
            vector(put, motion + 128 + i as u32 * 16, column);
        }
    }
    if entry == 0x31_3810 {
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
        BASE_CINFO | BASE_CONSTRUCT | CCI_UPDATE => Some((dst, 0x4abc_0000 | k)),
        BASE_GET => Some((CINFO, 0x4def_0000 | k)),
        BASE_UPDATE => Some((BODY + 24, k)),
        VALID | ALT_VALIDATE => Some((SP + 4, CINFO | (k % 2))),
        BUILD_HEADER | BUILD_ANGULAR | BUILD_FRICTION | BUILD_LIMIT | BUILD_POINTS => {
            Some((QUERY_OUT, target))
        }
        ATAN2 => {
            let angle = (k % 7) as f32 * 0.25 - 0.75;
            fp::ld_f32(&mut cpu.x87, angle.to_bits());
            None
        }
        _ => panic!("unexpected limited-hinge callee {target:#x}"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn limited_hinge_callbacks_match_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: 24,
            world,
            answer,
        },
    );
}
