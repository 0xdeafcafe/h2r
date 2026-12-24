use super::*;
use crate::callback_abi::{assert_memory, image};
use runtime::{guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const STATE: u32 = 0x600000;
const OPTIONS_AT: u32 = 0x601000;
const POOL: u32 = 0x603000;
const DATA: u32 = 0x604000;
const IMPLEMENTATION: u32 = 0x607100;
const TABLE: u32 = 0x607200;
const TIME: u32 = 0x607300;
const GLOBALS_AT: u32 = 0x607500;
const TAG_TABLE: u32 = 0x607700;
const DEFINITION: u32 = 0x607800;
const ROWS: u32 = 0x607e00;
const WEAPON_ROWS: u32 = ROWS + 0x80;
const OBJECTS: u32 = 0x608000;
const ENTITY_DATA: u32 = 0x609000;
const OUT: u32 = 0x60da00;
const SP: u32 = 0x60e800;
const VIRTUAL: u32 = 0x700000;
const REGIONS: [(u32, u32); 9] = [
    (0x46d000, 4096),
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
fn time_string_stack_fault_keeps_the_signed_quotient_and_product() {
    let mut c = CpuAbi {
        esp: SP,
        ecx: i32::MIN as u32,
        ..CpuAbi::default()
    };
    let fault = text::time_string(0x161be0, &mut c, &mut Guest::new()).unwrap_err();
    assert_eq!(fault.addr, SP - 0x404);
    assert_eq!((c.esp, c.ecx), (SP - 0x400, i32::MIN as u32));
    assert_eq!(c.eax as i32, -35_791_394);
    assert_eq!(c.edx as i32, -2_147_483_640);
    assert_eq!(c.eflags_defined & 0x8d5, 0x801);
    assert_eq!(c.eflags & 0x801, 0);
}

#[test]
fn deleting_weapons_preserves_the_snapshot_prefix_on_fault() {
    let mut m = Guest::new();
    for base in [0x4e9000, STATE, SP & !4095] {
        m.map_zeroed(base, 4096, Permissions::RW).unwrap()
    }
    let state = STATE + 4096 - 0xc20;
    m.set_u32(ENGINE, state).unwrap();
    m.set_u32(state + 0xc18, 2).unwrap();
    m.set_u32(state + 0xc1c, 0xface).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    assert_eq!(
        events::delete_weapons(0x15e4d0, &mut c, &mut m)
            .unwrap_err()
            .addr,
        STATE + 4096 + 12
    );
    assert_eq!((c.esp, c.esi, c.ecx), (SP - 40, 1, 1));
    assert_eq!(m.u32(SP - 32).unwrap(), 0xface);
}

#[test]
fn a_large_weapon_table_yields_with_a_live_cursor() {
    let mut m = Guest::new();
    m.map_zeroed(STATE, 0x81000, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        ecx: STATE,
        edx: 0x10001,
        edi: 77,
        ..CpuAbi::default()
    };
    assert_eq!(
        events::weapon_index(0x15ebb8, &mut c, &mut m).unwrap(),
        TransferAbi::resume(0x15ebb8)
    );
    assert_eq!((c.esi, c.ecx), (0x10000, STATE + 0x80000));
    m.set_u32(c.ecx, c.edi).unwrap();
    m.set_u32(SP + 4, HARNESS_EXIT).unwrap();
    assert_eq!(
        events::weapon_index(0x15ebb8, &mut c, &mut m).unwrap(),
        TransferAbi::ret(HARNESS_EXIT)
    );
    assert_eq!(c.eax, 0x10000);
}

#[test]
fn corrupted_slot_cursors_yield_at_the_guest_loop_edges() {
    let mut m = Guest::new();
    m.map_zeroed(0x4e9000, 4096, Permissions::RW).unwrap();
    m.map_zeroed(SP & !4095, 4096, Permissions::RW).unwrap();
    for pc in [0x15c740, 0x15c8f5] {
        let mut c = CpuAbi {
            esp: SP,
            edi: 0x80000000,
            ..CpuAbi::default()
        };
        assert_eq!(
            standing::update(pc, &mut c, &mut m).unwrap(),
            TransferAbi::resume(pc)
        );
        assert_eq!(c.edi, 0x80000001);
        if pc == 0x15c740 {
            assert_eq!(m.u32(SP + 20).unwrap(), c.edi);
        }
    }
    let mut c = CpuAbi {
        esp: SP,
        esi: SP + 128,
        edi: 9,
        ..CpuAbi::default()
    };
    m.set_u32(SP + 24, 1).unwrap();
    assert_eq!(
        events::shot_hit(0x15ce33, &mut c, &mut m).unwrap(),
        TransferAbi::resume(0x15ce33)
    );
    assert_eq!((c.esi, c.edi), (SP + 192, 1));
}

fn handle(i: u32) -> u32 {
    0x81000000 | i
}

fn fixture(entry: u32, k: u32, c: &mut CpuAbi, mut put: impl FnMut(u32, u32)) {
    let kind = [1, 3, 4, 8, 7, 9, 2][(k % 7) as usize];
    let players = if entry == 0x15d920 { 6 + k % 6 } else { k % 11 };
    let teams = k % 2;
    let active = k % 13 != 0 || matches!(entry, 0x15c6f0 | 0x15b650 | 0x15ee30);
    let variant = teams | ((k % 5) << 1) | u32::from(k % 7 != 0) << 14;
    let special = (k >> 1) & 1;
    for (address, value) in [
        (ENGINE, STATE),
        (OPTIONS, OPTIONS_AT),
        (PLAYERS, POOL),
        (CLOCK, TIME),
        (TIME, 30 << 16),
        (TIME + 8, if k % 7 == 2 { 11 } else { 201 }),
        (ENGINES + 4 * kind, if active { IMPLEMENTATION } else { 0 }),
        (IMPLEMENTATION, TABLE),
        (OPTIONS_AT + 8, if k % 9 == 0 { 1 } else { 2 }),
        (OPTIONS_AT + 12, if k % 10 == 0 { 4 } else { 1 }),
        (OPTIONS_AT + 0x180, kind),
        (OPTIONS_AT + 0x184, variant),
        (OPTIONS_AT + 0x188, k % 8),
        (OPTIONS_AT + 0x18c, k % 6),
        (OPTIONS_AT + 0x1b8, u32::from(k % 7 == 3)),
        (OPTIONS_AT + 0x1e0, k % 4),
        (OPTIONS_AT + 0x22c, k % 2),
        (OPTIONS_AT + 0x1128, special),
        (STATE + 0xc14, kind),
        (STATE + 0xc18, k % 9),
        (STATE + 40, if k % 11 == 1 { NONE } else { handle(4) }),
        (STATE + 0x6e, if k % 9 == 2 { 31 } else { k % 6 }),
        (STATE + 0x70, 14),
        (STATE + 0xe0, [0, 1, 4, 5, 20, NONE][(k % 6) as usize]),
        (POOL + 0x24, PLAYER_SIZE),
        (POOL + 0x38, players),
        (POOL + 0x44, DATA),
        (0x510ca0, if k % 3 == 0 { 0x101 } else { 1 }),
        (0x510c9c, ROWS + 0x100),
        (ROWS + 0x100, 0x55),
        (0x46de28, 0x75300000),
        (GLOBALS, if k % 13 == 0 { 0 } else { GLOBALS_AT }),
        (GLOBALS_AT + 0x16c, if k % 11 == 0 { NONE } else { 1 }),
        (TAGS, TAG_TABLE),
        (TAG_TABLE + 24, DEFINITION),
        (DEFINITION + 4, ROWS),
        (ROWS + 0x1c, if k % 5 == 1 { NONE } else { 7 }),
        (DEFINITION + 12, ROWS),
        (ROWS + 0x68, k % 6),
        (ROWS + 0x6c, WEAPON_ROWS),
        (0x4e0300, OBJECTS),
        (OBJECTS + 0x44, OBJECTS + 0x100),
        (DEFINITION + 0x1cc, DEFINITION + 0x300),
        (DEFINITION + 0x300, if k % 3 == 0 { 0 } else { 0x800 }),
        (DEFINITION + 0x290, k % 3),
        (SP, HARNESS_EXIT),
        (SP + 4, handle(0)),
        (SP + 8, OUT),
        (SP + 12, OUT + 8),
    ] {
        put(address, value)
    }
    if entry == 0x15eb80 {
        put(GLOBALS, GLOBALS_AT);
        put(GLOBALS_AT + 0x16c, 1)
    }
    for slot in [0x94, 0x6c, 0x74, 0x38, 0x44, 0x8c] {
        put(TABLE + slot, VIRTUAL + slot)
    }
    for i in 0..8 {
        put(STATE + 0xc1c + i * 16, handle(i));
        put(STATE + 0x304 + 0x1c4 + i * 18, ((i + 1) << 16) | i);
        put(STATE + 0x304 + 0x1d2 + i * 18, k % 5);
        put(WEAPON_ROWS + 4 + i * 8, handle(i));
        let obj = ENTITY_DATA + i * 0x300;
        put(OBJECTS + 0x108 + i * 12, obj);
        put(obj, 1);
        put(obj + 0xaa, if k % 8 == 0 { 1 } else { 2 });
        put(obj + 0x13c, if k % 5 == 0 { NONE } else { handle(0) });
        put(obj + 0x1fc, if k % 7 == 0 { NONE } else { 0 });
        put(obj + 0x16c, 0x40);
    }
    for i in 0..12 {
        let p = DATA + i * PLAYER_SIZE;
        let team = if entry == 0x15d920 {
            u32::from(i >= 5)
        } else if k % 11 == 7 && i == 0 {
            0xff
        } else {
            i % 2
        };
        put(p, 0x8100 | if i == 5 { 0x20000 } else { 0 });
        put(p + 0xc0, team);
        put(
            p + 44,
            if (i + k) % 3 == 0 || (entry == 0x15d920 && i < 3) {
                NONE
            } else {
                handle(i)
            },
        );
        put(p + 0x164, k.wrapping_sub(30));
        put(p + 0x1a8, k);
        put(p + 0x1ac, k % 3);
        put(p + 0x1b4, (i + k) % 4);
        let score = STATE + 0x304 + i * 28;
        put(score + 4, ((i + k) << 16) | ((i + k) % 7));
        put(
            score + 18,
            [0, 1, 29999, 30001, 0x8000][((i + k) % 5) as usize],
        );
        put(0x511c00 + i * 0x36a, 0x8001);
    }
    for i in 0..8 {
        put(DATA + 0x1d8 + i * 8, (i << 16) | (i % 3))
    }
    c.eax = handle(0);
    c.ecx = handle(1);
    c.esi = OUT;
    c.edi = handle(k % 4);
    c.ebx = 0x9aa9feed;
    match entry {
        0x159050 => c.eax = (k % 20).wrapping_sub(1),
        0x159130 | 0x161be0 => {
            c.eax = OUT;
            c.ecx = [NONE, 0, 9, 10, 59, 60, 61, 0x80000000, 0x7fffffff][(k % 9) as usize];
            put(SP + 4, OUT)
        }
        0x159460 => {}
        0x15b3a0 => {
            c.ebx = if k % 11 == 0 {
                NONE
            } else if teams != 0 {
                0
            } else {
                handle(0)
            };
            put(SP + 4, u32::from(k % 10 == 0))
        }
        0x15b650 => {
            put(SP + 4, k % 2);
            put(SP + 8, (k % 15).wrapping_sub(4))
        }
        0x15cbf0 => {
            if k % 9 == 1 {
                c.ecx = NONE
            } else if k % 5 == 1 {
                c.eax = 0x82000000
            }
        }
        0x15cd90 => {
            c.eax = handle(1);
            put(SP + 8, if k % 4 == 0 { NONE } else { k % 3 })
        }
        0x15ea80 => {
            c.eax = if k % 2 == 0 { 0xe423 } else { 0 };
            c.ecx = OUT
        }
        0x15fef0 => put(SP + 4, k % 8),
        0x15ea50 | 0x162b10 => {
            if k % 3 == 0 {
                c.eax = NONE;
                c.ecx = NONE
            }
        }
        _ => {}
    }
}

fn answer(c: &mut CpuAbi, m: &Guest, k: u32) -> Vec<(u32, u32)> {
    let target = c.eip;
    let pops = match target {
        0x1e9ce0 => 16,
        0x700074 => 12,
        0x23f3e0 | 0x196ab0 | 0x1e9df0 | 0xb58c0 | 0x23f260 | 0x70006c | 0x700044 | 0x700094
        | 0x70008c => 8,
        0x196b00 | 0x1967d0 | 0x196e60 | 0x1dedb0 | 0xb8540 | 0x15b980 | 0x1a0180 | 0x700038 => 4,
        _ => 0,
    };
    let mut writes = Vec::new();
    c.eax = match target {
        NEXT_PLAYER => {
            let i = m.u32(c.esi + 12).unwrap().wrapping_add(1);
            if i >= m.u32(POOL + 0x38).unwrap() {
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
        0x700094 => {
            let flag = m.u32(c.esp + 8).unwrap();
            writes.push((flag, (m.u32(flag).unwrap() & !255) | u32::from(k % 9 == 1)));
            if k % 9 < 2 { 17 } else { NONE }
        }
        0x70006c => u32::from(k % 5 != 0),
        0x23f3e0 => {
            writes.extend([
                (c.esi, handle(0)),
                (c.esi + 64, k % 3),
                (c.esi + 80, k % 2),
                (c.esi + 96, (k >> 1) & 1),
            ]);
            0
        }
        0x23f260 | 0x23f360 => [0, 1, 2, NONE, 0x80000000, 0x7fffffff][((k + c.edi) % 6) as usize],
        0x158eb0 | 0x158f50 => u32::from(k % 4 == 3),
        0x158e90 => k % 3,
        0x1587f0 => {
            if k % 3 == 1 {
                0
            } else {
                c.edi
            }
        }
        0x161e60 | 0x161e10 => u32::from(c.ecx < 3),
        0x162030 => STATE + 0x304,
        0x15db30 => u32::from(k % 7 == 1),
        0x15d770 => u32::from(k % 9 == 1),
        0x16bae0 | 0x1ded60 => {
            if k % 9 == 2 {
                0
            } else {
                DATA
            }
        }
        _ => 0xdead0000 | k,
    };
    c.edx = 0xbeeffeed;
    c.ecx = 0x44556677;
    c.eflags = 0x246;
    c.eflags_defined = NONE;
    c.eip = m.u32(c.esp).unwrap();
    c.esp += 4 + pops;
    writes
}
#[test]
#[ignore = "needs the supplied default.xbe in $H2_XBE"]
fn every_game_engine_rule_matches_retail() {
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
                    &|t| matches!(t, 0x1a0180 | 0x70008c),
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
    for pc in continuations {
        assert!(reached.contains(&pc), "untested resume {pc:#x}");
    }
}
