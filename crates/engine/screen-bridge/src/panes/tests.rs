use super::*;
use runtime::{guest::Permissions, runner::HARNESS_EXIT};

const LIST: u32 = 0x600000;
const SOURCE: u32 = 0x603000;
const SP: u32 = 0x605000;
const REGIONS: [(u32, usize); 2] = [(0x46e000, 4096), (LIST, 0x6000)];

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    cpu.ecx = LIST;
    let offset = match entry {
        0x2b2d81 => 0x688,
        0x2b3923 => 0x29a8,
        0x2b3efc => 0x1818,
        _ => 0u32,
    };
    if offset != 0 && k % 4 == 3 {
        cpu.ecx = offset.wrapping_neg();
    }
    put(LIST + 0x684, LIST + offset + (k & 1));
    put(FRIENDS, if k % 3 == 0 { 0 } else { SOURCE });
    put(CLAN, if k % 3 == 1 { 0 } else { SOURCE });
    put(SOURCE + 0x3c, k);
    put(LIST + 0x4ac, k ^ (k & 1));
}

fn answer(_: u32, k: u32, c: &mut CpuAbi) -> Option<(u32, u32)> {
    c.eax = k;
    c.edx = !k;
    c.ecx = 0;
    None
}

#[test]
#[ignore = "requires H2_XBE"]
fn pane_selection_and_list_refresh_match_retail() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &[],
            regions: &REGIONS,
            sp: SP,
            cases: 12,
            world,
            answer,
        },
    );
}

#[test]
fn failed_revision_store_preserves_flags() {
    let mut m = Guest::new();
    m.map_zeroed(LIST, 4096, Permissions::READ).unwrap();
    let mut c = CpuAbi {
        eflags: 0x43,
        ..CpuAbi::default()
    };
    let err = invalidate(0x2b2e1e, &mut c, &mut m, LIST).unwrap_err();
    assert_eq!((err.addr, c.eip, c.eflags), (LIST + 0x4ac, 0x2b2e1e, 0x43));
    assert_eq!(err.access, runtime::guest::Access::Write);
}
