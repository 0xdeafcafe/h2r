use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

/// From below the float at `0x44ae88`, which the flag nav point loads.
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
const USED: u32 = OBJECT + 0x200;
const DATA: u32 = OBJECT + 0x1000;
const OBJECT_POOL: u32 = OBJECT + 0x3400;
const ENTRIES: u32 = OBJECT + 0x3500;
const UNITS: u32 = OBJECT + 0x4000;
const TAGS_AT: u32 = OBJECT + 0x6000;
const DEFS: u32 = OBJECT + 0x7000;
const BLOCK: u32 = OBJECT + 0x8000;
const SUB: u32 = OBJECT + 0x8800;
const SCENARIO_AT: u32 = OBJECT + 0x9000;
const NETPOINTS: u32 = OBJECT + 0x9400;
const OPTIONS_AT: u32 = OBJECT + 0x9800;
const ENGINE_AT: u32 = OBJECT + 0xa000;
const ENGINE_OBJECT: u32 = OBJECT + 0xb000;
const VTABLE: u32 = OBJECT + 0xb100;
const CLOCK_AT: u32 = OBJECT + 0xb200;
const GLOBALS_AT: u32 = OBJECT + 0xb300;
const GAME_GLOBALS_AT: u32 = OBJECT + 0xb800;
const CORNER: u32 = OBJECT + 0xb900;
const JUGGERNAUT_AT: u32 = OBJECT + 0xba00;
const KING_AT: u32 = OBJECT + 0xbc00;
const ODDBALL_AT: u32 = OBJECT + 0xbf00;
const CTF_AT: u32 = OBJECT + 0xc000;
/// Scratch for arguments.
const ARG: u32 = OBJECT + 0x1_0000;
const BUFFER: u32 = ARG + 0x1000;
const BASELINE: u32 = ARG + 0x2000;
const MASK: u32 = ARG + 0x2200;
const UPDATE: u32 = ARG + 0x2400;
const NO_WEAPON: u32 = ARG + 0x2600;

#[test]
fn a_null_output_skips_only_the_first_hill_position() {
    let mut mem = Guest::new();
    mem.map_zeroed(SCENARIO & !0xfff, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(OBJECT, OBJECT_LEN, Permissions::RW).unwrap();
    mem.map_zeroed(STACK, STACK_LEN, Permissions::RW).unwrap();
    mem.set_u32(SCENARIO, SCENARIO_AT).unwrap();
    mem.set_u32(SCENARIO_AT + 0x11c, NETPOINTS).unwrap();
    mem.set_u32(KING_AT + 0x60, 2).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        esi: KING_AT,
        edx: 0,
        ..CpuAbi::default()
    };
    let fault = netpoint_positions(&mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, cpu.ecx, cpu.edx), (12, 1, 12));
}

#[test]
fn ball_point_fault_preserves_the_last_load_and_partial_vector() {
    let mut mem = Guest::new();
    mem.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(STACK, STACK_LEN, Permissions::RW).unwrap();
    for (offset, value) in [(0, 7), (4, 8), (8, 9)] {
        mem.set_u32(OBJECT + offset, value).unwrap();
    }
    let end = OBJECT + 0x1000;
    let mut cpu = CpuAbi {
        esp: SP,
        eax: end - 0x54,
        ecx: OBJECT,
        ..CpuAbi::default()
    };
    let fault = add_ball_point(&mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, end);
    assert_eq!((cpu.edx, cpu.edi, cpu.esi), (end - 8, 8, 9));
    assert_eq!(cpu.esp, SP - 8);
    assert_eq!(mem.u32(end - 8).unwrap(), 7);
    assert_eq!(mem.u32(end - 4).unwrap(), 8);
}

// The virtual callees.
const BASELINES: u32 = 0x7_0001;
const UPDATES: u32 = 0x7_0003;
const APPLIES: u32 = 0x7_0005;
const VIRTUAL: [u32; 3] = [BASELINES, UPDATES, APPLIES];
/// The group's own bodies that others in it call.
const INNER: [u32; 10] = [
    CARRIED_WEAPON,
    TEAM_PLAYERS,
    SWITCH_SIDES_EVENT,
    COLOR_FLAG,
    FLAG_EXISTS,
    NEW_TELEPORTER,
    RENDER_HILL,
    PLACE_HILL,
    QUAD_INITIALIZE,
    ADD_BALL_POINT,
];

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 61);
    assert!(
        BODIES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(BODIES.iter().map(|b| b.len).sum::<u32>(), 5845);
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
fn callee(
    target: u32,
    cpu: &mut CpuAbi,
    round: u32,
    call: usize,
    load: impl Fn(u32) -> u32,
) -> Vec<(u32, u32)> {
    let choice = mix(round, call);
    let index = (choice >> 8) & 3;
    let either = [u32::MAX, player_id(index), player_id(1)][(choice % 3) as usize];
    let mut writes = vec![];
    cpu.eax = choice;
    match target {
        CARRIED_WEAPON | UNIT_OF | NEW_OBJECT => cpu.eax = either,
        NEXT_DATUM => cpu.eax = if choice % 4 == 0 { u32::MAX } else { index },
        TEAM_PLAYERS => {
            // Ends, at the latest, after a few players.
            if choice % 3 == 0 || call > 16 {
                cpu.eax = 0;
            } else {
                writes = vec![
                    (cpu.esi, DATA + index * UNIT_SIZE),
                    (cpu.esi + 8, player_id(index)),
                ];
                cpu.eax = 1;
            }
        }
        NETPOINT_OF_TEAM => cpu.eax = [0xffff, 0, 3][(choice % 3) as usize],
        COLOR_OF_TEAM => cpu.eax = CORNER,
        WINNING_TEAM => cpu.eax = choice % 8,
        MULTIPLAYER_WEAPON => {
            cpu.eax = [0, NO_WEAPON, NO_WEAPON + 4][(choice % 3) as usize];
        }
        FIND_NETPOINTS => {
            let max = load(cpu.esp + 0x18);
            let out = load(cpu.esp + 0x1c);
            let count = choice % (max.min(6) + 1);
            writes = (0..count)
                .map(|n| (out + n * 4, (choice >> (8 + n)) & 7))
                .collect();
            cpu.eax = count;
        }
        _ => {}
    }
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    writes
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        CARRIED_WEAPON | CREATE_FLAG | SWITCH_SIDES_EVENT | NEW_OBJECT | REPLICATE_OBJECT
        | COLOR_OF_TEAM | SET_OBJECT_COLOR | SHOW_MESSAGE | TAG_STRING | NETPOINT_OF_TEAM
        | HILL_SHELL | HILL_COLOR | BASELINES => 4,
        QUEUE_ENTITY | QUEUE_CALLBACK | FILTER_TEXT | PLACE_HILL | APPLIES => 8,
        PLACE_OBJECT | UPDATES => 0xc,
        FIND_NETPOINTS => 0x1c,
        DRAW_GEOMETRY => 0x20,
        DRAW_RING => 0x24,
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
        (GAME_GLOBALS, GAME_GLOBALS_AT),
        (SCENARIO, SCENARIO_AT),
        (TAGS, TAGS_AT),
        (OPTIONS, OPTIONS_AT),
        (ENGINE, ENGINE_AT),
        (CLOCK, CLOCK_AT),
        (JUGGERNAUTS, JUGGERNAUT_AT),
        (KING, KING_AT),
        (ODDBALL, ODDBALL_AT),
        (CTF, CTF_AT),
        (0x46_8710, CORNER),
    ] {
        w.d(global, value);
    }
    w.d(GLOBALS_TAG, pick(rng, [0, GLOBALS_AT, GLOBALS_AT]));
    w.d(GLOBALS_AT + 0x3fc, pick(rng, [u32::MAX, 5]));
    w.d(0x4b_9ed8, pick(rng, [u32::MAX, 0, 3]));
    w.d(GAME_GLOBALS_AT + 0x16c, rng.below(4));
    w.d(POOL + 0x20, 16);
    w.d(POOL + 0x24, UNIT_SIZE);
    w.d(POOL + 0x38, pick(rng, [0, 2, 16]));
    w.d(POOL + 0x44, DATA);
    w.d(POOL + 0x48, USED);
    w.d(OBJECT_POOL + 0x44, ENTRIES);
    w.d(SCENARIO_AT + 0x118, pick(rng, [0, 3, 12]));
    w.d(SCENARIO_AT + 0x11c, NETPOINTS);
    w.b(SCENARIO_AT + 0x12, pick(rng, [0, 8]));
    for point in 0..16 {
        w.h(
            NETPOINTS + point * 32 + 0x10,
            pick(rng, [0, 0xb, 0xc, 0x12, 0x13]),
        );
    }
    w.b(OPTIONS_AT + 0xc, pick(rng, [0, 2, 4]));
    w.d(OPTIONS_AT + 0x180, pick(rng, [0, 9]));
    w.h(OPTIONS_AT + 0x230, pick(rng, [0, 1, 3, 0xffff]));
    w.h(OPTIONS_AT + 0x234, rng.below(3));
    w.d(OPTIONS_AT + 0x240, rng.below(3));
    w.d(ENGINE_AT + 0x24, pick(rng, [u32::MAX, 3]));
    w.d(ENGINE_AT + 0xc14, rng.below(4));
    for slot in 0..4 {
        w.d(ENGINES + slot * 4, pick(rng, [0, ENGINE_OBJECT]));
    }
    w.d(ENGINE_OBJECT, VTABLE);
    for (offset, target) in [(0xa4, BASELINES), (0xa8, UPDATES), (0xac, APPLIES)] {
        w.d(VTABLE + offset, target);
    }
    w.h(CLOCK_AT + 2, pick(rng, [30, 60, 0x7fff]));
    for user in 0..4 {
        w.d(USERS_AT + 0xc + user * 4, some_player(rng));
    }
    for player in 0..16 {
        let at = DATA + player * UNIT_SIZE;
        w.h(at, player + 1);
        w.h(at + 0x28, pick(rng, [0xffff, 0, 1]));
        w.d(at + 0x2c, pick(rng, [u32::MAX, 0, 1, 2, 3]));
        w.b(at + 0xc0, pick(rng, [0, 1, 0xff]));
    }
    for unit in 0..4 {
        let at = UNITS + unit * 0x400;
        w.d(ENTRIES + unit * 12 + 8, at);
        w.d(at, rng.below(4));
        w.b(at + 0xaa, rng.below(4));
        w.d(at + 0x13c, some_player(rng));
        w.h(at + 0x17e, pick(rng, [0xffff, 0, 1, 2, 3, 9]));
        for weapon in 0..4 {
            w.d(at + 0x218 + weapon * 4, pick(rng, [u32::MAX, 0, 1, 2, 3]));
        }
        let def = DEFS + unit * 0x400;
        w.d(TAGS_AT + unit * 16 + 8, def);
        w.d(def + 4, BLOCK);
        w.d(def + 8, pick(rng, [0, 1]));
        w.d(def + 0xc, BLOCK);
        w.h(def + 0x290, rng.below(3));
    }
    w.d(BLOCK + 0xc, pick(rng, [u32::MAX, 7]));
    w.d(BLOCK + 0x534, SUB);
    w.h(JUGGERNAUT_AT, rng.below(0x1_0000));
    for team in 0..16 {
        w.h(CTF_AT + 2 + team * 2, pick(rng, [0xffff, 3]));
    }
    w.d(NO_WEAPON, u32::MAX);
    w.d(NO_WEAPON + 4, player_id(1));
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
    let mut rng = Rng(0x1921d0);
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
                let writes = callee(target, cpu, seed.load(Ordering::Relaxed), call, |at| {
                    memory.u32(at).unwrap()
                });
                for (at, value) in writes {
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
                eflags: 0xad7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut args = [0; 7];
            for arg in &mut args {
                *arg = small(&mut rng);
            }
            let mut words = world(&mut rng);
            match entry {
                0x192240 | 0x240300 | 0x241900 | 0x2bc370 | 0x2bd260 => {
                    args[0] = player_id(rng.below(4));
                }
                0x192750 => args[1] = BUFFER,
                0x192870 | 0x243390 | 0x2bdb40 => {
                    cpu.ecx = ENGINE_OBJECT;
                    args[1] = BASELINE;
                }
                0x1928b0 | 0x2bdb80 => {
                    cpu.ecx = ENGINE_OBJECT;
                    args[0] = MASK;
                    args[2] = UPDATE;
                    words.d(
                        MASK,
                        rng.next_u64() as u32 & pick(&mut rng, [0x60, 0x7f, !0]),
                    );
                }
                0x192900 | 0x2bdc00 => {
                    cpu.ecx = ENGINE_OBJECT;
                    args[0] = rng.next_u64() as u32 & pick(&mut rng, [0x60, 0x7f, !0]);
                    args[2] = UPDATE;
                }
                0x19ca10 => cpu.eax = rng.below(16),
                0x19cb20 => cpu.esi = ARG,
                0x19d620 => cpu.eax = ARG,
                0x19ea60 => {
                    cpu.eax = rng.below(16);
                    cpu.esi = BUFFER;
                }
                0x19eae0 => cpu.esi = BUFFER,
                0x19ebe0 | 0x19ec10 => {
                    cpu.eax = rng.below(16);
                    cpu.ecx = ARG;
                }
                0x19f300 => {
                    cpu.esi = ARG;
                    words.d(ARG + 4, POOL);
                    words.d(ARG + 0xc, pick(&mut rng, [u32::MAX, 0, 5, 14]));
                    for player in 0..16 {
                        let unit = pick(&mut rng, [u32::MAX, u32::MAX, 0]);
                        words.d(DATA + player * UNIT_SIZE + 0x2c, unit);
                    }
                    words.d(POOL + 0x38, 16);
                }
                0x19f3c0 => {
                    cpu.eax = rng.below(16);
                    args[0] = rng.below(3);
                }
                0x240e80 => args[0] = rng.below(4),
                0x2420d0 => {
                    args[0] = player_id(rng.below(16));
                    args[1] = BUFFER;
                }
                0x2421d0 => cpu.eax = pick(&mut rng, [u32::MAX, 0, 3, 7, 8, 9]),
                0x242210 => cpu.edi = ARG,
                0x243a20 => cpu.eax = rng.below(4),
                0x243a80 => cpu.esi = pick(&mut rng, [u32::MAX, 0, 1, 7, 8, 9]),
                0x243b10 => {
                    cpu.edx = rng.below(8);
                    args[0] = pick(&mut rng, [0, BUFFER]);
                }
                0x244240 | 0x2bcf90 => (cpu.esi, cpu.edi) = (ARG, BUFFER),
                0x2bc420 | 0x2bc4f0 => {
                    args[0] = rng.below(4);
                    args[1] = pick(&mut rng, [u32::MAX, 0, 1, 2, 3]);
                }
                0x2bcd20 => {
                    args[0] = player_id(rng.below(16));
                    args[1] = BUFFER;
                }
                0x2bcf10 => {
                    (cpu.eax, cpu.ecx) = (ARG, BUFFER);
                    words.d(ARG + 0x44, pick(&mut rng, [0, 1, 2, u32::MAX]));
                }
                0x2bdc70 => {
                    args[0] = KING_AT;
                    args[1] = pick(&mut rng, [u32::MAX, 0, 3]);
                }
                0x2bdd20 => {
                    cpu.esi = KING_AT;
                    cpu.edx = pick(&mut rng, [0, BUFFER]);
                    let count = pick(&mut rng, [u32::MAX, 0, 1, 6]);
                    // Each iteration advances the output by 12, even when
                    // the first position is skipped for a null pointer.
                    if count as i32 > 1 {
                        cpu.edx = BUFFER;
                    }
                    words.d(KING_AT + 0x60, count);
                    for point in 0..8 {
                        words.d(KING_AT + point * 4, rng.below(16));
                    }
                }
                0x2bd240 | 0x2bdb00 | 0x2be5d0 => {
                    words.d(KING_AT + 0x60, pick(&mut rng, [0, 3, 4, 5, 6]));
                }
                0x2be670 => cpu.eax = KING_AT,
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
                if entry == 0x2413c0 {
                    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 1_000, |c| {
                        c.eip == WINNING_TEAM || c.eip == HARNESS_EXIT
                    })
                    .unwrap();
                    state = lifted::cpu::from_interp(&oracle);
                    if state.eip == WINNING_TEAM {
                        expected.push(state);
                        callee(WINNING_TEAM, &mut state, round, expected.len(), |at| {
                            ram.read_u32(at).unwrap()
                        });
                        state.esp += 4;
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
                    assert_eq!(target, HARNESS_EXIT, "{entry:#x} round {round}");
                    break;
                }
                let resume = ram.read_u32(state.esp).unwrap();
                assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                state.eip = target;
                expected.push(state);
                let writes = callee(target, &mut state, round, expected.len(), |at| {
                    ram.read_u32(at).unwrap()
                });
                for (at, value) in writes {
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
