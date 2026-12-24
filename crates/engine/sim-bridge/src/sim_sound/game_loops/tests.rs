//! Each port against the lifted retail body over seeded worlds. Every
//! retained callee is stubbed the same way on both sides, so what each call
//! is given, their order, the final CPU and the memory must all agree, also
//! where an access or a compare faults.

use super::*;
use crate::sim_sound::callback_abi::harness::{Case, Dice, End, Harness, PAGE, SP, STACK, Subject, World, handle};
use std::collections::BTreeSet;

const TAGS: u32 = 0x60_0000;
/// Tag `i`'s data is at `DATA + 0x200 * i`.
const DATA: u32 = 0x60_0200;
const LOOPS: u32 = 0x60_1400;
const ROWS: u32 = 0x60_1500;
const OBJECTS: u32 = 0x60_1700;
/// Object `i` is at `BODIES + 0x200 * i`.
const BODIES: u32 = 0x60_2000;
const EFFECTS: u32 = 0x60_3000;
const IMPACTS: u32 = 0x60_3800;
const SG: u32 = 0x60_3900;
const CUTSCENE: u32 = 0x60_3a00;
const TIME: u32 = 0x60_3b00;
const DIALOGUE: u32 = 0x60_3c00;
const OUT: u32 = 0x60_4000;
/// A structure slid to `WALL - k` faults from its offset `k` on.
const WALL: u32 = 0x60_7000;
/// Object -1's entry, which retail reads for a source that has no object.
const NONE: u32 = OBJECTS + 0x100 + 12 * 0xffff;

const GLOBALS: [u32; 11] = [
    0x44_4000, 0x45_d000, 0x46_8000, 0x4e_0000, 0x4e_3000, 0x4e_6000, 0x4e_a000, 0x4e_d000, 0x51_0000, 0x51_e000,
    0x54_e000,
];

const WORLD: World = World {
    pages,
    globals: &GLOBALS,
    wall: WALL,
    cleanup,
    float_callee: 0x18_d6e0,
    indirect: &[],
};

/// The image's constants, the zeroed globals, then the invented world.
fn pages() -> Vec<u32> {
    let mut pages = vec![
        0x44_4000, 0x45_d000, 0x46_8000, 0x4e_0000, 0x4e_3000, 0x4e_6000, 0x4e_a000, 0x4e_d000, 0x51_0000, 0x51_e000,
        0x54_e000, 0x61_0000,
    ];
    pages.extend((TAGS..OUT + PAGE).step_by(PAGE as usize));
    pages.extend([NONE & !(PAGE - 1), WALL - PAGE, WALL, STACK - PAGE]);
    pages
}

fn case(entry: u32, dice: &mut Dice) -> Case {
    let mut pokes = vec![
        (0x4e_3b44, TAGS),
        (0x4e_d28c, LOOPS),
        (0x4e_0300, OBJECTS),
        (0x4e_a93c, EFFECTS),
        (0x51_ebfc, IMPACTS),
        (0x4e_6380, SG),
        (0x51_0c50, dice.pick([0, CUTSCENE])),
        (0x51_0c54, TIME),
        (0x4e_d288, DIALOGUE),
        (CUTSCENE + 4, dice.pick([0, 0x100])),
        (TIME + 8, 1000),
        (DIALOGUE + 0x24, dice.pick([999, 1000, u32::MAX])),
        (SG + 0x78, dice.pick([0x0001_0101, 0x0001_0101, 0, 1, 0x0101])),
        (LOOPS + 0x24, 0x18),
        (LOOPS + 0x38, dice.pick([0, 3, 3, 3])),
        (LOOPS + 0x44, ROWS),
        (LOOPS + 0x48, LOOPS + 0x80),
        (LOOPS + 0x80, dice.roll() & 7),
        (OBJECTS + 0x44, OBJECTS + 0x100),
        (EFFECTS + 0x44, EFFECTS + 0x100),
        (IMPACTS + 0x44, IMPACTS + 0x80),
        (0x54_e89c, dice.roll()),
        (0x54_e8a0, dice.roll()),
        (0x54_e8a4, dice.roll()),
    ];
    for i in 0..8 {
        let data = DATA + 0x200 * i;
        pokes.extend([
            (TAGS + 16 * i + 8, data),
            (data, dice.roll() & 0x78),
            (data + 0x10, dice.float(1.5)),
        ]);
    }
    for i in 0..3 {
        let row = ROWS + 0x18 * i;
        let kind = dice.pick([0, 1, 1, 2, 3, 4]);
        let object = if kind == 1 {
            dice.pick([u32::MAX, 0x2222_0000, 0x2222_0001])
        } else if kind == 4 {
            dice.pick([u32::MAX, 999, 1000, 1001])
        } else {
            dice.pick([0x2222_0000, 0x2222_0001])
        };
        pokes.extend([
            (row, (0x1111 + i) | (dice.roll() & 3) << 16 | kind << 24),
            (row + 4, (dice.roll() & 0xffff) | dice.pick([0xffff, 3]) << 16),
            (row + 8, dice.float(1.5)),
            (row + 0xc, 0xe174_0000 | (dice.roll() & 7)),
            (row + 0x10, object),
            (
                row + 0x14,
                dice.pick([0xff, 0]) | dice.pick([0xff, 2]) << 8 | dice.pick([0xffff, 7]) << 16,
            ),
        ]);
        let body = BODIES + 0x200 * i;
        let entry_at = OBJECTS + 0x100 + 12 * i;
        pokes.extend([
            (entry_at, dice.pick([0, 1, 2, 10]) << 24),
            (entry_at + 8, body),
            (body + 0x12c, dice.roll()),
            (body + 0x130, dice.float(1.5)),
        ]);
        for at in (0x134..=0x144).step_by(4) {
            pokes.push((body + at, dice.float(1.5)));
        }
        for at in [0x30, 0x34, 0x38] {
            pokes.push((EFFECTS + 0x100 + 0x190 * i + at, dice.roll()));
        }
    }
    pokes.extend([(NONE, dice.pick([0, 1, 2, 10]) << 24), (NONE + 8, BODIES)]);
    // Kind-4 rows name objects 999 to 1001, which have the same body.
    pokes.extend([999, 1000, 1001].map(|i| (OBJECTS + 0x100 + 12 * i + 8, BODIES)));
    for at in (OUT..OUT + 0x44).step_by(4) {
        pokes.push((at, dice.roll()));
    }
    let index = dice.pick([0, 1, 2]);
    let (mut eax, mut ecx, mut args) = (dice.roll(), dice.roll(), Vec::new());
    let mut writes = Vec::new();
    if entry == source::ENTRY {
        eax = handle(index);
        ecx = OUT;
    } else if entry == audible::ENTRY {
        args = vec![handle(index)];
        // The frame is 0xac bytes under four pushes; the source at +0x34.
        writes.push((source::ENTRY, 0xbc - 0x34, dice.roll()));
        writes.push((source::ENTRY, 0xbc - 0x6c, dice.float(1.5)));
    } else {
        args = vec![dice.float(1.5)];
        // The cluster `0xba300` finds, at `esp + 0x14` of the update's frame.
        let cluster = dice.pick([0xffff, 0, 5, 40, 0xfff0]);
        writes.push((0x000b_a300, 0x28 - 0x14, cluster));
    }
    let returns = (0..64)
        .map(|_| match dice.roll() % 3 {
            0 => 0,
            1 => handle(dice.pick([0, 1, 2])),
            _ => dice.pick([1, 2, 0x0100, u32::MAX]),
        })
        .collect();
    Case {
        df: dice.roll() & 7 == 0,
        mxcsr: 0x1f80,
        eax,
        ecx,
        edx: 0x7777_8888,
        ebx: 0x1111_2222,
        esi: 0x3333_4444,
        edi: 0x5555_6666,
        args,
        pokes,
        returns,
        writes,
    }
}

/// The bytes each callee pops above its return address.
fn cleanup(target: u32) -> u32 {
    match target {
        0x12_7400 | 0x18_bb80 | 0x22_5b60 | 0x18_a7b0 | 0x0b_adc0 | 0x18_d1c0 | 0x0b_a1d0 | 0x21_9c30 => 4,
        0x17_b2d0 => 8,
        0x0b_ab40 | 0x22_a110 | 0x0b_8d30 | 0x18_d4f0 => 0xc,
        0x21_a250 => 0x20,
        0x18_cb10 | 0x18_bf90 | 0x12_72c0 | 0x21_d390 | 0x16_ba40 | 0x0b_9d20 | 0x0b_a300 | 0x18_cbc0 | 0x18_d670
        | 0x18_8dd0 | 0x0b_9dd0 | 0x0b_9fc0 | 0x18_d6e0 | 0x11_bed0 | 0x0b_8c40 | 0x18_8790 => 0,
        other => panic!("no convention for {other:#x}"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_game_loop_matches_retail_cpu_memory_and_calls() {
    let mut harness = Harness::new(WORLD);
    for port in PORTS {
        harness.matches(port, 600, case);
    }
}

/// Each sound scenery override compared under NaNs and denormals, with the
/// invalid and denormal exceptions masked and not, with and without DAZ.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn scenery_overrides_compare_like_comiss() {
    let mut harness = Harness::new(WORLD);
    let port = PORTS.iter().find(|port| port.entry == source::ENTRY).unwrap();
    let values = [
        0x7fc0_0000, // quiet NaN
        0x7f80_0001, // signalling NaN
        0x0000_0001, // denormals
        0x8000_0001,
        0x3f80_0000,
        0xbf80_0000,
        0,
    ];
    let mut faults = BTreeSet::new();
    for field in [0x134, 0x138, 0x13c, 0x140, 0x144] {
        for value in values {
            for mxcsr in [0x1f80, 0x1f00, 0x1e80, 0x1fc0, 0x1ec0] {
                let mut case = case(source::ENTRY, &mut Dice(1));
                case.eax = handle(0);
                case.mxcsr = mxcsr;
                case.pokes.extend([
                    (LOOPS + 0x44, ROWS),
                    (ROWS, 0x1111 | 1 << 24),
                    (ROWS + 4, 0xffff_0000),
                    (ROWS + 0x10, 0x2222_0000),
                    (OBJECTS + 0x100, 10 << 24),
                    (OBJECTS + 0x108, BODIES),
                ]);
                case.pokes.extend((0x134..=0x144).step_by(4).map(|at| (BODIES + at, 0)));
                case.pokes.push((BODIES + field, value));
                for status in [0x2, 0x8d7] {
                    let tag = format!("{field:#x} = {value:#x} mxcsr {mxcsr:#x} flags {status:#x}");
                    let (end, ..) = harness.compare(port, &case, status, SP, None, &tag);
                    if end == End::Simd {
                        faults.insert((value, mxcsr));
                    }
                }
            }
        }
    }
    // Any NaN raises invalid; a denormal raises only without DAZ, but
    // `simd` decides that and both sides must agree on it.
    for unmasked in [(0x7fc0_0000, 0x1f00), (0x7f80_0001, 0x1f00), (1, 0x1e80)] {
        assert!(faults.contains(&unmasked), "{unmasked:x?} did not fault");
    }
}

fn subjects() -> Vec<Subject> {
    let plain = |base, len, step| Subject {
        base,
        len,
        step,
        pokes: Vec::new(),
    };
    let mut subjects = vec![
        plain(TAGS, 0x90, 4),
        plain(LOOPS, 0x4c, 1),
        plain(ROWS, 0x48, 1),
        plain(OBJECTS, 0x128, 1),
        plain(EFFECTS, 0x460, 4),
        plain(IMPACTS, 0x48, 4),
        plain(SG, 0x80, 1),
        plain(CUTSCENE, 8, 1),
        plain(TIME, 12, 1),
        plain(DIALOGUE, 0x28, 1),
        plain(OUT, 0x44, 1),
    ];
    subjects.push(Subject {
        base: DATA,
        len: 0x14,
        step: 1,
        pokes: (0..8).map(|i| (TAGS + 16 * i + 8, DATA)).collect(),
    });
    subjects.push(Subject {
        base: BODIES,
        len: 0x148,
        step: 4,
        pokes: (0..3).map(|i| (OBJECTS + 0x100 + 12 * i + 8, BODIES)).collect(),
    });
    subjects
}

/// Fault reads and writes all over one body: every global's page, each
/// structure from every offset tried, and the stack from every depth. One test
/// a port, so that each stays bounded on its single thread.
fn faults_like_retail(entry: u32) {
    let mut harness = Harness::new(WORLD);
    let subjects = subjects();
    let port = PORTS.iter().find(|port| port.entry == entry).unwrap();
    let mut dice = Dice(!entry);
    let mut instructions = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for index in 0..24 {
        let case = case(entry, &mut dice);
        let status = if index & 1 == 0 { 0x2 } else { 0x8d7 };
        let label = format!("{entry:#x} case {index}");
        harness.sweep(port, &case, status, &label, &subjects, |end, pc| {
            if let End::Memory(_, write) = end {
                kinds.insert(write);
                instructions.extend(pc);
            }
        });
    }
    assert_eq!(
        kinds,
        BTreeSet::from([false, true]),
        "{entry:#x}: read and write faults"
    );
    assert!(instructions.len() >= 20, "{entry:#x}: only {instructions:x?} faulted");
}

/// The ports with a sweep test below.
const SWEPT: [u32; 3] = [audible::ENTRY, update::ENTRY, source::ENTRY];

#[test]
fn every_game_loop_is_swept() {
    let ports: BTreeSet<u32> = PORTS.iter().map(|port| port.entry).collect();
    assert_eq!(ports, BTreeSet::from(SWEPT));
    assert_eq!(PORTS.len(), SWEPT.len());
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_audible_loop_faults_like_retail() {
    faults_like_retail(audible::ENTRY);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_update_loop_faults_like_retail() {
    faults_like_retail(update::ENTRY);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_source_loop_faults_like_retail() {
    faults_like_retail(source::ENTRY);
}
