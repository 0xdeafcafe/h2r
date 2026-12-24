use super::*;
use crate::callback_abi::{assert_memory, image};
use runtime::{guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const STATE: u32 = 0x600000;
const OPTIONS_AT: u32 = 0x601000;
const POOL: u32 = 0x603000;
const DATA: u32 = 0x604000;
const USERS_AT: u32 = 0x607000;
const IMPLEMENTATION: u32 = 0x607100;
const TABLE: u32 = 0x607200;
const TIME: u32 = 0x607300;
const NETWORK: u32 = 0x607400;
const GLOBALS_AT: u32 = 0x607500;
const TAG_TABLE: u32 = 0x607700;
const DEFINITION: u32 = 0x607800;
const ROWS: u32 = 0x607e00;
const OBJECTS: u32 = 0x608000;
const ENTITY_DATA: u32 = 0x609000;
const OUT: u32 = 0x60da00;
const SP: u32 = 0x60e800;
const VIRTUAL: u32 = 0x700000;
const REGIONS: [(u32, u32); 10] = [
    (0x46d000, 4096),
    (0x4cf000, 4096),
    (0x4e0000, 4096),
    (0x4e3000, 4096),
    (0x4e6000, 4096),
    (0x4e8000, 8192),
    (0x510000, 4096),
    (0x511000, 0x5000),
    (0x55e000, 4096),
    (STATE, 0xf000),
];

#[test]
fn unique_entries_and_return_sites() {
    assert_eq!(SITES.len(), 27);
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
fn map_fill_fault_keeps_the_completed_prefix() {
    let mut m = Guest::new();
    for base in [0x4e9000, STATE, SP & !4095] {
        m.map_zeroed(base, 4096, Permissions::RW).unwrap();
    }
    m.set_u32(ENGINE, STATE + 4092).unwrap();
    m.set_u32(STATE + 4092, NONE).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    assert_eq!(
        map::new_map(0x1574c0, &mut c, &mut m).unwrap_err().addr,
        STATE + 4096
    );
    assert_eq!((c.esp, c.edi, c.ecx), (SP - 16, STATE + 4096, 0x326));
    assert_eq!(m.u32(STATE + 4092).unwrap(), 0);
}

fn handle(i: u32) -> u32 {
    0x81000000 | i
}
fn fixture(entry: u32, k: u32, c: &mut CpuAbi, mut put: impl FnMut(u32, u32)) {
    let index = [1, 4, 9, 3][(k % 4) as usize];
    let players = k % 12;
    let team_game = (k >> 1) & 1;
    let active = k % 7 != 0 || matches!(entry, 0x157670 | 0x15d6c0);
    for (at, value) in [
        (ENGINE, STATE),
        (OPTIONS, OPTIONS_AT),
        (PLAYERS, POOL),
        (USERS, USERS_AT),
        (CLOCK, TIME),
        (TIME, if k % 2 == 0 { 30 << 16 } else { 0xfffe0000 }),
        (TIME + 8, k % 10),
        (ENGINES - 4, 0),
        (ENGINES, 0),
        (ENGINES + 4 * index, if active { IMPLEMENTATION } else { 0 }),
        (IMPLEMENTATION, TABLE),
        (OPTIONS_AT + 12, if k % 5 == 0 { 4 } else { 2 }),
        (OPTIONS_AT + 0x180, index),
        (OPTIONS_AT + 0x184, team_game),
        (OPTIONS_AT + 0x1b8, k % 3),
        (OPTIONS_AT + 0x240, (k >> 2) & 1),
        (OPTIONS_AT + 0x1128, k.wrapping_mul(71)),
        (
            STATE + 4,
            if k % 6 == 0 {
                0x1ff
            } else {
                0x00ff01c3 ^ k.wrapping_mul(0x11301)
            },
        ),
        (STATE + 12, (k * 13) << 16),
        (STATE + 0x24, if k % 6 == 0 { NONE } else { 3 }),
        (STATE + 0x6c, u32::from(k % 4 != 0)),
        (STATE + 0x2f0, k % 3),
        (STATE + 0xc04, k % 2),
        (STATE + 0xc14, index),
        (POOL + 0x24, PLAYER_SIZE),
        (POOL + 0x38, players),
        (POOL + 0x44, DATA),
        (POOL + 0x48, POOL + 0x80),
        (POOL + 0x80, if k % 3 == 0 { 0x55 } else { 0xffff }),
        (0x4cf77c, NETWORK),
        (NETWORK + 4, ENTITY_DATA),
        (NETWORK + 8, 3 + k % 3),
        (ENTITY_DATA + 0x20a4, ENTITY_DATA + 0x2500),
        (ENTITY_DATA + 0x255c, k & 4),
        (GLOBALS, GLOBALS_AT),
        (
            GLOBALS_AT + 0x16c,
            if entry == 0x1574c0 && k % 8 == 0 {
                NONE
            } else {
                2
            },
        ),
        (TAGS, TAG_TABLE),
        (TAG_TABLE + 40, DEFINITION),
        (DEFINITION + 8, k % 5),
        (DEFINITION + 12, DEFINITION),
        (DEFINITION + 0x538, k % 6),
        (DEFINITION + 0x53c, ROWS),
        (0x4e0300, OBJECTS),
        (OBJECTS + 0x44, OBJECTS + 0x80),
        (OBJECTS + 0x94, OBJECTS + 0x180),
        (OBJECTS + 0x180, 2),
        (DEFINITION + 0x1c8, (k % 6).wrapping_sub(1)),
        (0x510ca0, k % 4 | ((k % 3) << 8)),
        (0x46ddc8, k % 4 | ((k % 3) << 16)),
    ] {
        put(at, value);
    }
    for slot in [4, 8, 12, 16, 0x20, 0x28, 0x68, 0x6c] {
        put(TABLE + slot, VIRTUAL + slot);
    }
    for i in 0..6 {
        put(ROWS + 4 + i * 0x1c, i);
    }
    for i in 0..4 {
        put(
            USERS_AT + 12 + 4 * i,
            if k & (1 << i) == 0 { NONE } else { handle(i) },
        );
        put(USER_STATES + 12 * i, (k + i) % 4);
    }
    for i in 0..16 {
        let p = DATA + i * PLAYER_SIZE;
        let n = (k + i) % 8;
        let flags = [0, 1, 1, 1, 2, 3, 0x4001, 0x4000][n as usize];
        put(p, 0x8100 | (flags << 16));
        put(
            p + 0xc0,
            [0, 0, 1, 2, 3, 15, 16, 255][((k / 3 + i) % 8) as usize],
        );
        put(p + 0x2c, if n == 1 || n == 5 { handle(1) } else { NONE });
        put(p + 0x164, (n * 11).wrapping_sub(5));
        put(p + 0x1ac, n % 2);
        put(STATE + 0x2c + 4 * i, if n % 4 == 0 { NONE } else { i });
    }
    c.eax = handle(k % 8);
    c.esi = handle(k % 8);
    c.ebx = handle(1);
    c.ecx = 60;
    c.edi = OUT;
    let args = match entry {
        0x158090 => [handle((k + 1) % 8), k % 3, 0],
        0x158c00 => [
            OUT,
            if k % 5 == 0 { 0 } else { OUT + 4 },
            if k % 3 == 0 { 0 } else { OUT + 8 },
        ],
        0x158d20 => [if k % 3 == 0 { 0 } else { OUT + 4 }, 0, 0],
        0x15cba0 => {
            c.eax = k % 6;
            [0, 0, 0]
        }
        0x15d6c0 => [k % 32, 0, 0],
        _ => [k % 4, k % 5, k],
    };
    put(SP, HARNESS_EXIT);
    for (i, arg) in args.into_iter().enumerate() {
        put(SP + 4 + 4 * i as u32, arg);
    }
}

/// External callees have the same effects on both sides. Calls between
/// these methods execute real bodies, including nested round decisions.
fn answer(c: &mut CpuAbi, m: &Guest, k: u32) -> Vec<(u32, u32)> {
    let target = c.eip;
    let mut writes = Vec::new();
    let arg = m.u32(c.esp + 4).unwrap();
    let pops = match target {
        0x0dbfb0 => 12,
        0x0b58c0 | 0x23f260 | 0x70006c => 8,
        0x0c8f60 | 0x14cad0 | 0x15b3a0 | 0x15ee30 | 0x1e9c90 | 0x700010 | 0x700020 | 0x700028 => 4,
        _ => 0,
    };
    c.eax = match target {
        NEXT_PLAYER => {
            let i = m.u32(c.esi + 12).unwrap().wrapping_add(1);
            if i >= k % 12 {
                0x123400
            } else {
                writes.extend([
                    (c.esi, DATA + i * PLAYER_SIZE),
                    (c.esi + 8, handle(i)),
                    (c.esi + 12, i),
                ]);
                0x123401
            }
        }
        0x700004 => k % 2,
        0x700010 => u32::from((arg + k) % 3 != 0),
        0x700068 => (k % 9).wrapping_sub(1),
        0x70006c => u32::from(arg as u16 != m.u32(c.esp + 8).unwrap() as u16),
        0x0c8f60 => {
            if c.esi == k % 3 {
                77
            } else {
                NONE
            }
        }
        0x0dbfb0 => {
            if k % 3 == 0 {
                writes.push((c.ebp + 0x2c, NONE));
            }
            0
        }
        0x15db30 => (c.ecx ^ k) & 1,
        0x15eaf0 => (k >> 1) & 1,
        0x15d770 => u32::from(c.eax % 4 == 0),
        0x15d920 => u32::from(c.eax % 3 == 0),
        0x15ee30 => (arg.wrapping_add(k)) % 7,
        0x23f260 | 0x23f360 => {
            [0, 1, 2, 3, NONE, 0x80000000, 0x7fffffff][((k + c.edi) % 7) as usize]
        }
        _ => 0xdead0000 | k,
    };
    c.edx = 0xbeeffeed;
    c.ecx = 0x44556677;
    c.eflags = 0x246;
    c.eflags_defined = 0xffff_ffff;
    c.eip = m.u32(c.esp).unwrap();
    c.esp += 4 + pops;
    writes
}

#[test]
#[ignore = "needs the supplied default.xbe in $H2_XBE"]
fn every_game_engine_state_method_matches_retail() {
    let image = image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(STATE..STATE + 0xf000);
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
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut reached = BTreeSet::new();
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
        assert_eq!(&calls[..], s.resumes);
        for &pc in s.resumes {
            assert!(dispatch.resume_claimed(pc));
        }
        for k in 0..128u32 {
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
            for _ in 0..256 {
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
                    20000,
                    &|t| matches!(t, 0x158140 | 0x159e20 | 0x70000c | 0x70006c),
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
                    assert!(
                        targets().any(|t| t == c.eip)
                            || (VIRTUAL..VIRTUAL + 0x100).contains(&c.eip),
                        "{label}"
                    );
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
    for b in SITES {
        for &pc in b.resumes {
            assert!(reached.contains(&pc), "untested resume {pc:#x}");
        }
    }
}
