use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const GLOBALS: u32 = 0x44_0000;
const NOISE: u32 = 0x4c_0000;
const GLOBALS_END: u32 = 0x56_0000;
const OBJECT: u32 = 0x60_0000;
const OBJECT_LEN: u32 = 0x2_0000;
const STACK: u32 = 0x62_0000;
const STACK_LEN: u32 = 0x1000;
const SP: u32 = STACK + 0x800;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_END - GLOBALS),
    (OBJECT, OBJECT_LEN),
    (STACK, STACK_LEN),
];

// What the globals point at.
const USERS_AT: u32 = OBJECT;
const POOL: u32 = OBJECT + 0x100;
const DATA: u32 = OBJECT + 0x1000;
const OBJECT_POOL: u32 = OBJECT + 0x3400;
const ENTRIES: u32 = OBJECT + 0x3500;
const UNITS: u32 = OBJECT + 0x4000;
const TAGS_AT: u32 = OBJECT + 0x6000;
const DEFS: u32 = OBJECT + 0x7000;
const SCENARIO_AT: u32 = OBJECT + 0x9000;
const NETPOINTS: u32 = OBJECT + 0x9400;
const OPTIONS_AT: u32 = OBJECT + 0x9800;
const ENGINE_AT: u32 = OBJECT + 0xb000;
const ENGINE_OBJECT: u32 = OBJECT + 0xc000;
const VTABLE: u32 = OBJECT + 0xc100;
const CLOCK_AT: u32 = OBJECT + 0xc200;
const JUGGERNAUT_AT: u32 = OBJECT + 0xc300;
const KING_AT: u32 = OBJECT + 0xc400;
const CTF_AT: u32 = OBJECT + 0xc800;
const COLOR: u32 = OBJECT + 0xd000;
const WEAPON: u32 = OBJECT + 0xd100;
/// Scratch for arguments.
const ARG: u32 = OBJECT + 0x1_0000;
const BUFFER: u32 = ARG + 0x1000;
const MASK: u32 = ARG + 0x2000;
const UPDATE: u32 = ARG + 0x2100;

// The virtual callees: the engine's baseline, apply and ally slots.
const STUB_PAGE: u32 = 0x70_0000;
const BUILDS: u32 = STUB_PAGE + 1;
const APPLIES: u32 = STUB_PAGE + 3;
const ALLIES: u32 = STUB_PAGE + 5;
const VIRTUAL: [u32; 3] = [BUILDS, APPLIES, ALLIES];

#[test]
fn carrier_lookup_fault_leaves_the_scaled_index_in_eax() {
    let mut mem = Guest::new();
    mem.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    let pool = OBJECT + 0x1000 - 0x40;
    mem.set_u32(pool + 0x24, 0x21c).unwrap();
    mem.set_u32(pool + 0x38, 4).unwrap();
    let mut cpu = CpuAbi {
        ecx: 3,
        edx: pool,
        ..CpuAbi::default()
    };
    let fault = player_handle(&mut cpu, &mem, 3, |c| &mut c.eax).unwrap_err();
    assert_eq!(fault.addr, pool + 0x44);
    assert_eq!((cpu.eax, cpu.ecx), (3 * 0x21c, 3));
}

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 16);
    assert!(
        BODIES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
}

fn mix(round: u32, call: usize) -> u32 {
    let mut x = (u64::from(round) << 32 | call as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as u32
}

fn player_id(index: u32) -> u32 {
    ((index + 1) << 16) | index
}

/// A callee, the same on both sides: the words it writes, and its registers.
fn callee(target: u32, cpu: &mut CpuAbi, round: u32, call: usize) -> Vec<(u32, u32)> {
    let choice = mix(round, call);
    let index = (choice >> 8) & 3;
    let mut writes = vec![];
    cpu.eax = choice;
    match target {
        NEXT_PLAYER => {
            // Ends, at the latest, after a few players.
            if choice % 4 == 0 || call > 24 {
                cpu.eax = 0;
            } else {
                writes = vec![
                    (cpu.esi, DATA + index * PLAYER_SIZE),
                    (cpu.esi + 8, player_id(index)),
                ];
                cpu.eax = 1;
            }
        }
        NETPOINT_OF_TEAM => cpu.eax = [0xffff, 0, 3][(choice % 3) as usize],
        MULTIPLAYER_WEAPON => {
            cpu.eax = [0, WEAPON, WEAPON + 0x40][(choice % 3) as usize];
        }
        TEAM_COLOR => cpu.eax = COLOR,
        GAME_RUNNING => cpu.eax = choice & 3,
        CARRIED_WEAPON => cpu.eax = [u32::MAX, player_id(index)][(choice & 1) as usize],
        _ => {}
    }
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    writes
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        BUILDS => 0xc,
        QUEUE_ENTITY | REGISTER_WEAPON | APPLIES | ALLIES => 8,
        FIND_NETPOINT | NETPOINT_OF_TEAM | DELETE_OBJECT | CREATE_FLAG | PLAYER_STATISTIC
        | DIRTY_STATE | FLAG_RESET | TEAM_COLOR | HILL_NAV_POINTS | PLAYER_NAV_POINT
        | ADD_NAV_POINT | CARRIED_WEAPON | BALL_NAV_POINT | SWITCH_SIDES => 4,
        _ => 0,
    }
}

fn pick<const N: usize>(rng: &mut Rng, from: [u32; N]) -> u32 {
    from[rng.below(N as u32) as usize]
}

/// A player's id, or none.
fn some_player(rng: &mut Rng) -> u32 {
    match rng.below(4) {
        0 => u32::MAX,
        _ => player_id(rng.below(4)),
    }
}

#[derive(Default)]
struct Writes(Vec<(u32, Vec<u8>)>);

impl Writes {
    fn d(&mut self, at: u32, value: u32) {
        self.0.push((at, value.to_le_bytes().into()));
    }
    fn h(&mut self, at: u32, value: u32) {
        self.0.push((at, (value as u16).to_le_bytes().into()));
    }
    fn b(&mut self, at: u32, value: u32) {
        self.0.push((at, vec![value as u8]));
    }
}

/// What every body's globals need to be followable.
fn world(rng: &mut Rng) -> Writes {
    let mut w = Writes::default();
    for (global, value) in [
        (PLAYERS, POOL),
        (USERS, USERS_AT),
        (OBJECTS, OBJECT_POOL),
        (SCENARIO, SCENARIO_AT),
        (TAGS, TAGS_AT),
        (OPTIONS, OPTIONS_AT),
        (ENGINE, ENGINE_AT),
        (CLOCK, CLOCK_AT),
        (JUGGERNAUTS, JUGGERNAUT_AT),
        (KING, KING_AT),
        (CTF, CTF_AT),
        (0x46_8714, COLOR),
    ] {
        w.d(global, value);
    }
    w.d(RENDERING_USER, pick(rng, [u32::MAX, 0, 1]));
    w.d(POOL + 0x24, PLAYER_SIZE);
    w.d(POOL + 0x38, pick(rng, [0, 2, 16]));
    w.d(POOL + 0x44, DATA);
    w.d(OBJECT_POOL + 0x44, ENTRIES);
    w.d(SCENARIO_AT + 0x11c, NETPOINTS);
    w.b(OPTIONS_AT + 0xc, pick(rng, [0, 2, 4]));
    w.d(OPTIONS_AT + 0x180, pick(rng, [0, 9]));
    w.b(OPTIONS_AT + 0x184, rng.below(2));
    w.b(OPTIONS_AT + 0x22c, pick(rng, [0, 4, 0x20, 0x24]));
    w.h(OPTIONS_AT + 0x230, pick(rng, [0, 1, 3, 0xffff]));
    w.h(OPTIONS_AT + 0x236, rng.below(3));
    w.d(OPTIONS_AT + 0x240, rng.below(3));
    w.b(OPTIONS_AT + 0x1128, rng.below(2));
    w.d(ENGINE_AT + 0x24, pick(rng, [u32::MAX, 3]));
    w.h(ENGINE_AT + 0x6c, rng.below(3));
    w.d(ENGINE_AT + 0xc04, rng.below(3));
    w.d(ENGINE_AT + 0xc14, rng.below(4));
    w.d(ENGINE_AT + 0xc18, rng.below(5));
    for weapon in 0..4 {
        w.d(ENGINE_AT + 0xc1c + weapon * 16, player_id(rng.below(4)));
    }
    for team in 0..20 {
        w.h(ENGINE_AT + 0x10 + team * 2, pick(rng, [0xffff, 0, 1, 2]));
        w.h(CTF_AT + 2 + team * 2, pick(rng, [0xffff, 0, 3]));
        w.h(CTF_AT + 0x14 + team * 2, pick(rng, [0xffff, 1, 5]));
    }
    w.d(CTF_AT + 0x38, pick(rng, [u32::MAX, 2]));
    // The defending team, which indexes the flag states.
    w.d(CTF_AT + 0x1f4, pick(rng, [u32::MAX, 0, 1, 7]));
    for slot in 0..4 {
        w.d(ENGINES + slot * 4, pick(rng, [0, ENGINE_OBJECT]));
    }
    w.d(ENGINE_OBJECT, VTABLE);
    for (offset, target) in [(0xa8, BUILDS), (0xac, APPLIES), (0x6c, ALLIES)] {
        w.d(VTABLE + offset, target);
    }
    w.h(CLOCK_AT + 2, rng.below(0x100));
    for user in 0..4 {
        w.d(USERS_AT + 0xc + user * 4, some_player(rng));
    }
    for player in 0..16 {
        let at = DATA + player * PLAYER_SIZE;
        w.h(at, pick(rng, [0, player + 1]));
        w.d(at + 0x2c, pick(rng, [u32::MAX, 0, 1]));
        w.b(at + 0x88, rng.below(4));
        w.b(at + 0xc0, pick(rng, [0, 1, 8, 0xff]));
    }
    for unit in 0..4 {
        let at = UNITS + unit * 0x400;
        w.d(ENTRIES + unit * 12 + 8, at);
        w.d(at, rng.below(4));
        w.d(at + 0x13c, some_player(rng));
        w.h(at + 0x17e, pick(rng, [0xffff, 0, 1, 7, 8, 9]));
        let def = DEFS + unit * 0x400;
        w.d(TAGS_AT + unit * 16 + 8, def);
        w.h(def + 0x290, rng.below(3));
    }
    for weapon in [WEAPON, WEAPON + 0x40] {
        w.d(weapon, pick(rng, [u32::MAX, 5]));
        w.d(weapon + 0xc, pick(rng, [u32::MAX, player_id(1)]));
    }
    w.h(JUGGERNAUT_AT, rng.below(0x1_0000));
    w
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_body_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(OBJECT..STACK + STACK_LEN);
    let mut rng = Rng(0x192780);
    // A quarter of the noise is zero, so unset words occur.
    for (start, len) in [
        (NOISE, GLOBALS_END - NOISE),
        (OBJECT, OBJECT_LEN),
        (STACK, STACK_LEN),
    ] {
        for at in start as usize..(start + len) as usize {
            let n = rng.next_u64();
            ram.bytes[at] = if n & 3 == 0 { 0 } else { (n >> 8) as u8 };
        }
    }
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);

    for body in BODIES {
        let entry = body.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0x04_0000, 0x2f_0000, Permissions::RX)
            .unwrap();
        mem.map_zeroed(STUB_PAGE, 0x1000, Permissions::RX).unwrap();
        for (start, len) in REGIONS {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        // Only this body, so its calls into the group reach the test.
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for target in targets()
            .chain([CREATE_FLAG, BALL_COLOR])
            .chain(VIRTUAL)
            .filter(|&target| target != entry)
        {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut at_entry = *cpu;
                at_entry.eip = target;
                let call = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(at_entry);
                    calls.len()
                };
                let mut memory = ctx.memory();
                for (at, value) in callee(target, cpu, seed.load(Ordering::Relaxed), call) {
                    memory.set_u32(at, value)?;
                }
                memory.ret(cpu, pop_bytes(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);

        for round in 0..256 {
            ram.bytes.copy_from_slice(&pristine);
            calls.lock().unwrap().clear();
            seed.store(round, Ordering::Relaxed);
            let small = |rng: &mut Rng| pick(rng, [u32::MAX, 0, 1, 2, 3, 7, 8, 9]);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: small(&mut rng),
                ecx: small(&mut rng),
                edx: small(&mut rng),
                ebx: small(&mut rng),
                esi: small(&mut rng),
                edi: small(&mut rng),
                ebp: 0x6666,
                eflags: if entry == 0x240160 && round & 1 != 0 {
                    0x6d7
                } else {
                    0x2d7
                },
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut args = [0; 3];
            for arg in &mut args {
                *arg = small(&mut rng);
            }
            let mut words = world(&mut rng);
            match entry {
                0x192780 | 0x2bd820 => args[0] = pick(&mut rng, [u32::MAX, 0, 1, 2]),
                0x2bc6e0 => {
                    let user = pick(&mut rng, [u32::MAX, 0, 1, 2]);
                    args[0] = user;
                    // A carried ball can require the viewer's team at
                    // 0x2bc78f. Without a viewer, use loose balls.
                    if user == u32::MAX {
                        for weapon in [WEAPON, WEAPON + 0x40] {
                            words.d(weapon + 0xc, u32::MAX);
                        }
                    } else {
                        words.d(USERS_AT + 0xc + 4 * user, player_id(user));
                    }
                }
                0x240ff0 | 0x2411b0 => {
                    args[0] = player_id(rng.below(4));
                    args[1] = player_id(rng.below(4));
                }
                0x2413f0 => {
                    args[0] = player_id(rng.below(16));
                    args[1] = ARG;
                    words.d(ARG + 0xc, rng.below(16));
                }
                0x241520 | 0x241620 => {
                    args[0] = pick(&mut rng, [u32::MAX, player_id(0), player_id(1)]);
                    args[1] = pick(&mut rng, [u32::MAX, player_id(0), player_id(3)]);
                    if entry == 0x241620 {
                        args[0] = player_id(rng.below(4));
                        args[1] = player_id(rng.below(4));
                    }
                }
                0x2417a0 => args[0] = player_id(rng.below(16)),
                0x2422d0 => args[0] = small(&mut rng),
                0x243400 => {
                    cpu.ecx = ENGINE_OBJECT;
                    args[0] = MASK;
                    args[2] = UPDATE;
                    words.d(
                        MASK,
                        rng.next_u64() as u32 & pick(&mut rng, [0x7e0, 0x7ff, !0]),
                    );
                    for slot in 0..9 {
                        words.d(CTF_AT + 0x17c + slot * 4, some_player(&mut rng));
                    }
                }
                0x2437a0 => {
                    cpu.ecx = ENGINE_OBJECT;
                    args[0] = rng.next_u64() as u32 & pick(&mut rng, [0x7e0, 0x7ff, !0]);
                    args[2] = UPDATE;
                    for slot in 0..10 {
                        let index = pick(&mut rng, [u32::MAX, 0, 1, 3, 20]);
                        words.d(UPDATE + 0x5c + slot * 4, index);
                    }
                }
                0x243ed0 => (cpu.ecx, cpu.edx) = (BUFFER, ARG),
                0x2bc5c0 => cpu.esi = BUFFER,
                _ => {}
            }
            words.d(SP, HARNESS_EXIT);
            for (slot, arg) in args.into_iter().enumerate() {
                words.d(SP + 4 + slot as u32 * 4, arg);
            }
            for (at, bytes) in words.0 {
                assert!(ram.load(at, &bytes));
            }
            for (start, len) in REGIONS {
                rt.memory()
                    .write_bytes(start, &ram.bytes[start as usize..(start + len) as usize], 1)
                    .unwrap();
            }

            let mut state = cpu;
            let mut expected = vec![];
            loop {
                assert!(expected.len() < 1024, "{entry:#x} round {round}: no return");
                let mut oracle = lifted::cpu::to_interp(&state);
                let transfer =
                    lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000).unwrap();
                state = lifted::cpu::from_interp(&oracle);
                let target = transfer.target_pc;
                if transfer == TransferAbi::ret(target) {
                    state.eip = target;
                    assert_eq!(target, HARNESS_EXIT, "{entry:#x} round {round}");
                    break;
                }
                let resume = ram.read_u32(state.esp).unwrap();
                assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                state.eip = target;
                expected.push(state);
                for (at, value) in callee(target, &mut state, round, expected.len()) {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                state.esp += 4 + pop_bytes(target);
                state.eip = resume;
            }

            let result = Runner {
                max_transfers: 1024,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{entry:#x} round {round}: {result:?}"
            );
            assert_eq!(*calls.lock().unwrap(), expected, "{entry:#x} round {round}");
            assert_eq!(cpu, state, "{entry:#x} round {round}");
            for (start, len) in REGIONS {
                let want = &ram.bytes[start as usize..(start + len) as usize];
                let label = format!("{entry:#x} round {round}");
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &label);
            }
        }
    }
}
