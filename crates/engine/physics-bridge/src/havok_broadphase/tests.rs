use crate::havok_broadphase::SITES;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const BASE: u32 = 0x60_0000;
const REGION_LEN: usize = 0x1000;
const END: u32 = BASE + REGION_LEN as u32;
const STACK: u32 = BASE + 0xd00;
const REGIONS: [(u32, usize); 1] = [(BASE, REGION_LEN)];

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broadphase_handler_leaves_match_the_lifted_image() {
    crate::harness::compare(
        &SITES,
        &[],
        &[],
        crate::harness::Fixture {
            virtuals: &[],
            regions: &REGIONS,
            sp: STACK,
            cases: 24,
            world: |_, case, cpu, put| {
                cpu.ecx = BASE + 0x20 * case;
                put(STACK, HARNESS_EXIT);
            },
            answer: |_, _, _| unreachable!("a handler lifetime callback has no callee"),
        },
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broadphase_handler_leaves_match_the_lifted_fault_prefixes() {
    let cpu = |site: usize, handler, stack| CpuAbi {
        eip: SITES[site].entry,
        ecx: handler,
        esp: stack,
        eax: 0x1122_3344,
        edx: 0x2233_4455,
        esi: 0x3344_5566,
        edi: 0x4455_6677,
        eflags: 0x8d7,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let bytes = [0xa5; REGION_LEN];
    crate::harness::compare_leaf_faults(
        &SITES[0],
        BASE,
        &bytes,
        &[cpu(0, END, STACK), cpu(0, BASE, END)],
    );
    crate::harness::compare_leaf_faults(
        &SITES[1],
        BASE,
        &bytes,
        &[
            cpu(1, BASE, BASE),
            cpu(1, BASE, BASE + 4),
            cpu(1, END - 0x100, STACK),
            cpu(1, BASE - 0x20, STACK),
            cpu(1, BASE, END),
        ],
    );
}
