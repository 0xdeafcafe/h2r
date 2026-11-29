//! The slice 7a leaf bodies on a synthetic guest: the registers and flags
//! they leave, and what they store. Every value is made
//! up for the test (the image constants and instruction immediates they
//! read are planted with test values); no game data.

use super::*;
use guest_layout::points;
use runtime::guest::Permissions;

const STACK: u32 = 0x0007_0000;
const CALLER: u32 = 0xdead;
const ARRAY: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_1000;
const BODY: u32 = 0x0060_2000;
const TAGS: u32 = 0x0060_4000;
const DEF: u32 = 0x0060_5000;
const TIME: u32 = 0x0060_6000;
const BIPED: u32 = 0x8001_0001;

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// Object slot 1, a biped (type 0, active) with its definition at tag
/// index 0 and game time at 30 ticks a second; slots 2 and 3 for parent
/// chains. The whole low 8 MiB is mapped, so image addresses (constants,
/// immediates, the x87 exits' instruction bytes) read as planted or zero.
fn world() -> (CpuAbi, Guest) {
    let mut g = Guest::new();
    g.map_zeroed(0, 0x0080_0000, Permissions::RW).unwrap();
    g.set_u32(STACK, CALLER).unwrap();
    g.set_u32(STACK + 4, BIPED).unwrap();
    g.set_u32(points::OBJECTS.base, ARRAY).unwrap();
    g.set_u32(ARRAY + 0x44, HEADERS).unwrap();
    for slot in 1..4u32 {
        let h = HEADERS + 12 * slot;
        g.set_u16(h, 0x8001).unwrap();
        g.set_u8(h + 2, 0x01).unwrap();
        g.set_u32(h + 8, BODY + 0x400 * (slot - 1)).unwrap();
        for link in [0x0c, 0x10, 0x14, 0xb4, 0xd4, 0x13c] {
            g.set_u32(BODY + 0x400 * (slot - 1) + link, NONE).unwrap();
        }
        g.set_u16(BODY + 0x400 * (slot - 1) + 0x12a, 0xffff).unwrap();
    }
    g.set_u32(points::TAG_ENTRIES.base, TAGS).unwrap();
    g.set_u32(TAGS + 8, DEF).unwrap();
    g.set_u32(points::GAME_TIME.base, TIME).unwrap();
    g.set_u16(TIME + 2, 30).unwrap();
    g.set_u32(TIME + 4, f(1.0 / 30.0)).unwrap();
    g.set_u32(TIME + 8, 0x1234).unwrap();
    let cpu = CpuAbi { esp: STACK, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, ..Default::default() };
    (cpu, g)
}

fn run(f: fn(&mut Cx<'_>, u32) -> Result<Next>, cpu: &mut CpuAbi, g: &mut Guest, pc: u32) -> Next {
    f(&mut Cx { cpu, g }, pc).unwrap()
}

#[test]
fn the_carrier_skips_ancestors_flagged_bit_26() {
    let (mut cpu, mut g) = world();
    // 1 -> 2 -> 3: 1 and 2 flagged, 3 not.
    g.set_u32(BODY + 4, 1 << 26).unwrap();
    g.set_u32(BODY + 0x14, 0x8001_0002).unwrap();
    g.set_u32(BODY + 0x404, 1 << 26).unwrap();
    g.set_u32(BODY + 0x414, 0x8001_0003).unwrap();
    cpu.eax = BIPED;
    assert_eq!(run(carrier, &mut cpu, &mut g, points::OBJECT_CARRIER.base), Next::Ret { pop: 0 });
    assert_eq!(cpu.eax, 0x8001_0003);
    assert_eq!(cpu.ecx, BODY + 0x800);
    assert_eq!((cpu.esi, cpu.esp), (0x3333, STACK));
    // `test dl, 1` with the bit clear.
    assert_eq!(cpu.eflags & 0x40, 0x40);

    // The chain ends flagged: none.
    g.set_u32(BODY + 0x804, 1 << 26).unwrap();
    cpu.eax = BIPED;
    run(carrier, &mut cpu, &mut g, points::OBJECT_CARRIER.base);
    assert_eq!(cpu.eax, NONE);
    assert_eq!(cpu.esi, 0x3333);

    // None in, none out, nothing pushed.
    cpu.eax = NONE;
    cpu.ecx = 0x77;
    run(carrier, &mut cpu, &mut g, points::OBJECT_CARRIER.base);
    assert_eq!((cpu.eax, cpu.ecx, cpu.esp), (NONE, 0x77, STACK));
}

#[test]
fn the_animation_kind_follows_the_signed_compares() {
    let (mut cpu, mut g) = world();
    // Test values at the nine immediates.
    for (at, v) in [
        (0xdd302, 1000),
        (0xdd30e, 500),
        (0xdd318, 100),
        (0xdd320, 200),
        (0xdd329, 600),
        (0xdd331, 700),
        (0xdd33d, 1010),
        (0xdd34a, 20),
    ] {
        g.set_u32(at, v).unwrap();
    }
    g.set_u8(0xdd345, 3).unwrap();
    for (name, kind, ecx) in [
        (1000u32, 0u8, 1000u32),
        (500, 0, 500),
        (100, 0, 100),
        (200, 1, 200),
        (50, 2, 50),
        (450, 2, 450),
        (550, 2, 550),
        (650, 1, 650),
        (700, 1, 700),
        (800, 2, 800),
        (1010, 1, 0),
        (1013, 1, 0),
        (1033, 1, 0),
        (1034, 2, 1),
        ((-5i32) as u32, 2, (-5i32) as u32),
    ] {
        cpu.ecx = name;
        cpu.eax = 0xabcd_ef00;
        assert_eq!(run(animation_kind, &mut cpu, &mut g, points::BIPED_ANIMATION_KIND.base), Next::Ret { pop: 0 });
        assert_eq!(cpu.eax, 0xabcd_ef00 | u32::from(kind), "name {name}");
        assert_eq!(cpu.ecx, ecx, "name {name}");
    }
}

#[test]
fn seconds_become_ticks_in_eax_and_ecx() {
    let (mut cpu, mut g) = world();
    g.set_u32(STACK + 4, f(0.5)).unwrap();
    cpu.ecx = 0x5555;
    let next = run(seconds_to_ticks, &mut cpu, &mut g, points::GAME_SECONDS_TO_TICKS.base);
    assert_eq!(next, Next::Ret { pop: 4 });
    assert_eq!((cpu.eax, cpu.ecx, cpu.esp), (15, 15, STACK));
    // The product is stored over the argument.
    assert_eq!(g.u32(STACK + 4).unwrap(), f(15.0));
    assert_eq!(cpu.x87.instruction_pointer, 0x146a0e);
    assert_eq!(cpu.x87.data_pointer, STACK - 4);
}

#[test]
fn the_airborne_test_needs_every_condition() {
    // 0.25 s at 30 ticks a second: 7.5, rounded to 8 ticks.
    let cases = [
        // (+c1, +348, +399, +3dc, parent, answer)
        (0u8, 1u8, 8u8, 1u8, NONE, 1u32),
        (0, 1, 9, 3, NONE, 1),
        (0, 1, 7, 1, NONE, 0),
        (0, 1, 8, 2, NONE, 0),
        (0, 1, 8, 1, 0x8001_0002, 0),
        (1, 1, 8, 1, NONE, 0),
        (0, 0, 8, 1, NONE, 0),
        (0, 1, 0x80, 1, NONE, 0),
    ];
    for (c1, flags, count, state, parent, answer) in cases {
        let (mut cpu, mut g) = world();
        g.set_u32(0x0045_df20, f(0.25)).unwrap();
        g.set_u8(BODY + 0xc1, c1).unwrap();
        g.set_u8(BODY + 0x348, flags).unwrap();
        g.set_u8(BODY + 0x399, count).unwrap();
        g.set_u8(BODY + 0x3dc, state).unwrap();
        g.set_u32(BODY + 0x14, parent).unwrap();
        cpu.eax = BIPED;
        let next = run(airborne_test, &mut cpu, &mut g, points::BIPED_AIRBORNE_TEST.base);
        assert_eq!(next, Next::Ret { pop: 0 });
        assert_eq!(cpu.eax, answer, "{c1} {flags} {count} {state} {parent:#x}");
        assert_eq!((cpu.edx, cpu.esp), (1, STACK));
    }
}
