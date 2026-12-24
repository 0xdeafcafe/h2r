//! Each port against the lifted retail body over seeded worlds. Every
//! retained callee is stubbed the same way on both sides, so what each call
//! is given, their order, the final CPU and the memory must all agree, also
//! where an access or a compare faults.

use super::*;
use runtime::cpu::X87Abi;
use std::collections::BTreeSet;

mod world;

use crate::sim_sound::callback_abi::harness::{Dice, End, Harness, SP, World};
use world::{GLOBAL_PAGES, INDIRECT, WALL, case, cleanup, pages, subjects};

const WORLD: World = World {
    pages,
    globals: &GLOBAL_PAGES,
    wall: WALL,
    cleanup,
    float_callee: 0x13_b390,
    indirect: &INDIRECT,
};

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_channel_method_matches_retail_cpu_memory_and_calls() {
    let mut harness = Harness::new(WORLD);
    for port in PORTS {
        harness.matches(port, 800, case);
    }
}

/// Fault reads and writes all over each body: every global's page, each
/// structure from every offset tried, and the stack from every depth.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_channel_method_faults_like_retail() {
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
        }
        assert_eq!(
            kinds,
            BTreeSet::from([false, true]),
            "{entry:#x}: read and write faults"
        );
    }
}

/// The low-frequency curve's two compares under NaNs and denormals, with the
/// invalid and denormal exceptions masked and not, with and without DAZ.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_low_frequency_curve_compares_like_comiss() {
    let mut harness = Harness::new(WORLD);
    let port = PORTS.iter().find(|port| port.entry == device::LOW_FREQUENCY).unwrap();
    let values = [
        0x7fc0_0000, // quiet NaN
        0x7f80_0001, // signalling NaN
        0x0000_0001, // denormals
        0x8000_0001,
        0x3f00_0000,
        0x4000_0000,
        0xbf80_0000,
    ];
    let mut faults = BTreeSet::new();
    for value in values {
        for mxcsr in [0x1f80, 0x1f00, 0x1e80, 0x1fc0, 0x1ec0] {
            let mut case = world::sampled_curve(value);
            case.mxcsr = mxcsr;
            for status in [0x2, 0x8d7] {
                let tag = format!("{value:#x} mxcsr {mxcsr:#x} flags {status:#x}");
                let (end, ..) = harness.compare(port, &case, status, SP, None, &tag);
                if end == End::Simd {
                    faults.insert((value, mxcsr));
                }
            }
        }
    }
    for unmasked in [(0x7fc0_0000, 0x1f00), (0x7f80_0001, 0x1f00), (1, 0x1e80)] {
        assert!(faults.contains(&unmasked), "{unmasked:x?} did not fault");
    }
}

/// The two x87 sites with an exception pending on entry, and with the invalid
/// and precision exceptions unmasked.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_x87_instructions_fault_like_retail() {
    let mut harness = Harness::new(WORLD);
    let port = |entry| PORTS.iter().find(|port| port.entry == entry).unwrap();
    let curve = (port(device::LOW_FREQUENCY), world::sampled_curve(0.5f32.to_bits()));
    let mut format = world::case(device::WAVEFORMAT, &mut Dice(1));
    format.eax = 1;
    let format = (port(device::WAVEFORMAT), format);
    // Control, status and tag words.
    let masked = (0x037f, 0, 0xffff);
    let pending = (0x037e, 0x8081, 0xffff);
    let full = (0x037e, 0, 0);
    let inexact = (0x035f, 0, 0xffff);
    for ((port, case), (control, status, tag), expected, pc) in [
        (&format, masked, End::Returned, None),
        (&format, pending, End::X87Pending, Some(0x0021_e43b)),
        // The overflowing load is suppressed; nothing here waits after it.
        (&format, full, End::Returned, None),
        (&curve, masked, End::Returned, None),
        (&curve, pending, End::X87Pending, Some(0x0021_f83a)),
        (&curve, full, End::X87Pending, Some(0x0021_f83e)),
        (&curve, inexact, End::Unmodelled, Some(0x0021_f83e)),
    ] {
        harness.x87 = X87Abi {
            control,
            status,
            tag,
            ..X87Abi::default()
        };
        let label = format!("{:#x} control {control:#x} status {status:#x} tag {tag:#x}", port.entry);
        let (end, faulting, _) = harness.compare(port, case, 0x2, SP, None, &label);
        assert_eq!((end, faulting), (expected, pc), "{label}");
    }
}
