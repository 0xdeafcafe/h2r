use callback_tests::{Fixture, compare, compare_leaf_faults};
use guest_callback::site::Site;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const BASE: u32 = 0x80_0000;
const SP: u32 = BASE + 0x1000;
const LEN: usize = 0x100;
const END: u32 = BASE + LEN as u32;

const SECTION_SIZE: u32 = 0x002d_5809;
const LOWEST_SET_BIT: u32 = 0x002d_6c00;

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
            regions: &[(BASE, 0x2000)],
            sp: SP,
            cases: 8,
            world,
            answer: |_, _, _| None,
        },
    );
}

fn cpu(entry: u32, esp: u32, ecx: u32) -> CpuAbi {
    CpuAbi {
        eip: entry,
        esp,
        eax: 0x1234,
        ecx,
        edx: 0x5678,
        eflags: 0x8d7,
        eflags_defined: 0x8d5,
        ..CpuAbi::default()
    }
}

fn words(set: &[(u32, u32)]) -> [u8; LEN] {
    let mut bytes = [0xa5; LEN];
    for &(at, value) in set {
        let at = (at - BASE) as usize;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

#[test]
#[ignore = "requires H2_XBE"]
fn section_size_matches_the_original() {
    check(SECTION_SIZE, |_, case, _, put| {
        let header = BASE + 0x100 + case * 0x11;
        let sizes = [0, 1, 0x1000, 0x7fff_ffff, 0x8000_0000, u32::MAX, 0x35_0000, 8];
        put(SP, HARNESS_EXIT);
        put(SP + 4, header);
        put(header + 8, sizes[case as usize]);
    });
}

#[test]
#[ignore = "requires H2_XBE"]
fn section_size_faults_match_the_original() {
    // At BASE the argument names a mapped header, for the return fault.
    let bytes = words(&[(BASE, BASE + 0x40), (BASE + 0x14, END)]);
    compare_leaf_faults(
        site(SECTION_SIZE),
        BASE,
        &bytes,
        &[
            cpu(SECTION_SIZE, END - 4, 0),
            cpu(SECTION_SIZE, BASE + 0x10, 0),
            cpu(SECTION_SIZE, BASE - 4, 0),
        ],
    );
}

#[test]
#[ignore = "requires H2_XBE"]
fn lowest_set_bit_matches_the_original() {
    check(LOWEST_SET_BIT, |_, case, cpu, put| {
        let members = [0, 1, 2, 6, 0x100, 0x1_0000, 0x8000_0000, u32::MAX];
        cpu.ecx = members[case as usize];
        put(SP, HARNESS_EXIT);
    });
}

#[test]
#[ignore = "requires H2_XBE"]
fn lowest_set_bit_return_fault_matches_the_original() {
    compare_leaf_faults(
        site(LOWEST_SET_BIT),
        BASE,
        &[0; LEN],
        &[cpu(LOWEST_SET_BIT, END, 0), cpu(LOWEST_SET_BIT, END, 8)],
    );
}
