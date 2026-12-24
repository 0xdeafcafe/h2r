//! Each port against the lifted retail body over seeded worlds. Every
//! retained callee is stubbed the same way on both sides, so what each call
//! is given, their order, the final CPU and the memory must all agree, also
//! where an access or an instruction faults.

use super::*;
use crate::sim_sound::callback_abi::harness::{Case, Dice, End, Harness, PAGE, SP, STACK, Subject, Wall, World};
use runtime::cpu::X87Abi;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

const STRUCTURE: u32 = 0x60_0000;
const CLUSTERS: u32 = 0x60_0080;
const LISTENER: u32 = 0x60_0100;
const POINT: u32 = 0x60_0140;
const IMAGE: u32 = 0x60_0160;
const BUFFER_OUT: u32 = 0x60_0180;
/// Three pages.
const DEVICE: u32 = 0x60_2000;
/// The pool's memory, with room below for a descending fill.
const SAMPLES: u32 = 0x60_6000;
/// A structure slid to `WALL - k` faults from its offset `k` on.
const WALL: u32 = 0x60_9000;

const GLOBALS: [u32; 6] = [0x43_f000, 0x45_d000, 0x45_e000, 0x47_f000, 0x51_0000, 0x51_e000];

const WORLD: World = World {
    pages,
    globals: &GLOBALS,
    wall: WALL,
    cleanup,
    float_callee: 0x14_b240,
    indirect: &[],
};

/// The image's constants, the zeroed globals, then the invented world.
fn pages() -> Vec<u32> {
    let mut pages = GLOBALS.to_vec();
    pages.extend((STRUCTURE..WALL - PAGE).step_by(PAGE as usize));
    pages.extend([WALL - PAGE, WALL, STACK - PAGE, STACK]);
    pages
}

/// The bytes each callee pops above its return address.
fn cleanup(target: u32) -> u32 {
    match target {
        0x14_b240 | 0x32_2bd8 | 0x2a_e1d0 => 0,
        0x16_3ba0 => 4,
        0x37_c5e4 | 0x37_b66f | 0x37_d7de | 0x37_b6a7 => 8,
        0x37_c620 | 0x37_c644 | 0x37_cc4a => 0xc,
        0x37_d4be | 0x37_b6df => 0x10,
        other => panic!("no convention for {other:#x}"),
    }
}

fn number(dice: &mut Dice) -> u32 {
    dice.pick([0.0, -0.0, 1.0, -1.0, 0.5, 3.0, 100.0, -250.0, 1.0e-5, f32::NAN].map(f32::to_bits))
}

fn floats(dice: &mut Dice, pokes: &mut Vec<(u32, u32)>, base: u32, len: u32) {
    pokes.extend((0..len).step_by(4).map(|at| (base + at, number(dice))));
}

fn case(entry: u32, dice: &mut Dice) -> Case {
    let mut case = Case {
        df: dice.roll() & 7 == 0,
        mxcsr: 0x1f80,
        eax: dice.roll(),
        ecx: dice.roll(),
        edx: dice.roll(),
        ebx: dice.roll(),
        esi: dice.roll(),
        edi: dice.roll(),
        ..Case::default()
    };
    let mut pokes = vec![(0x51_ebe4, DEVICE)];
    let mut returns: Vec<u32> = (0..64).map(|_| dice.pick([0, 1, 2, 0x8000_0000, u32::MAX])).collect();
    match entry {
        azimuth::AZIMUTH => {
            (case.eax, case.esi) = (STRUCTURE, LISTENER);
            case.ecx = dice.pick([u32::MAX, 0, 1]);
            case.args = vec![
                POINT,
                dice.pick([0.001, 1.0, 10.0, 200.0, 0.0].map(f32::to_bits)),
                IMAGE,
            ];
            pokes.push((STRUCTURE + 0x60, CLUSTERS));
            floats(dice, &mut pokes, CLUSTERS, 0x48);
            floats(dice, &mut pokes, LISTENER, 0x30);
            floats(dice, &mut pokes, POINT, 0xc);
            returns[0] = dice.pick([0.0, 0.0005, 0.5, 5.0, 500.0, f32::NAN].map(f32::to_bits));
        }
        voices::EFFECT_VOICE => {
            case.ecx = dice.pick([0, 1, 2, 3, 0x103]);
            case.args = vec![dice.roll()];
            let row = dice.pick([0, 1, 0x3f, 0x40]);
            pokes.push((DEVICE + 4, row << 16));
            pokes.push((DEVICE + 0x2ab0, dice.roll()));
            for at in [0x34, 0x38] {
                pokes.push((DEVICE + 0x1a18 + 0x3c * row + at, dice.roll()));
            }
        }
        voices::OSCILLATOR => {
            case.args = vec![BUFFER_OUT];
            pokes.extend([(0x51_0800, SAMPLES), (0x51_0804, dice.pick([0, 1, 2, 3, 0x80]))]);
        }
        voices::CODEC_INITIALIZE => case.args = vec![dice.pick([0, 1, 1, 2])],
        voices::CODEC_DISPOSE => pokes.push((0x47_f0e4, dice.pick([0, 5]))),
        other => panic!("no world for {other:#x}"),
    }
    case.pokes = pokes;
    case.returns = returns;
    case
}

fn subjects() -> Vec<Subject> {
    [
        (STRUCTURE, 0x64, 4),
        (CLUSTERS, 0x48, 2),
        (LISTENER, 0x30, 2),
        (POINT, 0xc, 1),
        (IMAGE, 0x10, 1),
        (BUFFER_OUT, 4, 1),
    ]
    .map(|(base, len, step)| Subject {
        base,
        len,
        step,
        pokes: Vec::new(),
    })
    .into()
}

#[test]
fn every_port_has_a_world() {
    for port in PORTS {
        case(port.entry, &mut Dice(1));
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_spatial_method_matches_retail_cpu_memory_and_calls() {
    let mut harness = Harness::new(WORLD);
    for port in PORTS {
        harness.matches(port, 800, case);
    }
}

/// Fault reads and writes all over each body: every global's page, each
/// structure from every offset tried, and the stack from every depth.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_spatial_method_faults_like_retail() {
    let mut harness = Harness::new(WORLD);
    let subjects = subjects();
    for port in PORTS {
        let entry = port.entry;
        let mut dice = Dice(!entry);
        let mut kinds = BTreeSet::new();
        for index in 0..4 {
            let case = case(entry, &mut dice);
            let status = if index & 1 == 0 { 0x2 } else { 0x8d7 };
            let label = format!("{entry:#x} case {index}");
            harness.sweep(port, &case, status, &label, &subjects, |end, _| {
                if let End::Memory(_, write) = end {
                    kinds.insert(write);
                }
            });
            // Codec initialize reads only its argument, which the sweep's
            // downward stack wall never reaches: wall that alone.
            if entry == voices::CODEC_INITIALIZE {
                let wall = Wall {
                    page: STACK,
                    perms: Permissions::NONE,
                };
                let (end, ..) = harness.compare(port, &case, status, STACK - 4, Some(wall), &label);
                assert_eq!(end, End::Memory(STACK, false), "{label}: argument");
                kinds.insert(false);
            }
        }
        assert_eq!(
            kinds,
            BTreeSet::from([false, true]),
            "{entry:#x}: read and write faults"
        );
    }
}

/// The azimuth image with an x87 exception pending on entry, a full stack and
/// the invalid and precision exceptions unmasked, and its compares with
/// invalid and denormal unmasked.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_azimuth_image_floats_fault_like_retail() {
    let mut harness = Harness::new(WORLD);
    let port = PORTS.iter().find(|port| port.entry == azimuth::AZIMUTH).unwrap();
    let mut dice = Dice(azimuth::AZIMUTH);
    let mut ends = BTreeSet::new();
    // Control, status and tag words, then MXCSR.
    for (control, status, tag, mxcsr) in [
        (0x037f, 0, 0xffff, 0x1f80),
        (0x037e, 0x8081, 0xffff, 0x1f80),
        (0x037e, 0, 0, 0x1f80),
        (0x035f, 0, 0xffff, 0x1f80),
        (0x037f, 0, 0xffff, 0x1f00),
        (0x037f, 0, 0xffff, 0x1e80),
    ] {
        harness.x87 = X87Abi {
            control,
            status,
            tag,
            ..X87Abi::default()
        };
        for index in 0..200 {
            let mut case = case(azimuth::AZIMUTH, &mut dice);
            case.mxcsr = mxcsr;
            let label = format!("case {index} control {control:#x} mxcsr {mxcsr:#x}");
            let (end, ..) = harness.compare(port, &case, 0x2, SP, None, &label);
            ends.insert(match end {
                End::Returned => "returned",
                End::X87Pending => "x87 pending",
                End::Unmodelled => "unmodelled",
                End::Simd => "simd",
                End::Memory(..) => panic!("{label}: {end:?}"),
            });
        }
    }
    assert_eq!(ends, BTreeSet::from(["returned", "simd", "unmodelled", "x87 pending"]));
}
