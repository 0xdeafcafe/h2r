use super::*;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const REGIONS: [(u32, usize); 4] = [
    (0x41_2000, 0x1000),
    (0x46_1000, 0x1000),
    (0x48_0000, 0x1000),
    (0x60_0000, 0x2000),
];
const SP: u32 = 0x60_1e10;
const FRAME: u32 = ((SP - 4) & !7) - 0x48 - 16;
const CLOCK: u32 = 0x60_0100;
const ALLOCATOR: u32 = 0x60_0200;
const ALLOCATOR_VTABLE: u32 = 0x60_0300;
const ALLOCATE: u32 = 0x3f_f100;
const TEST_TICK: u32 = 0x3f_f200;
const VIRTUALS: [(u32, u32); 2] = [(ALLOCATE, 8), (TEST_TICK, 0)];
const FREQUENCY: u32 = 0x2bb5_c755;

// Ordinary ratio, low-word carry in both deltas, ratio above the cap,
// unordered 0/0. The remaining cases take the cached return.
const TICKS: [[u64; 2]; 4] = [
    [16, 272],
    [0xffff_ffe0, 0x1_0000_0040],
    [0, 0x20_0000],
    [7, 7],
];
const COUNTERS: [[u64; 2]; 4] = [
    [64, 576],
    [0xffff_fff0, 0x1_0000_0020],
    [100, 101],
    [100, 100],
];

fn world(_: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    cpu.ecx = CLOCK;
    cpu.x87.control = 0x037f | ((case % 4) as u16) << 10;
    put(CLOCK, CLOCK_VTABLE);
    put(CLOCK_VTABLE + 4, TEST_TICK);
    put(MEMORY, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VTABLE);
    put(ALLOCATOR_VTABLE + 0x10, ALLOCATE);
    put(SINGLETON_HEAD, 0x46_1e64);

    let cap = 1_000_000.0f64.to_bits();
    put(CALIBRATION_CAP, cap as u32);
    put(CALIBRATION_CAP + 4, (cap >> 32) as u32);
    put(TICKS_PER_SECOND, if case == 4 { FREQUENCY } else { 0 });
    put(TICKS_PER_SECOND + 4, u32::from(case == 5));

    let index = (case % 4) as usize;
    put(FRAME + 0x3c, (COUNTERS[index][0] >> 32) as u32);
    put(FRAME + 0x34, (COUNTERS[index][1] >> 32) as u32);
}

fn answer(target: u32, case: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let index = (case % 4) as usize;
    match target {
        ALLOCATE => cpu.eax = CLOCK,
        TEST_TICK => {
            let second = usize::from(cpu.edx != CLOCK_VTABLE);
            let tick = TICKS[index][second];
            (cpu.eax, cpu.edx) = (tick as u32, (tick >> 32) as u32);
        }
        QUERY_COUNTER => {
            // The first sample reaches its output through EAX, the
            // second through ECX. Their high dwords are fixture seeds.
            let second = usize::from(cpu.eax != FRAME + 0x38);
            let address = [FRAME + 0x38, FRAME + 0x30][second];
            let counter = COUNTERS[index][second];
            cpu.eax = 1;
            cpu.ecx = address;
            cpu.edx = (counter >> 32) as u32;
            return Some((address, counter as u32));
        }
        QUERY_FREQUENCY => {
            cpu.eax = 1;
            return Some((TICKS_PER_SECOND, FREQUENCY));
        }
        FTOL => {
            // Model the retained CRT call's truncating qword result and pop.
            let mut rounding = cpu.x87;
            rounding.control |= 3 << 10;
            let (code, store) = fp::st_i64(&rounding, 0);
            assert_eq!(code, status::OK);
            fp::store_commit(&mut cpu.x87, store.status, true);
            let bits = store.value as u64;
            (cpu.eax, cpu.edx) = (bits as u32, (bits >> 32) as u32);
        }
        _ => unreachable!("unexpected clock callee {target:#x}"),
    }
    None
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn clock_reads_and_calibration_match_retail() {
    crate::harness::compare_with_budget(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: 6,
            world,
            answer,
        },
        40_000,
    );
}
