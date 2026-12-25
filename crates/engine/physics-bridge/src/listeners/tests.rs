use super::*;
use runtime::{guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
const REGIONS: [(u32, usize); 1] = [HEAP];
const WORLD: u32 = 0x60_1000;
/// The data every world listener array points at.
const ARRAY: u32 = 0x60_2000;
const EVENT: u32 = 0x60_3000;
/// Listener objects, 10h apart: 16 for the world, then 8 for each entity.
const LISTENERS: u32 = 0x60_4000;
const WORLD_LISTENERS: u32 = 16;
const VTABLE: u32 = 0x60_6000;
const ISLAND: u32 = 0x60_6100;
const ENTITY_TABLE: u32 = 0x60_6200;
const ENTITIES: u32 = 0x60_7000;
/// Each entity's listener data, eight slots each.
const ENTITY_ARRAYS: u32 = 0x60_8000;
const SP: u32 = 0x60_f000;
/// Vtable offsets `+0`, `+4`, `+8` and `+0Ch`, each its own target.
const VIRTUALS: [(u32, u32); 4] = [
    (0x30_0000, 4),
    (0x30_0010, 4),
    (0x30_0020, 4),
    (0x30_0030, 4),
];
const CASES: u32 = 192;
/// The array offsets in a world.
const ARRAYS: [u32; 7] = [0x3c, 0x48, 0x54, 0x60, 0x6c, 0x78, 0xb4];

/// A listener clobbers its volatile registers, and some remove themselves,
/// which empties their slot for the compaction to close.
fn answer(_: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let index = cpu.ecx.wrapping_sub(LISTENERS) / 0x10;
    let slot = if index < WORLD_LISTENERS {
        ARRAY + index * 4
    } else {
        ENTITY_ARRAYS + (index - WORLD_LISTENERS) * 4
    };
    cpu.eax = 0x5500_0000 | k;
    cpu.ecx = 0x4400_0000 | k;
    cpu.edx = 0x3300_0000 | k;
    ((k + index) % 4 == 0).then_some((slot, 0))
}

/// Fills `count` slots at `array`, leaving those set in `empty` null.
fn listeners(array: u32, first: u32, count: u32, empty: u32, put: &mut dyn FnMut(u32, u32)) {
    for i in 0..count {
        let listener = LISTENERS + (first + i) * 0x10;
        put(listener, VTABLE);
        put(
            array + i * 4,
            if empty >> i & 1 != 0 { 0 } else { listener },
        );
    }
}

fn world(entry: u32, k: u32, _: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    put(SP + 4, WORLD);
    let argument = match entry {
        0x31_8320 | 0x31_83b0 | 0x31_8440 => EVENT,
        0x31_8540 => ISLAND,
        _ => 0x1234_0000 | k,
    };
    put(SP + 8, argument);
    for (at, (target, _)) in VIRTUALS.iter().enumerate() {
        put(VTABLE + at as u32 * 4, *target);
    }

    let count = [0, 1, 2, 3, 5, u32::MAX][(k % 6) as usize];
    for offset in ARRAYS {
        put(WORLD + offset, ARRAY);
        put(WORLD + offset + 4, count);
    }
    listeners(
        ARRAY,
        0,
        if count == u32::MAX { 0 } else { count },
        k / 6,
        put,
    );

    let entities = [0, 1, 2, 3, u32::MAX][(k / 2 % 5) as usize];
    put(ISLAND + 0x3c, ENTITY_TABLE);
    put(ISLAND + 0x40, entities);
    for j in 0..3 {
        let entity = ENTITIES + j * 0x100;
        let data = ENTITY_ARRAYS + j * 0x20;
        let count = (k / 3 + j) % 4;
        put(ENTITY_TABLE + j * 4, entity);
        put(entity + 0x70, data);
        put(entity + 0x74, count);
        listeners(data, WORLD_LISTENERS + j * 8, count, k >> (j + 2), put);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_world_callback_matches_retail() {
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
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 1463);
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
fn faults_report_the_instruction() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    // A wild world and event.
    for at in [SP + 4, SP + 8] {
        mem.set_u32(at, 0x7000_0000).unwrap();
    }
    for (entry, fault) in [
        (0x31_8010, 0x31_8017),
        (0x31_8320, 0x31_832b),
        (0x31_84d0, 0x31_84d6),
        (0x31_8540, 0x31_854c),
    ] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            ..CpuAbi::default()
        };
        (site.run)(entry, &mut cpu, &mut mem).unwrap_err();
        assert_eq!(cpu.eip, fault, "{entry:#x}");
    }
}
