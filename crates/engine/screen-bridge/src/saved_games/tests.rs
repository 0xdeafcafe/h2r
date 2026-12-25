use super::*;
use runtime::guest::Permissions;
use runtime::runner::HARNESS_EXIT;

/// The image words the bodies read and write, and the scratch heap.
const REGIONS: [(u32, usize); 5] = [
    (0x4e_6000, 0x1000),
    (0x50_2000, 0x1000),
    (0x51_e000, 0x1000),
    (0x54_d000, 0x2000),
    (0x60_0000, 0x1_0000),
];
/// The screen, list or pool.
const OBJECT: u32 = 0x60_1000;
/// What an allocation returns.
const BUFFER: u32 = 0x60_2000;
/// What a screen constructor returns.
const BUILT: u32 = 0x60_3000;
const VTABLE: u32 = 0x60_4000;
const HANDLE: u32 = 0x60_5000;
const CHAIN: u32 = 0x60_5100;
const ROW: u32 = 0x60_5200;
const EVENT: u32 = 0x60_5300;
const OUT: u32 = 0x60_5400;
const ITEMS: u32 = 0x60_5500;
const DATA: u32 = 0x60_6000;
const ARRAY: u32 = 0x60_6100;
const DATUMS: u32 = 0x60_7000;
const TABLE: u32 = 0x60_8000;
const SOURCE: u32 = 0x60_9000;
const GAME_GLOBALS: u32 = 0x60_a000;
const SP: u32 = 0x60_f000;
/// The vtable slot `+30h` and the bound loader.
const VIRTUALS: [(u32, u32); 2] = [(0x30_0000, 0), (0x30_0010, 4)];
const CASES: u32 = 64;
const BYTES: usize = 2685;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), BYTES);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc <= end));
    }
}

/// The differential never answers a screen allocation with zero, since retail
/// then writes through the null screen.
#[test]
fn a_failed_screen_allocation_faults_on_the_first_write() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x60_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    for (entry, at, len, write) in [
        (0x2b_a666, 0x6c, 1, 0x2e),
        (0x2b_aa9b, 0x614, 4, 0x2e),
        (0x2b_aae7, 0x6c, 1, 0x31),
    ] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            ..CpuAbi::default()
        };
        let fault = (site.run)(entry + 0xc, &mut cpu, &mut mem).unwrap_err();
        assert_eq!((fault.addr, fault.len), (at, len), "{entry:#x}");
        assert_eq!((cpu.eip, cpu.esp), (entry + write, SP), "{entry:#x}");
    }
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let (eax, ecx, edi, esi) = (cpu.eax, cpu.ecx, cpu.edi, cpu.esi);
    // keep_waiting leaves the work pointer in ECX and the zero in EDX.
    if target != PENDING {
        cpu.ecx = 0x4444_0000 | k;
        cpu.edx = 0xdead_0000 | k;
    }
    let flag = |on: bool| 0xabcd_ef00 | u32::from(on);
    let mut write = None;
    cpu.eax = match target {
        // Only the storage work has EAX's source, ESI, zeroed here.
        ALLOCATE if esi == 0 && k % 5 == 0 => 0,
        ALLOCATE | 0x12_3d40 => BUFFER,
        0x13_8800 => flag(k % 2 == 1),
        0x21_2f10 | 0x1a_0680 => flag(k / 4 % 2 == 1),
        BLOCK_SAVING if k % 4 == 0 => 0,
        BLOCK_SAVING => BUFFER,
        PENDING => flag(k / 2 % 2 == 1),
        0x21_5561 => k % 3,
        0x21_6ce0 | 0x18_fc75 => flag(k / 2 % 2 == 1),
        0x22_edb8 if k % 4 == 3 => 0,
        0x22_edb8 => ROW,
        0x23_7758 | 0x2b_ab33 => BUILT,
        0x1a_480d => DATA,
        ADD_DATUM => 0xabcd_0000 | k % 8,
        BIND_LOADER => {
            write = Some((ecx.wrapping_add(0x1c), VIRTUALS[1].0));
            0x5500_0000 | k
        }
        // The wanted game type lands at `ebp - 0fch`; ECX counts the rows.
        NEW_ITERATOR => {
            cpu.ecx = 0;
            write = Some((eax.wrapping_add(0x44), k % 12));
            if k % 5 == 0 { u32::MAX } else { k % 4 }
        }
        NEXT_ROW => {
            cpu.ecx = ecx + 1;
            write = Some((edi, DATUMS + ecx * 8));
            flag(ecx < k % 7)
        }
        _ => 0x5500_0000 | k,
    };
    write
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    let n = k as usize;
    put(SP, HARNESS_EXIT);
    put(SP + 4, OBJECT);
    for at in [8, 0xc, 0x10, 0x14] {
        put(SP + at, OUT + at);
    }
    put(TIME, 100_000);
    put(SAVES_IN_FLIGHT, k);
    put(GAME, GAME_GLOBALS);
    put(GAME_GLOBALS + 8, [3, 1][n / 2 % 2]);
    put(GUEST_MODE, k % 2);
    match entry {
        0x21_5367 | 0x21_53dd => {
            put(SP + 4, k % 4);
            put(SP + 0xc, SOURCE);
            put(SP + 0x10, k / 2 % 2);
        }
        0x21_5454 => {
            put(SP + 4, if k % 3 == 0 { 0 } else { OBJECT });
            put(SP + 8, k);
        }
        0x21_54b4 => put(SP + 4, if k % 2 == 0 { 0 } else { BUFFER }),
        0x21_54cd => cpu.esi = BUFFER,
        0x21_5513 | 0x21_5561 => {
            cpu.eax = OBJECT;
            for i in 0..8 {
                let item = ITEMS + i * 4;
                put(OBJECT + 4 + i * 4, if k >> i & 1 == 1 { item } else { 0 });
                put(item, (k + i) % 3 % 2);
            }
        }
        0x21_5541 => {
            cpu.ecx = OBJECT;
            for i in 0..8 {
                put(OBJECT + 4 + i * 4, u32::from(i < k % 9));
            }
        }
        0x21_5593 => {
            put(SP + 8, OUT);
            put(SP + 0x10, OUT + 4);
            put(OBJECT, u32::from(k % 3 != 0) | (k % 2) << 16);
            put(OBJECT + 0x110, 100_000 - [0, 600, 1500, 4000][n % 4]);
        }
        0x21_55f4 => {
            put(SP + 8, OUT);
            put(
                OBJECT,
                100_000 - [0, 500, 600, 1000, 1001, 2999, 3000, 4000][n % 8],
            );
        }
        0x21_5651 => put(SP + 4, [0, 500, 501, 2999, 3000, u32::MAX][n % 6]),
        0x21_566f => put(SP + 8, k % 2),
        0x22_c041 | 0x22_c075 => {
            let index = [u32::MAX, 0, 1, 4, 5, 0x8000_0000, 3, 2][n % 8];
            cpu.edx = index;
            cpu.ecx = index;
            put(OBJECTIVES, TABLE);
            for i in 0..5 {
                put(TABLE + i * 4, (k >> i & 1) * 2);
            }
        }
        0x2b_a666 | 0x2b_aa9b | 0x2b_aae7 => {
            put(SP + 4, EVENT);
            put(EVENT, k << 16 | 0x1234);
            put(EVENT + 4, 0x4000_0000 | k);
            put(EVENT + 8, 0x8000_0000 | k);
        }
        0x2b_a798 => {
            put(SP + 4, OBJECT);
            put(OBJECT + 0x70, 0x5a5a_0000 | [0, 1, 2, 3, 0xffff][n / 4 % 5]);
        }
        0x2b_a7e3 => {
            cpu.ecx = OBJECT;
            put(SP + 4, HANDLE);
            put(SP + 8, ROW);
            put(HANDLE, CHAIN);
            put(CHAIN + 4, k % 4);
            put(ROW, [0, 1, 2, 3, u32::MAX][n % 5]);
            put(OBJECT + 0x88, k / 5 % 3);
        }
        0x2b_a8a0 | 0x2b_a9ab => {
            put(SP + 4, k % 4);
            put(PROFILE_FILE, (k / 4 % 2) << 21 | 1);
            put(VARIANT_FILE, (k / 4 % 2) << 21 | 1);
        }
        0x2b_a8e9 | 0x2b_a9f4 => {
            put(SP + 4, k % 4);
            put(PROFILE_FILE, (k % 2) << 21 | 1);
            put(VARIANT_FILE, (k % 2) << 21 | 1);
        }
        0x2b_a953 => {
            cpu.esi = k % 4;
            put(PROFILE_FILE, (k % 2) << 21 | k);
        }
        0x2b_aa60 => {
            cpu.eax = OBJECT;
            put(OBJECT, VTABLE);
            put(VTABLE + 0x30, VIRTUALS[0].0);
            put(SP + 4, k % 4);
            put(VARIANT_FILE, (k / 4 % 2) << 21);
        }
        0x2b_aba2 | 0x2b_ac02 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x614, k % 3);
        }
        0x2b_ac18 => {
            cpu.ecx = OBJECT;
            put(SP + 4, EVENT);
            put(EVENT, if k % 5 == 0 { 4 } else { 5 });
            put(EVENT + 8, [1, 0xd, 2, 0][n % 4]);
            put(OBJECT + 0x614, k / 4 % 2);
        }
        0x2c_55f8 => {
            cpu.esi = OBJECT;
            put(DATA + 0x44, ARRAY);
        }
        0x2c_5759 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x508, [0, 1, 0x100, 0x1_0000][n % 4]);
        }
        0x2c_5782 | 0x2c_9fa2 => {
            cpu.ebx = OBJECT;
            put(OBJECT + 0x70, DATA);
            for i in 0..8 {
                // The row's game type at `+2`, or its file at `+4`.
                put(DATUMS + i * 8, ((i * 3 + k) % 9) << 16);
                put(DATUMS + i * 8 + 4, i % 4);
            }
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_saved_game_screen_method_matches_retail_cpu_memory_and_calls() {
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
