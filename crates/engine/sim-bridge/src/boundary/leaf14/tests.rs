use super::super::SITES;
use callback_tests::{Fixture, compare, compare_leaf_faults, compare_with_budget};
use guest_callback::site::Site;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const BASE: u32 = 0x60_0000;
const LEN: usize = 0x1_0000;
const SP: u32 = BASE + 0x9000;
const OUT: u32 = BASE + 0xa003;
const LIST: u32 = BASE + 0xb000;
const SOURCE: u32 = BASE + 0xc000;
const REGIONS: &[(u32, usize)] = &[(BASE, LEN)];

/// The page that holds the pairs of errors and conditions.
const ERRORS: u32 = 0x46_7000;
const PAIRS: u32 = 0x46_72e0;
const WITH_ERRORS: &[(u32, usize)] = &[(ERRORS, 0x1000), (BASE, LEN)];

/// Fault fixtures: one region with the stack and data low in it.
const SHORT: usize = 0x4000;
const TOP: u32 = BASE + SHORT as u32;
const FSP: u32 = BASE + 0x1000;
const MID: u32 = BASE + 0x2000;

type World = fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32));

fn site(entry: u32) -> &'static Site {
    SITES
        .iter()
        .find(|s| s.entry == entry)
        .expect("registered site")
}

fn fixture(regions: &'static [(u32, usize)], cases: u32, world: World) -> Fixture {
    Fixture {
        virtuals: &[],
        regions,
        sp: SP,
        cases,
        world,
        answer: |_, _, _| None,
    }
}

fn check(entry: u32, regions: &'static [(u32, usize)], cases: u32, world: World) {
    let sites = std::slice::from_ref(site(entry));
    compare(sites, &[], &[], fixture(regions, cases, world));
}

fn cpu(entry: u32, esp: u32, set: impl FnOnce(&mut CpuAbi)) -> CpuAbi {
    let mut cpu = CpuAbi {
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
    };
    set(&mut cpu);
    cpu
}

fn image(base: u32, len: usize, words: &[(u32, u32)]) -> Vec<u8> {
    let mut bytes = vec![0; len];
    for &(at, value) in words {
        let at = (at - base) as usize;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn faults(entry: u32, words: &[(u32, u32)], cases: &[CpuAbi]) {
    compare_leaf_faults(site(entry), BASE, &image(BASE, SHORT, words), cases);
}

/// Words with every byte set, up to the end of the fault region.
fn set_to_top(len: u32) -> Vec<(u32, u32)> {
    (1..=len / 4)
        .map(|word| (TOP - 4 * word, 0x0101_0101))
        .collect()
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn compare_time_synchronize_matches_retail() {
    const ENTRY: u32 = 0x0a_da90;
    check(ENTRY, REGIONS, 4, |_, case, _, put| {
        put(SP, HARNESS_EXIT);
        put(SP + 0xc, [LIST, OUT, SP - 0x18, SP + 0x10][case as usize]);
    });
    // The argument.
    faults(ENTRY, &[], &[cpu(ENTRY, TOP - 0xc, |_| {})]);
    for before in [8, 0xc, 0x10, 0x14] {
        faults(
            ENTRY,
            &[(FSP + 0xc, TOP - before)],
            &[cpu(ENTRY, FSP, |_| {})],
        );
    }
    // The return, below a mapped argument.
    faults(ENTRY, &[(BASE + 8, MID)], &[cpu(ENTRY, BASE - 4, |_| {})]);
}

fn put_string(put: &mut dyn FnMut(u32, u32), at: u32, len: u32) {
    for word in 0..=len / 4 {
        let bytes = [0, 1, 2, 3].map(|byte| {
            if 4 * word + byte < len {
                0x41u8.wrapping_add(0x40 * byte as u8)
            } else {
                0
            }
        });
        put(at + 4 * word, u32::from_le_bytes(bytes));
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn static_string_length_matches_retail() {
    const ENTRY: u32 = 0x0b_3cf0;
    check(ENTRY, REGIONS, 68, |_, case, cpu, put| {
        put(SP, HARNESS_EXIT);
        cpu.ecx = LIST + case % 4;
        put_string(put, LIST, 3 + case / 4);
    });
    // Either side of the longest string.
    compare_with_budget(
        std::slice::from_ref(site(ENTRY)),
        &[],
        &[],
        fixture(REGIONS, 9, |_, case, cpu, put| {
            put(SP, HARNESS_EXIT);
            cpu.ecx = LIST;
            put_string(put, LIST, 4089 + case);
        }),
        0x1_0000,
    );
    // Every read of the first two rounds.
    let unterminated: Vec<_> = (0..11)
        .map(|before| cpu(ENTRY, FSP, |c| c.ecx = TOP - before))
        .collect();
    faults(ENTRY, &set_to_top(12), &unterminated);
    // Every return for a terminated string. The return after the longest
    // string comes later than a fault case runs.
    for len in 0..10 {
        let mut words = Vec::new();
        put_string(&mut |at, value| words.push((at, value)), MID, len);
        faults(ENTRY, &words, &[cpu(ENTRY, TOP, |c| c.ecx = MID)]);
    }
}

fn pair(index: u32) -> [(u32, u32); 2] {
    [
        (PAIRS + 8 * index, 0x8015_0000 + index),
        (PAIRS + 8 * index + 4, 0x100 + index),
    ]
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn online_error_condition_matches_retail() {
    const ENTRY: u32 = 0x0b_4a20;
    check(ENTRY, WITH_ERRORS, 43, |_, case, cpu, put| {
        put(SP, HARNESS_EXIT);
        for (at, value) in (0..40).flat_map(pair) {
            put(at, value);
        }
        cpu.edx = 0x8015_0000 + case;
        if case == 42 {
            // The first of two pairs for an error.
            put(PAIRS + 8 * 7, 0x8015_0013);
            cpu.edx = 0x8015_0013;
        }
    });
    let words: Vec<_> = (0..40).flat_map(pair).collect();
    let page = image(ERRORS, 0x1000, &words);
    for index in 0..40 {
        // The pair's error, then its condition.
        for end in [PAIRS + 8 * index, PAIRS + 8 * index + 4] {
            let mapped = &page[..(end - ERRORS) as usize];
            let search = cpu(ENTRY, FSP, |c| c.edx = 0x8015_0000 + index);
            compare_leaf_faults(site(ENTRY), ERRORS, mapped, &[search]);
        }
    }
    let returns = [0, 39, 40].map(|error| cpu(ENTRY, FSP, |c| c.edx = 0x8015_0000 + error));
    compare_leaf_faults(site(ENTRY), ERRORS, &page, &returns);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn reported_attributes_match_retail() {
    const ENTRY: u32 = 0x0b_4a40;
    check(ENTRY, REGIONS, 5, |_, case, cpu, put| {
        put(SP, HARNESS_EXIT);
        cpu.ecx = SOURCE;
        // Apart, unaligned, and over the source and the saved register.
        cpu.eax = [LIST, OUT, SOURCE, SOURCE + 0x14, SP - 0x1c][case as usize];
    });
    let reads: Vec<_> = (0..7)
        .map(|attribute| {
            cpu(ENTRY, FSP, |c| {
                (c.eax, c.ecx) = (MID, TOP - 8 * attribute);
            })
        })
        .collect();
    faults(ENTRY, &set_to_top(0x40), &reads);
    let stores: Vec<_> = (0..7)
        .map(|attribute| {
            cpu(ENTRY, FSP, |c| {
                (c.eax, c.ecx) = (TOP - 4 * attribute, MID);
            })
        })
        .collect();
    faults(ENTRY, &[], &stores);
    faults(
        ENTRY,
        &[],
        &[
            cpu(ENTRY, BASE, |_| {}),
            cpu(ENTRY, TOP, |c| (c.eax, c.ecx) = (MID, MID + 0x100)),
        ],
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn search_parameters_match_retail() {
    const ENTRY: u32 = 0x0b_4a90;
    const LEVELS: [u32; 14] = [
        0,
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
        9,
        100,
        0x7fff_ffff,
        0x8000_0000,
        u32::MAX,
    ];
    check(ENTRY, REGIONS, 8 * 14, |_, case, cpu, put| {
        put(SP, HARNESS_EXIT);
        cpu.esi = SOURCE;
        cpu.ecx = if case % 3 == 0 { OUT } else { LIST };
        // Only the low byte of each mark counts.
        let mark = |bit: u32| {
            if case & bit != 0 { 0x80 } else { 0xffff_ff00 }
        };
        put(SOURCE + 8, mark(1));
        put(SOURCE + 0x10, mark(2));
        put(SOURCE + 0x18, mark(4));
        put(SOURCE + 0x1c, LEVELS[(case / 8) as usize]);
    });
    // Each field in turn, every mark set.
    let reads: Vec<_> = (0..8)
        .map(|field| {
            cpu(ENTRY, FSP, |c| {
                (c.ecx, c.esi) = (MID, TOP - 4 * field);
            })
        })
        .collect();
    faults(ENTRY, &set_to_top(0x20), &reads);
    // Each store, for every pick of the marks. The first two attributes'
    // stores are the same for all.
    for level in [0, 4, 8] {
        for marks in 0..4 {
            let words = [
                (MID + 8, marks & 1),
                (MID + 0x10, marks >> 1),
                (MID + 0x18, u32::from(level != 0)),
                (MID + 0x1c, level),
            ];
            let mut cases: Vec<_> = (0..0xc0 / 4)
                .map(|word| {
                    cpu(ENTRY, FSP, |c| {
                        (c.ecx, c.esi) = (TOP - 4 * word, MID);
                    })
                })
                .collect();
            // The saved registers and the return.
            for esp in [BASE, BASE + 4, TOP] {
                cases.push(cpu(ENTRY, esp, |c| {
                    (c.ecx, c.esi) = (MID + 0x100, MID);
                }));
            }
            faults(ENTRY, &words, &cases);
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn session_attributes_match_retail() {
    const ENTRY: u32 = 0x0b_4b80;
    const FLAGS: [u32; 16] = [
        0,
        1,
        2,
        4,
        8,
        0x10,
        0x20,
        0x40,
        0x80,
        0x100,
        0x8000_0000,
        0x7f,
        0xffff_ff80,
        0x55,
        0xaa,
        u32::MAX,
    ];
    check(ENTRY, REGIONS, 96, |_, case, cpu, put| {
        put(SP, HARNESS_EXIT);
        cpu.ebx = SOURCE;
        cpu.esi = if case % 5 == 0 { OUT } else { LIST };
        cpu.ecx = [0, 15, 16, 20, 1, 0x1000_000f][(case / 16) as usize];
        if case % 7 == 0 {
            // Clear downwards.
            cpu.eflags |= 0x400;
        }
        put(SOURCE + 0x18, FLAGS[(case % 16) as usize]);
    });
    let reads: Vec<_> = (0..7)
        .map(|word| {
            cpu(ENTRY, FSP, |c| {
                (c.ebx, c.ecx, c.esi) = (TOP - 4 * word, 15, MID);
            })
        })
        .collect();
    faults(ENTRY, &set_to_top(0x20), &reads);
    for flags in [0, 0x55, 0xaa, u32::MAX] {
        let words = [(MID, u32::MAX), (MID + 4, 5), (MID + 0x18, flags)];
        // Each store, with nothing cleared before it.
        let mut cases: Vec<_> = (0..0xf0 / 4)
            .map(|word| {
                cpu(ENTRY, FSP, |c| {
                    (c.ebx, c.ecx, c.esi) = (MID, 0, TOP - 4 * word);
                })
            })
            .collect();
        // Part way through clearing, either way.
        cases.push(cpu(ENTRY, FSP, |c| {
            (c.ebx, c.ecx, c.esi) = (MID, 15, TOP - 0x24);
        }));
        cases.push(cpu(ENTRY, FSP, |c| {
            (c.ebx, c.ecx, c.esi) = (MID, 15, BASE + 0x24);
            c.eflags |= 0x400;
        }));
        // The saved register, and the return.
        for (esp, count) in [(BASE, 0), (BASE, 15), (TOP, 15)] {
            cases.push(cpu(ENTRY, esp, |c| {
                (c.ebx, c.ecx, c.esi) = (MID, count, MID + 0x100);
            }));
        }
        faults(ENTRY, &words, &cases);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn platform_socket_option_matches_retail() {
    const ENTRY: u32 = 0x0b_4da0;
    const CASES: u32 = 0x0b_4de8;
    check(ENTRY, REGIONS, 12, |_, case, _, put| {
        put(SP, HARNESS_EXIT);
        // Only the low half of the argument counts.
        let option = [
            0,
            1,
            2,
            3,
            4,
            5,
            6,
            0x7fff,
            0x8000,
            0xffff,
            0x7_0003,
            0xffff_0005,
        ];
        put(SP + 4, option[case as usize]);
    });
    faults(ENTRY, &[], &[cpu(ENTRY, TOP - 4, |_| {})]);
    for option in 0..6 {
        // The choice of case.
        faults(ENTRY, &[(FSP + 4, option)], &[cpu(ENTRY, FSP, |_| {})]);
        // Each case's return, below a mapped argument.
        const CODE: u32 = 0x0b_4000;
        let mut words: Vec<_> = (0..6)
            .map(|case| (CASES + 4 * case, 0x0b_4db1 + 8 * case))
            .collect();
        words.push((CODE, option));
        let page = image(CODE, 0x1000, &words);
        compare_leaf_faults(site(ENTRY), CODE, &page, &[cpu(ENTRY, CODE - 4, |_| {})]);
    }
    for option in [6, 0xffff] {
        faults(ENTRY, &[(BASE, option)], &[cpu(ENTRY, BASE - 4, |_| {})]);
    }
}

/// Address lengths a transport address may hold, beside its port.
const LENGTHS: [u32; 6] = [4, 0x10, 0, 6, 0xffff, 0x8004];

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn socket_address_matches_retail() {
    const ENTRY: u32 = 0x0b_5470;
    check(ENTRY, REGIONS, 30, |_, case, cpu, put| {
        put(SP, HARNESS_EXIT);
        cpu.esi = SOURCE;
        cpu.edi = BASE + 0xd000;
        // Apart, unaligned, and over the source both ways.
        cpu.ecx = [LIST, OUT, SOURCE, SOURCE + 2, SOURCE - 8][(case / 6) as usize];
        cpu.edx = 0xabcd_1234;
        put(
            SOURCE + 0x10,
            LENGTHS[(case % 6) as usize] << 16 | 0x1200 + case,
        );
    });
    for (length, stores) in [(4, 6), (0x10, 0x18)] {
        let to = |esp: u32, ecx: u32, esi: u32, edi: u32| {
            cpu(ENTRY, esp, |c| {
                (c.ecx, c.esi, c.edi) = (ecx, esi, edi);
            })
        };
        let words = [
            (MID, 0x0102_0304),
            (MID + 0x10, length << 16 | 0x1234),
            // Sources whose first word is below the region.
            (BASE + 0xc, length << 16),
        ];
        let mut cases = vec![
            // The length to clear, the address length, and the address.
            to(FSP, MID + 0x100, MID, TOP),
            to(FSP, MID + 0x100, TOP - 0x12, MID + 0x200),
            to(FSP, MID + 0x100, BASE - 4, MID + 0x200),
            // The return.
            to(TOP, MID + 0x100, MID, MID + 0x200),
            // The register saved for an IPv4 address, or the IPv6 family.
            to(BASE, TOP, MID, MID + 0x200),
        ];
        // Each store above every earlier one.
        for before in (0..stores).step_by(2) {
            cases.push(to(FSP, TOP - before, MID, MID + 0x200));
        }
        faults(ENTRY, &words, &cases);
    }
    faults(
        ENTRY,
        &[],
        &[cpu(ENTRY, TOP, |c| {
            (c.ecx, c.esi, c.edi) = (MID, MID + 0x100, MID + 0x200);
        })],
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn transport_address_matches_retail() {
    const ENTRY: u32 = 0x0b_5560;
    check(ENTRY, REGIONS, 30, |_, case, cpu, put| {
        put(SP, HARNESS_EXIT);
        cpu.esi = SOURCE;
        cpu.ecx = [LIST, OUT, SOURCE, SOURCE + 2, SOURCE + 0xa][(case / 6) as usize];
        cpu.edx = [0x10, 0x1c, 0, 4, 0x11, u32::MAX][(case % 6) as usize];
    });
    let to = |esp: u32, ecx: u32, edx: u32, esi: u32| {
        cpu(ENTRY, esp, |c| {
            (c.ecx, c.edx, c.esi) = (ecx, edx, esi);
        })
    };
    let words = [
        (MID, 0x1234_0017),
        (MID + 4, 0x0102_0304),
        (MID + 8, 0x0506_0708),
    ];
    let mut cases = vec![
        // The IPv4 address, then either family's port.
        to(FSP, MID + 0x100, 0x10, TOP - 4),
        to(FSP, MID + 0x100, 0x10, BASE - 4),
        to(FSP, MID + 0x100, 0x1c, BASE - 4),
        // The register saved for an IPv4 address.
        to(BASE, MID + 0x100, 0x10, MID),
    ];
    for group in 0..8 {
        cases.push(to(FSP, MID + 0x100, 0x1c, TOP - 8 - 2 * group));
    }
    for length in [0x10, 0x1c, 0] {
        cases.push(to(TOP, MID + 0x100, length, MID));
        for before in (0..0x14).step_by(2) {
            // The IPv4 address and the cleared address are whole words.
            if length == 0x1c || before % 4 == 0 {
                cases.push(to(FSP, TOP - before, length, MID));
            }
        }
    }
    faults(ENTRY, &words, &cases);
}
