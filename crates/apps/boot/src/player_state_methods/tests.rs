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

const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x1_0000;
const STACK: u32 = 0x62_0000;
const STACK_LEN: u32 = 0x2000;
const SIZE: u32 = STACK + STACK_LEN;
const SP: u32 = STACK + 0x1800;
/// The world, the stack and the pages of the globals and constants read.
const REGIONS: [(u32, u32); 9] = [
    (0x44_5000, 0x1000),
    (0x45_d000, 0x1000),
    (0x47_f000, 0x1000),
    (0x4e_0000, 0xe000),
    (0x4f_5000, 0x1000),
    (0x51_0000, 0x1000),
    (0x55_e000, 0x1000),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
];
const CODE: u32 = 0x02_0000;
const CODE_LEN: u32 = 0x39_0000;
/// Unmapped on both sides.
const POISON: u32 = 0xf000_0000;
const ROUNDS: u32 = 768;

const GLOBALS_AT: u32 = WORLD + 0x100;
const GAME_AT: u32 = WORLD + 0x400;
const ENGINE_AT: u32 = WORLD + 0x1800;
const PLAYER_ARRAY: u32 = WORLD + 0x2600;
const IN_USE: u32 = WORLD + 0x2680;
const OBJECT_ARRAY: u32 = WORLD + 0x2700;
const HEADERS: u32 = WORLD + 0x2800;
const TAG_TABLE: u32 = WORLD + 0x2900;
const TAG: u32 = WORLD + 0x2a00;
const TRIGGER: u32 = WORLD + 0x2e00;
const REMEMBERED_AT: u32 = WORLD + 0x3000;
const USERS_AT: u32 = WORLD + 0x3100;
const EFFECTS_AT: u32 = WORLD + 0x3400;
const INPUT_AT: u32 = WORLD + 0x3500;
const MACHINES: u32 = WORLD + 0x3700;
const ACTIONS: u32 = WORLD + 0x3800;
const OUT: u32 = WORLD + 0x3900;
const RECORDS: u32 = WORLD + 0x4000;
const BODIES: u32 = WORLD + 0x8000;

/// The pointers a faulting round may aim at nothing.
const POINTERS: [u32; 16] = [
    PLAYERS,
    PLAYER_GLOBALS,
    OBJECTS,
    TAGS,
    GAME,
    ENGINE,
    0x4e_d284,
    PLAYER_ARRAY + 0x44,
    PLAYER_ARRAY + 0x48,
    OBJECT_ARRAY + 0x44,
    HEADERS + 8,
    HEADERS + 20,
    HEADERS + 32,
    HEADERS + 44,
    TAG_TABLE + 8,
    0x4f_55cc,
];

#[test]
fn the_entries_are_pinned() {
    let pinned = [
        0x14_c320, 0x14_c630, 0x14_c880, 0x14_cad0, 0x14_cdd0, 0x14_df40, 0x14_ea20, 0x14_eb10,
        0x14_ec00, 0x15_1320, 0x15_2580, 0x18_7a60,
    ];
    assert_eq!(entries().collect::<Vec<_>>(), pinned);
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
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 4567);
    assert_eq!(METHODS.iter().map(|m| m.resumes.len()).sum::<usize>(), 46);
    assert_eq!(targets().collect::<BTreeSet<_>>().len(), CALLEES.len());
    assert_eq!(CALLEES.len(), 30);
}

/// The bodies other features hook, and the sim seat's neutral control.
fn claimed_elsewhere() -> [(u32, u32); 5] {
    use guest_layout::points;
    [
        (points::PLAYERS_DELETE.base, 229),
        (points::PLAYER_PLACE_NEAR.base, 167),
        (points::PLAYER_NEUTRAL_UNIT_CONTROL.base, 130),
        (points::PLAYER_PRESS_INTERACT.base, 520),
        (points::PLAYER_CONTROL_PREPARE.base, 132),
    ]
}

#[test]
fn hooked_bodies_are_not_claimed() {
    for (base, len) in claimed_elsewhere() {
        let body = base..base + len;
        assert!(
            METHODS
                .iter()
                .all(|m| !body.contains(&m.entry) && m.resumes.iter().all(|pc| !body.contains(pc))),
            "{base:#x}"
        );
    }
    // The swap's observed notice stays a guest call.
    let swapped = guest_layout::points::ENGINE_PLAYERS_SWAPPED.base;
    assert!(targets().any(|t| t == swapped));
}

#[test]
fn a_faulting_decrement_keeps_the_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RX).unwrap();
    let mut cpu = CpuAbi {
        eflags: 0xad7,
        ..CpuAbi::default()
    };
    let before = cpu;
    let fault = ops::dec_word(&mut cpu, &mut mem, WORLD).unwrap_err();
    assert_eq!((fault.addr, cpu), (WORLD, before));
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

/// A small float, so comparisons go both ways and nothing traps.
fn float(rng: &mut Rng) -> u32 {
    ((rng.below(9) as f32 - 4.0) * 0.25).to_bits()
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

fn pop_bytes(target: u32) -> u32 {
    CALLEES.iter().find(|&&(t, _)| t == target).unwrap().1
}

/// A callee, the same on both sides: the bytes it writes, and its registers.
fn callee(target: u32, cpu: &mut CpuAbi, round: u32, call: usize) -> Writes {
    let choice = mix(round, call);
    let mut w = Writes::default();
    let small = choice >> 8 & 3;
    let body = BODIES + small * 0x400;
    cpu.eax = match target {
        // A body pointer, or none.
        0x0b_adc0 => {
            if choice % 4 == 0 {
                0
            } else {
                body
            }
        }
        // The next player in use.
        0x16_bc00 => {
            if cpu.edx < 4 && choice % 5 != 0 {
                cpu.edx
            } else {
                u32::MAX
            }
        }
        // A player iterator over the records.
        0x06_b380 => {
            w.d(cpu.esi, RECORDS + small * RECORD);
            u32::from(call < 8 && choice % 4 != 0)
        }
        // A point.
        0x0b_9dd0 => {
            for i in 0..3 {
                let value = ((choice >> (4 * i) & 7) as f32 - 3.0) * 0.5;
                w.d(cpu.esi + 4 * i, value.to_bits());
            }
            choice
        }
        0x15_88b0 => {
            cpu.xmm[0] = [(choice >> 8) as u8; 16];
            choice
        }
        0x16_b990 => small,
        _ => choice & !0xff | choice >> 3 & 1,
    };
    cpu.ecx = mix(choice, 7);
    cpu.edx = match target {
        // These leave the player array in EDX.
        0x16_b990 | 0x16_ba40 => PLAYER_ARRAY,
        _ => mix(choice, 8),
    };
    w
}

/// The registers, stack arguments and memory of one round.
fn world(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi, w: &mut Writes) -> Vec<u32> {
    for (global, value) in [
        (PLAYERS, PLAYER_ARRAY),
        (PLAYER_GLOBALS, GLOBALS_AT),
        (OBJECTS, OBJECT_ARRAY),
        (TAGS, TAG_TABLE),
        (GAME, GAME_AT),
        (ENGINE, ENGINE_AT),
        (0x4f_55cc, REMEMBERED_AT),
        (0x4e_d284, USERS_AT),
        (0x51_0c50, pick(rng, [0, INPUT_AT])),
        (0x51_0c5c, EFFECTS_AT),
        (0x45_dbc0, 1.0f32.to_bits()),
        (0x44_5420, 100.0f32.to_bits()),
    ] {
        w.d(global, value);
    }
    for at in [
        0x45_dc0c, 0x45_dbbc, 0x45_de48, 0x47_ff58, 0x47_ff5c, 0x47_ff60, 0x47_ff64, 0x47_ff68,
        0x47_ff6c, 0x47_ff70, 0x47_ff74, 0x47_ff78, 0x47_ff7c, 0x55_e73c, 0x55_e740, 0x55_e744,
        0x55_e748, 0x55_e74c, 0x55_e750,
    ] {
        w.d(at, float(rng));
    }
    w.b(INPUT_AT + 5, rng.below(2));

    w.d(PLAYER_ARRAY + 0x24, RECORD);
    w.d(PLAYER_ARRAY + 0x38, rng.below(5));
    w.d(PLAYER_ARRAY + 0x44, RECORDS);
    w.d(PLAYER_ARRAY + 0x48, IN_USE);
    w.d(IN_USE, rng.below(16));
    w.d(OBJECT_ARRAY + 0x44, HEADERS);

    // Six-byte machine identifiers from a small alphabet, so they match.
    let ident = |rng: &mut Rng, w: &mut Writes, at: u32| {
        w.d(at, rng.below(3));
        w.h(at + 4, 0);
    };
    w.d(GLOBALS_AT + 0x2c, rng.below(0x1_0000));
    for i in 0..16 {
        ident(rng, w, GLOBALS_AT + 0x30 + 6 * i);
        ident(rng, w, MACHINES + 6 * i);
    }
    w.b(GLOBALS_AT + 0x90, rng.below(2));
    ident(rng, w, GLOBALS_AT + 0x91);
    w.d(GLOBALS_AT + 0x98, handle(rng));
    w.h(GLOBALS_AT + 0x9c, 0);
    w.b(GLOBALS_AT + 0x9e, rng.below(4));
    w.b(GLOBALS_AT + 0x9f, u32::from(rng.below(4) == 0));
    w.d(GLOBALS_AT + 0xa0, pick(rng, [u32::MAX, 0, 0, 1, 2]));

    for i in 0..4 {
        let record = RECORDS + i * RECORD;
        w.h(record, rng.below(3));
        w.b(record + 2, rng.below(4));
        w.h(record + 0x1a, pick(rng, [0xffff, 0, 1, 2, 15]));
        w.h(record + 0x1c, rng.below(4));
        w.d(record + 0x20, handle(rng));
        w.d(record + 0x24, handle(rng));
        w.h(record + 0x28, pick(rng, [0xffff, 0, 1, 2, 3]));
        w.d(record + 0x2c, handle(rng));
        w.b(record + 0x88, rng.below(3));

        let body = BODIES + i * 0x400;
        w.d(HEADERS + i * 12 + 8, body);
        w.d(body, rng.below(4));
        w.d(body + 4, pick(rng, [0, 0x4_0000]));
        // Parents only ever have a higher index, so chains end.
        let parent = if i < 3 && rng.below(3) == 0 {
            i + 1
        } else {
            u32::MAX
        };
        w.d(body + 0x14, parent);
        for offset in [0x30, 0x34, 0x38, 0x184] {
            w.d(body + offset, float(rng));
        }
        w.b(body + 0xaa, rng.below(3));
        w.d(body + 0xd4, pick(rng, [u32::MAX, 1]));
        w.d(body + 0x22a, rng.next_u64() as u32);
        w.b(body + 0x348, rng.below(2));
        w.b(body + 0x34c, rng.below(2));

        w.d(TAG_TABLE + i * 16 + 8, TAG);
        w.d(ENGINE_TABLES + i * 4, pick(rng, [0, 1]));
    }
    w.d(TAG + 0x1ec, pick(rng, [0, 0x40]));
    w.b(TAG + 0x1fc, rng.below(3));
    w.d(TAG + 0x2c0, rng.below(2));
    w.d(TAG + 0x2d0, rng.below(2));
    w.d(TAG + 0x2d4, TRIGGER);
    w.b(TAG + 0x128, rng.below(3));
    w.d(TRIGGER + 0x88, rng.below(3));
    w.d(TRIGGER + 0x90, pick(rng, [u32::MAX, 0, 1]));
    w.d(TRIGGER + 0x98, pick(rng, [u32::MAX, 0]));

    w.d(GAME_AT + 8, rng.below(4));
    w.b(GAME_AT + 0x1121, u32::from(rng.below(4) == 0));
    w.d(ENGINE_AT + 0xc14, rng.below(4));
    w.d(REMEMBERED_AT, handle(rng));
    w.d(REMEMBERED_AT + 0x1c, handle(rng));
    for base in [0x58, 0xec, 0x180, 0x214] {
        w.d(USERS_AT + base, handle(rng));
    }

    let player = rng.below(4);
    match entry {
        0x14_c320 => vec![handle(rng), handle(rng)],
        0x14_c630 => vec![rng.below(0x1_0000), MACHINES],
        0x14_c880 => vec![pick(rng, [0, MACHINES, MACHINES + 6])],
        0x14_cad0 => {
            cpu.ebx = handle(rng);
            vec![player]
        }
        0x14_df40 => vec![OUT],
        0x14_ea20 | 0x14_eb10 | 0x14_ec00 => {
            cpu.eax = handle(rng);
            vec![]
        }
        0x15_1320 => {
            cpu.ebx = ACTIONS;
            cpu.edi = ACTIONS + 0x10;
            for at in [ACTIONS, ACTIONS + 0x10] {
                w.h(at, pick(rng, [0, 1, 1, 0xffff]));
                w.d(at + 4, player);
            }
            vec![player]
        }
        0x15_2580 => {
            cpu.eax = player;
            cpu.ebx = OUT;
            vec![]
        }
        0x18_7a60 => {
            cpu.edx = handle(rng);
            vec![]
        }
        _ => vec![],
    }
}

fn root(entry: u32) -> Root {
    Root {
        entry,
        feature: FEATURE.into(),
        point: NAME.into(),
    }
}

// Every register, flag and byte against the lifted original at each call,
// return and fault. The second pass repeats the first's rounds with one
// pointer aimed at nothing.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x14_c320);
    for (start, len) in [(WORLD, WORLD_LEN), (STACK, STACK_LEN)] {
        for at in start as usize..(start + len) as usize {
            ram.bytes[at] = (rng.next_u64() >> 8) as u8;
        }
    }
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);

    // The whole group installs together: no entry or resume is claimed twice.
    let roots: Vec<Root> = entries().map(root).collect();
    let mut group = Dispatch::default();
    install(&mut group, image.xbe, &roots).unwrap();
    for (base, _) in claimed_elsewhere() {
        assert!(group.override_name(base).is_none(), "{base:#x}");
    }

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
        for target in targets().filter(|&t| t != entry) {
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
                let writes = callee(target, cpu, seed.load(Ordering::Relaxed), call);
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

        for round in 0..ROUNDS {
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
                eflags: 0x2d7 & !0x400,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                ..CpuAbi::default()
            };
            cpu.x87.control = 0x027f;
            cpu.x87.tag = 0xffff;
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
                // To the next call or the return.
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
                        ir::interp::Flow::Return { target } => Some(TransferAbi::ret(target)),
                        ir::interp::Flow::Call {
                            target,
                            continuation,
                        } => Some(TransferAbi::call(target, continuation)),
                        _ => None,
                    };
                    if transfer.is_some() {
                        break;
                    }
                }
                state = lifted::cpu::from_interp(&oracle);
                if faulted {
                    break;
                }
                let transfer = transfer.expect("the original leaves within its bound");
                let target = transfer.target_pc;
                if transfer == TransferAbi::ret(target) {
                    state.eip = target;
                    assert_eq!(target, HARNESS_EXIT, "{entry:#x} round {round}");
                    break;
                }
                assert!(expected.len() < 256, "{entry:#x} round {round}: runaway");
                let resume = ram.read_u32(state.esp).unwrap();
                assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                returned.insert(resume);
                state.eip = target;
                expected.push(state);
                let writes = callee(target, &mut state, round, expected.len());
                for (at, bytes) in writes.0 {
                    assert!(ram.load(at, &bytes), "{at:#x}");
                }
                state.esp = state.esp.wrapping_add(4 + pop_bytes(target));
                state.eip = resume;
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
