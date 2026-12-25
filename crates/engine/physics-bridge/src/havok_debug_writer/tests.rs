use super::*;
use runtime::{CpuAbi, Dispatch, runner::HARNESS_EXIT};

const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), (0x60_0000, 0x2000)];
const SP: u32 = 0x60_1e10;
const ALLOCATOR: u32 = 0x60_0300;
const VTABLE: u32 = 0x60_0400;
const DATA: u32 = 0x60_0500;
const BUFFER: u32 = 0x60_0600;
const ALLOCATE: u32 = 0x3f_e000;
const RELEASE: u32 = 0x3f_e100;
const VIRTUALS: [(u32, u32); 2] = [(ALLOCATE, 8), (RELEASE, 12)];

fn world(entry: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    let count = [0, 4, 4, 9, u32::MAX - 1][case as usize];
    put(MEMORY, ALLOCATOR);
    put(ALLOCATOR, VTABLE);
    put(VTABLE + 0x10, ALLOCATE);
    put(VTABLE + 0x14, RELEASE);
    put(DATA - 4, u32::from_le_bytes(*b"prev"));
    put(
        DATA,
        u32::from_le_bytes(if case == 1 { *b"yes\0" } else { *b"some" }),
    );
    put(DATA + 4, u32::from_le_bytes(*b"text"));
    put(DATA + 8, u32::from_le_bytes(*b"!\0\0\0"));
    put(BUFFER, 0);

    match entry {
        0x2d_7c00 => {
            put(SP, HARNESS_EXIT);
            put(SP + 4, DATA);
            put(SP + 8, count);
        }
        0x2d_7c20 => {
            put(SP, cpu.ebp);
            put(SP + 4, cpu.esi);
            put(SP + 8, HARNESS_EXIT);
            put(SP + 12, DATA);
            put(SP + 16, count);
            cpu.ebp = DATA;
            cpu.esi = count;
        }
        0x2d_7c65 => {
            put(SP, cpu.edi);
            put(SP + 4, cpu.ebx);
            put(SP + 8, cpu.ebp);
            put(SP + 12, cpu.esi);
            put(SP + 16, HARNESS_EXIT);
            put(SP + 20, DATA);
            put(SP + 24, count);
            cpu.edi = BUFFER;
            cpu.ebx = count.wrapping_add(1);
            cpu.esi = count;
        }
        _ => unreachable!("unexpected fixture entry {entry:#x}"),
    }
}

fn answer(target: u32, case: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    cpu.eax = match target {
        ALLOCATE => BUFFER,
        OUTPUT_DEBUG_STRING => 0x3300_0000 | case,
        PRINTF => 0x5500_0000 | case,
        RELEASE => 0x6600_0000 | case,
        _ => unreachable!("unexpected debug writer callee {target:#x}"),
    };
    cpu.ecx = 0x4400_0000 | case;
    cpu.edx = 0x2200_0000 | case;
    None
}

// Compare each alias with an actual frame from the shared function. This
// gives the test's isolated dispatch ownership of its own continuations.
static ALIASES: [Site; 2] = [
    Site {
        resumes: &[0x2d_7c2b],
        ..SITES[1]
    },
    Site {
        resumes: &[0x2d_7c70, 0x2d_7c8c],
        ..SITES[2]
    },
];

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn debug_writer_lifetime_matches_retail() {
    for sites in [&SITES[..1], &ALIASES[..]] {
        crate::harness::compare(
            sites,
            &CALLEES,
            &REFERENCES,
            crate::harness::Fixture {
                virtuals: &VIRTUALS,
                regions: &REGIONS,
                sp: SP,
                cases: 5,
                world,
                answer,
            },
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn debug_writer_aliases_install_as_entries_and_resumes() {
    let mut dispatch = Dispatch::default();
    let name = "Havok debug writer";
    let image = crate::harness::image();
    crate::callback_abi::install(
        &mut dispatch,
        name,
        &SITES,
        |at, len| image.xbe.bytes_at(at, len).ok(),
        SITES.iter().map(|site| site.entry),
    )
    .unwrap();
    for alias in &SITES[1..] {
        assert_eq!(dispatch.override_name(alias.entry), Some(name));
        assert!(dispatch.resume_claimed(alias.entry));
    }
}
