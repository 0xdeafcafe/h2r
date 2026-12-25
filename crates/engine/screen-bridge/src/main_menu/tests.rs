use super::*;
use runtime::guest::Permissions;
use runtime::runner::HARNESS_EXIT;

/// The image words the bodies read and write, and the scratch heap.
const REGIONS: [(u32, usize); 5] = [
    (0x4e_3000, 0x1000),
    (0x51_0000, 0x1000),
    (0x51_e000, 0x1000),
    (0x54_d000, 0x6000),
    (0x60_0000, 0x1_0000),
];
const REQUEST: u32 = 0x60_0000;
/// The screen or list; the game settings constructor writes up to `+19b5h`.
const OBJECT: u32 = 0x60_1000;
const LIST: u32 = 0x60_3000;
const VTABLE: u32 = 0x60_4000;
const HANDLE: u32 = 0x60_5000;
const CHAIN: u32 = 0x60_5100;
const EVENT: u32 = 0x60_6000;
const BUILT: u32 = 0x60_7000;
const TAG: u32 = 0x60_a000;
const BLOCKS: u32 = 0x60_b000;
const TAG_TABLE: u32 = 0x60_c000;
const BITMAPS: u32 = 0x60_d000;
const SPRITES: u32 = 0x60_e000;
const SP: u32 = 0x60_f000;
/// The vtable slot `+1ch` and the bound loader.
const VIRTUALS: [(u32, u32); 2] = [(0x30_0000, 4), (0x30_0010, 4)];
const CASES: u32 = 64;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 1994);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        // A call ending a graph row returns to the next row's first byte.
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc <= end));
    }
}

/// The differential never answers an allocation with zero, since retail then
/// writes through address `6ch`.
#[test]
fn a_failed_allocation_faults_on_the_first_screen_write() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x60_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    mem.set_u32(SP + 0xc, REQUEST).unwrap();
    // Each loader, its allocation return and its `mov byte [edi+6ch], 1`.
    for (entry, back, write) in [
        (0x22_f11e, 0x13, 0x2f),
        (0x23_0616, 0xc, 0x30),
        (0x23_0691, 0xc, 0x2e),
        (0x2b_19dc, 0xc, 0x30),
        (0x2b_1b01, 0xc, 0x32),
        (0x2b_1b43, 0xc, 0x32),
        (0x2b_1b85, 0xc, 0x34),
        (0x2b_1bc9, 0xc, 0x32),
    ] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            ebx: REQUEST,
            ..CpuAbi::default()
        };
        let fault = (site.run)(entry + back, &mut cpu, &mut mem).unwrap_err();
        assert_eq!((fault.addr, fault.len), (0x6c, 1), "{entry:#x}");
        assert_eq!((cpu.eip, cpu.esp), (entry + write, SP), "{entry:#x}");
    }
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let write = (target == BIND_LOADER).then(|| (cpu.ecx.wrapping_add(0x1c), VIRTUALS[1].0));
    let n = k as usize;
    cpu.eax = match target {
        ALLOCATE => OBJECT,
        0x22_f15d | 0x23_0656 | 0x23_06cf | 0x2b_1a1c | 0x2b_1ab3 => BUILT,
        0x1a_480d => LIST,
        0x22_f871 => TAG,
        0x14_73b6 => 0x1234_5600 | [0, 0, 1][n % 3],
        0x22_f0ff => [0, 0, 0, 1][n % 4],
        // The next controller after the one in EAX.
        0x19_0262 if cpu.eax < 3 => cpu.eax + 1,
        0x19_0262 => u32::MAX,
        0x18_f911 => 0xabcd_0000 | [0, 1, 2][n % 3],
        0x19_01fc => k % 4,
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
    put(CHAIN + 4, [0, 1, 2, 31, 32, 33][n % 6]);
    put(OBJECT, VTABLE);
    put(VTABLE + 0x1c, VIRTUALS[0].0);
    put(LIST + 0x20, [0, 1, 3, u32::MAX][n % 4]);
    put(GUEST_MODE, k % 2);
    for user in 0..4 {
        put(USERS + user * 0xc70, ((k / 4) >> user & 1) << 4);
    }
    match entry {
        0x22_f0ff => {
            cpu.eax = OBJECT;
            put(OBJECT + 0x40, (k % 4) << 16 | 0xaa00_5555);
        }
        0x22_f15d | 0x2b_1942 => cpu.eax = OBJECT,
        0x22_f1ce => {
            cpu.edi = if k % 4 == 0 {
                0u32.wrapping_sub(0x710)
            } else {
                OBJECT
            }
        }
        0x22_f1f7 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x620, if k % 2 == 0 { OBJECT } else { 0 });
        }
        0x22_f28c => {
            cpu.ecx = OBJECT;
            put(TAG + 0x38, [2, 0, 3, 1][n / 2 % 4]);
            put(TAG + 0x3c, BLOCKS);
            put(TAGS, TAG_TABLE);
            for i in 0..3 {
                put(BLOCKS + i * 8 + 4, if i == 1 { u32::MAX } else { i });
                let bitmap = BITMAPS + i * 0x100;
                put(TAG_TABLE + i * 16 + 8, bitmap);
                put(bitmap + 0x44, [2, 0, 1][i as usize]);
                put(bitmap + 0x48, SPRITES);
            }
        }
        0x23_0656 | 0x2b_19bd | 0x2b_1a1c => cpu.esi = OBJECT,
        0x23_06cf | 0x2b_1a9e => cpu.edi = OBJECT,
        0x23_0888 | 0x23_0aff => cpu.eax = HANDLE,
        0x23_0700 => {
            // The saved ESI, then the return address.
            put(SP, 0x7777);
            put(SP + 4, HARNESS_EXIT);
        }
        0x23_0b32 => {
            cpu.ecx = OBJECT;
            put(PENDING_DIALOG, if k % 2 == 0 { u32::MAX } else { 5 });
            put(MENU_ROW, [u32::MAX, 0, 4, 5, 7][n % 5]);
        }
        0x23_0c2b => {
            cpu.ecx = OBJECT;
            put(SP + 4, EVENT);
            put(EVENT, if k % 7 == 0 { 4 } else { 5 });
            put(EVENT + 4, k % 4);
            put(EVENT + 8, [1, 0xd, 2, 0xc][n / 8 % 4]);
        }
        0x2b_198e => {
            cpu.ecx = OBJECT;
            put(SP + 4, EVENT);
        }
        0x2b_1c0b => cpu.ecx = OBJECT,
        0x2b_1c30 => {
            cpu.ecx = OBJECT;
            let modes = (k & 1) | (k >> 1 & 1) << 8 | (k >> 2 & 1) << 16;
            put(OBJECT + 0xb38, modes);
        }
        0x2b_1cca => cpu.esi = OBJECT,
        0x2b_1d60 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x220, k % 3);
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_main_menu_screen_method_matches_retail_cpu_memory_and_calls() {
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
