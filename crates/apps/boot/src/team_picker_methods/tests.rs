use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
/// The stand-ins for the sessions' virtual methods `+4` and `+8`.
const VIRTUAL: u32 = 0x70_0000;
/// The records, then a stack deep enough for the picker's frames.
const SCRATCH: (u32, u32) = (0x61_0000, 0x68_0000);
const REGIONS: [(u32, u32); 3] = [
    (0x51_0000, 0x1000),
    (0x52_7000, 0x1000),
    (SCRATCH.0, SCRATCH.1 - SCRATCH.0),
];

const SP: u32 = 0x67_e000;
const VTABLE: u32 = 0x61_0000;
const OUT: u32 = 0x61_1000;
const LINK: u32 = 0x61_2000;
/// The teams, which the improver follows with its flag and best copy.
const TEAMS: u32 = 0x62_0000;
const PICKER: u32 = 0x62_8000;
const GROUP_RECORD: u32 = 0x62_c000;
const SQUAD_RECORD: u32 = 0x62_d000;
const PLAYER: u32 = 0x62_e000;
const SESSION: [u32; 2] = [0x63_0000, 0x64_0000];
const SQUAD_OF: u32 = 0x65_0000;
const SKILLS: u32 = 0x65_1000;
const NONE: u32 = u32::MAX;
const STANDARD_CASES: u32 = 110;
const GATHERING: u32 = 0x05_94a0;

fn pick(values: &[u32], k: u32) -> u32 {
    values[k as usize % values.len()]
}

fn stubs() -> Vec<(u32, u32)> {
    CALLEES
        .into_iter()
        .chain(OTHERS)
        .chain([(VIRTUAL + 4, 0xc), (VIRTUAL + 8, 4)])
        .collect()
}

/// What a stand-in does on call `n` of case `k`: the stack probe lowers the
/// stack, the array constructor empties its players and the rest answer.
/// Returns where to continue.
fn stand_in(
    target: u32,
    k: u32,
    n: u32,
    cpu: &mut CpuAbi,
    mut read: impl FnMut(u32) -> u32,
    mut write: impl FnMut(u32, u32),
) -> u32 {
    let resume = read(cpu.esp);
    if target == CHKSTK {
        cpu.esp = cpu.esp.wrapping_add(4).wrapping_sub(cpu.eax);
        return resume;
    }
    let salt = k / 3 + n;
    cpu.eax = if target == 0x07_0570 && k >= STANDARD_CASES {
        [2, 4][(k - STANDARD_CASES) as usize]
    } else {
        pick(&[0, 1, 2, 4, 1, NONE], salt)
    };
    if target == CONSTRUCT_ARRAY {
        let [at, size, count] = [4, 8, 12].map(|o| read(cpu.esp + o));
        for i in 0..count {
            write(at + i * size, NONE);
            write(at + i * size + 4, NONE);
        }
    }
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x246;
    let pops = stubs().iter().find(|&&(t, _)| t == target).unwrap().1;
    cpu.esp += 4 + pops;
    resume
}

/// A squad of `players` `(skill, index)` pairs, most skilled first.
fn squad(at: u32, id: u32, clan: u32, players: &[(u32, u32)], put: &mut impl FnMut(u32, u32)) {
    let mut sorted = players.to_vec();
    sorted.sort_by(|a, b| b.0.cmp(&a.0));
    put(at, clan);
    put(at + 4, id);
    put(at + 8, sorted.len() as u32);
    put(at + 0xc, sorted.iter().map(|p| p.0).sum());
    for (i, (skill, index)) in (0..).zip(sorted) {
        put(at + 0x10 + 8 * i, skill);
        put(at + 0x14 + 8 * i, index);
    }
}

/// A team of one to three squads and their combined squad.
fn team(at: u32, t: u32, k: u32, put: &mut impl FnMut(u32, u32)) {
    let squads = 1 + (k / 2 + t) % 3;
    let mut combined = Vec::new();
    let mut clans = 0;
    for s in 0..squads {
        let id = 16 * t + s;
        let players: Vec<_> = (0..1 + (k + t + s) % 3)
            .map(|p| ((k * 7 + t * 5 + s * 3 + p) % (2 + k % 9), 4 * id + p))
            .collect();
        let clan = u32::from((k + s) % 4 == 0);
        clans += clan;
        squad(at + 8 + 0x90 * s, id, clan, &players, put);
        combined.extend(players);
    }
    put(at, squads);
    put(at + 4, clans);
    squad(at + 0x908, NONE, 0, &combined, put);
}

/// `{count, team[4]}`.
fn teams(at: u32, count: u32, k: u32, put: &mut impl FnMut(u32, u32)) {
    put(at, count);
    for t in 0..4 {
        team(at + 4 + 0x998 * t, t, k, put);
    }
}

/// The registers each body takes something in.
struct Inputs {
    args: [u32; 11],
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
}

/// The life cycle's globals and its two sessions.
fn sessions(k: u32, put: &mut impl FnMut(u32, u32)) {
    put(INITIALIZED, u32::from(k % 7 != 0));
    put(STATE, k % 11);
    for i in 0..11 {
        put(SESSIONS + 4 * i, SESSION[(i + k) as usize % 2]);
    }
    put(SQUAD, SESSION[0]);
    put(GROUP, SESSION[1]);
    put(0x51_0518, k / 2 % 2);
    put(0x52_74fc, u32::from(k % 5 == 4));
    put(0x52_7400, LINK);
    put(0x52_7508, LINK);
    put(0x52_7fa0, LINK);
    put(LINK + 0x30, SESSION[(k / 3 % 2) as usize]);
    put(LINK + 0x38, SESSION[(k / 5 % 2) as usize]);
    put(0x52_7e78, k / 4 % 5);
    put(0x52_7fa8, k / 3 % 5);
    put(VTABLE + 4, VIRTUAL + 4);
    put(VTABLE + 8, VIRTUAL + 8);
    for (i, s) in (0..).zip(SESSION) {
        put(s, VTABLE);
        put(s + 0x18, (k / 2 + i) % 3);
        put(s + 0x50, 2);
        put(s + 0x72d8, pick(&[2, 3, 2], k / 2 + i));
        put(s + 0x741c, (k / (1 + i) + 3 * i) % 11);
        put(s + 0x7420, k % 3);
        put(s + 0x49a8, (k / 3 + i) % 2);
        put(s + 0x49ac, 90 + k);
        put(s + 0x49f8, 40 + k);
    }
}

/// The records and globals case `k` of `entry` reads, and what it is handed.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) -> Inputs {
    let mut i = Inputs {
        args: std::array::from_fn(|a| 0x61_3000 + 0x100 * a as u32),
        eax: SESSION[0],
        ecx: SESSION[0],
        edx: SESSION[0],
        ebx: 0x61_4000,
        esi: if k % 3 == 0 { 0 } else { OUT },
        edi: if k % 4 == 0 { 0 } else { OUT + 8 },
    };
    let count = 2 + k % 3;
    if entry < 0x09_0000 {
        sessions(k, put);
    } else {
        teams(TEAMS, count, k, put);
    }
    match entry {
        // Both replies from 0x70570 tail-call 0x705f0 when gathering.
        GATHERING if k >= STANDARD_CASES => {
            put(0x52_7e78, 3);
            put(STATE, 6);
        }
        0x05_9360 | 0x05_93a0 => i.args[0] = k / 2 % 2,
        0x05_9670 | 0x05_96a0 | 0x05_9780 => i.edx = if k % 3 == 0 { 0 } else { OUT },
        0x09_1530 | 0x09_1540 => i.ecx = SQUAD_RECORD,
        0x09_1580 => {
            squad(
                SQUAD_RECORD,
                1,
                0,
                &[(5, 1), (3, 2), (1, 3)][..k as usize % 4 % 3],
                put,
            );
            put(PLAYER, k % 7);
            put(PLAYER + 4, 9);
            (i.edx, i.esi) = (SQUAD_RECORD, PLAYER);
        }
        0x09_15d0 => {
            squad(SQUAD_RECORD, 1, 0, &[(5, 1), (3, 2), (1, 3)], put);
            put(PLAYER, pick(&[5, 3, 1], k));
            put(PLAYER + 4, pick(&[1, 2, 3], k));
            (i.edx, i.edi) = (SQUAD_RECORD, PLAYER);
        }
        0x09_1620 => i.args[0] = SQUAD_RECORD,
        0x09_1690 => {
            squad(
                SQUAD_RECORD,
                99,
                k % 2,
                &[(8, 70), (2, 71)][..k as usize % 3],
                put,
            );
            (i.ebx, i.args[0]) = (TEAMS + 4, SQUAD_RECORD);
        }
        0x09_16e0 => {
            // One of team 0's own squads.
            let s = k % (1 + k / 2 % 3);
            (i.ebx, i.args[0]) = (TEAMS + 4, TEAMS + 0xc + 0x90 * s);
        }
        0x09_1760 => (i.eax, i.args[0]) = (TEAMS + 4, SQUAD_RECORD),
        0x09_17c0 => (i.eax, i.edx) = (TEAMS, k % 5),
        0x09_1800 | 0x09_1860 | 0x09_19a0 => i.ebx = TEAMS,
        0x09_18c0 => i.args[0] = TEAMS,
        0x09_1a00 => i.ebx = PICKER,
        0x09_1a30 => {
            team(GROUP_RECORD, 0, k, put);
            i.edx = count;
            i.args[..3].copy_from_slice(&[PICKER, GROUP_RECORD, k % 9]);
        }
        0x09_1b30 => i.edi = TEAMS,
        0x09_1b90 => {
            teams(PICKER, count, k + 1, put);
            (i.eax, i.edx) = (TEAMS, PICKER);
        }
        0x09_1bd0 => {
            (i.ecx, i.edx) = (0, 1 + k / 3 % (count - 1));
            i.args[0] = TEAMS;
            teams(TEAMS + 0x2668, count, k, put);
            put(TEAMS + 0x2664, k / 2 % 2);
        }
        0x09_1dd0 => {
            i.ebx = TEAMS;
            teams(TEAMS + 0x2668, count, k, put);
        }
        0x09_1e30 | 0x09_1f00 | 0x09_1fc0 => {
            let players = k % 9;
            for p in 0..16 {
                put(SQUAD_OF + 4 * p, (p * 3 + k / 5) % (1 + k % 4));
                put(SKILLS + 4 * p, (p * 5 + k) % 11);
            }
            let ranged = k / 2 % 2;
            let squadded = u32::from(k % 5 != 0);
            match entry {
                0x09_1e30 => {
                    (i.eax, i.edx) = (players, SQUAD_OF);
                    i.args[..7].copy_from_slice(&[count, 8, ranged, 2, 3, squadded, OUT]);
                }
                0x09_1f00 => {
                    (i.eax, i.ecx, i.edx) = (players, SQUAD_OF, 1 + k % 4);
                    i.args[..7].copy_from_slice(&[count, 6, ranged, 2, 3, squadded, k % 3]);
                }
                _ => {
                    let improve = k / 3 % 2;
                    i.args = [
                        count,
                        1 + k % 8,
                        ranged,
                        2,
                        3,
                        squadded,
                        players,
                        SQUAD_OF,
                        SKILLS,
                        improve,
                        OUT,
                    ];
                }
            }
        }
        _ => {}
    }
    i
}

#[test]
fn missing_player_and_squad_yield_without_replaying_pushes() {
    let mut m = Guest::new();
    m.map_zeroed(TEAMS, 0xa000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        eax: TEAMS,
        esi: 1,
        ..CpuAbi::default()
    };
    assert_eq!(
        squad_remove_player(0x09_15e0, &mut cpu, &mut m).unwrap(),
        TransferAbi::resume(0x09_15e0)
    );
    assert_eq!((cpu.esp, cpu.ecx, cpu.eax), (SP, 256, TEAMS + 256 * 8));
    cpu.ecx = TEAMS;
    cpu.eax = 0;
    cpu.edx = 1;
    assert_eq!(
        team_remove_squad(0x09_16f0, &mut cpu, &mut m).unwrap(),
        TransferAbi::resume(0x09_16f0)
    );
    assert_eq!((cpu.esp, cpu.eax, cpu.ecx), (SP, 256, TEAMS + 256 * 0x90));
}

#[test]
fn reverse_squad_copy_reads_before_advancing() {
    let mut m = Guest::new();
    m.map_zeroed(OUT, 0x1000, Permissions::RW).unwrap();
    m.set_u32(OUT, 7).unwrap();
    m.set_u32(OUT + 4, 13).unwrap();
    let mut cpu = CpuAbi {
        esi: OUT + 4,
        edi: OUT + 12,
        ecx: 3,
        eflags: 0x4d7,
        ..CpuAbi::default()
    };
    assert_eq!(copy(&mut cpu, &mut m).unwrap_err().addr, OUT - 4);
    assert_eq!((cpu.esi, cpu.edi, cpu.ecx), (OUT - 4, OUT + 4, 1));
    assert_eq!((m.u32(OUT + 8).unwrap(), m.u32(OUT + 12).unwrap()), (7, 13));
    assert_eq!(cpu.eflags, 0x4d7);
}

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 51);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    let mut resumes = BTreeSet::new();
    for s in SITES {
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < s.entry + s.len as u32, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_team_picker_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(SCRATCH.0..SCRATCH.1);
    let pristine = ram.bytes.clone();
    let stubs = stubs();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
        })
        .collect();
    let mut reached = BTreeSet::new();
    for s in SITES {
        let extra = if s.entry == GATHERING { 2 } else { 0 };
        for k in 0..STANDARD_CASES + extra {
            let label = format!("{:#x} case {k}", s.entry);
            ram.bytes.copy_from_slice(&pristine);
            let mut mem = Guest::new();
            mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
                .unwrap();
            mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
            for (start, len) in REGIONS {
                mem.map_zeroed(start, len, Permissions::RW).unwrap();
                if start == SCRATCH.0 {
                    for at in (start..start + len).step_by(4) {
                        let value = (at ^ k).wrapping_mul(0x9e37_79b9).rotate_left(k);
                        assert!(ram.load(at, &value.to_le_bytes()));
                    }
                }
                let range = start as usize..(start + len) as usize;
                mem.write_bytes(start, &ram.bytes[range], 1).unwrap();
            }
            let mut put = |at: u32, value: u32| {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            };
            let inputs = world(s.entry, k, &mut put);
            put(SP, HARNESS_EXIT);
            for (a, value) in (1..).zip(inputs.args) {
                put(SP + 4 * a, value);
            }

            let mut dispatch = Dispatch::default();
            install(&mut dispatch, image.xbe, &roots).unwrap();
            let seen = Arc::new(Mutex::new(Vec::new()));
            for &(target, _) in &stubs {
                let seen = seen.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let n = {
                        let mut seen = seen.lock().unwrap();
                        seen.push(CpuAbi { eip: target, ..*c });
                        seen.len() as u32 - 1
                    };
                    let mem = std::cell::RefCell::new(ctx.memory());
                    let resume = stand_in(
                        target,
                        k,
                        n,
                        c,
                        |at| mem.borrow().u32(at).unwrap(),
                        |at, v| mem.borrow_mut().set_u32(at, v).unwrap(),
                    );
                    Ok(TransferAbi::ret(resume))
                });
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                eax: inputs.eax,
                ecx: inputs.ecx,
                edx: inputs.edx,
                ebx: inputs.ebx,
                ebp: 0x6666_0000,
                esi: inputs.esi,
                edi: inputs.edi,
                eflags: 0xad7,
                mxcsr: 0x1f80,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            cpu.x87.control = 0x37f;
            cpu.x87.tag = 0xffff;

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_seen = Vec::new();
            loop {
                assert!(expected_seen.len() < 2000, "{label}: no return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 2_000_000, |c| {
                    c.eip == HARNESS_EXIT || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|e| panic!("{label}: {e}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let target = at.eip;
                let n = expected_seen.len() as u32;
                expected_seen.push(at);
                reached.insert(target);
                let ram_cell = std::cell::RefCell::new(&mut ram);
                at.eip = stand_in(
                    target,
                    k,
                    n,
                    &mut at,
                    |p| ram_cell.borrow().read_u32(p).unwrap(),
                    |p, v| assert!(ram_cell.borrow_mut().load(p, &v.to_le_bytes())),
                );
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 100_000,
            }
            .run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            if k >= STANDARD_CASES {
                let targets: Vec<_> = expected_seen.iter().map(|cpu| cpu.eip).collect();
                assert_eq!(targets, [0x07_0570, 0x07_05f0], "{label}");
            }
            assert_eq!(*seen.lock().unwrap(), expected_seen, "{label}: calls");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{label}");
            let m = rt.memory();
            for (start, len) in REGIONS {
                let range = start as usize..(start + len) as usize;
                crate::callback_abi::assert_memory(&m, start, &ram.bytes[range], &label);
            }
        }
    }
    assert_eq!(
        reached,
        stubs.iter().map(|&(t, _)| t).collect(),
        "every callee"
    );
}
