use callback_tests::{Fixture, compare, compare_leaf_faults};
use guest_callback::site::Site;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const BASE: u32 = 0x80_0000;
const SP: u32 = BASE + 0x1000;
const LEN: usize = 0x2000;
const END: u32 = BASE + LEN as u32;

const RESET_PHYSICS: u32 = 0x001e_b5f0;
const START_KILL_VOLUMES: u32 = 0x001e_c480;
const END_KILL_VOLUMES: u32 = 0x001e_c4b0;

const PHYSICS: u32 = 0x0051_e9c4;
const KILL_VOLUMES: u32 = 0x0051_e9c8;
const GRAVITY: u32 = 0x0044_55d8;
const SECOND_SCALAR: u32 = 0x0045_dbc0;
const THIRD_SCALAR: u32 = 0x0044_55e0;
const VELOCITY: u32 = 0x0046_87a4;

fn site(entry: u32) -> &'static Site {
    super::super::SITES
        .iter()
        .find(|site| site.entry == entry)
        .expect("registered site")
}

fn check(entry: u32, world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32))) {
    compare(
        std::slice::from_ref(site(entry)),
        &[],
        &[],
        Fixture {
            virtuals: &[],
            regions: &[
                (BASE, LEN),
                (0x0044_5000, 0x1000),
                (0x0045_d000, 0x1000),
                (0x0046_8000, 0x1000),
                (0x0051_e000, 0x1000),
            ],
            sp: SP,
            cases: 8,
            world,
            answer: |_, _, _| None,
        },
    );
}

fn cpu(entry: u32, esp: u32) -> CpuAbi {
    CpuAbi {
        eip: entry,
        esp,
        eax: 0x1234,
        ecx: 0x9abc,
        edx: 0x5678,
        eflags: 0x8d7,
        eflags_defined: 0x8d5,
        xmm: [[0x5a; 16]; 8],
        ..CpuAbi::default()
    }
}

/// `len` bytes at `base` holding the given words.
fn words(base: u32, len: usize, set: &[(u32, u32)]) -> Vec<u8> {
    let mut bytes = vec![0xa5; len];
    for &(at, value) in set {
        let at = (at - base) as usize;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

#[test]
#[ignore = "requires H2_XBE"]
fn physics_reset_matches_the_original() {
    check(RESET_PHYSICS, |_, case, _, put| {
        let block = BASE + 0x100 + case * 0x41;
        let velocity = BASE + 0x800 + case * 0x11;
        put(SP, HARNESS_EXIT);
        put(PHYSICS, block);
        put(VELOCITY, velocity);
        put(GRAVITY, 0x407a_0000 ^ case);
        put(SECOND_SCALAR, 0x3f80_0000 ^ (case << 8));
        put(THIRD_SCALAR, 0x7fc0_0000 ^ (case << 16));
        for axis in 0..3 {
            put(velocity + 4 * axis, 0x8000_0000 ^ (axis << 4) ^ case);
        }
        put(block + 0x18, u32::MAX);
    });
}

#[test]
#[ignore = "requires H2_XBE"]
fn physics_constant_faults_match_the_original() {
    // The block pointer, then gravity.
    for base in [0x0040_0000, 0x0051_e000] {
        let len = 0x1000;
        let set: &[(u32, u32)] = if base == 0x0051_e000 {
            &[(PHYSICS, 0x0051_e100)]
        } else {
            &[]
        };
        compare_leaf_faults(
            site(RESET_PHYSICS),
            base,
            &words(base, len, set),
            &[cpu(RESET_PHYSICS, base + 0x800)],
        );
    }
}

#[test]
#[ignore = "requires H2_XBE"]
fn physics_frame_and_store_faults_match_the_original() {
    // One block covers every fixed address, so only the pointers can fail.
    const LOW: u32 = 0x0044_0000;
    const HIGH: u32 = 0x0052_0000;
    let len = (HIGH - LOW) as usize;
    let block = LOW + 0x100;
    let velocity = LOW + 0x200;
    for (block, velocity) in [
        // Each velocity load.
        (block, HIGH),
        (block, HIGH - 4),
        (block, HIGH - 8),
        // Each store.
        (HIGH, velocity),
        (HIGH - 4, velocity),
        (HIGH - 8, velocity),
        (HIGH - 0x18, velocity),
        (HIGH - 0xc, velocity),
        (HIGH - 0x10, velocity),
        (HIGH - 0x14, velocity),
    ] {
        let bytes = words(LOW, len, &[(PHYSICS, block), (VELOCITY, velocity)]);
        compare_leaf_faults(
            site(RESET_PHYSICS),
            LOW,
            &bytes,
            &[cpu(RESET_PHYSICS, LOW + 0x800)],
        );
    }
    // The return.
    let bytes = words(LOW, len, &[(PHYSICS, block), (VELOCITY, velocity)]);
    compare_leaf_faults(site(RESET_PHYSICS), LOW, &bytes, &[cpu(RESET_PHYSICS, HIGH)]);
}

fn kill_world(case: u32, put: &mut dyn FnMut(u32, u32)) {
    let block = BASE + 0x100 + case * 0x25;
    put(SP, HARNESS_EXIT);
    put(KILL_VOLUMES, block);
    for i in 0..10 {
        put(block + 4 * i, u32::MAX - i - case);
    }
}

#[test]
#[ignore = "requires H2_XBE"]
fn kill_volume_start_matches_the_original() {
    check(START_KILL_VOLUMES, |_, case, _, put| kill_world(case, put));
}

#[test]
#[ignore = "requires H2_XBE"]
fn kill_volume_end_matches_the_original() {
    check(END_KILL_VOLUMES, |_, case, _, put| kill_world(case, put));
}

#[test]
#[ignore = "requires H2_XBE"]
fn kill_volume_faults_match_the_original() {
    for entry in [START_KILL_VOLUMES, END_KILL_VOLUMES] {
        // The pointer load.
        compare_leaf_faults(site(entry), BASE, &words(BASE, LEN, &[]), &[cpu(entry, SP)]);

        const PAGE: u32 = 0x0051_e000;
        const PAGE_END: u32 = PAGE + 0x1000;
        // Every store in turn falls off the page, then the return.
        let blocks = (0..=9).map(|i| PAGE_END - 4 * i);
        for block in blocks {
            // With room for every store, only the return can fail.
            let esp = if block <= PAGE_END - 0x24 { PAGE_END } else { PAGE + 0x800 };
            let bytes = words(PAGE, 0x1000, &[(KILL_VOLUMES, block)]);
            compare_leaf_faults(site(entry), PAGE, &bytes, &[cpu(entry, esp)]);
        }
    }
    // The return, past the end of the test block.
    let bytes = words(0x0051_e000, 0x1000, &[(KILL_VOLUMES, 0x0051_e100)]);
    for entry in [START_KILL_VOLUMES, END_KILL_VOLUMES] {
        compare_leaf_faults(site(entry), 0x0051_e000, &bytes, &[cpu(entry, END)]);
    }
}
