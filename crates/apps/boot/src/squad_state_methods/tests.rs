use super::*;
use crate::callback_abi::{assert_memory, image};
use runtime::{guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const BASE: u32 = 0x600000;
const AI_AT: u32 = BASE;
const CLOCK_AT: u32 = BASE + 0x400;
const POOL: u32 = BASE + 0x500;
const ACTOR_POOL: u32 = BASE + 0x600;
const SQUAD_DATA: u32 = BASE + 0x1000;
const DATA: u32 = BASE + 0x2000;
const OBJECT_POOL: u32 = BASE + 0x6000;
const OBJECT_DATA: u32 = BASE + 0x6100;
const VEHICLES: u32 = BASE + 0x6200;
const SCENARIO: u32 = BASE + 0x8000;
const SQUAD_DEFS: u32 = BASE + 0x8400;
const CHARACTERS: u32 = BASE + 0x8900;
const TAGS: u32 = BASE + 0x8a00;
const CHARACTER: u32 = BASE + 0x8b00;
const UNIT: u32 = BASE + 0x8c00;
const PROFILE: u32 = BASE + 0x8d00;
const TABLE: u32 = BASE + 0x9000;
const ENTRY: u32 = BASE + 0x9100;
const CONTEXT: u32 = BASE + 0x9200;
const CANDIDATE: u32 = BASE + 0xa000;
const POSITION: u32 = BASE + 0xa100;
const PATH: u32 = BASE + 0xa200;
const SP: u32 = BASE + 0x1b000;
const REGIONS: [(u32, u32); 9] = [
    (0x44a000, 4096),
    (0x468000, 4096),
    (0x470000, 4096),
    (0x4e0000, 4096),
    (0x4e3000, 4096),
    (0x4f5000, 4096),
    (0x510000, 4096),
    (0x51e000, 4096),
    (0x557000, 4096),
];

#[test]
fn unique_ownership() {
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
fn cyclic_actor_list_yields_and_resumes_after_repair() {
    let mut m = Guest::new();
    for (at, len) in REGIONS {
        m.map_zeroed(at, len, Permissions::RW).unwrap();
    }
    m.map_zeroed(BASE, 0x1c000, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        edi: 1,
        esi: 7,
        ..CpuAbi::default()
    };
    for (addr, v) in [
        (SP, HARNESS_EXIT),
        (AI, AI_AT),
        (AI_AT, 256),
        (AI_AT + 20, 0),
        (ACTORS, ACTOR_POOL),
        (ACTOR_POOL + 68, DATA),
        (DATA + 32, 0),
        (DATA + ACTOR + 32, NONE),
    ] {
        m.set_u32(addr, v).unwrap();
    }
    assert_eq!(
        membership::detach_loose(0x203fb0, &mut c, &mut m).unwrap(),
        TransferAbi::resume(0x203fe0)
    );
    assert_eq!(c.esp, SP - 4);
    m.set_u32(DATA + 32, 1).unwrap();
    assert_eq!(
        membership::detach_loose(0x203fe0, &mut c, &mut m).unwrap(),
        TransferAbi::ret(HARNESS_EXIT)
    );
    assert_eq!(m.u32(DATA + 32).unwrap(), NONE);
    assert_eq!((c.esp, c.esi), (SP + 4, 7));
}

#[test]
fn ownership_copy_preserves_prefix_on_fault() {
    let mut m = Guest::new();
    m.map_zeroed(BASE, 4096, Permissions::RW).unwrap();
    m.set_u32(BASE, 0x12345678).unwrap();
    let mut c = CpuAbi {
        edi: BASE + 4092,
        esi: BASE,
        ecx: 2,
        ..CpuAbi::default()
    };
    assert_eq!(
        positions::owner(0x262a68, &mut c, &mut m).unwrap_err().addr,
        BASE + 4096
    );
    assert_eq!((c.edi, c.esi, c.ecx), (BASE + 4096, BASE + 4, 1));
    assert_eq!(m.u32(BASE + 4092).unwrap(), 0x12345678);
}

fn actor(i: u32) -> u32 {
    0x81000000 | i
}
fn fixture(entry: u32, k: u32, c: &mut CpuAbi, mut put: impl FnMut(u32, u32)) {
    let chosen = if k % 5 == 0 { NONE } else { 10 };
    let current = [NONE, 10, 20][(k % 3) as usize];
    let squad = SQUAD_DATA + SQUAD;
    let team = (k >> 1) & 1;
    for (addr, value) in [
        (SP, HARNESS_EXIT),
        (CLOCK, CLOCK_AT),
        (CLOCK_AT, if k % 3 == 0 { 0x7fff0000 } else { 30 << 16 }),
        (CLOCK_AT + 8, 37),
        (AI, AI_AT),
        (AI_AT, u32::from(k % 9 != 0) << 8),
        (AI_AT + 20, actor(3)),
        (AI_AT + 0x36a, k),
        (BSP, 2),
        (SQUADS, POOL),
        (GROUPS, POOL),
        (ACTORS, ACTOR_POOL),
        (ACTOR_POOL + 0x44, DATA),
        (POOL + 0x20, 8),
        (POOL + 0x24, SQUAD),
        (POOL + 0x38, k % 8),
        (POOL + 0x44, SQUAD_DATA),
        (POOL + 0x48, POOL + 0x80),
        (POOL + 0x80, if k % 3 == 0 { 0x55 } else { 0xff }),
        (0x4e0300, OBJECT_POOL),
        (OBJECT_POOL + 0x44, OBJECT_DATA),
        (0x4e0350, SCENARIO),
        (SCENARIO + 0x164, SQUAD_DEFS),
        (SCENARIO + 0x178, 1),
        (SCENARIO + 0x17c, CHARACTERS),
        (SQUAD_DEFS + 0x24, team | (1 << 16)),
        (SQUAD_DEFS + 0x36, if k % 7 == 0 { NONE } else { 0 }),
        (CHARACTERS + 4, if k % 8 == 0 { NONE } else { 1 }),
        (0x4e3b44, TAGS),
        (TAGS + 24, CHARACTER),
        (TAGS + 40, UNIT),
        (CHARACTER + 16, if k % 3 == 0 { 2 } else { NONE }),
        (CHARACTER + 24, if k % 4 == 0 { 2 } else { NONE }),
        (UNIT + 0xc0, k % 2),
        (PROFILE + 4, [NONE, 1, 20, 19][(k % 4) as usize]),
        (0x470fa0, NONE),
        (0x557c6c, TABLE),
        (TABLE + 0x28, if entry == 0x262a30 { k % 5 } else { 4 }),
        (ENTRY + 12, if k % 4 == 0 { NONE } else { actor(2) }),
        (CONTEXT, k % 4),
        (CONTEXT + 0x56, (k >> 1) & 1),
        (CONTEXT + 0x618, k & 1),
        (CANDIDATE, POSITION),
        (CANDIDATE + 0x4c, 1),
        (POSITION + 14, [0, 0x20, 0x40][(k % 3) as usize]),
        (POSITION + 20, (k % 4).wrapping_sub(1)),
        (0x4e0348, PATH),
        (PATH + 0xc4, k % 2),
        (PATH + 0xc8, PATH + 0xd0),
        (PATH + 0xd0, 2),
    ] {
        put(addr, value);
    }
    for i in 0..8 {
        let s = SQUAD_DATA + i * SQUAD;
        put(s, 0x8100);
        put(s + 16, if i % 2 == 0 { NONE } else { 1 });
        put(s + 0x80, if i % 3 == 0 { 7 } else { 0 });
        put(
            SQUAD_DEFS + i * 0x74 + 0x20,
            if i % 2 == 0 { 0x1300 } else { 0 },
        );
    }
    put(squad + 2, if k % 4 == 0 { 0x80 } else { 0 });
    put(
        squad + 0x68,
        if k % 7 == 0 && entry != 0x203ed0 {
            NONE
        } else {
            actor(0)
        },
    );
    put(squad + 0x70, if k % 6 == 0 { NONE } else { actor(0) });
    put(squad + 0x76, 2);
    put(squad + 0x7e, if k % 3 == 0 { 1 } else { 2 });
    for i in 0..6 {
        let p = DATA + i * ACTOR;
        put(p + 7, u32::from(k % 4 == 0));
        put(p + 9, u32::from((k + i) % 3 != 0));
        put(p + 0x20, if i == 2 || i == 5 { NONE } else { actor(i + 1) });
        put(p + 0x24, (k + i) % 4);
        put(p + 0x2c, [0, 1, 2, 0xffff][(k % 4) as usize]);
        put(p + 0x30, if k % 8 == 0 { NONE } else { 1 });
        put(p + 0x34, 1);
        put(p + 0x3c, u32::from(k % 6 != 0));
        put(p + 0x220, k % 2);
        put(p + 0x26c, if k % 2 == 0 { NONE } else { actor(0) });
        put(p + 0x3f8, if k % 3 == 0 { NONE } else { 1 });
        put(p + 0x3fe, (k % 10).wrapping_sub(5));
        put(p + 0x402, if k % 3 == 0 { chosen } else { 30 });
        put(p + 0x418, current);
        put(OBJECT_DATA + i * 12 + 8, VEHICLES + 0x400 * i);
        put(
            VEHICLES + 0x400 * i + 0x3a4,
            if i == 2 { NONE } else { actor(i + 1) },
        );
    }
    for (table, target) in [(0x44ad94, 0x25dd50), (0x44adf4, 0x25ff90)] {
        for i in 0..4 {
            put(table + i * 8 - 4, if i == 1 { 0xffff } else { 1 << i });
            put(table + i * 8, if i == 3 || k % 8 == 0 { 0 } else { target });
        }
    }
    c.eax = 1;
    c.ecx = actor(1);
    c.edx = 1;
    c.edi = actor(k % 3);
    c.ebx = 1;
    c.esi = actor(1);
    let mut args = [1, k % 2, 0, 500, (k >> 1) & 1, (k >> 2) & 1];
    match entry {
        0x200c20 => c.eax = SQUAD_DEFS,
        0x201a50 => c.ecx = actor(k % 4),
        0x203d70 => {
            args[0] = actor(5);
            args[1] = 1;
            args[2] = k % 2;
        }
        0x203ed0 => args[0] = k % 2,
        0x203fb0 => c.edi = actor(3 + k % 3),
        0x204390 => {
            if k % 4 == 0 {
                c.ebx = NONE;
            }
        }
        0x204ca0 => c.ebx = actor(1),
        0x204d30 => {
            c.ecx = CANDIDATE;
            c.eax = if k % 2 == 0 { NONE } else { 1 };
        }
        0x205320 => args[0] = 7,
        0x25dd20 => args[0] = k.wrapping_mul(1234567),
        0x260060 | 0x2600a0 => {
            c.ebx = CANDIDATE;
            c.edi = CONTEXT;
            args[0] = actor(1);
        }
        0x260160 => {
            c.eax = CANDIDATE;
            c.ecx = CONTEXT;
        }
        0x2605d0 => {
            c.ebx = CONTEXT;
            c.edi = actor(1);
        }
        0x2626b0 | 0x2628f0 => {
            args[0] = actor(1);
            args[1] = chosen;
            args[2] = if k % 2 == 0 { NONE } else { actor(2) };
        }
        0x262800 => {
            c.eax = actor(1);
            c.ebx = k % 2;
            args[0] = chosen;
        }
        0x262a30 => args[0] = chosen,
        _ => {}
    }
    for (i, v) in args.into_iter().enumerate() {
        put(SP + 4 + 4 * i as u32, v);
    }
}

/// Supply the same callee result on both sides, after checking the whole
/// machine state and outgoing argument area. Each method is also tested
/// separately as an entry, with all of its own continuations.
fn answer(c: &mut CpuAbi, m: &Guest, k: u32) -> Vec<(u32, u32)> {
    let target = c.eip;
    let resume = m.u32(c.esp).unwrap();
    let mut writes = vec![];
    let pop_bytes = match target {
        0x13e270 | 0x13e2d0 | 0x13e320 | 0x1e22d0 | 0x1e3400 | 0x1f4280 | 0x202420 | 0x202570
        | 0x203bf0 | 0x203ed0 | 0x2600a0 | 0x262800 | 0x262b40 => 4,
        0x204b20 | 0x260060 | 0x261510 | 0x2628f0 => 8,
        0x25f7b0 | 0x25ff90 => 12,
        0x201520 | 0x25dd50 | 0x261d20 => 16,
        0x1f46f0 => 20,
        0x260670 => 32,
        0x320560 => 0u32.wrapping_sub(c.eax),
        _ => 0,
    };
    c.eax = match target {
        0x16b840 => 1,
        0x1e4990 => {
            if k % 5 == 0 {
                0
            } else {
                PROFILE
            }
        }
        0x1e11b0 => c.eax.wrapping_add(k) & 1,
        0x1e13f0 => {
            if resume == 0x203dc3 {
                u32::from(k % 5 != 0)
            } else {
                u32::from((c.eax & 0xffff) == k % 7)
            }
        }
        0x204b20 => [NONE, 1, 2][(k % 3) as usize],
        0x204d30 => {
            writes.push((c.ecx + 8, m.u32(SQUAD_DATA + SQUAD + 0x68).unwrap()));
            0
        }
        0x13e2d0 => {
            if k % 3 == 0 || (resume == 0x2629b9 && k % 7 == 0) {
                0
            } else {
                ENTRY
            }
        }
        0x16bae0 => k % 3,
        0x2628f0 => {
            let handle = m.u32(c.esp + 4).unwrap() & 0xffff;
            writes.push((DATA + handle * ACTOR + 0x418, m.u32(c.esp + 8).unwrap()));
            1
        }
        0x262b40 => {
            if k % 6 == 0 {
                0
            } else {
                POSITION
            }
        }
        0x1f46f0 | 0x25ff90 | 0x2600a0 => k % 2,
        0x260060 => {
            writes.push((c.ebx + 0x4c, u32::from(k % 3 != 0)));
            1
        }
        _ => 0xdead0000 | k,
    };
    if target != 0x16b840 {
        c.edx = 0x456789ab;
    }
    c.ecx = 0xbeeffeed;
    c.eflags = 0x246;
    c.eflags_defined = NONE;
    c.eip = resume;
    c.esp = c.esp.wrapping_add(4).wrapping_add(pop_bytes);
    writes
}

#[test]
#[ignore = "needs the supplied default.xbe in $H2_XBE"]
fn every_squad_state_method_matches_retail() {
    let image = image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(BASE..BASE + 0x1c000);
    let mut m = Guest::new();
    for (at, len) in REGIONS.into_iter().chain([(BASE, 0x1c000)]) {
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
        for &pc in s.resumes {
            assert!(dispatch.resume_claimed(pc));
        }
        let mut reached = BTreeSet::new();
        for k in 0..96u32 {
            let mut c = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: 0xabcd1234,
                eflags: if k % 2 == 0 { 0xad7 } else { 2 },
                xmm: [[0x5a; 16]; 8],
                ..CpuAbi::default()
            };
            let regions = || REGIONS.into_iter().chain([(BASE, 0x1c000)]);
            for (at, len) in regions() {
                ram.bytes[at as usize..(at + len) as usize].fill((k as u8).wrapping_mul(71));
            }
            fixture(entry, k, &mut c, |at, v| {
                assert!(ram.load(at, &v.to_le_bytes()))
            });
            for (at, len) in regions() {
                m.write_bytes(at, &ram.bytes[at as usize..(at + len) as usize], 1)
                    .unwrap();
            }
            for _ in 0..128 {
                let pc = c.eip;
                let label = format!("{entry:#x} case {k} at {pc:#x}");
                assert!(pc == entry || s.resumes.contains(&pc), "{label}");
                reached.insert(pc);
                let mut oracle = lifted::cpu::to_interp(&c);
                let transfer = lifted::code::segment(&mut code, &mut oracle, &mut ram, 20000)
                    .unwrap_or_else(|e| panic!("{label} {e:?}"));
                let native =
                    (s.run)(pc, &mut c, &mut m).unwrap_or_else(|e| panic!("{label} {e:?}"));
                assert_eq!(native, transfer, "{label}");
                c.eip = native.target_pc;
                assert_eq!(c, lifted::cpu::from_interp(&oracle), "{label}");
                for (at, len) in regions() {
                    assert_memory(&m, at, &ram.bytes[at as usize..(at + len) as usize], &label);
                }
                if c.eip == HARNESS_EXIT {
                    break;
                }
                assert!(
                    targets().any(|t| t == c.eip),
                    "{label} missing {:#x}",
                    c.eip
                );
                for (at, v) in answer(&mut c, &m, k) {
                    m.set_u32(at, v).unwrap();
                    assert!(ram.load(at, &v.to_le_bytes()));
                }
            }
            assert_eq!(c.eip, HARNESS_EXIT, "{entry:#x} case {k} did not return");
        }
        for pc in calls {
            assert!(reached.contains(&pc), "untested resume {pc:#x}");
        }
    }
}
