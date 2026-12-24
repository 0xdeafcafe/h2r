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
/// Where the object header of handle `-1` (slot `0xffff`) falls: retail reads
/// it unguarded for an actor without a unit (`1e3920`, `1e4650`).
const NULL_SLOT: u32 = HEADERS + 0xffff * 12 + 8;
const NULL_PAGE: u32 = NULL_SLOT & !0xfff;
const NULL_PAGE_LEN: u32 = 0x1000;
const SIZE: u32 = NULL_PAGE + NULL_PAGE_LEN;
const SP: u32 = STACK + 0x800;
const REGIONS: [(u32, u32); 4] = [
    (GLOBALS, GLOBALS_LEN),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
    (NULL_PAGE, NULL_PAGE_LEN),
];

const TAG_POOL: u32 = WORLD;
const ACTOR_POOL: u32 = WORLD + 0x100;
const SWARM_POOL: u32 = WORLD + 0x200;
const OBJECT_POOL: u32 = WORLD + 0x300;
const REFERENCE_POOL: u32 = WORLD + 0x400;
const OBSERVATION_POOL: u32 = WORLD + 0x500;
const PROP_POOL: u32 = WORLD + 0x600;
const STRUCTURE: u32 = WORLD + 0x700;
const TIME: u32 = WORLD + 0x710;
const SEED: u32 = WORLD + 0x720;
const HEADERS: u32 = WORLD + 0x800;
const SWARM_DATA: u32 = WORLD + 0x900;
const REFERENCE_DATA: u32 = WORLD + 0xa00;
const OBSERVATION_DATA: u32 = WORLD + 0xb00;
const PROP_DATA: u32 = WORLD + 0x1000;
const ARRAY: u32 = WORLD + 0x1600;
const ITERATOR: u32 = WORLD + 0x1700;
const BITS: u32 = WORLD + 0x1800;
const OUT: u32 = WORLD + 0x1900;
const VECTOR: u32 = WORLD + 0x1a00;
const VECTOR2: u32 = WORLD + 0x1a20;
const CLASSED: u32 = WORLD + 0x1b00;
const PROPERTIES: u32 = WORLD + 0x2000;
const VARIANTS: u32 = WORLD + 0x2400;
const DEFINITIONS: u32 = WORLD + 0x3000;
const ELEMENTS: u32 = WORLD + 0x4000;
const ACTOR_DATA: u32 = WORLD + 0x5000;
const OBJECT_BODIES: u32 = WORLD + 0x8000;
/// The body behind that header, past the eight real ones.
const NULL_BODY: u32 = OBJECT_BODIES + 8 * 0x400;

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 22);
    assert!(
        BODIES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
}

#[test]
fn parent_cycles_yield_without_replaying_the_prologue() {
    let mut m = Guest::new();
    m.map_zeroed(WORLD, WORLD_LEN, Permissions::RW).unwrap();
    m.set_u32(HEADERS + 8, OBJECT_BODIES).unwrap();
    m.set_u32(OBJECT_BODIES + 0x14, 0).unwrap();
    for pc in [0x1e14b2, 0x1e3ab0, 0x2640f1] {
        let body = BODIES.iter().find(|b| b.resumes.contains(&pc)).unwrap();
        let mut c = CpuAbi {
            edx: HEADERS,
            esp: SP,
            ..CpuAbi::default()
        };
        assert_eq!(
            (body.resume)(pc, &mut c, &mut m).unwrap(),
            TransferAbi::resume(pc)
        );
        assert_eq!((c.esp, c.eax, c.ecx, c.edx), (SP, 0, 0, HEADERS));
    }
}

#[test]
fn wrapped_region_count_yields_with_the_next_index() {
    let mut m = Guest::new();
    m.map_zeroed(WORLD, WORLD_LEN, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        esi: WORLD,
        esp: SP,
        edx: u32::MAX >> 3,
        ..CpuAbi::default()
    };
    assert_eq!(
        scan_regions(0x265230, &mut c, &mut m).unwrap(),
        TransferAbi::resume(0x265230)
    );
    assert_eq!((c.esp, c.edi, c.ecx), (SP, 4096, 4096));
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

/// None, or a handle after `index`, so that no chain cycles.
fn later(rng: &mut Rng, index: u32, count: u32) -> u32 {
    if index + 1 == count || rng.below(3) == 0 {
        u32::MAX
    } else {
        (rng.below(3) << 16) | (index + 1 + rng.below(count - index - 1))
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
fn callee(target: u32, cpu: &mut CpuAbi, round: u32, call: usize) -> Vec<(u32, u32)> {
    let choice = mix(round, call);
    let block = PROPERTIES + (choice >> 8) % 4 * 0x100;
    let vector = |at: u32| -> Vec<(u32, u32)> {
        (0..3)
            .map(|i| {
                let value = ((mix(round, call + 100 + i as usize) % 32) as f32 - 16.0) * 0.25;
                (at + 4 * i, value.to_bits())
            })
            .collect()
    };
    let mut writes = vec![];
    cpu.eax = match target {
        OBJECT_POSITION | CREATURE_HEAD => {
            writes = vector(cpu.esi);
            choice
        }
        OBJECT_MOTION => {
            writes = vector(cpu.ecx);
            choice
        }
        OBJECT_ORIENTATION => {
            writes = vector(cpu.ebx + 0x60);
            choice
        }
        ROOT_OBJECT => (choice >> 8) % 8,
        UNIT_BUSY if choice % 2 == 0 => choice | 0xffff,
        WEAPON if choice % 3 == 0 => u32::MAX,
        WEAPON => (choice >> 8) % 8,
        ITERATOR_NEXT if choice % 4 == 0 || call > 6 => 0,
        ITERATOR_NEXT => ACTOR_DATA + (choice >> 8) % 4 * 0x888,
        MOVEMENT_PROPERTIES | VEHICLE_PROPERTIES | PROP_GET if choice % 3 == 0 => 0,
        MOVEMENT_PROPERTIES | VEHICLE_PROPERTIES | PROP_GET => block,
        _ => choice,
    };
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    writes
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        SET_CAMO => 8,
        OBJECT_ORIENTATION => 0x0c,
        OBJECT_MOTION | VEHICLE_PROPERTIES | ENTER_COMBAT | SWARM_SENSE => 4,
        _ => 0,
    }
}

/// The bodies that leave by a jump rather than a call or return.
fn tail(entry: u32) -> Option<u32> {
    match entry {
        0x2675b0 => Some(IS_MAJORLY_SCARY),
        0x267680 | 0x2676d0 => Some(HAS_SCARY_WEAPON),
        _ => None,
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

/// Followable data for every body's walk; `tag` the variant query's tag.
fn world(rng: &mut Rng, tag: u32) -> Writes {
    let mut w = Writes::default();
    for (global, value) in [
        (TAGS, TAG_POOL),
        (ACTORS, ACTOR_POOL),
        (SWARMS, SWARM_POOL),
        (OBJECTS, OBJECT_POOL),
        (REFERENCES, REFERENCE_POOL),
        (OBSERVATIONS, OBSERVATION_POOL),
        (PROPS, PROP_POOL),
        (SCENARIO_STRUCTURE, STRUCTURE),
        (GAME_TIME, TIME),
        (RANDOM_SEED, SEED),
    ] {
        w.d(global, value);
    }
    w.d(ACTOR_PROPS, rng.next_u64() as u32);
    for (pool, data) in [
        (ACTOR_POOL, ACTOR_DATA),
        (SWARM_POOL, SWARM_DATA),
        (OBJECT_POOL, HEADERS),
        (REFERENCE_POOL, REFERENCE_DATA),
        (OBSERVATION_POOL, OBSERVATION_DATA),
        (PROP_POOL, PROP_DATA),
    ] {
        w.d(pool + 0x44, data);
    }
    w.b(STRUCTURE + 1, pick(rng, [0, 1, 1, 1]));
    w.h(TIME + 2, pick(rng, [30, 60]));
    w.d(SEED, rng.next_u64() as u32);
    w.d(NULL_SLOT, NULL_BODY);

    for def in 0..8 {
        let at = DEFINITIONS + def * 0x200;
        let variants = VARIANTS + def * 0x30;
        w.d(TAG_POOL + def * 16 + 8, at);
        w.d(at + 0x2c, pick(rng, [0, 1, 2, 3, 4, 4, u32::MAX]));
        w.d(at + 0x30, variants);
        w.b(at + 0x12f, rng.below(2));
        for i in 0..4 {
            w.d(variants + i * 12, pick(rng, [0, 5, 6, 7]));
            w.h(
                variants + i * 12 + 4,
                pick(rng, [0, 1, 2, 3, 0x3f, 0x40, 0xffff]),
            );
        }
    }
    for i in 0..4 {
        let swarm = SWARM_DATA + i * 0x34;
        w.d(swarm + 0x18, maybe(rng, 8));
        let reference = REFERENCE_DATA + i * 0x3c;
        w.d(reference + 0x08, handle(rng, 4));
        w.d(reference + 0x14, maybe(rng, 4));
        w.d(reference + 0x20, handle(rng, 8));
        w.d(reference + 0x2c, later(rng, i, 4));
        w.d(OBSERVATION_DATA + i * 0xc4 + 0x1c, maybe(rng, 4));
        let properties = PROPERTIES + i * 0x100;
        w.h(properties, rng.next_u64() as u32);
        w.d(properties + 8, float(rng));
        w.d(properties + 0x18, float(rng));
    }
    for object in 0..8 {
        let at = OBJECT_BODIES + object * 0x400;
        w.b(HEADERS + object * 12 + 3, rng.below(4));
        w.d(HEADERS + object * 12 + 8, at);
        w.d(at, handle(rng, 8));
        w.d(at + 4, pick(rng, [0, 0, 0x80, 0x4_0000]));
        w.d(at + 0x14, later(rng, object, 8));
        w.b(at + 0x19, rng.below(4));
        w.b(at + 0xaa, pick(rng, [0, 1, 2, 3, 0x0c, 0x0d]));
        w.b(at + 0xb1, pick(rng, [0, 1, 2, 3, 0x3f, 0x40, 0x80]));
        w.d(at + 0xd4, maybe(rng, 8));
        w.b(at + 0x10a, pick(rng, [0, 4, 4, 0xff]));
        w.h(at + 0x120, rng.below(5) * 8);
        w.h(at + 0x122, 0x180);
        for region in 0..4 {
            let timer = pick(rng, [0, 0, 7, 8, 0x10, 0xfff8, 0xffff]);
            w.h(at + 0x184 + region * 8, timer);
        }
        w.d(at + 0x134, u32::from(rng.below(4) == 0));
        w.h(at + 0x13a, 0x200);
        w.d(at + 0x20c, later(rng, object, 8));
        w.b(at + 0x212, pick(rng, [0xff, 0, 1, 2, 3]));
        for seat in 0..4 {
            w.d(at + 0x218 + seat * 4, maybe(rng, 8));
        }
        for offset in [0x28, 0x2c, 0x70, 0x74, 0x78, 0x88, 0x8c, 0x90] {
            w.d(at + offset, float(rng));
        }
    }
    for i in 0..4 {
        let at = ACTOR_DATA + i * 0x888;
        w.b(at + 7, rng.below(2));
        w.b(at + 9, rng.below(2));
        w.d(at + 0x18, maybe(rng, 8));
        w.d(at + 0x1c, maybe(rng, 4));
        let other = handle(rng, 8);
        w.d(at + 0x54, pick(rng, [tag, tag, other, u32::MAX]));
        w.d(at + 0x58, maybe(rng, 4));
        w.b(at + 0x225, rng.below(3));
        w.b(at + 0x229, rng.below(2));
        w.b(at + 0x268, rng.below(2));
        w.d(at + 0x26c, maybe(rng, 8));
        w.d(at + 0x274, maybe(rng, 8));
        w.h(at + 0x306, pick(rng, [0, 100, 600, 1200, 0x7fff, 0xffff]));
        w.h(at + 0x328, pick(rng, [0, 2, 3, 8, 0xffff]));
        w.d(
            at + 0x4cc,
            pick(rng, [0, 0, 0x8000_0000, 0x3f00_0000, 0x7fc0_0000]),
        );
    }

    // The iterator's data array: 64 elements of 0x40 bytes.
    w.d(ARRAY + 0x20, maybe(rng, 40));
    w.d(ARRAY + 0x24, 0x40);
    w.d(ARRAY + 0x38, rng.below(48));
    w.d(ARRAY + 0x44, ELEMENTS);
    w.d(ARRAY + 0x48, BITS);
    for word in 0..2 {
        let bits = rng.next_u64() as u32 & pick(rng, [0, 0x8000_0001, !0]);
        w.d(BITS + word * 4, bits);
    }
    for element in 0..64 {
        w.b(ELEMENTS + element * 0x40 + 9, rng.below(2));
    }
    w.d(ITERATOR + 4, ARRAY);
    w.d(
        ITERATOR + 0x0c,
        pick(rng, [u32::MAX, u32::MAX - 1, 0, 7, 31, 39]),
    );
    w.b(ITERATOR + 0x10, rng.below(2));

    for offset in (0..0x40).step_by(4) {
        w.d(VECTOR + offset, float(rng));
    }
    w.d(CLASSED + 0x338, maybe(rng, 4));
    w
}

/// The registers and stack arguments each body takes.
fn arguments(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi, tag: u32) -> u32 {
    let actor = handle(rng, 4);
    cpu.eax = actor;
    let mut arg = rng.next_u64() as u32;
    match entry {
        0x1e06b0 => cpu.eax = tag,
        0x1e1de0 => cpu.ecx = actor,
        0x1e32e0 => arg = pick(rng, [0, 1, 0x100]),
        0x1e3920 => cpu.ecx = actor,
        0x1e3a00 => {
            cpu.edi = handle(rng, 8);
            arg = OUT;
        }
        0x1e4500 => set_low16(&mut cpu.edi, pick(rng, [0, 1, 2, 3, 4, 0xffff]) as u16),
        0x1e4650 => set_low8(&mut cpu.edx, rng.below(3) as u8),
        0x1e46c0 => cpu.esi = ITERATOR,
        0x1e4770 => {
            cpu.eax = OUT;
            cpu.ecx = VECTOR;
            cpu.xmm[0] = u128::from(float(rng)).to_le_bytes();
        }
        0x2640c0 => {
            cpu.edi = OUT;
            arg = handle(rng, 8);
        }
        0x2641c0 => cpu.ecx = OUT,
        0x264260 => {
            cpu.eax = VECTOR;
            cpu.ecx = VECTOR2;
            arg = float(rng);
        }
        0x2651e0 => {
            cpu.eax = handle(rng, 8);
            arg = pick(rng, [0, OUT, OUT]);
        }
        0x2684f0 => cpu.eax = CLASSED,
        _ => {}
    }
    arg
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_body_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x1e06b0);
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
        for target in targets().filter(|&target| target != entry) {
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
            // The one copy that runs both ways.
            let down = entry == 0x2641c0 && round % 5 == 0;
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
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
            let tag = if rng.below(4) == 0 {
                handle(&mut rng, 8)
            } else {
                rng.below(8)
            };
            let mut words = world(&mut rng, tag);
            let arg = arguments(entry, &mut rng, &mut cpu, tag);
            words.d(SP, HARNESS_EXIT);
            words.d(SP + 4, arg);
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
                if let Some(target) = tail(entry) {
                    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 1_000, |c| {
                        c.eip == target || c.eip == HARNESS_EXIT
                    })
                    .unwrap();
                    state = lifted::cpu::from_interp(&oracle);
                    if state.eip == target {
                        expected.push(state);
                        for (at, value) in callee(target, &mut state, round, expected.len()) {
                            assert!(ram.load(at, &value.to_le_bytes()));
                        }
                        state.esp += 4 + pop_bytes(target);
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
                assert!(expected.len() < 256, "{entry:#x} round {round}: runaway");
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
