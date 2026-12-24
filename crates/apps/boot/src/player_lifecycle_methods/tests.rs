use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const GLOBALS: u32 = 0x4c_0000;
const GLOBALS_LEN: u32 = 0xa_0000;
const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x1_0000;
const STACK: u32 = 0x62_0000;
const STACK_LEN: u32 = 0x2000;
const SIZE: u32 = STACK + STACK_LEN;
const SP: u32 = STACK + 0x1800;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_LEN),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
];
const CODE: u32 = 0x02_0000;
const CODE_LEN: u32 = 0x39_0000;

const PLAYER_STATE: u32 = WORLD + 0x100;
const GAME_STATE: u32 = WORLD + 0x200;
const PRESENCE: u32 = WORLD + 0x1000;
const CONFIG: u32 = WORLD + 0x300;
const ACTION: u32 = WORLD + 0x400;
const OUT: u32 = WORLD + 0x500;
const EQUIPMENT: u32 = WORLD + 0x600;
const STRUCTURE: u32 = WORLD + 0x700;
const NETWORK: u32 = WORLD + 0x800;
const ITERATED: u32 = WORLD + 0xa000;
const PLAYER_ARRAY: u32 = WORLD + 0x2000;
const IN_USE: u32 = WORLD + 0x2100;
const OBJECT_ARRAY: u32 = WORLD + 0x2200;
const HEADERS: u32 = WORLD + 0x2300;
const VIEW: u32 = WORLD + 0x2400;
const VTABLE: u32 = WORLD + 0x2500;
const TAGS: u32 = WORLD + 0x2600;
const TAG: u32 = WORLD + 0x2800;
const SEATS: u32 = WORLD + 0x2c00;
const USERS: u32 = WORLD + 0x3000;
const RECORDS: u32 = WORLD + 0x4000;
const BODIES: u32 = WORLD + 0x8000;
const INPUT: u32 = 0x54_e8e0;
/// Unmapped on both sides.
const POISON: u32 = 0xf000_0000;
/// The pointers a faulting round may aim at nothing.
const POINTERS: [u32; 18] = [
    PLAYERS,
    PLAYER_GLOBALS,
    OBJECTS,
    GAME,
    0x4e_9ae8,
    0x4e_0348,
    0x51_0c54,
    0x4e_d284,
    0x4e_3b44,
    PLAYER_ARRAY + 0x44,
    PLAYER_ARRAY + 0x48,
    OBJECT_ARRAY + 0x44,
    HEADERS + 8,
    HEADERS + 20,
    HEADERS + 32,
    HEADERS + 44,
    VIEW,
    TAG + 0x1cc,
];

/// The presence object's method, reached through its table.
const PRESENT: u32 = 0x31_0000;
const TAIL: u32 = 0x0b_9ef0;
/// The one method that calls itself, and where that call returns.
const RECURSIVE: u32 = 0x14_f190;
const RECURSION: u32 = 0x14_f1fc;

#[test]
fn methods_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(METHODS.len(), 16);
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for method in METHODS {
        let end = method.entry + method.len as u32;
        assert!(
            method
                .resumes
                .iter()
                .all(|&pc| pc > method.entry && pc < end),
            "{:#x}",
            method.entry
        );
    }
    assert_eq!(targets().collect::<BTreeSet<_>>().len(), CALLEES.len());
}

#[test]
fn the_entries_are_pinned() {
    let pinned = [
        0x14_bac0, 0x14_be90, 0x14_bfc0, 0x14_d2a0, 0x14_e0f0, 0x14_ee20, 0x14_f190, 0x15_0820,
        0x15_15e0, 0x15_1940, 0x15_1aa0, 0x15_2bf0, 0x15_2cf0, 0x15_2df0, 0x18_71e0, 0x18_7df0,
    ];
    assert_eq!(entries().collect::<Vec<_>>(), pinned);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 3968);
    assert_eq!(METHODS.iter().map(|m| m.resumes.len()).sum::<usize>(), 76);
    assert_eq!(CALLEES.len(), 54);
}

#[test]
fn a_faulting_count_increment_preserves_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x4e_8000, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RX).unwrap();
    mem.set_u32(PLAYER_GLOBALS, WORLD).unwrap();
    let mut cpu = CpuAbi {
        eflags: 0xad7,
        ..CpuAbi::default()
    };
    let fault = add_players(0x14_bbad, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, cpu.eax, cpu.eflags), (WORLD, WORLD, 0xad7));
}

#[test]
fn a_faulting_walk_keeps_the_size_and_mask() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(WORLD + 0x38, 4).unwrap();
    mem.set_u32(WORLD + 0x48, POISON).unwrap();
    let mut cpu = CpuAbi {
        ebp: u32::MAX,
        ebx: WORLD,
        ..CpuAbi::default()
    };
    let fault = presence_next(&mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, cpu.esi, cpu.edi), (POISON, 4, 1));
}

#[test]
fn word_increments_keep_carry() {
    let mut c = CpuAbi {
        eflags: 1,
        ..CpuAbi::default()
    };
    assert_eq!(inc16(&mut c, 0x7fff), 0x8000);
    // CF kept; PF, AF, SF, OF.
    assert_eq!(c.eflags & 0x8d5, 0x895);
}

fn mix(round: u32, call: usize) -> u32 {
    let mut x = (u64::from(round) << 32 | call as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as u32
}

fn pick<const N: usize>(rng: &mut Rng, from: [u32; N]) -> u32 {
    from[rng.below(N as u32) as usize]
}

/// -1 or one of four indices.
fn handle(rng: &mut Rng) -> u32 {
    pick(rng, [u32::MAX, 0, 1, 2, 3])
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
    fn noise(&mut self, rng: &mut Rng, start: u32, len: u32) {
        for at in (start..start + len).step_by(4) {
            self.d(at, rng.next_u64() as u32);
        }
    }
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        PRESENT => 4,
        _ => CALLEES.iter().find(|&&(t, _)| t == target).unwrap().1,
    }
}

/// A callee, the same on both sides: the bytes it writes, and its registers.
fn callee(
    target: u32,
    cpu: &mut CpuAbi,
    round: u32,
    call: usize,
    load: impl Fn(u32) -> u32,
) -> Writes {
    let choice = mix(round, call);
    let esp = cpu.esp;
    let arg = |n: u32| load(esp + 4 * n);
    let mut w = Writes::default();
    // The seat query's four answers.
    if target == 0x0c_d7b0 {
        for i in 0..4 {
            w.b(arg(3) + i, choice >> (8 + i) & 1);
        }
    }
    let answer = choice & !0xff | (choice >> 3 & 1);
    cpu.eax = match target {
        // An object index.
        0x0b_af80 => choice >> 5 & 3,
        // An object walk that ends.
        0x0b_aeb0 if call < 6 && choice & 3 != 0 => ITERATED + (choice >> 4 & 3) * 0x2c0,
        0x0b_aeb0 => 0,
        0x0b_ae20 if choice % 4 == 0 => 0,
        0x15_2a50 if choice % 3 == 0 => u32::MAX,
        0x15_2a50 => choice >> 6 & 3,
        _ => answer,
    };
    cpu.ecx = mix(choice, 7);
    cpu.edx = mix(choice, 8);
    w
}

/// The registers, stack arguments and memory of one round.
fn world(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi, w: &mut Writes) -> Vec<u32> {
    for (global, value) in [
        (PLAYERS, PLAYER_ARRAY),
        (PLAYER_GLOBALS, PLAYER_STATE),
        (OBJECTS, OBJECT_ARRAY),
        (GAME, GAME_STATE),
        (0x4e_9ae8, PRESENCE),
        (0x4e_0348, STRUCTURE),
        (0x51_0c54, NETWORK),
        (0x4e_d284, USERS),
        (0x4e_3b44, TAGS),
    ] {
        w.d(global, value);
    }
    for at in [0x4c_f770, 0x4c_f77a, 0x4c_f77b] {
        w.b(at, rng.below(2));
    }
    w.d(0x4c_f77c, rng.next_u64() as u32);

    w.noise(rng, RECORDS, 8 * RECORD);
    w.noise(rng, BODIES, 4 * 0x400);
    w.noise(rng, CONFIG, 0x90);
    w.noise(rng, PLAYER_STATE, 0xb0);
    w.d(PLAYER_ARRAY + 0x24, RECORD);
    w.d(PLAYER_ARRAY + 0x38, rng.below(5));
    w.d(PLAYER_ARRAY + 0x44, RECORDS);
    w.d(PLAYER_ARRAY + 0x48, IN_USE);
    w.d(IN_USE, rng.below(16));
    for i in 0..4 {
        let record = RECORDS + i * RECORD;
        w.b(record + 2, rng.below(4));
        w.d(record + 0x24, handle(rng));
        w.h(record + 0x28, handle(rng));
        w.h(record + 0x2a, handle(rng));
        w.d(record + 0x2c, handle(rng));
        w.d(record + 0x30, handle(rng));
        w.b(record + 0x88, rng.below(3));
        w.h(record + 0xc0, pick(rng, [0, 1, 0x100, 0x101]));
        w.d(record + 0x174, handle(rng));
        w.d(PLAYER_STATE + 0xc + 4 * i, handle(rng));

        let body = BODIES + i * 0x400;
        w.d(OBJECT_ARRAY + 0x44, HEADERS);
        w.d(HEADERS + i * 12, rng.below(3) << 24);
        w.d(HEADERS + i * 12 + 8, body);
        w.d(body, rng.below(4));
        w.d(body + 0x14, pick(rng, [u32::MAX, 0, 1]));
        w.b(body + 0xaa, rng.below(3));
        w.d(body + 0x154, pick(rng, [u32::MAX, u32::MAX, 1]));
        w.h(body + 0x1fc, pick(rng, [0xffff, 0, 1]));
        w.h(body + 0x212, pick(rng, [0xffff, 0x0100, 0x00ff, 0xff01]));
        for seat in 0..3 {
            w.d(body + 0x218 + 4 * seat, handle(rng));
        }

        w.d(PRESENCE + 0x2c + 4 * i, handle(rng));
        w.d(0x55_e4d0 + 4 * i, pick(rng, [0, VIEW, VIEW]));
        w.d(TAGS + i * 16 + 8, TAG);
        w.d(USERS + 0x14 + i * 0x94, handle(rng));
        w.d(SEATS + i * 0xb0, rng.next_u64() as u32);

        let input = INPUT + i * 0xc70;
        w.noise(rng, input + 0x18, 0x1e4);
        w.b(input, rng.next_u64() as u32);
    }
    for i in 0..4 {
        let object = ITERATED + i * 0x2c0;
        w.d(object + 0x2a8, handle(rng));
    }
    w.d(PRESENCE + 0xc14, rng.below(4));
    w.d(VIEW, VTABLE);
    w.d(VTABLE + 0x18, PRESENT);
    w.d(TAG + 0x1cc, SEATS);
    w.d(GAME_STATE + 8, rng.below(4));
    w.b(GAME_STATE + 0xc, pick(rng, [0, 4, 4]));
    w.d(STRUCTURE + 0x9c, rng.below(96));
    w.d(NETWORK + 8, rng.next_u64() as u32);

    let player = rng.below(4);
    let flag = rng.below(2);
    match entry {
        0x14_be90 => {
            cpu.eax = CONFIG;
            w.h(CONFIG + 0x7c, pick(rng, [0, 1, 0x100, 0x101]));
            vec![player]
        }
        0x14_bfc0 => {
            cpu.eax = player;
            cpu.ebx = rng.below(4);
            vec![]
        }
        0x14_e0f0 => vec![player, rng.below(4), pick(rng, [0, 1, 2]), flag],
        0x14_ee20 => {
            cpu.ecx = player;
            vec![rng.next_u64() as u32]
        }
        RECURSIVE => vec![player, handle(rng)],
        0x15_0820 => {
            w.noise(rng, OUT, 0x40);
            vec![OUT, flag]
        }
        0x15_15e0 => {
            cpu.eax = rng.below(4);
            // This one indexes its unit untested.
            w.d(RECORDS + player * RECORD + 0x2c, rng.below(4));
            w.d(ACTION + 8, rng.next_u64() as u32);
            vec![player, ACTION]
        }
        0x15_1940 => {
            cpu.eax = player;
            cpu.ecx = ACTION;
            w.h(ACTION, pick(rng, [1, 7, 7, 2]));
            w.d(ACTION + 4, rng.below(4));
            vec![flag]
        }
        0x15_1aa0 => {
            cpu.eax = player;
            vec![flag]
        }
        0x15_2bf0 => {
            cpu.eax = EQUIPMENT;
            cpu.esi = rng.below(4);
            w.noise(rng, EQUIPMENT, 0x20);
            w.b(EQUIPMENT, pick(rng, [0, 1, 1]));
            vec![]
        }
        0x15_2cf0 => vec![rng.below(4)],
        0x15_2df0 => vec![player],
        0x18_71e0 => {
            cpu.eax = player;
            cpu.esi = OUT;
            // The seated path indexes the parent untested.
            for i in 0..4 {
                w.d(BODIES + i * 0x400 + 0x14, rng.below(4));
            }
            vec![]
        }
        0x18_7df0 => vec![flag],
        _ => vec![],
    }
}

// Every register, flag and byte against the lifted original at each call,
// tail jump, return and fault. The second pass repeats the first's rounds with
// one pointer aimed at nothing.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x14_bac0);
    for (start, len) in [(WORLD, WORLD_LEN), (STACK, STACK_LEN)] {
        for at in start as usize..(start + len) as usize {
            ram.bytes[at] = (rng.next_u64() >> 8) as u8;
        }
    }
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);

    // The whole group installs together: no entry or resume is claimed twice.
    let roots: Vec<Root> = entries().map(root).collect();
    install(&mut Dispatch::default(), image.xbe, &roots).unwrap();

    // A faulting round stops at its unmapped access, as the original does.
    runtime::ffi::set_unmapped_carry_on(Some(false));
    let start_of_rounds = rng.0;
    for (faulting, method) in [false, true]
        .into_iter()
        .flat_map(|faulting| METHODS.iter().map(move |method| (faulting, method)))
    {
        if method.entry == METHODS[0].entry {
            rng = Rng(start_of_rounds);
        }
        let entry = method.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(CODE, CODE_LEN, Permissions::RX).unwrap();
        for (start, len) in REGIONS {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        // Only this method, so its calls into the group reach the test.
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root(entry)]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for target in targets().chain([PRESENT]).filter(|&t| t != entry) {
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
                for (at, bytes) in writes.0 {
                    for (i, byte) in bytes.into_iter().enumerate() {
                        memory.set_u8(at + i as u32, byte)?;
                    }
                }
                memory.ret(cpu, pop_bytes(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut returned = BTreeSet::new();
        let mut faults = 0;

        for round in 0..1024 {
            for (start, len) in REGIONS {
                let pages = start as usize..(start + len) as usize;
                ram.bytes[pages.clone()].copy_from_slice(&pristine[pages]);
            }
            calls.lock().unwrap().clear();
            seed.store(round, Ordering::Relaxed);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: rng.next_u64() as u32,
                ecx: rng.next_u64() as u32,
                edx: rng.next_u64() as u32,
                ebx: rng.next_u64() as u32,
                esi: rng.next_u64() as u32,
                edi: rng.next_u64() as u32,
                ebp: 0x6666,
                eflags: 0x2d7,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                ..CpuAbi::default()
            };
            let mut words = Writes::default();
            let args = world(entry, &mut rng, &mut cpu, &mut words);
            words.d(SP, HARNESS_EXIT);
            for (slot, arg) in args.into_iter().enumerate() {
                words.d(SP + 4 + slot as u32 * 4, arg);
            }
            if faulting {
                words.d(pick(&mut rng, POINTERS), POISON);
            }
            for (at, bytes) in words.0 {
                let end = at + bytes.len() as u32;
                assert!(
                    REGIONS
                        .iter()
                        .any(|&(start, len)| start <= at && end <= start + len),
                    "{at:#x} is outside the compared regions"
                );
                assert!(ram.load(at, &bytes), "{at:#x}");
            }
            for (start, len) in REGIONS {
                rt.memory()
                    .write_bytes(start, &ram.bytes[start as usize..(start + len) as usize], 1)
                    .unwrap();
            }

            let mut state = cpu;
            let mut expected = vec![];
            let mut faulted = false;
            loop {
                let mut oracle = lifted::cpu::to_interp(&state);
                // To the next call, tail jump or return. The recursive call
                // runs through on both sides.
                let mut transfer = None;
                for _ in 0..1_000_000 {
                    let flow = match lifted::code::step(&mut code, &mut oracle, &mut ram) {
                        Ok(flow) => flow,
                        Err(e) => {
                            assert!(faulting, "{entry:#x} round {round}: {e:?}");
                            faulted = true;
                            break;
                        }
                    };
                    transfer = match flow {
                        ir::interp::Flow::Return { target }
                            if entry != RECURSIVE || target != RECURSION =>
                        {
                            Some(TransferAbi::ret(target))
                        }
                        ir::interp::Flow::Call {
                            target,
                            continuation,
                        } => {
                            if target == entry {
                                returned.insert(continuation);
                                None
                            } else {
                                Some(TransferAbi::call(target, continuation))
                            }
                        }
                        _ if oracle.eip == TAIL => Some(TransferAbi::jump(TAIL)),
                        _ => None,
                    };
                    if transfer.is_some() {
                        break;
                    }
                }
                if faulted {
                    state = lifted::cpu::from_interp(&oracle);
                    break;
                }
                let transfer = transfer.expect("the original leaves within its bound");
                state = lifted::cpu::from_interp(&oracle);
                let target = transfer.target_pc;
                if transfer == TransferAbi::ret(target) {
                    state.eip = target;
                    assert_eq!(target, HARNESS_EXIT, "{entry:#x} round {round}");
                    break;
                }
                assert!(expected.len() < 256, "{entry:#x} round {round}: runaway");
                // A jump leaves the caller's return address in place.
                let resume = ram.read_u32(state.esp).unwrap();
                if transfer != TransferAbi::jump(target) {
                    assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                    returned.insert(resume);
                }
                state.eip = target;
                expected.push(state);
                let writes = callee(target, &mut state, round, expected.len(), |at| {
                    ram.read_u32(at).unwrap()
                });
                for (at, bytes) in writes.0 {
                    assert!(ram.load(at, &bytes), "{at:#x}");
                }
                state.esp = state.esp.wrapping_add(4 + pop_bytes(target));
                state.eip = resume;
                if resume == HARNESS_EXIT {
                    break;
                }
            }

            let result = Runner { max_transfers: 256 }.run(&mut cpu, &mut ctx, entry);
            assert_eq!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                !faulted,
                "{entry:#x} round {round}: {result:?}"
            );
            if faulted {
                faults += 1;
                // A callback leaves EIP to the fault event.
                state.eip = cpu.eip;
            }
            assert_eq!(*calls.lock().unwrap(), expected, "{entry:#x} round {round}");
            assert_eq!(cpu, state, "{entry:#x} round {round}");
            for (start, len) in REGIONS {
                crate::callback_abi::assert_memory(
                    &rt.memory(),
                    start,
                    &ram.bytes[start as usize..(start + len) as usize],
                    &format!("{entry:#x} round {round}"),
                );
            }
        }
        if faulting {
            assert!(faults > 0, "{entry:#x} never faulted");
            continue;
        }
        // Every call site of the method was reached.
        for pc in method.resumes {
            assert!(
                returned.contains(pc),
                "{entry:#x} never returned to {pc:#x}"
            );
        }
    }
}

fn root(entry: u32) -> Root {
    Root {
        entry,
        feature: FEATURE.into(),
        point: NAME.into(),
    }
}
