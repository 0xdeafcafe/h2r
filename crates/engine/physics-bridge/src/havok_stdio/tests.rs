use super::*;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), (0x60_0000, 0x2000)];
const SP: u32 = 0x60_1e10;
const FS: u32 = 0x60_0100;
const ALLOCATOR: u32 = 0x60_0200;
const ALLOCATOR_VTABLE: u32 = 0x60_0300;
const RAW: u32 = 0x60_0400;
const RAW_VTABLE: u32 = 0x60_0500;
const BUFFERED: u32 = 0x60_0600;
const NAME: u32 = 0x60_0700;
const RESULT: u32 = 0x60_0800;
const FILE: u32 = 0x60_0900;
const ALLOCATE: u32 = 0x3f_e000;
const IS_OK: u32 = 0x3f_e100;
const DELETE: u32 = 0x3f_e200;
const VIRTUALS: [(u32, u32); 3] = [(ALLOCATE, 8), (IS_OK, 4), (DELETE, 4)];

fn world(entry: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    put(SP + 4, NAME);
    put(FS, 0xffff_ffff);
    cpu.fs_base = FS;
    cpu.ecx = RAW;

    put(MEMORY, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VTABLE);
    put(ALLOCATOR_VTABLE + 0x10, ALLOCATE);
    put(RAW, RAW_VTABLE);
    put(RAW_VTABLE, DELETE);
    put(RAW_VTABLE + 0x10, IS_OK);
    put(RAW + 4, (1 + case / 2 % 2) << 16);
    put(NAME, u32::from_le_bytes(*b"log\0"));
    put(RESULT, case % 2);
    match entry {
        0x2d_7990 => put(RAW + 0xc, if case % 2 == 0 { FILE } else { 0 }),
        0x2d_7bd0 => {
            put(RAW + 8, if case % 3 == 0 { 0 } else { FILE });
            put(RAW + 0xc, case / 3 % 2);
        }
        _ => {}
    }
}

fn answer(target: u32, case: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    cpu.eax = match target {
        ALLOCATE if cpu.esi != RAW => RAW,
        ALLOCATE => BUFFERED,
        READER | WRITER | BUFFERED_READER | BUFFERED_WRITER => cpu.ecx,
        IS_OK => RESULT,
        LAST_REFERENCE => 0x5500_0000 | (case / 4 % 2),
        DELETE | FCLOSE => 0x5600_0000 | case,
        _ => unreachable!("unexpected stdio callee {target:#x}"),
    };
    cpu.ecx = 0x4400_0000 | case;
    cpu.edx = 0x6600_0000 | case;
    None
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn stdio_factories_and_destructors_match_retail() {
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
