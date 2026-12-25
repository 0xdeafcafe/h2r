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
const FS: u32 = 0x60_0c00;
const ALT_TABLE: u32 = 0x60_0d00;
const ALT_VALIDATE: u32 = 0x30_0000;
const VIRTUALS: [(u32, u32); 2] = [(VALID, 4), (ALT_VALIDATE, 4)];

const FRAME: u32 = ((SP - 4) & !15) - 0xe4 - 12;
const WORLD_PIVOT_A: u32 = FRAME + 96;
const WORLD_PIVOT_B: u32 = FRAME + 160;
const WORLD_SLIDE: u32 = FRAME + 80;
const WORLD_PERP: u32 = FRAME + 64;

type Put<'a> = &'a mut dyn FnMut(u32, u32);

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 1462);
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
    put(0x45_dbd8, 0);
    put(VTABLE + 28, VALID);
    put(ALT_TABLE + 28, ALT_VALIDATE);
    put(BODY, if k % 2 == 0 { VTABLE } else { ALT_TABLE });
    put(BODY + 12, ENTITY_A);
    put(BODY + 16, ENTITY_B);
    put(ENTITY_A + 60, MOTION_A);
    put(ENTITY_B + 60, MOTION_B);

    let mut slide = [1.0, 0.0, 0.0, 0.0];
    let mut perp = [0.0, 1.0, 0.0, 0.0];
    let mut limits: [f32; 2] = [-1.0, 1.0];
    if entry == VALID {
        match k % 7 {
            1 => perp[0] = 0.25,
            2 => perp[1] = 0.25,
            3 => slide[0] = 0.25,
            4 => limits = [1.0, -1.0],
            5 => limits = [1.0, 1.0],
            6 => limits[0] = f32::NAN,
            _ => {}
        }
    }
    let columns = [
        [1.0, -0.5, 0.25, 0.0],
        [-1.0, 0.25, -0.5, 0.0],
        [4.0, 5.0, 6.0, 7.0],
        slide,
        perp,
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    for (i, values) in columns.into_iter().enumerate() {
        vector(put, BODY + 32 + i as u32 * 16, values);
        vector(put, CINFO + 16 + i as u32 * 16, values);
    }
    let friction = [0.0f32, 0.75, -0.5, f32::NAN][k as usize % 4];
    for (base, offset) in [(BODY, 160), (CINFO, 144)] {
        put(base + offset, limits[0].to_bits());
        put(base + offset + 4, limits[1].to_bits());
        put(base + offset + 8, friction.to_bits());
    }
    for motion in [MOTION_A, MOTION_B] {
        for (i, column) in [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]
        .into_iter()
        .enumerate()
        {
            vector(put, motion + 128 + i as u32 * 16, column);
        }
    }
    if entry == 0x31_4fc0 {
        put(SP + 4, QUERY_IN);
        put(SP + 8, QUERY_OUT);
        for (at, column) in [
            (FRAME + 176, [1.0, 0.0, 0.0, 0.0]),
            (FRAME + 192, [0.0, 1.0, 0.0, 0.0]),
            (FRAME + 208, [0.0, 0.0, 1.0, 0.0]),
            (WORLD_PIVOT_A, [0.0, 0.5, 0.25, 0.0]),
            (WORLD_PIVOT_B, [0.0, -0.25, -0.5, 0.0]),
            (WORLD_SLIDE, [0.0; 4]),
            (WORLD_PERP, [0.0, 1.0, 0.0, 0.0]),
        ] {
            vector(put, at, column);
        }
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
        BUILD_HEADER | BUILD_ANGULAR | BUILD_LINEAR | BUILD_LIMIT | BUILD_FRICTION => {
            Some((QUERY_OUT, target))
        }
        MULTIPLY_MATRICES => Some((dst, 1.0f32.to_bits())),
        TRANSFORM_POSITION => {
            let x = match dst {
                WORLD_PIVOT_A => 0.5 + k as f32 * 0.25,
                WORLD_PIVOT_B => -0.5,
                _ => panic!("transform wrote unexpected pivot {dst:#x}"),
            };
            Some((dst, x.to_bits()))
        }
        ROTATE_DIRECTION => {
            let x: f32 = match dst {
                WORLD_SLIDE => 1.0,
                WORLD_PERP => 0.0,
                _ => panic!("rotation wrote unexpected direction {dst:#x}"),
            };
            Some((dst, x.to_bits()))
        }
        _ => panic!("unexpected prismatic callee {target:#x}"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn prismatic_callbacks_match_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: 28,
            world,
            answer,
        },
    );
}
