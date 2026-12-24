use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

/// Retail's constants, globals and data array pointers.
const GLOBALS: u32 = 0x43_0000;
const GLOBALS_LEN: u32 = 0x13_0000;
const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x2_0000;
const STACK: u32 = 0x62_0000;
const STACK_LEN: u32 = 0x2000;
const SIZE: u32 = STACK + STACK_LEN;
const SP: u32 = STACK + 0x1000;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_LEN),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
];

const FIRST_PERSON: u32 = WORLD;
const TAG_TABLE: u32 = WORLD + 0x8400;
const DEFINITIONS: u32 = WORLD + 0x9000;
const OBJECT_POOL: u32 = WORLD + 0xd000;
const PLAYER_POOL: u32 = WORLD + 0xd100;
const HEADERS: u32 = WORLD + 0xd200;
const BODIES_AT: u32 = WORLD + 0xe000;
const SCENARIO: u32 = WORLD + 0x1_1000;
const SCENARIO_CHARACTERS: u32 = WORLD + 0x1_1200;
const OPTIONS: u32 = WORLD + 0x1_1800;
const PLAYER_DATA: u32 = WORLD + 0x1_1900;
const CHARACTERS: u32 = WORLD + 0x1_3000;
const SEATS: u32 = WORLD + 0x1_3200;
const NODES: u32 = WORLD + 0x1_3600;
const CHAINS: u32 = WORLD + 0x1_3700;
const VECTOR: u32 = WORLD + 0x1_4000;
const VECTOR2: u32 = WORLD + 0x1_4040;
const TABLE: u32 = WORLD + 0x1_4100;
const SOURCE: u32 = WORLD + 0x1_5000;
const OUT: u32 = WORLD + 0x1_6000;

const NAMES: [u32; 2] = [0x0a00_00b6, 0x0700_0101];

#[test]
fn long_node_table_yields_before_reading_the_next_index() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x2000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        ebp: WORLD + 0x800,
        ebx: 512,
        esp: WORLD + 0x700,
        ..CpuAbi::default()
    };
    mem.set_u32(cpu.ebp + 0x18, WORLD + 0x1000).unwrap();
    mem.write_bytes(WORLD + 0x1000, &[0xff; 1024], 1).unwrap();
    assert_eq!(
        remap_resume(0x1683c6, &mut cpu, &mut mem).unwrap(),
        TransferAbi::resume(0x1683c6)
    );
    assert_eq!(mem.u32(cpu.ebp - 4).unwrap(), 256);
    assert_eq!(mem.u32(cpu.ebp + 0x10).unwrap(), 256 * 0x34);
    assert_eq!(cpu.esp, WORLD + 0x700);
}

#[test]
fn first_person_float_faults_report_the_instruction() {
    let mut ctx = ExecCtx::new(Runtime::new(Guest::new(), Dispatch::default()), 1);
    let mut cpu = CpuAbi {
        mxcsr: 0x1f00,
        eflags: 0xad7,
        ..CpuAbi::default()
    };
    let step = flags_ss(&mut cpu, 0x1661fa, SseOp::Comiss, 0, 0x7fc0_0000)
        .map(|_| TransferAbi::ret(HARNESS_EXIT));
    let transfer = finish(&mut cpu, &mut ctx, step).unwrap();
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: 0x1661fa,
            saved_eip: 0x1661fa,
            exception: GuestException::SimdException,
            ..
        })
    ));
    assert_eq!((cpu.eip, cpu.eflags, cpu.mxcsr & 1), (0x1661fa, 0xad7, 1));
    cpu.x87.status = 0x81;
    let step = x87(
        &mut cpu,
        &mut ctx.memory(),
        0x1686ed,
        &[0xd9, 0x45, 0xf8],
        Some(0),
    )
    .map(|_| TransferAbi::ret(HARNESS_EXIT));
    let transfer = finish(&mut cpu, &mut ctx, step).unwrap();
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: 0x1686ed,
            saved_eip: 0x1686ed,
            exception: GuestException::FpError { status: 0x81 },
            ..
        })
    ));
}

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 20);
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

fn pick<const N: usize>(rng: &mut Rng, from: [u32; N]) -> u32 {
    from[rng.below(N as u32) as usize]
}

/// A datum handle below `count`, its salt ignored by every lookup.
fn handle(rng: &mut Rng, count: u32) -> u32 {
    (rng.below(3) << 16) | rng.below(count)
}

fn maybe(rng: &mut Rng, count: u32) -> u32 {
    if rng.below(4) == 0 {
        u32::MAX
    } else {
        handle(rng, count)
    }
}

fn float(rng: &mut Rng) -> u32 {
    match rng.below(24) {
        0 => rng.next_u64() as u32,
        1 => f32::NAN.to_bits(),
        2 => (-0.0_f32).to_bits(),
        _ => ((rng.below(17) as f32 - 8.0) * 0.125).to_bits(),
    }
}

/// A callee, the same on both sides: the words it writes, and its registers.
/// Only the ones retail's callers rely on being kept are kept.
fn callee(target: u32, cpu: &mut CpuAbi, round: u32, call: usize) -> Vec<(u32, u32)> {
    let choice = mix(round, call);
    let pick = choice >> 8;
    let floats = |at: u32, count: u32| -> Vec<(u32, u32)> {
        (0..count)
            .map(|i| {
                let value = ((mix(round, call + 100 + i as usize) % 32) as f32 - 16.0) * 0.25;
                (at + 4 * i, value.to_bits())
            })
            .collect()
    };
    let mut writes = vec![];
    cpu.eax = match target {
        FROM_VECTORS => {
            writes = floats(cpu.edx, 13);
            choice
        }
        UP_VECTOR => {
            writes = floats(cpu.edx, 3);
            choice
        }
        UNIT_CAMERA_POSITION => {
            writes = floats(cpu.eax, 3);
            choice
        }
        OBJECT_MOTION => {
            writes = floats(cpu.ecx, 3);
            choice
        }
        OBJECT_POSITION => {
            writes = floats(cpu.esi, 3);
            choice
        }
        OBJECT_MARKERS => {
            writes = floats(cpu.ebx, 0x1c);
            choice & 1
        }
        IK_NEXT => {
            writes = vec![
                (cpu.ecx, pick % 8),
                (cpu.ecx + 4, [u32::MAX, 0, 1, 1][pick as usize % 4]),
            ];
            u32::from(call < 24 && choice % 4 != 0)
        }
        IK_RATIO => {
            let value = [0.0_f32, 0.5, -0.5, 1.0, f32::NAN, 1.0e-9][pick as usize % 6];
            cpu.xmm[0] = u128::from(value.to_bits()).to_le_bytes();
            choice
        }
        OBJECT_GET if choice % 4 == 0 => 0,
        OBJECT_GET => BODIES_AT + pick % 8 * 0x600,
        USER_INDEX if choice % 5 == 0 => u32::MAX,
        USER_INDEX => pick % 4,
        WEAPON_SLOT => [u32::MAX, 0, 1][pick as usize % 3],
        PERSPECTIVE => u32::from(choice % 4 == 0),
        CHARACTER => pick % 4,
        RENDER_MARKERS => pick % 4,
        FIND_NODE if choice % 4 == 0 => u32::MAX,
        FIND_NODE => pick % 4,
        GRAPH_FIND if choice % 4 == 0 => 0,
        GRAPH_SOUND => VECTOR,
        SOUND_INDEX if choice % 4 == 0 => choice | 0xffff,
        _ => choice,
    };
    if !matches!(target, MULTIPLY | UP_VECTOR | CHARACTER) {
        cpu.ecx = 0xdddd;
        cpu.edx = 0xeeee;
    }
    cpu.eflags = 0x246;
    writes
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        MULTIPLY | OBJECT_GET | OBJECT_MOTION | NODE_MATRICES | GRAPH_SELECT | WEAPON_SLOT
        | USER_INDEX | CAMERA_FOR_UNIT => 4,
        GRAPH_FIND | NEW_UNIT | HAND_IK => 8,
        NOTIFY_EFFECTS | OBJECT_MARKERS => 0x0c,
        APPLY_IK | MARKERS => 0x10,
        BUILD_MODEL | REMAP => 0x14,
        RENDER_MARKERS => 0x20,
        DETACH => 4,
        _ => 0,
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

/// Followable data for every body's walk, over noise.
fn world(rng: &mut Rng) -> Writes {
    let mut w = Writes::default();
    for (global, value) in [
        (WEAPONS, FIRST_PERSON),
        (TAGS, TAG_TABLE),
        (OBJECTS, OBJECT_POOL),
        (PLAYERS, PLAYER_POOL),
        (SCENARIO_GLOBALS, SCENARIO),
        (GAME_OPTIONS, OPTIONS),
        (FORWARD, VECTOR),
        (IDENTITY, VECTOR2),
    ] {
        w.d(global, value);
    }
    w.d(FIRST_PERSON_OFF, pick(rng, [0, 0, 0, 1, 0xff]));
    w.d(RENDER_USER, rng.below(4));
    w.d(CAMERA_DEPTH, float(rng));
    w.d(HAND_SCALE, float(rng));
    w.d(OPTIONS + 8, pick(rng, [0, 1, 1, 2]));
    w.d(OBJECT_POOL + 0x44, HEADERS);
    w.d(PLAYER_POOL + 0x44, PLAYER_DATA);
    for user in 0..4 {
        let at = FIRST_PERSON + user * USER;
        w.d(at + 4, maybe(rng, 8));
        w.d(at + 8, pick(rng, [0, 1, 2, 3, u32::MAX, 9]));
        for slot in 0..2 {
            let slot = at + 0x0c + slot * SLOT;
            w.b(slot, pick(rng, [0, 1, 1, 3, 5, 7]));
            w.d(slot + 4, maybe(rng, 8));
        }
    }
    for i in 0..8 {
        let body = BODIES_AT + i * 0x600;
        w.d(HEADERS + i * 12 + 8, body);
        w.d(body, handle(rng, 8));
        w.d(body + 0x14, maybe(rng, 8));
        w.d(body + 0x13c, maybe(rng, 8));
        w.d(body + 0x154, maybe(rng, 8));
        w.h(body + 0x1fc, rng.below(4));
        w.h(body + 0x33e, 0x400);
        w.b(body + 0x480, rng.below(2));
        w.b(body + 0x481, rng.below(3));
        for offset in [0x168, 0x16c, 0x170] {
            w.d(body + offset, float(rng));
        }
        w.b(
            PLAYER_DATA + i * 0x21c + 0x88,
            pick(rng, [0, 1, 2, 3, 4, 0xff]),
        );

        let definition = DEFINITIONS + i * 0x400;
        w.d(TAG_TABLE + i * 16 + 8, definition);
        w.d(definition + 4, maybe(rng, 8));
        w.d(definition + 0x38, maybe(rng, 8));
        w.d(definition + 0x44, rng.below(2));
        w.d(definition + 0x48, pick(rng, [0, 1, 2, 2, 4]));
        w.d(definition + 0x5c, NODES);
        w.d(definition + 0x70, pick(rng, [0, 0x3f80_0000, 0x4000_0000]));
        w.d(definition + 0x1cc, SEATS);
        w.d(definition + 0x2a8, 4);
        w.d(definition + 0x2ac, CHARACTERS);
    }
    for i in 0..4 {
        w.d(CHARACTERS + i * 16 + 4, maybe(rng, 8));
        w.d(CHARACTERS + i * 16 + 0x0c, maybe(rng, 8));
        w.d(SEATS + i * 0xb0, pick(rng, [0, 0x80, 0xff, 0x7f]));
        w.d(SCENARIO_CHARACTERS + i * 0xbc + 4, maybe(rng, 8));
        w.d(SCENARIO_CHARACTERS + i * 0xbc + 0x0c, maybe(rng, 8));
    }
    w.d(SCENARIO + 0x138, 4);
    w.d(SCENARIO + 0x13c, SCENARIO_CHARACTERS);
    for i in 0..8 {
        w.d(NODES + i * 12 + 4, pick(rng, [0, 1, 1, u32::MAX]));
        w.d(NODES + i * 12 + 8, CHAINS + i * 0x40);
        w.b(CHAINS + i * 0x40 + 2, rng.below(8));
    }
    for i in 0..16 {
        w.d(TABLE + i * 4, pick(rng, [u32::MAX, 0, 1, 2, 3]));
        w.d(VECTOR + i * 4, float(rng));
    }
    w
}

/// The registers and stack arguments each body takes.
fn arguments(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi, words: &mut Writes) -> [u32; 5] {
    let mut args = [rng.next_u64() as u32; 5];
    let user = rng.below(4);
    let weapon = maybe(rng, 8);
    // Often the weapon a slot already holds.
    if rng.below(2) == 0 {
        words.d(
            FIRST_PERSON + user * USER + 0x10 + rng.below(2) * SLOT,
            weapon,
        );
    }
    match entry {
        0x165e9f => {
            cpu.ecx = pick(rng, [0, 1, 3, 0x40, 0x41, u32::MAX]);
            cpu.edx = SOURCE;
            args[2] = pick(rng, [0, VECTOR]);
            args[3] = pick(rng, [0, VECTOR2]);
            args[4] = OUT;
        }
        0x165f16 => {
            let unit = handle(rng, 8);
            if rng.below(4) != 0 {
                words.d(FIRST_PERSON + user * USER + 4, unit);
            }
            let user = if rng.below(8) == 0 { u32::MAX } else { user };
            args = [user, unit, pick(rng, [0, 1, 2, 4]), OUT, 0];
        }
        0x166283 | 0x16658d => {
            cpu.ecx = if rng.below(6) == 0 { u32::MAX } else { user };
            args[0] = weapon;
        }
        0x1662c1 => {
            args[1] = pick(rng, NAMES);
            args[2] = OUT;
            args[3] = 0x40;
        }
        0x1664a5 => {
            cpu.eax = user;
            args[1] = rng.below(4);
        }
        0x1664da => {
            cpu.ecx = user;
            args[1] = rng.below(4);
            args[2] = OUT;
        }
        0x166cb0 => {
            cpu.eax = user;
            cpu.ecx = rng.below(2);
        }
        0x16834a => {
            cpu.eax = rng.below(2);
            cpu.edi = weapon;
            args[0] = user;
        }
        0x168395 => {
            cpu.eax = handle(rng, 8);
            args = [
                pick(rng, [0, VECTOR]),
                OUT,
                pick(rng, [0, 1, 2, 8, u32::MAX]),
                SOURCE,
                TABLE,
            ];
        }
        0x168470 => {
            cpu.ecx = handle(rng, 8);
            args[1] = pick(rng, [0, OUT]);
        }
        0x168644 => {
            cpu.eax = user;
            args[0] = OUT;
            args[1] = OUT + 0x800;
        }
        0x23bc90 => {
            cpu.ecx = handle(rng, 8);
            args[0] = OUT;
            args[1] = OUT + 0x20;
        }
        0x23bd70 => {
            cpu.ecx = maybe(rng, 8);
            cpu.eax = VECTOR;
            args[0] = OUT;
        }
        0x23c0e0 => {
            cpu.ecx = handle(rng, 8);
            cpu.eax = OUT;
        }
        _ => {}
    }
    args
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_body_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x165f16);
    // A quarter of the noise is zero, so unset words occur.
    for (start, len) in [(WORLD, WORLD_LEN), (STACK, STACK_LEN)] {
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
        mem.map_zeroed(0x0b_0000, 0x1f_0000, Permissions::RX)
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
        let callees: Vec<u32> = targets().filter(|&target| target != entry).collect();
        for &target in &callees {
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

        for round in 0..512 {
            for (start, len) in REGIONS {
                let pages = start as usize..(start + len) as usize;
                ram.bytes[pages.clone()].copy_from_slice(&pristine[pages]);
            }
            calls.lock().unwrap().clear();
            seed.store(round, Ordering::Relaxed);
            // The string copies also run down.
            let down = matches!(entry, 0x165e9f | 0x168395) && round % 9 == 0;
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
                eflags: if down { 0xed7 } else { 0xad7 },
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                ..CpuAbi::default()
            };
            let mut words = world(&mut rng);
            let args = arguments(entry, &mut rng, &mut cpu, &mut words);
            words.d(SP, HARNESS_EXIT);
            for (i, arg) in (0..).zip(args) {
                words.d(SP + 4 + i * 4, arg);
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
            while state.eip != HARNESS_EXIT {
                let mut oracle = lifted::cpu::to_interp(&state);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 200_000, |c| {
                    c.eip == HARNESS_EXIT || callees.contains(&c.eip)
                })
                .unwrap();
                state = lifted::cpu::from_interp(&oracle);
                let target = state.eip;
                if target == HARNESS_EXIT {
                    break;
                }
                assert!(
                    callees.contains(&target),
                    "{entry:#x} round {round}: stopped at {target:#x}"
                );
                assert!(expected.len() < 256, "{entry:#x} round {round}: runaway");
                let resume = ram.read_u32(state.esp).unwrap();
                expected.push(state);
                for (at, value) in callee(target, &mut state, round, expected.len()) {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                state.esp += 4 + pop_bytes(target);
                state.eip = resume;
            }

            let result = Runner { max_transfers: 256 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{entry:#x} round {round}: {result:?}"
            );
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
    }
}
