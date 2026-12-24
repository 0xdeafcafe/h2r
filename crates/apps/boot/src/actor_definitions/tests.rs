use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

/// Retail's constants, globals and data array pointers.
const GLOBALS: u32 = 0x44_0000;
const GLOBALS_LEN: u32 = 0x0d_0000;
const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x2_0000;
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
const SWARM_POOL: u32 = WORLD + 0x200;
const OBJECT_POOL: u32 = WORLD + 0x300;
const HEADERS: u32 = WORLD + 0x400;
const STRUCTURE: u32 = WORLD + 0x500;
const VECTORS: u32 = WORLD + 0x600;
const ITERATOR: u32 = WORLD + 0x700;
const POINT: u32 = WORLD + 0x800;
const STATE: u32 = WORLD + 0x900;
const SWARM_DATA: u32 = WORLD + 0xa00;
const DEFINITIONS: u32 = WORLD + 0x1000;
const ELEMENTS: u32 = WORLD + 0x2000;
const COMBAT: u32 = WORLD + 0x4000;
const ACTOR_DATA: u32 = WORLD + 0x5000;
const OBJECT_BODIES: u32 = WORLD + 0x8000;

const TAG_COUNT: u32 = 4;
const ACTOR_COUNT: u32 = 4;
const SWARM_COUNT: u32 = 4;
const OBJECT_COUNT: u32 = 8;
const BODY_LEN: u32 = 0x400;
/// Where a body's creature component sits.
const COMPONENT: u32 = 0x200;

/// The group's own bodies that others in it call.
const INNER: [u32; 4] = [
    WEAPON_PROPERTIES,
    GRENADE_PROPERTIES,
    DETACH,
    FREEZE_CREATURE,
];

/// Offsets of the tag blocks the bodies read.
const BLOCKS: [u32; 18] = [
    0x3c, 0x44, 0x4c, 0x5c, 0x64, 0x6c, 0x74, 0x7c, 0x8c, 0x94, 0x9c, 0xa4, 0xbc, 0xc4, 0xcc, 0xd4,
    0xdc, 0xe4,
];

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 36);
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
    match rng.below(12) {
        0 => rng.next_u64() as u32,
        1 => f32::NAN.to_bits(),
        _ => ((rng.below(64) as f32 - 32.0) * 0.25).to_bits(),
    }
}

/// A callee, the same on both sides: the words it writes, and its registers.
fn callee(target: u32, cpu: &mut CpuAbi, round: u32, call: usize) -> Vec<(u32, u32)> {
    let choice = mix(round, call);
    let mut writes = vec![];
    cpu.eax = match target {
        ITERATE_OBJECTS if choice % 3 == 0 || call > 6 => 0,
        ITERATE_OBJECTS => OBJECT_BODIES + (choice >> 8) % OBJECT_COUNT * BODY_LEN,
        COMBAT_PROPERTIES if choice % 3 == 0 => 0,
        COMBAT_PROPERTIES => COMBAT + (choice >> 8) % 4 * 0x100,
        ACTOR_WEAPON if choice % 3 == 0 => u32::MAX,
        ACTOR_WEAPON => (choice >> 8) % OBJECT_COUNT,
        _ => choice,
    };
    if target == OBJECT_POSITION {
        for axis in 0..3 {
            let value = ((mix(round, call + 100 + axis) % 64) as f32 - 32.0) * 0.5;
            writes.push((cpu.esi + 4 * axis as u32, value.to_bits()));
        }
    }
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    writes
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        ITERATE_OBJECTS | SENSE_FROM | WEAPON_PROPERTIES | GRENADE_PROPERTIES => 4,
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

/// Followable data. Tag parents and creature links only go forward, so no
/// walk cycles. With `all_creatures`, every object has a creature component,
/// as retail requires of the bodies that don't test for one.
fn world(rng: &mut Rng, all_creatures: bool) -> Writes {
    let mut w = Writes::default();
    for (global, value) in [
        (TAGS, TAG_POOL),
        (ACTORS, ACTOR_POOL),
        (SWARMS, SWARM_POOL),
        (OBJECTS, OBJECT_POOL),
        (SCENARIO_STRUCTURE, STRUCTURE),
        (ZERO_VECTOR, VECTORS),
        (0x46_87a8, VECTORS + 0x10),
        (0x46_87b0, VECTORS + 0x20),
    ] {
        w.d(global, value);
    }
    for offset in (0..0x30).step_by(4) {
        w.d(VECTORS + offset, float(rng));
    }
    w.d(ACTOR_POOL + 0x44, ACTOR_DATA);
    w.d(SWARM_POOL + 0x44, SWARM_DATA);
    w.d(OBJECT_POOL + 0x44, HEADERS);
    w.b(STRUCTURE + 1, rng.below(2));

    for tag in 0..TAG_COUNT {
        let at = DEFINITIONS + tag * 0x100;
        w.d(TAG_POOL + tag * 16 + 8, at);
        for block in BLOCKS {
            w.d(at + block, pick(rng, [0, 0, 1, 2, 3, 4, u32::MAX]));
            w.d(at + block + 4, ELEMENTS + tag * 0x400);
        }
        let parent = if tag + 1 == TAG_COUNT || rng.below(4) == 0 {
            u32::MAX
        } else {
            tag + 1 + rng.below(TAG_COUNT - tag - 1)
        };
        w.d(at + 8, parent);
        for word in 0..0x100 {
            w.d(ELEMENTS + tag * 0x400 + word * 4, rng.below(4));
        }
    }
    for combat in 0..4 {
        let at = COMBAT + combat * 0x100;
        w.h(at + 0x24, pick(rng, [0, 1, 3, 9, 0xffff]));
        for select in 0x28..0x33 {
            w.b(at + select, pick(rng, [0, 0, 1, 2, 5, 0x80, 0xff]));
        }
    }
    for actor in 0..ACTOR_COUNT {
        let at = ACTOR_DATA + actor * 0x888;
        w.d(at + 0x18, maybe(rng, OBJECT_COUNT));
        w.d(at + 0x1c, maybe(rng, SWARM_COUNT));
        w.d(at + 0x54, maybe(rng, TAG_COUNT));
        w.h(at + 0x86, pick(rng, [0, 1, 2, 4, 5, 0xffff]));
        w.d(at + 0x26c, pick(rng, [u32::MAX, 0, 7]));
    }
    for swarm in 0..SWARM_COUNT {
        let at = SWARM_DATA + swarm * 0x34;
        w.d(at + 4, maybe(rng, ACTOR_COUNT));
        w.h(at + 0x14, pick(rng, [0, 3, 0x7fff, 0xffff]));
        w.d(at + 0x18, maybe(rng, OBJECT_COUNT));
    }
    for object in 0..OBJECT_COUNT {
        let at = OBJECT_BODIES + object * BODY_LEN;
        w.d(HEADERS + object * 12 + 8, at);
        w.d(at, rng.next_u64() as u32);
        w.d(at + 0x14, pick(rng, [u32::MAX, 0, 3]));
        let other = !all_creatures && rng.below(4) == 0;
        w.d(at + 0x134, u32::from(other));
        w.h(at + 0x13a, COMPONENT);
        let state = at + COMPONENT;
        w.d(state, rng.below(4));
        w.d(state + 8, pick(rng, [u32::MAX, u32::MAX, 1]));
        let next = if object + 1 == OBJECT_COUNT || rng.below(3) == 0 {
            u32::MAX
        } else {
            object + 1 + rng.below(OBJECT_COUNT - object - 1)
        };
        w.d(state + 0x0c, next);
        w.d(state + 0x10, rng.below(3));
        for axis in 0..3 {
            w.d(state + 0x14 + axis * 4, float(rng));
        }
        w.b(state + 0x3c, pick(rng, [0, 1, 0x7f, 0xff]));
        w.d(state + 0x50, rng.below(3));
    }
    for offset in (0..0x20).step_by(4) {
        w.d(POINT + offset, float(rng));
    }
    w.d(ITERATOR, maybe(rng, OBJECT_COUNT));
    w
}

/// The registers and stack arguments each body takes.
fn arguments(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi) -> [u32; 2] {
    let mut args = [rng.below(4), rng.below(4)];
    match entry {
        0x1e49d0..=0x1e4b10 | 0x1e53e0 => cpu.ecx = maybe(rng, TAG_COUNT),
        0x1e4b50..=0x1e5030 => cpu.ebx = handle(rng, ACTOR_COUNT),
        0x1e51a0 | 0x28e160 => cpu.eax = handle(rng, ACTOR_COUNT),
        0x1e5240 => cpu.esi = handle(rng, ACTOR_COUNT),
        0x1e5280 | 0x1e5300 | 0x1e5380 | 0x1e5450 => cpu.ecx = handle(rng, ACTOR_COUNT),
        0x28da50 => cpu.eax = STATE,
        0x28e090 => args = [handle(rng, ACTOR_COUNT), handle(rng, SWARM_COUNT)],
        0x28e320 => {
            cpu.ebx = handle(rng, SWARM_COUNT);
            cpu.edi = handle(rng, OBJECT_COUNT);
        }
        0x28f890 => {
            cpu.eax = handle(rng, OBJECT_COUNT);
            cpu.edi = STATE;
        }
        0x28fa60 => {
            cpu.eax = handle(rng, SWARM_COUNT);
            cpu.ecx = POINT;
        }
        0x28fb50 => {
            cpu.ecx = handle(rng, SWARM_COUNT);
            args = [POINT, maybe(rng, OBJECT_COUNT)];
        }
        0x28ff90 => cpu.eax = handle(rng, OBJECT_COUNT),
        0x290bf0 | 0x28fd90 | 0x28e2b0 | 0x28f8d0 | 0x290040 => {
            cpu.eax = handle(rng, SWARM_COUNT);
            cpu.esi = rng.below(3);
        }
        0x290c50 => cpu.eax = ITERATOR,
        0x290c80 => cpu.edx = ITERATOR,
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
    let mut rng = Rng(0x1e49d0);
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
        for target in targets().chain(INNER).filter(|&target| target != entry) {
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
        let all_creatures = matches!(entry, 0x28f8d0 | 0x28fa60 | 0x28fb50);

        for round in 0..512 {
            ram.bytes.copy_from_slice(&pristine);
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
                // The string instructions run both ways.
                eflags: if round % 7 == 0 { 0xed7 } else { 0xad7 },
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                ..CpuAbi::default()
            };
            let mut words = world(&mut rng, all_creatures);
            let args = arguments(entry, &mut rng, &mut cpu);
            words.d(SP, HARNESS_EXIT);
            for (slot, arg) in args.into_iter().enumerate() {
                words.d(SP + 4 + slot as u32 * 4, arg);
            }
            for (at, bytes) in words.0 {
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
                state.eip = target;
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
                let want = &ram.bytes[start as usize..(start + len) as usize];
                let label = format!("{entry:#x} round {round}");
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &label);
            }
        }
    }
}
