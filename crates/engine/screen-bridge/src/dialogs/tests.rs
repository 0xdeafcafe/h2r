use super::*;
use runtime::{guest::Permissions, runner::HARNESS_EXIT};

/// The image constant the save dialog's constructor loads, and the scratch.
const REGIONS: [(u32, usize); 2] = [(0x45_d000, 0x1000), (0x60_0000, 0x1_0000)];
const REQUEST: u32 = 0x60_0000;
const EVENT: u32 = 0x60_0100;
const ITEM: u32 = 0x60_0200;
const LIST: u32 = 0x60_0300;
const ENTRIES: u32 = 0x60_0800;
const LABELS: u32 = 0x60_0c00;
const OBJECT: u32 = 0x60_1000;
const BUILT: u32 = 0x60_3000;
const HANDLE: u32 = 0x60_4000;
const CHAIN: u32 = 0x60_4100;
const SP: u32 = 0x60_f000;
/// The bound loader, the one-argument callbacks and the choice callback.
const VIRTUALS: [(u32, u32); 3] = [(0x30_0000, 4), (0x30_0010, 4), (0x30_0020, 8)];
const CASES: u32 = 48;
/// EDI in the worlds whose allocation may fail.
const NULLABLE: u32 = 0xd1a1;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 2499);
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

#[test]
fn events_and_loaders_are_chosen_as_retail_does() {
    let mut mem = Guest::new();
    mem.map_zeroed(REGIONS[1].0, REGIONS[1].1 as u32, Permissions::RW)
        .unwrap();
    mem.set_u32(SP, HARNESS_EXIT).unwrap();
    mem.set_u32(SP + 4, EVENT).unwrap();
    mem.set_u32(EVENT, 5).unwrap();
    for (button, taken) in [(1, 1), (3, 1), (13, 1), (2, 0), (0, 0)] {
        mem.set_u32(EVENT + 8, button).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            ..CpuAbi::default()
        };
        error_event(0x19_b70b, &mut cpu, &mut mem).unwrap();
        assert_eq!((cpu.eax & 0xff, cpu.esp), (taken, SP + 8), "{button}");
    }
    for (coop, loader) in [(0, 0x2b_130a), (1, 0x2b_136d)] {
        mem.set_u8(OBJECT + 0xe34, coop).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            ecx: OBJECT,
            ..CpuAbi::default()
        };
        campaign_loader(0x2b_13ea, &mut cpu, &mut mem).unwrap();
        assert_eq!(cpu.eax, loader);
    }
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let write = (target == BIND_LOADER).then(|| (cpu.ecx.wrapping_add(0x1c), VIRTUALS[0].0));
    let fails = cpu.edi == NULLABLE && k % 4 == 3;
    cpu.eax = match target {
        ALLOCATE if fails => 0,
        ALLOCATE => OBJECT,
        t if t == VIRTUALS[0].0 && fails => 0,
        t if t == VIRTUALS[0].0 => OBJECT,
        t if t == VIRTUALS[1].0 || t == VIRTUALS[2].0 => {
            if k % 3 == 0 {
                0x5555_5500
            } else {
                1
            }
        }
        OK_CTOR | CONFIRM_CTOR | SAVE_CTOR | COOP_CTOR | DIFFICULTY_CTOR | CHOICE_CTOR => BUILT,
        FIND_CHILD | LIST_OWNER | 0x16_bae0 if k % 3 == 0 => 0,
        FIND_CHILD | LIST_OWNER | 0x16_bae0 => ITEM,
        HIGHLIGHTED => [0, 1, 2, 3, 4, 5, 0xffff][k as usize % 7],
        NEW_DATUMS => LIST,
        NEW_DATUM => 0x1234_0000 | (k % 4),
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    write
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    let n = k as usize;
    put(SP, HARNESS_EXIT);
    put(SP + 4, REQUEST);
    put(HANDLE, CHAIN);
    put(LIST + 0x44, ENTRIES);
    match entry {
        0x19_b527 | 0x19_b5af | 0x19_b7f8 | 0x19_bb66 | 0x2b_130a | 0x2b_136d => cpu.edi = NULLABLE,
        0x19_b62e | 0x2a_caf3 | 0x2a_cba0 | 0x2b_14a3 | 0x2b_8bd6 => cpu.eax = OBJECT,
        0x19_b83c | 0x19_b8b1 | 0x2b_13b3 | 0x2b_8c51 => cpu.esi = OBJECT,
        0x19_bba8 => cpu.edi = OBJECT,
        0x19_b70b => {
            put(SP + 4, EVENT);
            put(EVENT, if k % 7 == 6 { 4 } else { 5 });
            put(EVENT + 8, [1, 3, 13, 2, 0][n % 5]);
        }
        0x19_bc8e => {
            cpu.ecx = OBJECT;
            put(SP + 4, EVENT);
            put(EVENT, if k % 7 == 6 { 4 } else { 5 });
            put(EVENT + 8, [1, 13, 2][n % 3]);
        }
        // A negative offset leaves the handler pointer null.
        0x19_b8d0 => {
            cpu.edi = if k % 4 == 3 {
                0u32.wrapping_sub(0xf1c)
            } else {
                OBJECT
            }
        }
        0x19_b97a => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0xf34, if k % 2 == 0 { VIRTUALS[1].0 } else { 0 });
            put(SP + 4, HANDLE);
        }
        0x19_bb1e => {
            cpu.ecx = OBJECT;
            put(SP + 4, HANDLE);
            put(SP + 8, ITEM);
            put(ITEM, k % 2);
            put(OBJECT + 0x188, if k % 8 < 6 { VIRTUALS[1].0 } else { 0 });
            put(OBJECT + 0x18c, if k % 5 != 0 { VIRTUALS[1].0 } else { 0 });
        }
        0x19_bc0c => {
            cpu.ecx = OBJECT;
            if k % 4 == 1 {
                cpu.eflags |= 0x400;
            }
        }
        0x19_bc60 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0xe14, k % 4);
        }
        0x2a_cc8c => {
            put(SP + 4, EVENT);
            put(EVENT, if k % 2 == 0 { 5 } else { 4 });
        }
        0x2a_cc9c => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x618, k % 2);
            put(OBJECT + 0x620, if k % 3 != 0 { VIRTUALS[1].0 } else { 0 });
        }
        0x2b_13ea => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0xe34, k % 2);
        }
        0x2b_160c => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x70, LIST);
        }
        0x2b_1845 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x220, k % 2);
        }
        0x2b_18b7 => {
            cpu.eax = OBJECT;
            put(OBJECT + 0x70, LIST);
        }
        0x2b_18d5 | 0x2b_8bad => cpu.ecx = OBJECT,
        0x2b_8b1a => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x70, if k % 4 == 0 { 0 } else { LIST });
            put(LIST + 0x3c, [0, 4, 5, u32::MAX][n / 4 % 4]);
        }
        0x2b_8ccf => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x70, LIST);
            put(SP + 4, ITEM);
            put(ITEM + 0x70, 0xabcd_0000 | (k % 4));
        }
        0x2b_8d07 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x70, LIST);
            put(OBJECT + 0x288, if k % 4 == 3 { 0 } else { VIRTUALS[2].0 });
            put(SP + 4, HANDLE);
            put(SP + 8, ITEM);
            put(ITEM, 0xabcd_0000 | (k % 4));
        }
        0x2b_8d50 => {
            cpu.edi = OBJECT;
            put(SP + 4, [0, 1, 3, u32::MAX][n % 4]);
            put(SP + 8, LABELS);
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_dialog_method_matches_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: CASES,
            world,
            answer,
        },
    );
}
