use super::*;
use runtime::{guest::Permissions, runner::HARNESS_EXIT};
const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The image words the bodies read and write.
const REGIONS: [(u32, usize); 4] = [
    (0x51_0000, 0x1000),
    (0x54_7000, 0x1000),
    (0x54_e000, 0x4000),
    HEAP,
];
const REQUEST: u32 = 0x60_0000;
const OBJECT: u32 = 0x60_1000;
const LIST: u32 = 0x60_2000;
const GAME: u32 = 0x60_3000;
const HANDLE: u32 = 0x60_4000;
const CHAIN: u32 = 0x60_5000;
const VTABLE: u32 = 0x60_6000;
const BUILT: u32 = 0x60_7000;
const ITEM: u32 = 0x60_8000;
const EVENT: u32 = 0x60_9000;
const SP: u32 = 0x60_f000;
/// The virtual slots `+0x50` and `+0x54` and the bound loader.
const VIRTUALS: [(u32, u32); 3] = [(0x30_0000, 0), (0x30_0010, 0), (0x30_0020, 4)];
const CASES: u32 = 40;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 756);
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
fn faults_report_the_instruction_and_keep_the_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    mem.set_u32(SP + 0xc, REQUEST).unwrap();
    // A failed allocation faults on the first screen write.
    for entry in [0x23_1db5, 0x23_20c4] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            ..CpuAbi::default()
        };
        let fault = (site.run)(entry + 0xc, &mut cpu, &mut mem).unwrap_err();
        assert_eq!((fault.addr, fault.len), (0x6c, 1));
        assert_eq!((cpu.eip, cpu.esp, cpu.ebx), (entry + 0x2e, SP, REQUEST));
    }
    for (pc, run) in [
        (0x23_206a, pause_screen as Run),
        (0x23_1e60, handle_event as Run),
    ] {
        let mut cpu = CpuAbi {
            esp: SP,
            edi: 0x7000_0000,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        mem.set_u32(SP + 4, 0x7000_0000).unwrap();
        let from = if pc == 0x23_1e60 { 0x23_1e5c } else { pc };
        run(from, &mut cpu, &mut mem).unwrap_err();
        assert_eq!((cpu.eip, cpu.esp, cpu.eflags), (pc, SP, 0x8d7));
    }
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let write = (target == BIND_LOADER).then(|| (cpu.ecx.wrapping_add(0x1c), VIRTUALS[2].0));
    cpu.eax = match target {
        ALLOCATE => OBJECT,
        CONTROLS_CTOR | PAUSE_CTOR => BUILT,
        NEW_DATUMS => LIST,
        FIND_CHILD if k % 3 == 0 => 0,
        FIND_CHILD => ITEM,
        USER_OF => [u32::MAX, 0, 1, 2, 3][k as usize % 5],
        DIFFICULTY => 0xabcd_0000 | [0, 1, 2, 3, 0xffff][k as usize % 5],
        IS_NETWORKED => 0x1234_5600 | [0, 1, 0x80][k as usize % 3],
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
    put(GAME, 0);
    put(PLAYERS, GAME);
    put(HANDLE, CHAIN);
    put(CHAIN + 4, [0, 1, 2, 31, 32, 33][n % 6]);
    put(OBJECT, VTABLE);
    put(VTABLE + 0x50, VIRTUALS[0].0);
    put(VTABLE + 0x54, VIRTUALS[1].0);
    put(LIST + 0x20, [0, 1, 3, u32::MAX][n % 4]);
    match entry {
        0x23_1e2e => cpu.ecx = OBJECT,
        0x23_1e5c => {
            put(SP + 4, EVENT);
            put(EVENT, if k % 4 == 0 { 4 } else { 5 });
            put(EVENT + 8, if k % 2 == 0 { 0xc } else { 0xb });
        }
        0x23_1e88 => cpu.esi = OBJECT,
        0x23_203e => cpu.edi = OBJECT,
        0x23_217b => cpu.eax = HANDLE,
        0x23_21ab => {
            cpu.esi = OBJECT;
            put(SP + 4, HANDLE);
        }
        0x23_21fc => put(SP + 8, HANDLE),
        0x23_2371 => cpu.eax = [0, 1, 2, 3, 4, 5, 9, u32::MAX][n % 8],
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_pause_screen_method_matches_retail_cpu_memory_and_calls() {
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
