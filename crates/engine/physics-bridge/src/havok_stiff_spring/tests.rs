use super::*;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const REGIONS: [(u32, usize); 2] = [(0x45_d000, 0x1000), (0x60_0000, 0x2000)];
const SP: u32 = 0x60_1e0c;
const BODY: u32 = 0x60_0100;
const CINFO: u32 = 0x60_0200;
const ENTITY_A: u32 = 0x60_0300;
const ENTITY_B: u32 = 0x60_0400;
const MOTION_A: u32 = 0x60_0500;
const MOTION_B: u32 = 0x60_0700;
const QUERY_IN: u32 = 0x60_0900;
const QUERY_OUT: u32 = 0x60_0a00;

/// After the aligned frame, its allocation and three saved registers.
const FRAME: u32 = ((SP - 4) & !15) - 0x44 - 12;
const WORLD_PIVOT_A: u32 = FRAME + 32;
const WORLD_PIVOT_B: u32 = FRAME + 48;

type Put<'a> = &'a mut dyn FnMut(u32, u32);

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 498);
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
    cpu.x87.control = 0x037f | ((k % 4) as u16) << 10;
    cpu.mxcsr = 0x1f80 | (k % 4) << 13;
    put(0x45_dbd8, 0);
    put(SP, HARNESS_EXIT);
    put(SP + 4, CINFO);
    put(BODY + 12, ENTITY_A);
    put(BODY + 16, ENTITY_B);
    put(ENTITY_A + 60, MOTION_A);
    put(ENTITY_B + 60, MOTION_B);
    vector(put, BODY + 32, [1.0, -0.5, 0.25, 0.0]);
    vector(put, BODY + 48, [-1.0, 0.25, -0.5, 0.0]);
    vector(put, CINFO + 16, [1.0, 2.0, 3.0, 4.0]);
    vector(put, CINFO + 32, [5.0, 6.0, 7.0, 8.0]);
    put(CINFO + 48, 9.0f32.to_bits());
    let rest = [0.0, -0.0, 3.125, -1.0, f32::NAN][k as usize % 5];
    put(BODY + 64, rest.to_bits());
    if entry == 0x31_49e0 {
        put(SP + 4, QUERY_IN);
        put(SP + 8, QUERY_OUT);
        // The narrow transform responses write the X lanes. These fixture
        // YZW lanes give distinct, coincident and nearly coincident pivots.
        let y = if k % 3 == 0 { 0.0 } else { 0.5 };
        let z = if k % 3 == 1 { -0.25 } else { 0.0 };
        vector(put, WORLD_PIVOT_A, [0.0, y, z, 0.0]);
        vector(put, WORLD_PIVOT_B, [0.0; 4]);
    }
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let dst = cpu.ecx;
    cpu.eax = 0x1010_0000 | k;
    cpu.ecx = 0x2020_0000 | k;
    cpu.edx = 0x3030_0000 | k;
    match target {
        TRANSFORM_POSITION => {
            let value: f32 = match (dst, k % 3) {
                (WORLD_PIVOT_A, 0) | (WORLD_PIVOT_B, _) => 0.0,
                (WORLD_PIVOT_A, 1) => 0.375,
                (WORLD_PIVOT_A, _) => f32::EPSILON,
                _ => panic!("transform wrote unexpected pivot {dst:#x}"),
            };
            Some((dst, value.to_bits()))
        }
        BASE_CINFO | BASE_CONSTRUCT | BASE_DESTROY => Some((dst, 0x4abc_0000 | k)),
        BASE_GET => Some((CINFO, 0x4def_0000 | k)),
        BUILD_HEADER | BUILD_LINEAR | REPLACE_RHS => Some((QUERY_OUT, target)),
        BASE_UPDATE => Some((BODY + 24, k)),
        _ => panic!("unexpected stiff-spring callee {target:#x}"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn stiff_spring_callbacks_match_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &[],
            regions: &REGIONS,
            sp: SP,
            cases: 15,
            world,
            answer,
        },
    );
}
