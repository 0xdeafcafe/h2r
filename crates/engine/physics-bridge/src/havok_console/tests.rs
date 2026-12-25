use super::*;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), (0x60_0000, 0x2000)];
const SP: u32 = 0x60_1e10;
const FS: u32 = 0x60_0100;
const CONSOLE: u32 = 0x60_0200;
const FACTORY: u32 = 0x60_0300;
const FACTORY_VTABLE: u32 = 0x60_0400;
const OUTPUT: u32 = 0x60_0500;
const ERROR: u32 = 0x60_0600;
const WRITER_VTABLE: u32 = 0x60_0700;
const OPEN_STREAM: u32 = 0x3f_e000;
const DELETE: u32 = 0x3f_e100;
const VIRTUALS: [(u32, u32); 2] = [(OPEN_STREAM, 4), (DELETE, 4)];

fn world(_: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    put(FS, 0xffff_ffff);
    cpu.fs_base = FS;
    cpu.ecx = CONSOLE;

    put(STREAM_FACTORY, FACTORY);
    put(FACTORY, FACTORY_VTABLE);
    put(FACTORY_VTABLE + 4, OPEN_STREAM);
    put(OUTPUT, WRITER_VTABLE);
    put(ERROR, WRITER_VTABLE);
    put(WRITER_VTABLE, DELETE);

    // Independent live-reference, keep-alive and deleting cases for each
    // stream. WRAP_WRITER writes the stream field of each ostream.
    put(OUTPUT + 4, if case % 3 == 0 { 2 << 16 } else { 1 << 16 });
    put(ERROR + 4, if case / 3 % 3 == 0 { 2 << 16 } else { 1 << 16 });
}

fn answer(target: u32, case: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut store = None;
    cpu.eax = match target {
        OPEN_STREAM if cpu.eax == FACTORY_VTABLE => OUTPUT,
        OPEN_STREAM => ERROR,
        WRAP_WRITER => {
            // The supplied writer occupies +8 in the ostream. The first
            // wrapper belongs to stdout, the second to stderr.
            let writer = if cpu.ecx == CONSOLE + 8 {
                OUTPUT
            } else {
                ERROR
            };
            store = Some((cpu.ecx + 8, writer));
            cpu.ecx
        }
        LAST_REFERENCE if cpu.edi == OUTPUT => 0x5500_0000 | u32::from(case % 3 == 1),
        LAST_REFERENCE => 0x5500_0000 | u32::from(case / 3 % 3 == 1),
        DESTROY_OSTREAM | DELETE => 0x5600_0000 | case,
        _ => unreachable!("unexpected console callee {target:#x}"),
    };
    cpu.ecx = 0x4400_0000 | case;
    cpu.edx = 0x6600_0000 | case;
    store
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn default_console_lifetime_matches_retail() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: 9,
            world,
            answer,
        },
    );
}
