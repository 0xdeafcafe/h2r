use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

/// Retail's constants, globals and data array pointers.
const GLOBALS: u32 = 0x43_0000;
const GLOBALS_LEN: u32 = 0x0f_0000;
const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x1_0000;
const STACK: u32 = 0x62_0000;
const STACK_LEN: u32 = 0x1000;
const SIZE: u32 = STACK + STACK_LEN;
const SP: u32 = STACK + 0x800;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_LEN),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
];

const TAG_POOL: u32 = WORLD;
const ACTOR_POOL: u32 = WORLD + 0x100;
const OBJECT_POOL: u32 = WORLD + 0x200;
const SQUAD_POOL: u32 = WORLD + 0x300;
const CLUMP_POOL: u32 = WORLD + 0x400;
const SCENARIO_AT: u32 = WORLD + 0x500;
const HEADERS: u32 = WORLD + 0x800;
const ORDERS: u32 = WORLD + 0x900;
const SQUAD_DATA: u32 = WORLD + 0xb00;
const CLUMP_DATA: u32 = WORLD + 0xf00;
const STYLE_WORDS: u32 = WORLD + 0x1200;
const VEC: u32 = WORLD + 0x1300;
const VEC2: u32 = WORLD + 0x1320;
const OUT: u32 = WORLD + 0x1340;
const FLAG: u32 = WORLD + 0x1360;
const PROPERTIES: u32 = WORLD + 0x1400;
const DEFINITIONS: u32 = WORLD + 0x2000;
const ACTOR_DATA: u32 = WORLD + 0x4000;
const OBJECT_BODIES: u32 = WORLD + 0x7000;

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 12);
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

/// A datum handle below `count`, its salt ignored by every body.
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
        _ => ((rng.below(32) as f32 - 16.0) * 0.25).to_bits(),
    }
}

/// A callee, the same on both sides: the words it writes, and its registers.
fn callee(target: u32, cpu: &mut CpuAbi, round: u32, call: usize) -> Vec<(u32, u32)> {
    let choice = mix(round, call);
    let small = |n: usize| (((mix(round, call + n) % 32) as f32 - 16.0) * 0.25).to_bits();
    let vector = |at: u32| -> Vec<(u32, u32)> {
        (0..3)
            .map(|i| (at + 4 * i, small(100 + i as usize)))
            .collect()
    };
    let block = (choice >> 8) % 4;
    let mut writes = vec![];
    match target {
        MOVEMENT_PROPERTIES | VEHICLE_PROPERTIES => {
            cpu.eax = if choice % 4 == 0 {
                0
            } else {
                PROPERTIES + block * 0x100
            };
        }
        ORDERS_STYLE => {
            cpu.eax = if choice % 3 == 0 {
                0
            } else {
                DEFINITIONS + block * 0x300
            };
        }
        JUMP_VELOCITY => {
            cpu.eax = choice;
            cpu.xmm[0] = u128::from(small(100)).to_le_bytes();
        }
        POINT_POSITION | VECTOR_BETWEEN => writes = vector(cpu.eax),
        VECTOR_FROM => {
            writes = vector(cpu.edi);
            cpu.eax = choice;
        }
        TRANSFORM_POINT => {
            if choice & 1 != 0 {
                writes = vector(cpu.edi);
            }
            cpu.eax = choice;
        }
        _ => unreachable!("{target:#x}"),
    }
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    writes
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        TRANSFORM_POINT | VEHICLE_PROPERTIES => 4,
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

/// Followable data for every body's walk.
fn world(rng: &mut Rng) -> Writes {
    let mut w = Writes::default();
    for (global, value) in [
        (TAGS, TAG_POOL),
        (ACTORS, ACTOR_POOL),
        (OBJECTS, OBJECT_POOL),
        (SQUADS, SQUAD_POOL),
        (CLUMPS, CLUMP_POOL),
        (SCENARIO, SCENARIO_AT),
    ] {
        w.d(global, value);
    }
    w.d(ACTOR_POOL + 0x44, ACTOR_DATA);
    w.d(OBJECT_POOL + 0x44, HEADERS);
    w.d(SQUAD_POOL + 0x44, SQUAD_DATA);
    w.d(CLUMP_POOL + 0x44, CLUMP_DATA);
    w.d(SCENARIO_AT + 0x244, ORDERS);

    for tag in 0..8 {
        let at = DEFINITIONS + tag * 0x300;
        w.d(TAG_POOL + tag * 16 + 8, if tag == 7 { 0 } else { at });
        w.d(at + 0x20, maybe(rng, 8));
        w.d(at + 0x4c, pick(rng, [0, 1, 1, u32::MAX]));
        w.d(at + 0x50, STYLE_WORDS + tag * 4);
        w.d(at + 0x1f8, float(rng));
        w.d(STYLE_WORDS + tag * 4, rng.next_u64() as u32);
    }
    for i in 0..4 {
        let squad = SQUAD_DATA + i * 0xd4;
        w.b(squad + 0x86, rng.below(2));
        w.d(squad + 0x88, handle(rng, 4));
        w.h(
            CLUMP_DATA + i * 0x98 + 0x2a,
            pick(rng, [0xffff, 0, 1, 2, 3]),
        );
        let orders = ORDERS + i * 0x7c;
        w.d(orders + 0x6c, pick(rng, [0, 1, u32::MAX]));
        w.d(orders + 0x70, STYLE_WORDS + i * 4);
        let properties = PROPERTIES + i * 0x100;
        for offset in [0x10, 0x12, 0x14, 0x16, 0xb0] {
            w.h(properties + offset, rng.next_u64() as u32);
        }
        w.h(properties + 0x1a, pick(rng, [0, 1, 5, 6, 7, 9, 0x8000]));
        w.d(properties + 0x1c, float(rng));
    }
    for object in 0..8 {
        let at = OBJECT_BODIES + object * 0x400;
        w.d(HEADERS + object * 12 + 8, at);
        w.d(at, handle(rng, 4));
        w.b(at + 0xaa, rng.below(3));
        for offset in [0x88, 0x8c, 0x90] {
            w.d(at + offset, float(rng));
        }
    }
    for i in 0..4 {
        let at = ACTOR_DATA + i * 0x888;
        let unit = maybe(rng, 8);
        w.d(at + 0x18, handle(rng, 8));
        w.d(at + 0x26c, unit);
        w.b(at + 0x266, u32::from(unit != u32::MAX && rng.below(2) == 0));
        w.d(at + 0x30, maybe(rng, 4));
        w.d(at + 0x54, handle(rng, 4));
        w.d(at + 0x858, maybe(rng, 4));
        for offset in [0x238, 0x23c, 0x240, 0x4ec, 0x4f0, 0x4f4] {
            w.d(at + offset, float(rng));
        }
        w.h(at + 0x4f8, pick(rng, [0xffff, 0]));
        w.b(at + 0x4ae, rng.below(2));
        w.h(at + 0x504, pick(rng, [0, 1, 1, 2, 3]));
        w.h(at + 0x508, pick(rng, [0, 0x0f, 0x7fff, 0xffff]));
        w.b(at + 0x50c, pick(rng, [0, 1, 1, 1]));
        let step = pick(rng, [0xff, 0, 1, 2, 3]);
        let count = if rng.below(2) == 0 {
            (step + 1) & 0xff
        } else {
            rng.below(6)
        };
        w.b(at + 0x53a, step);
        w.b(at + 0x539, count);
        // The steps from `+0x548`, 0x1c bytes each, one before included.
        for slot in 0..8 {
            let point = at + 0x52c + slot * 0x1c;
            for offset in [0, 4, 8] {
                w.d(point + offset, float(rng));
            }
            w.h(point + 0x0c, pick(rng, [0xffff, 0, 1]));
        }
        w.h(at + 0x61e, rng.next_u64() as u32);
        w.b(at + 0x622, rng.below(2));
        for offset in [0x624, 0x628, 0x62c, 0x630] {
            w.d(at + offset, float(rng));
        }
    }
    for offset in (0..0x40).step_by(4) {
        w.d(VEC + offset, float(rng));
    }
    w
}

/// The registers and stack arguments each body takes.
fn arguments(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi) -> [u32; 2] {
    let actor = handle(rng, 4);
    cpu.eax = actor;
    let mut args = [rng.next_u64() as u32, rng.next_u64() as u32];
    match entry {
        0x1f3230 => args[0] = (rng.below(32) as f32 * 0.5).to_bits(),
        0x1f34b0 => {
            cpu.edx = VEC;
            cpu.esi = VEC2;
            args[0] = float(rng);
        }
        0x1f5560 => cpu.ecx = VEC,
        0x1f8050 => cpu.edi = pick(rng, [0, FLAG]),
        0x1f8660 => cpu.ecx = actor,
        0x1f9240 => {
            cpu.eax = rng.next_u64() as u32;
            cpu.edi = OUT;
            args[0] = actor;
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
    let mut rng = Rng(0x1f3230);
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
        mem.map_zeroed(0x1e_0000, 0x0a_0000, Permissions::RX)
            .unwrap();
        for (start, len) in REGIONS {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for target in targets() {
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
                ecx: rng.next_u64() as u32,
                edx: rng.next_u64() as u32,
                ebx: rng.next_u64() as u32,
                esi: rng.next_u64() as u32,
                edi: rng.next_u64() as u32,
                ebp: 0x6666,
                eflags: 0xad7,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                ..CpuAbi::default()
            };
            let mut words = world(&mut rng);
            let args = arguments(entry, &mut rng, &mut cpu);
            words.d(SP, HARNESS_EXIT);
            for (slot, arg) in args.into_iter().enumerate() {
                words.d(SP + 4 + slot as u32 * 4, arg);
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
            loop {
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
                assert!(expected.len() < 128, "{entry:#x} round {round}: runaway");
                state.eip = target;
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
