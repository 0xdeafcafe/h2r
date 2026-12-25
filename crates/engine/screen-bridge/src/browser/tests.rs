use super::*;
use runtime::guest::Permissions;
use runtime::runner::HARNESS_EXIT;

/// Virtual methods the text widgets reach, with what they pop.
const VIRTUALS: [(u32, u32); 2] = [(0x30_0000, 0), (0x30_0010, 4)];
/// The fixed globals the bodies touch, then the objects and stack.
const REGIONS: [(u32, usize); 4] = [
    (0x47_0000, 0x1000),
    (0x51_0000, 0x1000),
    (0x51_e000, 0x1000),
    (0x60_0000, 0x5_0000),
];
const SP: u32 = 0x64_8000;
const CASES: u32 = 96;

/// A widget, datum or row the bodies follow from the list.
const ROW: u32 = 0x60_0000;
const DATUMS: u32 = 0x60_0400;
const DATA: u32 = 0x60_0800;
const VTABLE: u32 = 0x60_0c00;
const PLAYER: u32 = 0x60_1000;
/// The object ECX, ESI, EDI or EBX points at.
const LIST: u32 = 0x61_0000;

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    // The text widgets' own rows never go missing.
    let owned = cpu.ebx == ROW || cpu.esi == ROW;
    // The playlist iterator yields once: only its first call sees ECX the list.
    let first = cpu.ecx == LIST;
    let local = cpu.edi;
    cpu.ecx = 0xc000_0000 + k;
    cpu.edx = 0xd000_0000 + k;
    cpu.eax = match target {
        PLAYER_OF => PLAYER + (cpu.esi == PLAYER) as u32 * 0x100,
        SEARCH_STATE => k % 10,
        STAGE => k % 4,
        HOPPER => (k % 3).wrapping_sub(1),
        // A failed allocation faults in retail; see the fault test.
        ALLOCATE | CONSTRUCT | BROWSER_CTOR => LIST,
        NEW_DATUMS => (k % 3 != 0) as u32 * DATUMS,
        FIND_CHILD => (owned || k % 5 != 0) as u32 * ROW,
        FOCUSED => (k % 7).wrapping_sub(1),
        FOCUSED_DATUM | PLAYLIST_DATUM | CACHED_PLAYLIST => (k % 5 != 1) as u32 * DATA,
        MAP_INFO => (k % 3 != 0) as u32 * DATA,
        NEXT_ITEM => {
            cpu.eax = 0xa000_0000 | (first && k % 13 != 0) as u32;
            return Some((local, DATA));
        }
        0x30_0000 => ROW,
        _ => 0xa000_0000 | k & 1,
    };
    // A text widget's buffer is itself a virtual object.
    (target == 0x30_0000).then_some((ROW, VTABLE))
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    for at in 1..8 {
        put(SP + at * 4, 0x1234_0000 + at);
    }
    put(VTABLE + 4, 0x30_0010);
    put(VTABLE + 0x3c, 0x30_0000);
    put(ROW, VTABLE);
    put(ROW + 0x70, if k % 7 == 0 { u32::MAX } else { k % 3 });
    put(LIST + 0x70, DATUMS);
    put(DATUMS + 0x3c, k % 2);
    put(DATUMS + 0x44, DATA);
    // One playlist: its flag byte at +2 and id at +4.
    put(DATA, (k / 2 % 4) << 16);
    put(DATA + 4, if k % 11 == 0 { u32::MAX } else { 0x55 });
    put(0x51_0990, if k % 8 == 0 { u32::MAX } else { 0x55 });
    // Signed team and rank keys.
    let key =
        |k: u32| ((k % 3).wrapping_sub(1) & 0xff) | (((k / 3 % 3).wrapping_sub(1) & 0xff) << 16);
    put(PLAYER + 0x7c, key(k));
    put(PLAYER + 0x17c, key(k / 9));

    let args = SP + 0x40;
    cpu.ecx = LIST;
    match entry {
        0x25_1384 | 0x25_13c9 | 0x25_13fc => {
            put(SP + 4, args);
            put(SP + 8, args + 4);
        }
        0x25_1469 | 0x25_14b5 | 0x25_2b72 | 0x2b_1e08 => cpu.esi = LIST,
        0x25_16b3 => {
            put(SP + 4, ROW);
            // The roster's signed words, four bytes apart.
            for row in 0..3 {
                let kind = [0xffff, 3, 16, 0x8000, 17][((k / 3 + row) % 5) as usize];
                put(DATA + row * 4, kind << 16);
            }
        }
        0x25_1703 => cpu.ebx = ROW,
        0x25_1778 => cpu.esi = ROW,
        0x25_1977 => cpu.eax = (k % 4).wrapping_sub(1),
        0x25_19bb | 0x25_3185 | 0x25_31c9 => put(SP + 4, ROW),
        0x25_19f7 => cpu.eax = LIST,
        0x25_1afa => {
            put(SP + 4, args);
            put(args, 4 + k % 3);
            put(args + 8, [1, 3, 13, 2, 7][(k / 3 % 5) as usize]);
        }
        0x25_1bff => {
            cpu.eax = LIST;
            put(LIST + 0x610, k % 11);
        }
        0x25_1c68 => put(SP + 8, LIST),
        0x25_2b5e => {
            cpu.eax = LIST;
            if k % 3 == 0 {
                put(LIST + 0x70, 0);
            }
        }
        0x25_2ea0 => {
            if k % 5 == 0 {
                put(LIST + 0x70, 0);
            }
        }
        0x25_320d => put(LIST + 0x93c, k % 2),
        0x2b_1eef => {
            cpu.ebx = LIST;
            put(
                LIST + 0x2_e248,
                u32::from(k % 5 != 0) | (u32::from(k % 9 == 0) << 16),
            );
        }
        0x2b_1f5f => {
            put(SP + 4, ROW);
            // Eight-byte playlist rows.
            for row in 0..3 {
                put(DATA + row * 8, (k / 2 % 4) << 16);
                put(DATA + row * 8 + 4, 0x55 + row);
            }
        }
        0x2b_2149 => {
            // The first argument points to the event pointer, the second to its datum.
            put(SP + 4, args + 4);
            put(args + 4, ROW);
            put(SP + 8, args);
            put(args, if k % 6 == 0 { u32::MAX } else { ROW });
        }
        0x2b_221d => {
            cpu.esi = LIST;
            put(SP + 4, k % 2);
            put(SP + 8, 0x77);
            // The last variant matches none of the sixteen slots.
            let slot = LIST + 0x888 + (k % 17) * 0x2d9c;
            put(slot, k % 2);
            put(slot + 4, 0x77);
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs H2_XBE"]
fn browser_matches_retail() {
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
    assert!(
        SITES
            .windows(2)
            .all(|pair| pair[0].entry + pair[0].len as u32 <= pair[1].entry)
    );
    for (at, callee) in CALLEES.iter().enumerate() {
        assert!(CALLEES[at + 1..].iter().all(|other| other.0 != callee.0));
    }
}

#[test]
fn a_failed_allocation_faults_where_retail_does() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x60_0000, 0x1000, Permissions::RW).unwrap();
    for (entry, pc) in [
        (0x25_19bb, 0x25_19e7),
        (0x25_3185, 0x25_31b8),
        (0x25_31c9, 0x25_31fc),
    ] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            esp: 0x60_0800,
            ..CpuAbi::default()
        };
        let fault = (site.run)(site.resumes[0], &mut cpu, &mut mem).unwrap_err();
        assert_eq!(
            (fault.addr, fault.len, cpu.eip),
            (0x6c, 1, pc),
            "{entry:#x}"
        );
    }
}
