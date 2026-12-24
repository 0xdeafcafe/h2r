use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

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

const OBJECT_POOL: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const OPTIONS: u32 = WORLD + 0x400;
const SIM: u32 = WORLD + 0x500;
const VECTORS: u32 = WORLD + 0x600;
const CONTROL: u32 = WORLD + 0x700;
const PLAYER_POOL: u32 = WORLD + 0x740;
const PLAYER_DATA: u32 = WORLD + 0x1000;
const ELEMENTS: u32 = WORLD + 0x2000;
/// The records fake callees answer with.
const RECORDS: u32 = WORLD + 0x3000;
const DAMAGE: u32 = WORLD + 0x3400;
const GRAPH: u32 = WORLD + 0x3500;
const ITERATOR: u32 = WORLD + 0x3600;
const OUT: u32 = WORLD + 0x3700;
const DEFINITIONS: u32 = WORLD + 0x8000;
const BODIES_AT: u32 = WORLD + 0x1_0000;
const UNITS: u32 = 4;
const NAMES: [u32; 3] = [MELEE_NAME, ANY_NAME, 0x0e00_00c2];
const MAX_CALLS: usize = 128;

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 9);
    assert!(
        BODIES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert!(targets().all(|t| entries().all(|e| e != t)));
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
        NONE
    } else {
        handle(rng, count)
    }
}

/// A finite float, sometimes zero or negative.
fn float(rng: &mut Rng) -> u32 {
    ((rng.below(9) as f32 - 4.0) * 0.375).to_bits()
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
        (OBJECTS, OBJECT_POOL),
        (TAGS, TAG_TABLE),
        (GAME_OPTIONS, OPTIONS),
        (SIMULATION, SIM),
        (PLAYER_CONTROL, CONTROL),
        (PLAYERS, PLAYER_POOL),
        (SCALE_VECTOR, VECTORS),
        (FORWARD, VECTORS + 0x10),
        (LEFT, VECTORS + 0x20),
        (UP, VECTORS + 0x30),
    ] {
        w.d(global, value);
    }
    w.d(OBJECT_POOL + 0x44, HEADERS);
    w.d(PLAYER_POOL + 0x44, PLAYER_DATA);
    w.b(OPTIONS + 0x0c, pick(rng, [1, 1, 1, 4]));
    w.b(SIM, rng.below(2));
    for i in 0..16 {
        w.d(VECTORS + 4 * i, float(rng));
    }
    for i in 0..4 {
        let player = pick(rng, [NONE, NONE, 0, 1, 2, 3]);
        w.d(CONTROL + 0x0c + 4 * i, player);
        w.d(PLAYER_DATA + i * 0x21c + 0x2c, maybe(rng, UNITS));
    }
    for i in 0..4 {
        w.d(ELEMENTS + i * 0xb0, rng.next_u64() as u32);
        w.d(ELEMENTS + i * 0xb0 + 4, pick(rng, NAMES));
    }
    for i in 0..UNITS {
        let (body, def) = (BODIES_AT + i * 0x1000, DEFINITIONS + i * 0x400);
        w.d(HEADERS + 12 * i + 8, body);
        w.d(TAG_TABLE + 16 * i + 8, def);
        for offset in (0..0x380).step_by(4) {
            w.d(body + offset, float(rng));
        }
        w.d(body, handle(rng, UNITS));
        w.d(body + 4, rng.next_u64() as u32);
        w.d(body + 0x14, maybe(rng, UNITS));
        w.b(body + 0xaa, pick(rng, [0, 1, 1, 7]));
        w.b(body + 0xc0, rng.below(256));
        w.h(body + 0x12a, 0x600);
        w.d(body + 0x12c, maybe(rng, UNITS));
        w.b(body + 0x1cc, rng.below(256));
        w.h(body + 0x1fc, pick(rng, [0xffff, 0, 1, 2]));
        w.b(body + 0x212, pick(rng, [0xff, 0, 1]));
        w.h(body + 0x33e, 0x700);
        let animation = body + 0x600;
        w.d(animation, maybe(rng, UNITS));
        w.h(animation + 6, pick(rng, [0xffff, 0]));
        w.d(animation + 0x68, maybe(rng, UNITS));
        w.d(animation + 0x74, pick(rng, NAMES));
        w.d(animation + 0x7c, pick(rng, NAMES));
        let channels = body + 0x700;
        w.d(channels + 0x94, rng.next_u64() as u32);
        w.d(channels + 0x98, rng.next_u64() as u32);
        for channel in [channels + 0x9c, channels + 0xbc] {
            w.d(channel, maybe(rng, UNITS));
            w.d(channel + 4, rng.next_u64() as u32);
            w.h(channel + 6, pick(rng, [0xffff, 0]));
        }
        for offset in (0..0x300).step_by(4) {
            w.d(def + offset, rng.next_u64() as u32);
        }
        w.h(def + 0x0c, rng.below(3));
        w.d(def + 0x38, handle(rng, UNITS));
        for offset in [0x168, 0x170, 0x180, 0x188, 0x190] {
            w.d(def + offset, maybe(rng, UNITS));
        }
        w.d(def + 0x1c8, rng.below(4));
        w.d(def + 0x1cc, ELEMENTS);
    }
    w.d(DAMAGE, maybe(rng, UNITS));
    w.d(DAMAGE + 4, pick(rng, [NONE, 0, 5]));
    for offset in (8..0x1c).step_by(4) {
        w.d(DAMAGE + offset, float(rng));
    }
    w.d(GRAPH + 0x68, handle(rng, UNITS));
    w.d(GRAPH + 0x70, rng.next_u64() as u32);
    w.d(GRAPH + 0x74, rng.next_u64() as u32);
    for offset in (0..0x20).step_by(4) {
        w.d(ITERATOR + offset, pick(rng, [NONE, 0, 1]));
    }
    w
}

/// The registers and stack arguments each entry reads.
fn arguments(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi) -> Vec<u32> {
    match entry {
        AI_MELEE => {
            cpu.edi = handle(rng, UNITS);
            vec![rng.below(4)]
        }
        PLAYER_MELEE_DAMAGE => vec![handle(rng, UNITS), rng.next_u64() as u32, DAMAGE],
        PROCESS_IK => vec![
            maybe(rng, UNITS),
            maybe(rng, UNITS),
            rng.below(2),
            float(rng),
            GRAPH,
            ITERATOR,
            rng.next_u64() as u32,
            rng.next_u64() as u32,
        ],
        START_ACTION => {
            cpu.ecx = rng.below(4);
            vec![
                handle(rng, UNITS),
                pick(rng, NAMES),
                float(rng),
                pick(rng, [0, OUT]),
            ]
        }
        CAN_BLINK => {
            cpu.eax = maybe(rng, UNITS);
            vec![pick(rng, [0, 1, 0x100])]
        }
        BOARD_VEHICLE => {
            cpu.edi = pick(rng, [0, MELEE_NAME, ANY_NAME, 7]);
            cpu.esi = handle(rng, UNITS);
            vec![]
        }
        USER_ANIMATION => {
            cpu.ecx = maybe(rng, UNITS);
            cpu.eax = maybe(rng, UNITS);
            let blend = maybe(rng, UNITS);
            vec![
                rng.next_u64() as u32,
                rng.below(2),
                blend,
                rng.next_u64() as u32,
            ]
        }
        CUSTOM_PLAYING => {
            cpu.ecx = maybe(rng, UNITS);
            vec![]
        }
        _ => vec![],
    }
}

/// The argument bytes retail's callee pops.
fn pop_bytes(target: u32) -> u32 {
    use callee::*;
    match target {
        DAMAGE_PACKET | MELEE_FINISHED | BOARD_ACTION | INTERPOLATE | FACE | RESET_NODES
        | ACTIVATE | GRAPH_ENTRY | EFFECT_MATERIAL | MATERIAL_SOUND => 4,
        DAMAGE_OWNER | PREDICT | PLAY_OVERLAY | MELEE_HIT => 8,
        MARKERS | BREAK_PANE | PLACE | SWEEP => 0x0c,
        SET_ANIMATION | APPLY_IK => 0x10,
        MELEE_SOUND => 0x14,
        DAMAGE_OBJECT => 0x18,
        SET_STATE => 0x1c,
        _ => 0,
    }
}

/// A fake callee: what it leaves in the registers and writes to memory.
fn callee(target: u32, cpu: &mut CpuAbi, round: u32, call: usize) -> Vec<(u32, u32)> {
    use callee::*;
    let mut rng = Rng(u64::from(mix(round, call) ^ target));
    let (out, words) = match target {
        DAMAGE_PACKET => (cpu.edx, 4),
        MARKERS => (cpu.ebx, 0x1c),
        POSITION => (cpu.esi, 3),
        DEFAULT_NAME => (cpu.edx, 1),
        NEXT_IK | NEXT_WEAPON_IK => (cpu.esi, 2),
        _ => (0, 0),
    };
    let mut writes: Vec<(u32, u32)> = (0..words)
        .map(|i| {
            let value = match target {
                // The first word is the marker's node.
                MARKERS if i == 0 => rng.below(0x40),
                DEFAULT_NAME => pick(&mut rng, NAMES),
                NEXT_IK | NEXT_WEAPON_IK => pick(&mut rng, [NONE, 0, 1]),
                _ => float(&mut rng),
            };
            (out + 4 * i, value)
        })
        .collect();
    cpu.eax = match target {
        GRAPH_ENTRY => {
            writes.push((RECORDS + 0x18, rng.below(4)));
            RECORDS
        }
        ACTOR_DEFINITION => {
            writes.push((RECORDS + 0x40 + 0xc8, maybe(&mut rng, UNITS)));
            pick(&mut rng, [0, RECORDS + 0x40])
        }
        EFFECT_MATERIAL => {
            writes.push((RECORDS + 0x200, rng.next_u64() as u32));
            RECORDS + 0x200
        }
        WEAPON_OBJECT => maybe(&mut rng, UNITS),
        MELEE_HIT => pick(&mut rng, [NONE, 0]),
        NODE_COUNT => rng.below(0x40),
        NEXT_IK | NEXT_WEAPON_IK => u32::from(call < 6),
        _ => pick(&mut rng, [0, 1, 2, 0x100, 0x101]),
    };
    cpu.ecx = mix(round, call + 32);
    cpu.edx = mix(round, call + 64);
    cpu.eflags = 0x246;
    writes
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_body_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x000c_f040);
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
        let bytes = image.xbe.bytes_at(entry, body.len as usize).unwrap();
        let decoder =
            iced_x86::Decoder::with_ip(32, bytes, entry.into(), iced_x86::DecoderOptions::NONE);
        let mut returns = Vec::new();
        for ins in decoder {
            if ins.mnemonic() == iced_x86::Mnemonic::Call {
                assert!(body.calls.contains(&ins.near_branch32()), "{entry:#x}");
                returns.push(ins.next_ip32());
            }
        }
        assert_eq!(returns.as_slice(), body.resumes, "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0x0b_0000, 0x1f_0000, Permissions::RX)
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
        for &target in body.calls {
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
                eax: rng.next_u64() as u32,
                ecx: rng.next_u64() as u32,
                edx: rng.next_u64() as u32,
                ebx: rng.next_u64() as u32,
                esi: rng.next_u64() as u32,
                edi: rng.next_u64() as u32,
                ebp: 0x6666,
                eflags: 0x202,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                ..CpuAbi::default()
            };
            let mut words = world(&mut rng);
            let args = arguments(entry, &mut rng, &mut cpu);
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
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || body.calls.contains(&c.eip)
                })
                .unwrap();
                state = lifted::cpu::from_interp(&oracle);
                let target = state.eip;
                if target == HARNESS_EXIT {
                    break;
                }
                assert!(
                    body.calls.contains(&target),
                    "{entry:#x} round {round}: stopped at {target:#x}"
                );
                assert!(
                    expected.len() < MAX_CALLS,
                    "{entry:#x} round {round}: runaway"
                );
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
