use super::super::SITES;
use callback_tests::{Fixture, compare, compare_leaf_faults};
use guest_callback::site::Site;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const BASE: u32 = 0x60_0000;
const LEN: usize = 0x1_0000;
const SP: u32 = BASE + 0x9000;
const OUT: u32 = BASE + 0xa000;
const KEYS: u32 = BASE + 0xb000;
const REGIONS: &[(u32, usize)] = &[(BASE, LEN)];
const LOCAL: &[(u32, usize)] = &[(0x4c_d000, 0x1000), (BASE, LEN)];
const STORAGE: &[(u32, usize)] = &[(0x4d_8000, 0x1000), (BASE, LEN)];
/// Fault fixtures: one region, long enough to hold a session's state word.
const SHORT: usize = 0x8000;
const TOP: u32 = BASE + SHORT as u32;
/// The fault fixtures' stack.
const FSP: u32 = BASE + 0x2000;
const MID: u32 = BASE + 0x1000;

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

fn image(len: usize, words: &[(u32, u32)]) -> Vec<u8> {
    let mut bytes = vec![0; len];
    for &(at, value) in words {
        let at = (at - BASE) as usize;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn faults(entry: u32, words: &[(u32, u32)], cases: &[CpuAbi]) {
    compare_leaf_faults(site(entry), BASE, &image(SHORT, words), cases);
}

fn with(mut cpu: CpuAbi, set: impl FnOnce(&mut CpuAbi)) -> CpuAbi {
    set(&mut cpu);
    cpu
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn secure_key_matches_retail() {
    check(0x05_a620, REGIONS, 64, |_, case, cpu, put| {
        let pick = |bit: u32, at: u32| if case & bit != 0 { at } else { 0 };
        cpu.ecx = BASE;
        cpu.edx = pick(1, OUT + 0x20);
        cpu.edi = pick(2, OUT + 0x40);
        cpu.ebx = pick(4, OUT + 0x50);
        put(SP, HARNESS_EXIT);
        put(SP + 4, pick(8, OUT));
        put(BASE + 0x741c, if case & 16 != 0 { 5 } else { 0 });
        put(BASE + 0x24, if case & 32 != 0 { 0x0101_0101 } else { 0 });
    });
    let session = BASE - 0x20;
    faults(
        0x05_a620,
        &[
            (session + 0x741c, 5),
            (session + 0x24, 1),
            (FSP + 4, OUT),
            (BASE + 0x741c, 5),
            (BASE - 0x28 + 0x741c, 5),
        ],
        &[
            with(cpu(0x05_a620, FSP), |c| c.ecx = TOP),
            with(cpu(0x05_a620, TOP - 4), |c| c.ecx = BASE),
            with(cpu(0x05_a620, FSP), |c| c.ecx = BASE - 0x28),
            with(cpu(0x05_a620, FSP), |c| c.ecx = session),
        ],
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn remote_join_data_matches_retail() {
    check(0x05_b1a0, REGIONS, 28, |_, case, cpu, put| {
        cpu.edx = BASE;
        put(SP, HARNESS_EXIT);
        put(SP + 4, OUT);
        put(
            BASE + 0x741c,
            [0, 2, 3, 5, 8, 9, u32::MAX][case as usize % 7],
        );
        put(BASE + 0x5dd8, case & 1);
    });
    let session = BASE - 0x5ddc;
    faults(
        0x05_b1a0,
        &[
            (session + 0x741c, 5),
            (BASE + 0x741c, 5),
            (BASE + 0x5dd8, 1),
        ],
        &[
            with(cpu(0x05_b1a0, FSP), |c| c.edx = TOP),
            with(cpu(0x05_b1a0, FSP), |c| c.edx = session),
            with(cpu(0x05_b1a0, TOP - 4), |c| c.edx = BASE),
        ],
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn round_id_matches_retail() {
    check(0x05_c1c0, REGIONS, 36, |_, case, cpu, put| {
        cpu.edx = BASE;
        cpu.esi = if case & 1 != 0 { KEYS } else { 0 };
        put(SP, HARNESS_EXIT);
        put(
            BASE + 0x741c,
            [0, 2, 3, 4, 5, 6, 7, 8, 9][(case / 2) as usize % 9],
        );
    });
    let host = BASE - 0x497c;
    faults(
        0x05_c1c0,
        &[
            (host + 0x741c, 5),
            (BASE + 0x741c, 5),
            (BASE - 0x28 + 0x741c, 5),
        ],
        &[
            with(cpu(0x05_c1c0, FSP), |c| c.edx = TOP),
            with(cpu(0x05_c1c0, FSP), |c| (c.edx, c.esi) = (BASE, TOP)),
            with(cpu(0x05_c1c0, FSP), |c| (c.edx, c.esi) = (host, MID)),
            with(cpu(0x05_c1c0, FSP), |c| (c.edx, c.esi) = (BASE, TOP - 4)),
            with(cpu(0x05_c1c0, FSP), |c| (c.edx, c.esi) = (host, 0)),
            // The return, on the host's store and clear paths.
            with(cpu(0x05_c1c0, TOP), |c| (c.edx, c.esi) = (BASE, MID)),
            with(cpu(0x05_c1c0, TOP), |c| (c.edx, c.esi) = (BASE, 0)),
        ],
    );
    for state in [0, 3] {
        faults(
            0x05_c1c0,
            &[(BASE + 0x741c, state)],
            &[with(cpu(0x05_c1c0, TOP), |c| c.edx = BASE)],
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn peer_by_address_matches_retail() {
    check(0x05_f760, REGIONS, 64, |_, case, cpu, put| {
        cpu.ecx = BASE;
        put(SP, HARNESS_EXIT);
        put(SP + 4, KEYS);
        put(BASE + 0x741c, if case & 16 != 0 { 0 } else { 5 });
        put(BASE + 0x4c, if case & 32 != 0 { u32::MAX } else { 3 });
        put(BASE + 0x54, [u32::MAX, 0, 1, 3][case as usize % 4]);
        for peer in 0..3 {
            for word in 0..9 {
                // A miss differs in its last word.
                let miss = u32::from(word == 8 && peer != (case / 4) % 4);
                put(BASE + 0x58 + 0x10c * peer + 4 * word, 0x100 + word + miss);
                put(KEYS + 4 * word, 0x100 + word);
            }
        }
    });
    let words = [
        (BASE + 0x741c, 5),
        (BASE + 0x4c, 3),
        (BASE + 0x54, 1),
        (BASE - 0x50 + 0x741c, 5),
        (FSP + 4, MID),
    ];
    faults(
        0x05_f760,
        &words,
        &[
            with(cpu(0x05_f760, FSP), |c| c.ecx = TOP),
            with(cpu(0x05_f760, FSP), |c| c.ecx = BASE - 0x50),
            with(cpu(0x05_f760, TOP - 4), |c| c.ecx = BASE),
        ],
    );
    for address in [TOP, TOP - 4] {
        faults(
            0x05_f760,
            &[
                (BASE + 0x741c, 5),
                (BASE + 0x54, 1),
                (BASE + 0x58, 0),
                (FSP + 4, address),
            ],
            &[with(cpu(0x05_f760, FSP), |c| c.ecx = BASE)],
        );
    }
    // The return without and with a saved count.
    for state in [0, 5] {
        faults(
            0x05_f760,
            &[(BASE + 0x741c, state)],
            &[with(cpu(0x05_f760, TOP), |c| c.ecx = BASE)],
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn squad_by_nonce_matches_retail() {
    check(0x06_32e0, REGIONS, 80, |_, case, _, put| {
        put(SP, HARNESS_EXIT);
        put(SP + 4, BASE);
        put(SP + 8, KEYS);
        put(BASE, [0, u32::MAX, 1, 4][case as usize % 4]);
        put(KEYS, 7);
        put(KEYS + 4, 9);
        let first = (case / 4) % 5;
        for squad in 0..4 {
            put(BASE + 4 + 8 * squad, 7);
            // Every squad from the first match on matches.
            put(
                BASE + 8 + 8 * squad,
                if squad >= first { 9 } else { case / 40 },
            );
        }
    });
    let entry = 0x06_32e0;
    faults(entry, &[], &[cpu(entry, TOP - 4)]);
    for (composition, nonce, esp) in [
        (TOP, MID, FSP),
        (MID, MID, TOP - 8),
        (TOP - 4, MID, FSP),
        (TOP - 8, MID, FSP),
        (MID, TOP, FSP),
        (MID, TOP - 4, FSP),
    ] {
        let mut words = vec![(FSP + 4, composition), (FSP + 8, nonce), (MID, 1)];
        if composition < TOP {
            words.push((composition, 1));
        }
        if composition == TOP - 8 {
            words.push((TOP - 4, 1));
        }
        if esp == TOP - 8 {
            words.push((TOP - 4, composition));
        }
        faults(entry, &words, &[cpu(entry, esp)]);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn local_identifier_matches_retail() {
    check(0x06_4820, LOCAL, 8, |_, case, cpu, put| {
        cpu.eax = case % 4;
        cpu.ecx = KEYS;
        put(SP, HARNESS_EXIT);
    });
    // The copy writes to a fixed table, so the region sits over it.
    let base = 0x4c_d000;
    let end = base + 0x1000;
    let cases = [end, end - 4, end - 8].map(|source| {
        with(cpu(0x06_4820, base + 0x800), |c| {
            (c.eax, c.ecx) = (0, source)
        })
    });
    compare_leaf_faults(site(0x06_4820), base, &[0x5a; 0x1000], &cases);
    compare_leaf_faults(
        site(0x06_4820),
        base,
        &[0x5a; 0x1000],
        &[with(cpu(0x06_4820, end), |c| (c.eax, c.ecx) = (0, base))],
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn status_order_matches_retail() {
    check(0x06_4d30, REGIONS, 729, |_, case, _, put| {
        put(SP, HARNESS_EXIT);
        put(SP + 4, KEYS);
        put(SP + 8, OUT);
        let mut digits = case;
        for at in [KEYS, KEYS + 4, KEYS + 8, OUT, OUT + 4, OUT + 8] {
            put(at, (digits % 3).wrapping_sub(1));
            digits /= 3;
        }
    });
    let entry = 0x06_4d30;
    faults(entry, &[], &[cpu(entry, TOP - 4)]);
    faults(entry, &[(TOP - 4, MID)], &[cpu(entry, TOP - 8)]);
    for short in [TOP - 8, BASE - 8, BASE - 4] {
        faults(
            entry,
            &[(FSP + 4, short), (FSP + 8, MID)],
            &[cpu(entry, FSP)],
        );
        faults(
            entry,
            &[(FSP + 4, MID), (FSP + 8, short)],
            &[cpu(entry, FSP)],
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn session_by_identifier_matches_retail() {
    check(0x07_5800, REGIONS, 125, |_, case, cpu, put| {
        cpu.ebx = BASE;
        put(SP, HARNESS_EXIT);
        put(SP + 4, KEYS);
        put(KEYS, 7);
        put(KEYS + 4, 9);
        let mut kinds = case;
        for slot in 0..3 {
            let session = BASE + 0x100 + 0x200 * slot;
            let kind = kinds % 5;
            kinds /= 5;
            put(BASE + 4 * slot, if kind == 0 { 0 } else { session });
            put(session + 0x741c, u32::from(kind != 1));
            put(session + 0x24, u32::from(kind != 2));
            put(session + 0x1c, 7);
            put(session + 0x20, if kind == 4 { 9 } else { 8 });
        }
    });
    let entry = 0x07_5800;
    for manager in [TOP, TOP - 4, TOP - 8] {
        faults(
            entry,
            &[(FSP + 4, MID)],
            &[with(cpu(entry, FSP), |c| c.ebx = manager)],
        );
    }
    faults(entry, &[], &[with(cpu(entry, TOP - 4), |c| c.ebx = BASE)]);
    for session in [TOP, BASE - 0x28, BASE - 0x20] {
        faults(
            entry,
            &[
                (MID, session),
                (FSP + 4, MID),
                (BASE - 0x28 + 0x741c, 1),
                (BASE - 0x20 + 0x741c, 1),
                (BASE + 4, 1),
            ],
            &[with(cpu(entry, FSP), |c| c.ebx = MID)],
        );
    }
    let session = BASE + 0x100;
    for identifier in [TOP, TOP - 4] {
        faults(
            entry,
            &[
                (MID, session),
                (session + 0x741c, 1),
                (session + 0x24, 1),
                (FSP + 4, identifier),
            ],
            &[with(cpu(entry, FSP), |c| c.ebx = MID)],
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn network_link_reset_matches_retail() {
    check(0x08_1310, REGIONS, 4, |_, _, cpu, put| {
        cpu.eax = BASE;
        put(SP, HARNESS_EXIT);
    });
    faults(
        0x08_1310,
        &[],
        &[with(cpu(0x08_1310, TOP), |c| c.eax = BASE)],
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn connection_loss_matches_retail() {
    for entry in [0x08_1410, 0x08_14c0] {
        check(entry, REGIONS, 8, |_, case, cpu, put| {
            cpu.ecx = BASE;
            put(SP, HARNESS_EXIT);
            put(SP + 4, if case & 4 != 0 { OUT } else { 0 });
            put(BASE + 4, (case & 1) | (case & 2) << 7);
        });
        faults(
            entry,
            &[(TOP - 4, 0x0101_0101)],
            &[
                with(cpu(entry, FSP), |c| c.ecx = TOP),
                with(cpu(entry, FSP), |c| c.ecx = TOP - 5),
            ],
        );
        faults(
            entry,
            &[(BASE + 4, 0x0101)],
            &[with(cpu(entry, TOP - 4), |c| c.ecx = BASE)],
        );
        faults(entry, &[], &[with(cpu(entry, TOP), |c| c.ecx = BASE)]);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn simulation_resets_match_retail() {
    for entry in [0x08_14f0, 0x08_1550] {
        check(entry, REGIONS, 4, |_, _, cpu, put| {
            cpu.eax = BASE;
            put(SP, HARNESS_EXIT);
        });
        faults(entry, &[], &[with(cpu(entry, TOP), |c| c.eax = BASE)]);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn free_storage_request_matches_retail() {
    check(0x08_e1e0, STORAGE, 33, |_, case, _, put| {
        put(SP, HARNESS_EXIT);
        for request in 0..32 {
            put(0x4d_8c28 + 0x14 * request, u32::from(request != case));
        }
    });
    // A region below the table faults the first state read; one over it
    // faults only the return.
    for base in [0x4d_7000, 0x4d_8000] {
        compare_leaf_faults(
            site(0x08_e1e0),
            base,
            &[0; 0x1000],
            &[cpu(
                0x08_e1e0,
                if base == 0x4d_8000 {
                    base + 0x1000
                } else {
                    base + 0x800
                },
            )],
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn storage_queue_clear_matches_retail() {
    check(0x08_e210, STORAGE, 4, |_, _, _, put| {
        put(SP, HARNESS_EXIT);
    });
    compare_leaf_faults(
        site(0x08_e210),
        0x4d_8000,
        &[0x5a; 0x1000],
        &[cpu(0x08_e210, 0x4d_9000)],
    );
}
