use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const GLOBALS: u32 = 0x45_0000;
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
const ENTRIES_AT: u32 = OBJECT + 0x3500;
const UNITS: u32 = OBJECT + 0x4000;
const TAGS_AT: u32 = OBJECT + 0x6000;
const DEFS: u32 = OBJECT + 0x7000;
const SEATS: u32 = OBJECT + 0x8000;
const SCENARIO_AT: u32 = OBJECT + 0x9000;
const FLAGS: u32 = OBJECT + 0x9400;
const OPTIONS_AT: u32 = OBJECT + 0x9800;
const ENGINE_AT: u32 = OBJECT + 0xa000;
const ENGINE_OBJECT: u32 = OBJECT + 0xb000;
const VTABLE: u32 = OBJECT + 0xb100;
const CLOCK_AT: u32 = OBJECT + 0xb200;
const GLOBALS_AT: u32 = OBJECT + 0xb300;
const TRAINING_TEXTS: u32 = OBJECT + 0xc000;
const TRAINING_AT: u32 = OBJECT + 0xd000;
const TERRITORIES_AT: u32 = OBJECT + 0xe000;
const COLOR: u32 = OBJECT + 0xe800;
/// Scratch for arguments.
const ARG: u32 = OBJECT + 0x1_0000;
const ACTIONS: u32 = ARG + 0x3300;
const DEFINITION: u32 = ARG + 0x3400;
const MESSAGE: u32 = ARG + 0x3500;
const MASK: u32 = ARG + 0x3700;
const UPDATE: u32 = ARG + 0x3800;
const BASELINE: u32 = ARG + 0x4000;
const NO_WEAPON: u32 = ARG + 0x6000;

// The virtual callees.
const PROJECTS: u32 = 0x7_0001;
const BASELINES: u32 = 0x7_0003;
const UPDATES: u32 = 0x7_0005;
const APPLIES: u32 = 0x7_0007;
const VIRTUAL: [u32; 4] = [PROJECTS, BASELINES, UPDATES, APPLIES];
/// The group's own bodies that others in it call.
const INNER: [u32; 4] = [
    SET_COMPLETION,
    INCREMENT_COMPLETION,
    TERRITORY_COLOR,
    FLAG_COLOR,
];

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 29);
    assert!(
        BODIES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(BODIES.iter().map(|b| b.len).sum::<u32>(), 5384);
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
    let index = (choice >> 8) & 15;
    let mut writes = vec![];
    cpu.eax = choice;
    match target {
        PLAYER_DATUM => {
            cpu.eax = if choice % 4 == 0 {
                0
            } else {
                DATA + index * UNIT_SIZE
            };
        }
        MULTIPLAYER_WEAPON => {
            cpu.eax = [0, NO_WEAPON, NO_WEAPON + 4][(choice % 3) as usize];
        }
        NEUTRAL_COLOR => cpu.eax = COLOR,
        TEAM_COLOR => {
            writes = vec![(cpu.esi, choice), (cpu.esi + 4, 2), (cpu.esi + 8, 3)];
        }
        TERRITORY_COLOR => {
            writes = vec![(cpu.ebx, choice), (cpu.ebx + 4, 5), (cpu.ebx + 8, 6)];
        }
        NEXT_PLAYER => {
            if choice % 3 == 0 || call > 24 {
                cpu.eax = 0;
            } else {
                writes = vec![
                    (cpu.esi, DATA + index * UNIT_SIZE),
                    (cpu.esi + 8, player_id(index)),
                ];
                cpu.eax = 1;
            }
        }
        COMPARE_TOKEN => cpu.eax = choice & 1,
        _ => {}
    }
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    writes
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        READ_STREAM | DELETE_OBJECT | ADD_NAV_POINT | PROJECT_PLAYER | TAG_STRING | BASELINES => 4,
        RECORD_ACTION | QUEUE_ENTITY | APPLIES | PROJECTS => 8,
        SET_OBJECT_COLOR | SAVE_PROFILE | FLUSH_PROFILE | UPDATES => 0xc,
        INCREMENT_COMPLETION => 0x10,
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
        (USERS, USERS_AT),
        (PLAYERS, POOL),
        (OBJECTS, OBJECT_POOL),
        (SCENARIO, SCENARIO_AT),
        (TAGS, TAGS_AT),
        (OPTIONS, OPTIONS_AT),
        (ENGINE, ENGINE_AT),
        (CLOCK, CLOCK_AT),
        (TRAINING, TRAINING_AT),
        (TERRITORIES, TERRITORIES_AT),
        (0x46_8714, COLOR),
        (0x4e_6080, ARG + 0x5000),
        (0x4e_6084, 0x40),
    ] {
        w.d(global, value);
    }
    w.d(
        GLOBALS_TAG,
        pick(rng, [0, GLOBALS_AT, GLOBALS_AT, GLOBALS_AT]),
    );
    w.d(GLOBALS_AT + 0x420, pick(rng, [0, 5, 0x16, 0x17, 30]));
    w.d(GLOBALS_AT + 0x424, TRAINING_TEXTS);
    w.d(POOL + 0x24, UNIT_SIZE);
    w.d(POOL + 0x38, pick(rng, [2, 16]));
    w.d(POOL + 0x44, DATA);
    w.d(OBJECT_POOL + 0x44, ENTRIES_AT);
    w.d(SCENARIO_AT + 0x11c, FLAGS);
    w.d(SCENARIO_AT + 0x3a4, pick(rng, [u32::MAX, 5]));
    w.b(OPTIONS_AT + 0xc, pick(rng, [0, 2, 4]));
    for offset in [0x22c, 0x22e, 0x230] {
        w.h(OPTIONS_AT + offset, pick(rng, [0, 1, 3, 8, 0xffff, 0x7000]));
    }
    w.d(ENGINE_AT + 0x24, pick(rng, [u32::MAX, 3]));
    w.d(ENGINE_AT + 0xc14, rng.below(4));
    for slot in 0..4 {
        w.d(ENGINES + slot * 4, pick(rng, [0, ENGINE_OBJECT]));
    }
    w.d(ENGINE_OBJECT, VTABLE);
    for (offset, target) in [
        (0x6c, PROJECTS),
        (0xa4, BASELINES),
        (0xa8, UPDATES),
        (0xac, APPLIES),
    ] {
        w.d(VTABLE + offset, target);
    }
    w.h(CLOCK_AT + 2, pick(rng, [30, 60, 0x7fff]));
    w.d(CLOCK_AT + 8, 1000);
    for user in 0..4 {
        w.d(USERS_AT + 0xc + user * 4, some_player(rng));
    }
    for player in 0..16 {
        let at = DATA + player * UNIT_SIZE;
        w.h(at, pick(rng, [0, player + 1, player + 1, player + 1]));
        w.d(at + 0x24, pick(rng, [u32::MAX, 0, 1, 2, 3]));
        w.h(at + 0x28, pick(rng, [0xffff, 0, 1, 2, 3]));
        w.d(at + 0x2c, pick(rng, [u32::MAX, 5, 5]));
        w.b(at + 0xc0, rng.below(2));
    }
    for profile in 0..4 {
        w.d(
            PROFILES + profile * PROFILE_SIZE + 0x1f8,
            pick(rng, [u32::MAX, 7, 8]),
        );
    }
    for record in 0..4 {
        w.d(
            TRAINING_AT + record * RECORD_SIZE + 0x190,
            pick(rng, [7, 8]),
        );
    }
    for unit in 0..4 {
        let entry = ENTRIES_AT + unit * 12;
        let at = UNITS + unit * 0x400;
        w.b(entry + 3, pick(rng, [0, 1, 1, 2]));
        w.d(entry + 8, at);
        w.d(at, rng.below(4));
        w.d(at + 0x14, pick(rng, [u32::MAX, 0, 1, 2]));
        w.h(at + 0x17e, pick(rng, [0xffff, 0, 1, 3, 9]));
        w.h(at + 0x1fc, pick(rng, [0xffff, 0, 1, 2]));
        let def = DEFS + unit * 0x400;
        w.d(TAGS_AT + unit * 16 + 8, def);
        w.d(def + 0x1cc, SEATS);
        w.h(def + 0x21a, rng.below(3));
        w.h(def + 0x290, rng.below(2));
    }
    w.h(TERRITORIES_AT + 0x114, rng.below(9));
    for slot in 0..8 {
        w.h(
            TERRITORIES_AT + 0x60 + slot * 2,
            pick(rng, [0xffff, 0, 1, 2, 7]),
        );
        w.d(TERRITORIES_AT + 0x70 + slot * 4, some_player(rng));
    }
    for owner in 0..8 {
        w.d(
            UPDATE + 0x24 + owner * 4,
            pick(rng, [u32::MAX, 0, 1, 3, 100, 0x8000_0000]),
        );
    }
    w.d(NO_WEAPON, u32::MAX);
    w.d(NO_WEAPON + 4, 7);
    w
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_body_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    assert_eq!(ram.base, 0);
    ram.bytes.resize((STACK + STACK_LEN) as usize, 0);
    let mut rng = Rng(0x1e69d0);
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
        mem.map_zeroed(0x07_0000, 0x2c_0000, Permissions::RX)
            .unwrap();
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
            .chain(VIRTUAL)
            .chain(INNER)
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
            let small = |rng: &mut Rng| pick(rng, [u32::MAX, 0, 1, 2, 3, 7, 8, 0x15]);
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
                eflags: 0xad7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut args = [0; 5];
            for arg in &mut args {
                *arg = small(&mut rng);
            }
            let mut words = world(&mut rng);
            match entry {
                0x1e69d0 => {
                    cpu.edx = ACTIONS;
                    cpu.ebx = rng.below(4);
                    cpu.edi = pick(&mut rng, [0, 10, 0x7fff_ffff]);
                    for slot in 0..4 {
                        let age = pick(&mut rng, [0, 5, 100, u32::MAX]);
                        words.d(ACTIONS + slot * 8, 1000u32.wrapping_sub(age));
                        words.h(ACTIONS + slot * 8 + 4, rng.below(4));
                    }
                }
                0x1e6a00 => cpu.edx = ARG,
                0x1e75d0 => {
                    args[0] = rng.below(2);
                    // Half the rounds, the records hold what the profiles do.
                    if rng.below(2) == 0 {
                        for slot in 0..4 {
                            let record = TRAINING_AT + slot * RECORD_SIZE + 0x170;
                            let profile = PROFILES + slot * PROFILE_SIZE + 0x140;
                            words.0.push((record, vec![0; 32]));
                            words.0.push((profile, vec![0; 32]));
                        }
                    }
                }
                0x1e77c0 | 0x1e8f60 => cpu.eax = rng.below(16),
                0x1e7a10 | 0x1e7a60 => cpu.ecx = pick(&mut rng, [u32::MAX, 0, 1, 3]),
                0x1e8cb0 | 0x1e8d50 => {
                    cpu.ecx = pick(&mut rng, [u32::MAX, 0, 1, 4, 5, 0x15, 0x16, 29, 30]);
                }
                0x1e8d80 => {
                    args[0] = pick(&mut rng, [0, 5, 0x15, 0x15, 0x16]);
                    args[1] = TRAINING_AT + rng.below(4) * RECORD_SIZE;
                    args[2] = pick(&mut rng, [0, DEFINITION, DEFINITION]);
                    args[3] = MESSAGE;
                    words.h(DEFINITION + 6, pick(&mut rng, [0, 1, 2, 3, 4]));
                }
                0x1e8eb0 => {
                    cpu.eax = rng.below(4);
                    args[0] = pick(&mut rng, [0, 1, 2, u32::MAX]);
                }
                0x1e90b0 => {
                    (cpu.edx, cpu.ecx) = (ARG, ARG + 0x100);
                    cpu.eax = pick(&mut rng, [u32::MAX, 0, 1, 2, 3, 5, 0xffff_fffa]);
                }
                0x2bf4e0 => args[0] = some_player(&mut rng),
                0x2bf740 => {
                    args[0] = some_player(&mut rng);
                    args[1] = ARG;
                    words.d(ARG, pick(&mut rng, [0, 3, 0x7f, 0x80]));
                    // With no player, retail compares the team of player `0xffff`,
                    // far past the array, with any live owner's: callers always
                    // pass a player, so only nobody and stale ids own territory.
                    if args[0] == u32::MAX {
                        for slot in 0..8 {
                            let stale = 0x7fff_0000 | rng.below(4);
                            let owner = pick(&mut rng, [u32::MAX, stale]);
                            words.d(TERRITORIES_AT + 0x70 + slot * 4, owner);
                        }
                    }
                }
                0x2bf8d0 => {
                    cpu.eax = some_player(&mut rng);
                    cpu.ecx = rng.below(8);
                    cpu.ebx = ARG;
                }
                0x2bf960 => args[0] = pick(&mut rng, [u32::MAX, 0, 1, 3]),
                0x2bfbe0 => args[1] = rng.below(4),
                0x2c02f0 => {
                    args[2] = pick(&mut rng, [0, DEFINITION, DEFINITION, DEFINITION]);
                    args[4] = ARG + 0x3600;
                    words.h(DEFINITION + 0x20, pick(&mut rng, [0xffff, 0, 7, 8, 0x8000]));
                }
                0x2c0400 => args[0] = rng.below(4),
                0x2c0410 => {
                    cpu.ecx = ENGINE_OBJECT;
                    args[1] = BASELINE;
                }
                0x2c0450 => {
                    cpu.ecx = ENGINE_OBJECT;
                    args = [MASK, 0, UPDATE, 0, 0];
                    words.d(
                        MASK,
                        rng.next_u64() as u32 & pick(&mut rng, [0x20, 0x3f, !0]),
                    );
                }
                0x2c05f0 => {
                    cpu.ecx = ENGINE_OBJECT;
                    args = [rng.next_u64() as u32, 0, UPDATE, 0, 0];
                }
                0x2c0b70 => cpu.edi = rng.below(4),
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
                let mut oracle = lifted::cpu::to_interp(&state);
                // The one tail jump: it leaves without a call or a return.
                if entry == 0x1e77c0 {
                    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 1_000, |c| {
                        c.eip == RECORD_ACTION || c.eip == HARNESS_EXIT
                    })
                    .unwrap();
                    state = lifted::cpu::from_interp(&oracle);
                    if state.eip == RECORD_ACTION {
                        expected.push(state);
                        callee(RECORD_ACTION, &mut state, round, expected.len());
                        state.esp += 4 + pop_bytes(RECORD_ACTION);
                        state.eip = HARNESS_EXIT;
                    }
                    break;
                }
                let transfer =
                    lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000).unwrap();
                state = lifted::cpu::from_interp(&oracle);
                let target = transfer.target_pc;
                if transfer == TransferAbi::ret(target) {
                    state.eip = target;
                    if target == HARNESS_EXIT {
                        break;
                    }
                    // The return of the body's call to itself.
                    continue;
                }
                let resume = ram.read_u32(state.esp).unwrap();
                assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                state.eip = target;
                if target == entry {
                    continue;
                }
                expected.push(state);
                for (at, value) in callee(target, &mut state, round, expected.len()) {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                state.esp += 4 + pop_bytes(target);
                state.eip = resume;
            }

            let result = Runner { max_transfers: 128 }.run(&mut cpu, &mut ctx, entry);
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
