use super::*;
use runtime::guest::Permissions;
use runtime::runner::HARNESS_EXIT;

/// Text `+3Ch` and `+4`, and screen `+50h` and `+54h`.
const VIRTUALS: [(u32, u32); 4] = [
    (0x30_0000, 0),
    (0x30_0010, 4),
    (0x30_0020, 0),
    (0x30_0030, 0),
];
/// The globals the bodies touch, then the objects and stack.
const REGIONS: [(u32, usize); 2] = [(0x50_4000, 0x1000), (0x60_0000, 0x6_0000)];
const SP: u32 = 0x65_8000;
const CASES: u32 = 192;

const ROW: u32 = 0x60_0000;
const DATUMS: u32 = 0x60_0400;
const DATA: u32 = 0x60_0800;
const VTABLE: u32 = 0x60_0c00;
const PLAYER: u32 = 0x60_1000;
const SESSION: u32 = 0x60_4000;
const GAME: u32 = 0x60_6000;
const TAG: u32 = 0x60_8000;
const DESCRIPTOR: u32 = 0x60_9000;
const INFO: u32 = 0x60_a000;
const BUFFER: u32 = 0x60_b000;
const REQUEST: u32 = 0x60_c000;
const OBJECT: u32 = 0x60_e000;
const BUILT: u32 = 0x61_0000;
/// A screen or row all of whose children are tested before use.
const GUARDED: u32 = 0x62_0000;
const SCREEN: u32 = 0x63_0000;

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let (eax, ecx, esi) = (cpu.eax, cpu.ecx, cpu.esi);
    cpu.ecx = 0xc000_0000 + k;
    cpu.edx = 0xd000_0000 + k;
    let flag = |on: bool| 0xbb00 | u32::from(on);
    let some = |on: bool, value: u32| if on { value } else { 0 };
    let player = some(eax < 0x100 || k % 11 != 10, PLAYER + (eax & 1) * 0x100);
    let mut wrote = None;
    cpu.eax = match target {
        // The loaders write through the constructed screen.
        ALLOCATE | 0x24_f902 | 0x2b_8572 => BUILT,
        NEW_DATUMS | DATUMS_VALID => DATUMS,
        // Only the roster (ESI = FFFFh) is failed here: the first squad row and
        // the member rows index by the handle without testing it.
        ADD_DATUM if k % 6 == 5 && esi == 0xffff => u32::MAX,
        ADD_DATUM => k % 3,
        DATUM_AT => some(k % 5 != 1, DATA),
        ADD_AT if k % 4 == 3 => u32::MAX,
        ADD_AT => 0x40 + k % 8,
        FIND_CHILD => some(ecx != GUARDED || k / 7 % 3 != 0, ROW),
        FOCUSED => (k % 7).wrapping_sub(1),
        0x19_9ba5 => flag(k & 1 != 0),
        0x19_9bbf => some(k % 8 != 7, SESSION),
        0x19_9b6a if eax == u32::MAX && k % 9 != 8 => 0x10 + k % 4,
        0x19_9b6a => u32::MAX,
        0xb_35e0 => some(k % 6 != 5, DESCRIPTOR),
        0x19_c1f0 | 0x19_c5f0 => some(k % 5 != 4, INFO),
        0x19_10d9 => 0x68 + k % 2,
        // The level iterator yields once: its first call sees the datums.
        0x6_b380 => {
            let more = eax == DATUMS && k % 13 != 12;
            wrote = more.then_some((esi, DATA));
            flag(more)
        }
        0x19_ab0e | 0x19_aaa5 => player,
        0x19_a951 => flag((eax ^ k) & 1 != 0),
        0x19_a9b4 => flag((eax + k) % 3 != 0),
        0x19_ab77 => flag((eax + k) % 3 == 0),
        0x19_9dc9 => {
            // The first out pointer is in EAX, the Quickmatch one in ECX.
            let out = if eax != 0 { eax } else { ecx };
            wrote = Some((out, (k % 19).wrapping_sub(1)));
            flag(k & 1 != 0)
        }
        0x19_9ebc | 0x19_9ef8 => k % 20,
        0x25_142f => k % 4,
        0x19_a0c5 => flag(k / 4 & 1 != 0),
        0x19_a127 => flag(k / 8 & 1 != 0),
        0x19_9cfc => k % 13,
        0x19_9d7c => k % 5,
        0x18_f911 => k / 2 & 1,
        0x6_c7e0 | 0x19_a107 | 0x7_aaa0 => flag(k & 1 != 0),
        0x6_49c0 => some(k % 5 != 4, OBJECT),
        0x22_f871 => some(eax != SCREEN || k % 13 != 12, TAG),
        0x5_9590 if k % 3 == 0 => u32::MAX,
        0x5_9590 => 1,
        0x23_0195 => BUFFER,
        0x7_5870 => 0x1000 + k,
        0x7_5890 => [0x100, 0x4000][(k & 1) as usize],
        0x8_ca70 => flag(k / 2 & 1 != 0),
        0x21_7b70 => (k % 3).wrapping_sub(1),
        0x25_30a4 => some(k % 4 != 3, GAME),
        0x5_9260 => flag(k / 3 & 1 != 0),
        0x5_9330 => flag(k / 5 & 1 != 0),
        0x30_0000 => {
            wrote = Some((ROW, VTABLE));
            ROW
        }
        0x30_0020 => k % 4,
        _ => 0xa000_0000 | k & 1,
    };
    wrote
}

/// Twelve-byte squad rows: a session id and a locked byte.
fn squad_rows(k: u32, put: &mut dyn FnMut(u32, u32)) {
    for row in 0..3 {
        let id = if k % 9 == 8 { u32::MAX } else { 0x20 + row };
        put(DATA + row * 12 + 4, id);
        put(DATA + row * 12 + 8, u32::from(k % 5 == 0));
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    for at in 1..8 {
        put(SP + at * 4, 0x1234_0000 + at);
    }
    put(VTABLE + 4, 0x30_0010);
    put(VTABLE + 0x3c, 0x30_0000);
    put(VTABLE + 0x50, 0x30_0020);
    put(VTABLE + 0x54, 0x30_0030);
    put(ROW, VTABLE);
    put(SCREEN, VTABLE);
    put(SCREEN + 0x70, DATUMS);
    put(DATUMS + 0x3c, k % 3);
    put(DATUMS + 0x44, DATA);
    put(TAG + 0x1c, if k % 4 == 3 { u32::MAX } else { 7 });
    put(INFO + 0xc, if k % 7 == 6 { u32::MAX } else { 5 });
    // Signed team bytes, ranks and titles of the two players.
    for (at, step) in [(PLAYER, 1), (PLAYER + 0x100, 7)] {
        let n = k / step;
        put(at + 0x7c, ((n % 11).wrapping_sub(1) & 0xff) | (n % 5) << 16);
        put(at + 0x80, (n % 4) << 8);
    }
    let handle = if k % 7 == 0 { u32::MAX } else { k % 3 };

    match entry {
        0x24_f8c6 | 0x2b_8536 => put(SP + 4, REQUEST),
        0x24_f902 | 0x2b_8572 | 0x2b_8323 => cpu.eax = SCREEN,
        0x24_f927 | 0x25_14fd | 0x2b_85d9 => cpu.ecx = SCREEN,
        0x25_17e2 => {
            put(SP + 4, REQUEST);
            put(SP + 8, ROW);
            // Vary the player index independently of the membership answer.
            put(SP + 0xc, 0x100 + k / 2);
        }
        0x25_1b39 => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x40, u32::from(k % 7 == 0) << 17);
            put(SCREEN + 0x618, if k % 3 == 0 { k % 4 } else { 9 });
        }
        0x25_1c91 => {
            cpu.esi = BUFFER;
            put(SP + 4, 0x20);
        }
        0x25_1d84 => cpu.ebx = SCREEN,
        0x25_1f8d => {
            cpu.ebx = GUARDED;
            put(GUARDED + 0x620, u32::from(k % 3 == 0));
        }
        0x25_2c6a => {
            cpu.ecx = SCREEN;
            put(SP + 4, GUARDED);
            put(GUARDED + 0x70, handle);
            squad_rows(k, put);
            put(SESSION + 0x14, k % 4);
            put(SESSION + 0x9c, (k / 4 % 11) << 16);
        }
        0x25_2ed8 => {
            put(SP + 4, SCREEN);
            put(SCREEN + 0x70, if k % 13 == 12 { 0 } else { DATUMS });
            put(SCREEN + 0x324, u32::from(k % 11 != 10));
            for row in 0..5 {
                let empty = k % 4 == 0 && row == 0;
                put(
                    SCREEN + 0xf8 + row * 0x80,
                    if empty { u32::MAX } else { 0x30 + row },
                );
            }
            put(DESCRIPTOR + 0x44, u32::from(k % 4 != 1));
            // Our own address in the frame, matched by some sessions.
            for i in 0..9 {
                put(SP - 0x38 + i * 4, 0x5500 + i);
                put(
                    SESSION + 0x70 + i * 4,
                    0x5500 + i + u32::from(k % 3 == 0 && i == 8),
                );
            }
        }
        0x25_30a4 => {
            cpu.eax = SCREEN;
            squad_rows(k, put);
        }
        0x25_3339 => {
            cpu.ecx = GUARDED;
            put(GUARDED + 0x40, u32::from(k % 11 == 0) << 17);
            put(GAME + 0xa0, k % 9);
            put(GAME + 0xa8, k / 9 % 5);
            put(GAME + 0xb0, k & 1);
            put(GAME + 0xbc, k % 5);
        }
        0x2b_186e => {
            put(SP + 4, SCREEN);
            put(SP + 0xc, REQUEST);
            put(SP + 0x10, REQUEST + 4);
            put(SCREEN + 0x224, (k & 1) | (k >> 1 & 1) << 16);
        }
        0x2b_2310 => put(0x50_493c, k),
        0x2b_83db => {
            cpu.ecx = SCREEN;
            put(SP + 4, GUARDED);
            put(GUARDED + 0x70, handle);
        }
        0x2b_8446 => cpu.ebx = SCREEN,
        0x2c_4ff5 => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x824, 0x68);
            put(DATA + 4, 0x68 + k / 2 % 2);
        }
        0x2c_5049 => {
            cpu.ecx = SCREEN;
            put(SP + 4, REQUEST);
            put(REQUEST + 0x70, handle);
        }
        0x2c_51a2 => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x684, DATUMS);
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_progress_method_matches_retail() {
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

#[test]
fn sites_are_ordered_and_callees_unique() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 5285);
    assert!(
        SITES
            .windows(2)
            .all(|pair| pair[0].entry + pair[0].len as u32 <= pair[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc < end));
    }
    for (at, callee) in CALLEES.iter().enumerate() {
        assert!(CALLEES[at + 1..].iter().all(|other| other.0 != callee.0));
    }
}

#[test]
fn a_failed_allocation_faults_where_retail_does() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x60_0000, 0x1000, Permissions::RW).unwrap();
    for entry in [0x24_f8c6, 0x2b_8536] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            esp: 0x60_0800,
            ..CpuAbi::default()
        };
        let fault = (site.run)(entry + 0xc, &mut cpu, &mut mem).unwrap_err();
        assert_eq!(
            (fault.addr, fault.len, cpu.eip),
            (0x6c, 1, entry + 0x2c),
            "{entry:#x}"
        );
    }
}
