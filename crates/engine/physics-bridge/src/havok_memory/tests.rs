use super::*;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), HEAP];
const SP: u32 = 0x60_f000;
const ALLOCATOR: u32 = 0x60_0000;
const VTABLE: u32 = 0x60_0100;
const STACK: u32 = 0x60_0200;
const PREVIOUS_BLOCK: u32 = 0x60_1000;
const NEXT_BLOCK: u32 = 0x60_3000;
const NEW_INSTANCE: u32 = 0x60_9000;

const ALLOC: u32 = 0x30_0000;
const FREE: u32 = 0x30_0010;
const DESTROY: u32 = 0x30_0020;
const VIRTUALS: [(u32, u32); 3] = [(ALLOC, 8), (FREE, 12), (DESTROY, 4)];

fn world(entry: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    put(
        MEMORY,
        if entry == 0x2d_6fe0 && case / 4 % 3 == 0 {
            0
        } else {
            ALLOCATOR
        },
    );
    put(ALLOCATOR, VTABLE);
    put(ALLOCATOR + 4, [0, 1, 2, u32::MAX][case as usize % 4]);
    put(VTABLE + 0x10, ALLOC);
    put(VTABLE + 0x14, FREE);
    put(VTABLE + 0x20, DESTROY);
    put(STACK + 8, PREVIOUS_BLOCK + 0x100);
    put(STACK + 0xc, 0x1000 - 0x100);
    put(STACK + 0x10, PREVIOUS_BLOCK);
    put(STACK + 0x14, PREVIOUS_BLOCK + 0x10);
    for (offset, value) in [0x60_8100, 0xf00, 0x60_8000, 0x60_8010]
        .into_iter()
        .enumerate()
    {
        put(PREVIOUS_BLOCK + 4 * offset as u32, value);
    }
    cpu.ecx = STACK;
    match entry {
        0x2d_6fc0 => {
            put(SP + 4, NEXT_BLOCK);
            put(SP + 8, 0x100 + case);
        }
        0x2d_6fe0 => put(SP + 4, NEW_INSTANCE),
        0x2d_7020 => put(
            SP + 4,
            [0, 0xf00, 0x1000, 0x1001, 0x5000, u32::MAX][case as usize % 6],
        ),
        0x2d_7090 => {
            put(SP + 4, PREVIOUS_BLOCK + 0x100);
            put(SP + 8, 0x100);
        }
        _ => {
            put(SP + 4, NEW_INSTANCE);
            put(NEW_INSTANCE + 4, 0xdead_0000 | (16 + case));
        }
    }
}

fn answer(target: u32, case: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    cpu.eax = if target == ALLOC {
        NEXT_BLOCK
    } else {
        0x5500_0000 | case
    };
    cpu.ecx = 0x4400_0000 | case;
    cpu.edx = 0xdead_0000 | case;
    None
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn allocator_and_stack_methods_match_retail() {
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
