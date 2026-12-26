use super::super::SITES;
use callback_tests::{Fixture, compare, compare_leaf_faults};
use guest_callback::site::Site;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const BASE: u32 = 0x60_0000;
const LEN: usize = 0x1_0000;
const SP: u32 = BASE + 0x9000;
const REGIONS: &[(u32, usize)] = &[(BASE, LEN)];
/// The size of a fault fixture.
const SHORT: usize = 0x4000;

type World = fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32));

fn site(entry: u32) -> &'static Site {
    SITES
        .iter()
        .find(|s| s.entry == entry)
        .expect("registered site")
}

fn check(entry: u32, regions: &'static [(u32, usize)], cases: u32, world: World) {
    compare(
        std::slice::from_ref(site(entry)),
        &[],
        &[],
        Fixture {
            virtuals: &[],
            regions,
            sp: SP,
            cases,
            world,
            answer: |_, _, _| None,
        },
    );
}

fn cpu(entry: u32, esp: u32) -> CpuAbi {
    CpuAbi {
        eip: entry,
        esp,
        eax: 0x1122_3344,
        ebx: 0x2233_4455,
        ecx: 0x3344_5566,
        edx: 0x4455_6677,
        esi: 0x5566_7788,
        edi: 0x6677_8899,
        ebp: 0x7788_99aa,
        eflags: 0x8d7,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    }
}

fn with(mut cpu: CpuAbi, set: impl FnOnce(&mut CpuAbi)) -> CpuAbi {
    set(&mut cpu);
    cpu
}

fn faults(entry: u32, base: u32, words: &[(u32, u32)], cases: &[CpuAbi]) {
    let mut bytes = vec![0; SHORT];
    for &(at, value) in words {
        let at = (at - base) as usize;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    compare_leaf_faults(site(entry), base, &bytes, cases);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn long_ceiling_matches_retail() {
    check(0x04_8e70, REGIONS, 64, |_, case, _, put| {
        const VALUES: [u32; 16] = [
            0,
            0x8000_0000,
            1,
            0x3f00_0000,
            0xbf00_0000,
            0x3f80_0000,
            0xbf80_0000,
            0x3fc0_0000,
            0xbfc0_0000,
            0x4b00_0000,
            0x4b80_0001,
            0x4f00_0000,
            0x7f80_0000,
            0xff80_0000,
            0x7fc0_0000,
            0x42f6_e979,
        ];
        let x = VALUES[case as usize % 16].wrapping_add(case / 16 * 0x0012_3457);
        put(SP, HARNESS_EXIT);
        put(SP + 4, x);
    });
    // Each push, then the argument. The return word sits below the argument,
    // so no mapping can fail its read alone.
    let at = |esp| cpu(0x04_8e70, esp);
    faults(
        0x04_8e70,
        BASE,
        &[],
        &[
            at(BASE),
            at(BASE + 4),
            at(BASE + 8),
            at(BASE + SHORT as u32 - 4),
        ],
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn screen_quad_vertices_matches_retail() {
    check(0x05_2020, REGIONS, 32, |_, case, cpu, put| {
        // Apart, overlapping either way, and in place; both directions.
        let from = BASE + 0x4000;
        let to = match case % 4 {
            0 => BASE + 0x5000,
            1 => from + 8,
            2 => from - 8,
            _ => from,
        };
        if case & 4 != 0 {
            cpu.eflags |= 0x400;
        }
        put(SP, HARNESS_EXIT);
        put(SP + 4, to);
        put(SP + 8, 0);
        put(SP + 12, from);
    });
    let end = BASE + SHORT as u32;
    let stack = BASE + 0x800;
    let at = |esp| cpu(0x05_2020, esp);
    // The pushes and the source argument. The destination argument and the
    // return word sit below the source argument, so they cannot fail alone.
    faults(
        0x05_2020,
        BASE,
        &[],
        &[at(BASE), at(BASE + 4), at(end - 12)],
    );
    // A source and a destination that run out part way.
    for (to, from) in [(BASE + 0x2000, end - 8), (end - 8, BASE + 0x2000)] {
        faults(
            0x05_2020,
            BASE,
            &[(stack + 4, to), (stack + 12, from)],
            &[at(stack)],
        );
    }
    faults(
        0x05_2020,
        BASE,
        &[(stack + 4, BASE + 0x2000), (stack + 12, BASE + 4)],
        &[with(at(stack), |c| c.eflags |= 0x400)],
    );
}
