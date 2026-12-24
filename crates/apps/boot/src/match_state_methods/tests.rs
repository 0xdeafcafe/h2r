use super::*;
use crate::callback_abi::{assert_memory, image};
use runtime::{guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const BASE: u32 = 0x600000;
const SIZE: u32 = 0x24000;
const SETTINGS: u32 = BASE;
const PREVIOUS: u32 = BASE + 0x2000;
const CURRENT: u32 = BASE + 0x7000;
const UPDATE: u32 = BASE + 0xc000;
const POOL: u32 = BASE + 0x12000;
const DATA: u32 = BASE + 0x13000;
const HEADER: u32 = BASE + 0x15000;
const OUT: u32 = BASE + 0x18000;
const SP: u32 = BASE + 0x22000;
const REGIONS: [(u32, u32); 11] = [
    (0x440000, 4096),
    (0x468000, 4096),
    (0x46e000, 4096),
    (0x4cf000, 4096),
    (0x4e0000, 4096),
    (0x4e3000, 0x7000),
    (0x4ed000, 4096),
    (0x502000, 4096),
    (0x510000, 0xf000),
    (0x55e000, 4096),
    (BASE, SIZE),
];
#[test]
fn unique_entries_and_return_sites() {
    assert_eq!(SITES.len(), 47);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    let mut owned = BTreeSet::new();
    for s in SITES {
        assert!(owned.insert(s.entry));
        for &pc in s.resumes {
            assert!(s.entry < pc && pc < s.entry + s.len as u32);
            assert!(owned.insert(pc));
        }
    }
}

#[test]
fn snapshot_fault_retains_completed_stores() {
    let mut m = Guest::new();
    m.map_zeroed(BASE, 4096, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        esp: BASE + 2048,
        edx: BASE + 4088,
        ..CpuAbi::default()
    };
    m.set_u32(c.edx, NONE).unwrap();
    assert_eq!(
        delta::snapshot(0x197360, &mut c, &mut m).unwrap_err().addr,
        BASE + 4096
    );
    assert_eq!(m.u32(c.edx).unwrap(), 0);
    assert_eq!((c.edi, c.ecx), (BASE + 4096, 0x132e));
}

#[test]
fn unbounded_inputs_yield_at_registered_loop_heads() {
    let mut m = Guest::new();
    m.map_zeroed(BASE, 0x90000, Permissions::RW).unwrap();
    m.map_zeroed(0x4e6000, 4096, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        esp: BASE + 0x81000,
        esi: 65537,
        ecx: BASE,
        ebx: 0x20000,
        edi: 0x20000,
        ..CpuAbi::default()
    };
    assert_eq!(
        delta::stats(0x1984f6, &mut c, &mut m).unwrap(),
        TransferAbi::resume(0x1984f6)
    );
    assert_eq!((c.esi, c.ecx), (1, BASE + 0x20000));
    m.write_bytes(BASE, &vec![1; 0x10000], 1).unwrap();
    c.eax = BASE;
    c.esi = BASE;
    assert_eq!(
        options::matches(0x1384b5, &mut c, &mut m).unwrap(),
        TransferAbi::resume(0x1384b5)
    );
    assert_eq!((c.eax, c.esi), (BASE + 0x10000, BASE + 0x10000));
    c.edi = 0;
    c.esi = 257;
    c.ebx = NONE;
    assert_eq!(
        options::setup(0x1386b0, &mut c, &mut m).unwrap(),
        TransferAbi::resume(0x1386b0)
    );
    assert_eq!(c.edi, 256);
}

fn fixture(entry: u32, k: u32, c: &mut CpuAbi, mut put: impl FnMut(u32, u32)) {
    c.eax = OUT;
    c.esi = OUT;
    c.edi = 0x54321;
    c.ebx = 7;
    c.ecx = OUT + 256;
    c.edx = UPDATE;
    let mode = k % 4;
    let player_count = k % 17;
    for (address, value) in [
        (SP, HARNESS_EXIT),
        (SP + 4, OUT),
        (SP + 8, OUT + 64),
        (SP + 12, UPDATE),
        (CLOCK, OUT + 0x400),
        (PLAYERS, POOL),
        (OPTIONS, SETTINGS),
        (ENGINE, HEADER),
        (SETTINGS + 8, mode),
        (SETTINGS + 12, (k % 9).wrapping_sub(1)),
        (SETTINGS + 32, if k % 9 == 1 { NONE } else { 10 }),
        (SETTINGS + 0x134, k % 5),
        (SETTINGS + 0x1120, u32::from(k % 5 != 0)),
        (SETTINGS + 0x1128, k % 2),
        (SETTINGS + 0x112c, k % 3),
        (SETTINGS + 0x1130, (k % 6).wrapping_sub(1)),
        (0x4e7408, OUT),
        (0x4e0350, HEADER),
        (0x4ed39c, u32::from(k % 8 == 0)),
        (0x4cf770, k % 2),
        (0x4cf77b, (k >> 1) & 1),
        (POOL + 36, 0x180),
        (POOL + 56, player_count),
        (POOL + 68, DATA),
        (HEADER + 0xc14, mode),
        (ENGINES + mode * 4, u32::from(k % 6 != 1)),
        (0x4e3b60, k % 2),
        (0x4e6094, HEADER),
        (0x4e6080, DATA),
        (0x510c2c, if k % 2 == 0 { OUT } else { 0 }),
        (0x51ea10, (k % 3).wrapping_sub(1)),
        (
            0x510ca0,
            if k % 5 == 1 {
                0
            } else if k % 5 == 2 {
                0x101
            } else {
                1
            },
        ),
        (
            RESULTS,
            u32::from(k % 4 != 3) | ((k % 3 == 0) as u32) << 8 | ((k % 7 == 3) as u32) << 16,
        ),
        (0x510518, k % 5),
        (0x511020, k % 2),
        (0x511028, (k >> 1) & 1),
        (
            OUT + 256,
            [0x005c3a43, 0x005c3a78, 0x00003a78, 0xff][mode as usize],
        ),
        (CURRENT, mode),
        (PREVIOUS, mode),
        (CURRENT + 28, 0x00636261),
        (
            PREVIOUS + 28,
            if k % 5 == 3 { 0x00636241 } else { 0x00636261 },
        ),
    ] {
        put(address, value)
    }
    for i in 0..16 {
        let p = DATA + i * 0x180;
        put(p, u32::from(i % 5 != 3));
        put(p + 4, i + 1);
        put(p + 8, 0x4455);
        put(p + 12, 0x7788);
        let r = RESULT_PLAYERS + i * 0xa4;
        put(r, u32::from(i % 4 != 2));
        put(r + 2, (i + k) % 16 + 1);
        put(r + 6, 0x4455);
        put(r + 10, 0x7788);
        put(
            r + 0xa0,
            ((i + k) % 4) | (((i + k) % 7).wrapping_sub(3) << 16),
        );
        put(
            RESULT_TEAMS + i * 24,
            u32::from(i % 5 != 2) | ((i + k) % 3) << 8 | (i.wrapping_sub(k) << 16),
        );
        put(MACHINES + i * 11 + 6, u32::from(i % 4 != 0));
        put(SETTINGS + 0x2dc + i * 0xe4, u32::from(i % 5 == 0));
    }
    for i in 0..4 {
        put(0x4e61cc + 4 * i, (k >> i) & 1)
    }
    for i in 0..8 {
        put(0x46e098 + i * 16, 0x2ee00005)
    }
    for i in 0..1000 {
        put(0x515c35 + i * 36, (i % 19) | ((i % 24) << 8))
    }
    match entry {
        0x124490 => {
            if k == 3 {
                // With DF set, clearing the reference goes backward and leaves
                // the old reference flag set. This reaches the release call.
                c.eflags |= 0x400;
                put(OUT + 4, 1);
            }
        }
        0x124640 => c.esi = 20,
        0x124840 => {
            c.eax = if k % 2 == 0 { 0 } else { CURRENT };
            c.ecx = 0x3fe000;
            c.esi = 0x1288;
        }
        0x137dd0 => put(SP + 4, CURRENT),
        0x1384a0 => {
            put(SP + 4, PREVIOUS);
            put(SP + 8, CURRENT);
            for base in [PREVIOUS, CURRENT] {
                put(base + 0x2cc, 0x11223301);
                put(base + 0x2d0, 0x00445566);
                for i in 0..16 {
                    let row = base + 0x2d4 + i * 0xe4;
                    let slot = if base == CURRENT && k % 7 == 2 {
                        i + 1
                    } else {
                        i
                    };
                    put(row, 1 | (slot << 16));
                    put(row + 8, 0x66112233);
                    put(row + 12, 0x4455);
                }
            }
            if k % 6 == 1 {
                put(CURRENT + 0x12c, 0x102)
            }
        }
        0x138600 => {
            put(OUT, [0, 1, 2, NONE][mode as usize]);
            put(OUT + 64, [0, 2, 1, NONE][((k / 4) % 4) as usize]);
        }
        0x138640 => {
            put(SP + 4, k % 5);
            put(SP + 8, SETTINGS);
            put(SETTINGS, mode);
        }
        0x138800 => {
            if k % 7 == 0 {
                put(OPTIONS, 0)
            }
        }
        0x138a40 => c.eax = if k % 4 == 0 { NONE } else { k % 4 },
        0x138fa0 => put(SP + 4, k % 2),
        0x195a40 => {
            put(0x4cf780, OUT + 0x200);
            put(OUT + 0x20c, if k % 7 == 0 { 0 } else { OUT + 0x400 });
            put(OUT + 0x208, OUT + 0x600);
            put(OUT + 0x6a8, 7);
            put(OUT + 0x440, 0);
            put(OUT + 0x462, 1);
            put(OUT + 0x466, 0);
            put(0x4cf7cc, if k % 2 == 0 { 1 } else { 2 });
            put(0x4cf7d0, 0);
            put(SETTINGS + 0x138, if k == 3 { NONE } else { 7 });
            put(SETTINGS + 0x184, k % 2);
            put(OUT, if k % 2 == 1 { 5 } else { 2 });
            for row in 0..16 {
                put(SETTINGS + 0x2dc + row * 0xe4, 1);
                put(SETTINGS + 0x2f8 + row * 0xe4 + 0x7c, row % 4);
            }
        }
        0x197480 => {
            c.ebx = OUT;
            put(OUT, UPDATE);
            put(OUT + 4, if k % 4 == 0 { 0 } else { 16 });
            put(OUT + 16, (k % 15).wrapping_sub(1));
            put(SP + 4, CURRENT);
            put(SP + 8, (k % 9).wrapping_sub(1));
            put(SP + 12, PREVIOUS);
            for n in 0..8 {
                put(CURRENT + n * 2, if n % 3 == 2 { 4 } else { 0x8004 });
                put(PREVIOUS + n * 16 + 8, n);
                put(PREVIOUS + n * 16 + 12, [1, 7, 32, 12][(n % 4) as usize]);
            }
        }
        0x196b00 => {
            c.eax = (k % 11).wrapping_sub(1);
            c.ecx = [NONE, 0, 50000, 0x80000000][mode as usize];
        }
        0x196e60 => {
            c.eax = k % 8;
            c.ecx = k % 16;
            c.ebx = [1, 10000, NONE, 0xffff0000][mode as usize];
            put(SP + 4, k % 45);
        }
        0x1973f0 => {
            c.eax = CURRENT;
            put(CURRENT, k % 2);
        }
        0x1984e0 => {
            c.eax = (k % 8).wrapping_sub(1);
            c.ecx = UPDATE;
            c.edx = CURRENT;
            put(SP + 4, PREVIOUS);
            put(CURRENT + 4, k);
        }
        0x198540 => {
            put(SP + 4, PREVIOUS);
            put(SP + 8, CURRENT);
            for base in [PREVIOUS, CURRENT] {
                put(base, 0x101);
                put(base + 28, 0);
                put(base + 0xce0, 0);
            }
            if k >= 1 {
                put(CURRENT + 16, 1);
                put(CURRENT + 0xa50, 1);
                put(CURRENT + 0xbd0, 0x80070006);
                put(CURRENT + 0x4c18, 9)
            }
            if k >= 2 {
                put(CURRENT + 32, 0xc0ffee);
                put(CURRENT + 0xa58, 12);
                put(CURRENT + 0x4270, 0x40008);
                put(CURRENT + 0x4670, 7)
            }
            if k == 3 {
                put(CURRENT + 0x4ca0, 1);
                put(CURRENT + 0x2800, 0xabcd)
            }
        }
        0x1988e0 => {
            put(SP + 4, PREVIOUS);
            put(SP + 8, UPDATE);
            // Exercise both the partial and complete forms of a changed row,
            // marked and unmarked words, and untouched machine records.
            for row in 0..16 {
                put(UPDATE + 0x10 + row * 0xa8, (row % 3) | ((row % 2) << 8));
                put(UPDATE + 0xa90 + row * 28, (row % 4) | ((row % 2) << 8));
                put(UPDATE + 0x4ef0 + row * 12, row % 2);
                for addr in [UPDATE + 0xc50 + row * 0x36e, UPDATE + 0x4930 + row * 92] {
                    put(addr, 0x80000001 | row << 16);
                }
            }
        }
        0x199010 | 0x199060 => {
            put(SP + 4, k % 16);
            put(SP + 8, (k / 3) % 16)
        }
        0x1990b0 => {
            c.eax = OUT;
            c.esi = OUT + 4;
            c.ecx = OUT + 8;
            put(SP + 4, OUT + 128)
        }
        0x1994a0 => c.esi = (k % 17).wrapping_sub(1),
        _ => {}
    }
}

fn answer(c: &mut CpuAbi, m: &Guest, k: u32) -> Vec<(u32, u32)> {
    let mut writes = Vec::new();
    let target = c.eip;
    let resume = m.u32(c.esp).unwrap();
    let arg = |offset: u32| m.u32(c.esp + offset).unwrap();
    let pops = match target {
        0x2174b0 | 0x217520 | 0x2d2241 => 20,
        0x2d15da | 0x13de30 | 0x140440 => 12,
        0x136970 | 0x14c630 | 0x19043f | 0x73b10 => 8,
        0x14c880 | 0x209f00 | 0x209c80 | 0x33198b | 0x199250 | 0xb3e90 | 0x83b80 | 0x75d30
        | 0x195720 | 0x1994d0 | 0x2d1f3a | 0x2d1d66 => 4,
        _ => 0,
    };
    c.eax = match target {
        0x2174b0 | 0x217520 => {
            writes.push((arg(20), if k % 4 == 2 { 0x10001 } else { 0 }));
            u32::from(k % 4 != 0)
        }
        0x125d60 => {
            let ticket = c.esp + if resume == 0x124831 { 4 } else { 8 };
            writes.push((ticket, 1 | ((k % 2) << 16)));
            0
        }
        0x136970 => u32::from(k % 7 != 2),
        0x2d2241 => {
            writes.push((arg(16), if k % 3 == 1 { arg(12) } else { 0 }));
            u32::from(k % 3 != 0)
        }
        0x2d1f3a => k % 2,
        0x11bed0 => {
            writes.push((c.esi + 4, if k % 2 == 0 { NONE } else { 42 }));
            0
        }
        NEXT_PLAYER => {
            let slot = m.u32(c.esi + 12).unwrap().wrapping_add(1);
            if slot < k % 17 {
                writes.extend([
                    (c.esi, DATA + slot * 0x180),
                    (c.esi + 8, slot),
                    (c.esi + 12, slot),
                ]);
                1
            } else {
                0
            }
        }
        0x321b42 => u32::from(k % 7 != 0),
        0x321b55 => u32::from(k % 7 == 1),
        0x321b9f => {
            if k % 7 == 2 {
                0
            } else {
                arg(4)
            }
        }
        0x321940 => {
            if k % 7 == 3 {
                0
            } else {
                arg(4) + 8
            }
        }
        0x209f00 => {
            if k % 7 == 4 {
                NONE
            } else {
                4
            }
        }
        0x33198b => {
            let (month, day): (u32, u32) = [
                (12, 25),
                (1, 1),
                (10, 31),
                (7, 7),
                (7, 4),
                (12, 12),
                (2, 29),
                (12, 1),
            ][(k % 8) as usize];
            let p = arg(4);
            writes.extend([
                (p, 2024 | month << 16),
                (p + 4, day << 16),
                (p + 8, 0x000b000a),
                (p + 12, 12),
            ]);
            0
        }
        0x199290 => {
            if k % 3 == 2 {
                NONE
            } else {
                1
            }
        }
        0x199250 if resume == 0x195bad => {
            if k % 5 == 1 {
                0
            } else {
                NONE
            }
        }
        0x1991f0 => {
            writes.extend([
                (MACHINES, 1),
                (MACHINES + 4, 0x10000),
                (MACHINES + 11, 2),
                (MACHINES + 15, 0x10000),
            ]);
            0
        }
        0x192e60 => {
            if k % 5 == 1 {
                0
            } else {
                OUT
            }
        }
        0x83b80 | 0x75d30 => {
            if k % 8 == 4 {
                NONE
            } else {
                0
            }
        }
        0x199250 => k % 2 + 1,
        0x73b10 => {
            if k % 3 == 0 {
                2
            } else {
                0
            }
        }
        0x1994d0 => u32::from(k % 4 != if resume == 0x1971e4 { 2 } else { 3 }),
        _ => 0xdead0000 | k,
    };
    c.esp += 4 + pops;
    c.edx = 0xbeeffeed;
    c.ecx = 0x44556677;
    c.eflags = 0x246 | (c.eflags & 0x400);
    c.eflags_defined = NONE;
    c.eip = resume;
    writes
}

#[test]
#[ignore = "needs the supplied default.xbe in $H2_XBE"]
fn every_match_state_method_matches_retail() {
    let image = image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(BASE..BASE + SIZE);
    let mut m = Guest::new();
    for (at, len) in REGIONS {
        m.map_zeroed(at, len, Permissions::RW).unwrap();
    }
    let mut dispatch = Dispatch::default();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    // The two mappings are contiguous. Their lengths, the file length and
    // the header offset happen to fall in the executable address range.
    // Classify only the exact numeric operands in the hashed storage bodies.
    // Calls, branches and other references still need declared targets.
    const FIRST: u32 = 0x3be000;
    const SECOND: u32 = 0x40000;
    const FILE_SIZE: u32 = FIRST + SECOND;
    let mut numbers = analyze::prune::NOT_CODE_REFS.to_vec();
    numbers.extend([
        (0x123b08, FIRST),
        (0x123b1a, SECOND),
        (0x123b1f, FIRST),
        (0x124361, FILE_SIZE - 0x1288),
        (0x124772, FILE_SIZE),
    ]);
    let graph = analyze::prune::Graph::build_with(image.xbe, image.analysis, &numbers, true);
    let mut reached = BTreeSet::new();
    let mut continuations = BTreeSet::new();
    for s in SITES {
        let entry = s.entry;
        assert_eq!(dispatch.override_name(entry), Some(NAME));
        assert!(
            graph
                .interior
                .get(&entry)
                .is_none_or(|&owner| owner == entry),
            "{entry:#x}"
        );
        let node = &graph.functions[&entry];
        for &pc in node.targets.union(&node.refs) {
            assert!(
                entries().chain(targets()).any(|t| t == pc),
                "{entry:#x} lost {pc:#x}"
            );
        }
        let bytes = image.xbe.bytes_at(entry, s.len).unwrap();
        let calls: Vec<_> =
            iced_x86::Decoder::with_ip(32, bytes, entry.into(), iced_x86::DecoderOptions::NONE)
                .into_iter()
                .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
                .map(|ins| ins.next_ip32())
                .collect();
        assert!(calls.iter().all(|pc| s.resumes.contains(pc)));
        continuations.extend(calls);
        for &pc in s.resumes {
            assert!(dispatch.resume_claimed(pc));
        }
        let cases = match entry {
            0x198540 => 4,
            0x195a40 | 0x1988e0 => 12,
            _ => 48,
        };
        for k in 0..cases {
            let mut c = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: 0xabcd1234,
                edx: 0xcafefeed,
                eflags: if k % 2 == 0 { 0xad7 } else { 2 },
                xmm: [[0x5a; 16]; 8],
                ..CpuAbi::default()
            };
            for (at, len) in REGIONS {
                ram.bytes[at as usize..(at + len) as usize].fill((k as u8).wrapping_mul(71));
            }
            fixture(entry, k, &mut c, |at, v| {
                assert!(ram.load(at, &v.to_le_bytes()))
            });
            for (at, len) in REGIONS {
                m.write_bytes(at, &ram.bytes[at as usize..(at + len) as usize], 1)
                    .unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&c);
            for _ in 0..2304 {
                let pc = c.eip;
                let label = format!("{entry:#x} case {k} at {pc:#x}");
                let method = SITES
                    .iter()
                    .find(|b| b.entry == pc || b.resumes.contains(&pc))
                    .unwrap_or_else(|| panic!("{label} has no method"));
                reached.insert(pc);
                let transfer = lifted::code::segment_with_tails(
                    &mut code,
                    &mut oracle,
                    &mut ram,
                    200000,
                    &|t| matches!(t, 0x1e73b0 | 0x18e960 | 0x1389c0 | 0x232d77 | 0x196390),
                )
                .unwrap_or_else(|e| panic!("{label} {e:?}"));
                let native =
                    (method.run)(pc, &mut c, &mut m).unwrap_or_else(|e| panic!("{label} {e:?}"));
                assert_eq!(native, transfer, "{label}");
                c.eip = native.target_pc;
                assert_eq!(c, lifted::cpu::from_interp(&oracle), "{label}");
                for (at, len) in REGIONS {
                    assert_memory(&m, at, &ram.bytes[at as usize..(at + len) as usize], &label);
                }
                if c.eip == HARNESS_EXIT {
                    break;
                }
                if !entries().any(|e| e == c.eip) && native != TransferAbi::ret(c.eip) {
                    assert!(targets().any(|t| t == c.eip), "{label}");
                    for (at, v) in answer(&mut c, &m, k) {
                        m.set_u32(at, v).unwrap();
                        assert!(ram.load(at, &v.to_le_bytes()));
                    }
                    if c.eip == HARNESS_EXIT {
                        break;
                    }
                    oracle = lifted::cpu::to_interp(&c);
                }
            }
            assert_eq!(c.eip, HARNESS_EXIT, "{entry:#x} case {k} did not return");
        }
    }
    for pc in continuations {
        assert!(reached.contains(&pc), "untested resume {pc:#x}");
    }
}
