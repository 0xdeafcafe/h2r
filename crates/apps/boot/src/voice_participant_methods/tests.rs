//! Every port against the lifted retail body, each callee replaced by the
//! same recording stub on both sides.

use super::*;
use ir::interp::{Exit as Left, FlatMemory};
use lifted::{code::StepError, image::Rng};
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

const PAGE: u32 = 0x1000;
/// Kernel thunks share their page with code, so it stays executable.
const THUNKS: u32 = 0x41_1000;
const PAGES: [u32; 5] = [THUNKS, 0x47_6000, 0x48_4000, 0x4c_9000, 0x51_0000];
const ARENA: u32 = 0x60_0000;
const ARENA_END: u32 = 0x61_0000;
/// The object under test: a talker, or the observer's view of one listener.
const THIS: u32 = 0x60_0800;
/// The observer's player table and game globals, and one player's record.
const PLAYERS: u32 = 0x60_1000;
const GAME: u32 = 0x60_2400;
const RECORD: u32 = 0x60_4a00;
const FLAG: u32 = 0x60_4b00;
const OUT: u32 = 0x60_5000;
/// The settings and their voice object, two streams and a frame sink.
const SETUP: u32 = 0x60_5800;
const OBJECT: u32 = 0x60_5900;
const SETTINGS_VTABLE: u32 = 0x60_5940;
const STREAM: u32 = 0x60_5a00;
const OTHER_STREAM: u32 = 0x60_5a10;
const VTABLE: u32 = 0x60_5a40;
const SINK: u32 = 0x60_5b00;
const DATA: u32 = 0x60_5c00;
const MIX: u32 = 0x60_5d00;
const LIST: u32 = 0x60_5d40;
const BINS: u32 = 0x60_5e00;
const TIME: u32 = 0x60_5f00;
const RING: u32 = 0x60_6000;
const BUFFER: u32 = 0x60_7000;
const SCRATCH: u32 = BUFFER + 0x1000;
const SP: u32 = 0x60_f000;
const ROUNDS: u32 = 512;

/// Stand-ins for the imports and virtual methods.
const RAISE: u32 = 0x3_0010;
const LOWER: u32 = 0x3_0020;
const SAVE: u32 = 0x3_0030;
const RESTORE: u32 = 0x3_0040;
const CAPTURE: u32 = 0x3_0050;
const RESTART: u32 = 0x3_0060;
const SEND: u32 = 0x3_0070;
const RELEASE: u32 = 0x3_0080;
const STATUS: u32 = 0x3_0090;
const PROCESS: u32 = 0x3_00a0;
const START: u32 = 0x3_00b0;
const READY: u32 = 0x3_00c0;
const ATTACH: u32 = 0x3_00d0;
const DETACH: u32 = 0x3_00e0;
const INDIRECT: [u32; 14] = [
    RAISE, LOWER, SAVE, RESTORE, CAPTURE, RESTART, SEND, RELEASE, STATUS, PROCESS, START, READY, ATTACH, DETACH,
];

type Call = [u32; 15];

/// The bytes each callee pops.
fn popped(target: u32) -> u32 {
    match target {
        0x33_2e34 | 0x33_2e58 => 24,
        CAPTURE => 20,
        SEND | 0x37_b827 | 0x33_2c9c | 0x02_0670 => 16,
        0x33_5db0 | 0x33_4729 | 0x5_7eb0 | PROCESS => 12,
        RESTART | STATUS | 0x33_6ae5 | 0x33_716a | 0x33_7276 | 0x33_586d | 0x37_c70a | 0x37_b81d | 0x37_b818
        | 0x33_74df | 0x33_463f | 0x37_d835 | 0x33_4677 | 0x33_4c43 | 0x33_469f | 0x33_4c74 | 0x33_482b | 0x5_7c20 => 8,
        SAVE | RESTORE | RELEASE | ATTACH | DETACH | 0x33_6bed | 0x33_5d38 | 0x33_58e5 | 0x33_67bd | 0x33_5818
        | 0x33_4b8b | 0x5_5130 | 0x5_7d60 | 0x5_7620 | 0x19_2950 | 0x5_4f90 => 4,
        _ => 0,
    }
}

/// What a callee leaves: its answer, garbage in the volatile registers and
/// flags, and the dwords it writes through its arguments.
fn answer(target: u32, seed: u32, index: usize, stack: [u32; 4], cpu: &mut CpuAbi) -> Vec<(u32, u32)> {
    let mut rng = Rng(u64::from(seed) << 32 | (index as u64) << 24 | u64::from(target));
    let noise = rng.next_u64() as u32;
    let some = rng.below(4) != 0;
    let mut writes = Vec::new();
    match target {
        STATUS => writes.push((stack[1], rng.below(2) | u32::from(rng.below(4) == 0) << 16)),
        0x33_2c9c => {
            if stack[1] != 0 {
                // A zero period makes the copy's `div` raise `#DE`.
                let period = if rng.below(16) == 0 { 0 } else { 0x800 };
                writes.push((stack[1], period));
                writes.push((stack[2], BUFFER));
            }
            writes.push((stack[3], rng.below(0x200) * 4));
        }
        0x33_4c74 => writes.push((stack[0], OUT)),
        0x33_586d => {
            writes.push((stack[0], OUT + 0x300));
            writes.push((stack[0] + 4, rng.below(0x141)));
        }
        0x33_4729 => writes.push((stack[2], rng.below(0x80))),
        0x5_7a80 => cpu.xmm[0][..4].copy_from_slice(&noise.to_le_bytes()),
        _ => {}
    }
    cpu.eax = match target {
        0x33_463f => {
            if rng.below(8) == 0 {
                0
            } else {
                BUFFER + 0x800 * (index as u32 % 4)
            }
        }
        0x33_4710 => DATA,
        0x5_4b40 => PLAYERS,
        0x5_3de0 => {
            if some {
                GAME
            } else {
                0
            }
        }
        0x5_4e60 => {
            if some {
                RECORD
            } else {
                0
            }
        }
        // Present masks, sparse enough to bound the pair walks.
        0x5_4d20 => rng.next_u64() as u32 & noise & 0xffff,
        0x5_4c20 => {
            if some {
                noise >> 1
            } else {
                u32::MAX
            }
        }
        0x5_4f90 => 1 + rng.below(5),
        0x5_7c20 | 0x5_7d60 | 0x5_7b60 => rng.below(5),
        0x33_716a | 0x33_7276 => [0, 1, noise][rng.below(3) as usize],
        // Booleans in AL, with the upper bits dirty.
        0x5_4df0 | 0x5_5130 | 0x14_7da5 | 0x5_7620 | 0x5_7790 | 0x5_7270 | 0x5_89e0 | 0x5_3d40 | 0x5_3d90
        | 0x19_2950 | 0x33_6525 => noise << 8 | u32::from(some),
        _ if some => noise,
        _ => 0,
    };
    (cpu.ecx, cpu.edx) = (rng.next_u64() as u32, rng.next_u64() as u32);
    cpu.eflags = (cpu.eflags & !0x8d5) | (noise & 0x8d5);
    cpu.eflags_defined |= 0x8d5;
    writes
}

fn record(target: u32, cpu: &CpuAbi, stack: [u32; 4]) -> Call {
    [
        target,
        cpu.eax,
        cpu.ecx,
        cpu.edx,
        cpu.ebx,
        cpu.esi,
        cpu.edi,
        cpu.ebp,
        cpu.esp,
        stack[0],
        stack[1],
        stack[2],
        stack[3],
        cpu.eflags_defined,
        cpu.eflags & cpu.eflags_defined,
    ]
}

fn put(ram: &mut FlatMemory, at: u32, value: u32) {
    assert!(ram.load(at, &value.to_le_bytes()));
}

fn byte(ram: &mut FlatMemory, at: u32, value: u8) {
    assert!(ram.load(at, &[value]));
}

fn half(ram: &mut FlatMemory, at: u32, value: u16) {
    assert!(ram.load(at, &value.to_le_bytes()));
}

/// A team byte: none, or one of two.
fn team(rng: &mut Rng) -> u8 {
    [0xff, 0, 1][rng.below(3) as usize]
}

/// Globals, the import slots and the structures every group shares.
fn world(ram: &mut FlatMemory, rng: &mut Rng) {
    for &page in &PAGES[1..] {
        assert!(ram.load(page, &[0; PAGE as usize]));
    }
    for at in (ARENA..ARENA_END).step_by(4) {
        put(ram, at, rng.below(4));
    }
    byte(ram, ENABLED, u8::from(rng.below(8) != 0));
    byte(ram, STARTED, u8::from(rng.below(8) != 0));
    let session = if rng.below(2) == 0 { 1 } else { 2 + rng.below(2) };
    for (at, value) in [
        (SESSION, session),
        (HANDLE, rng.next_u64() as u32),
        (CLOCK, TIME),
        (TIME + 8, rng.next_u64() as u32),
        (SETTINGS, SETUP),
        (RAISE_IRQL, RAISE),
        (LOWER_IRQL, LOWER),
        (SAVE_FLOATS, SAVE),
        (RESTORE_FLOATS, RESTORE),
        (SETUP, OBJECT),
        (SETUP + 0x1c, rng.next_u64() as u32),
        (OBJECT, SETTINGS_VTABLE),
        (SETTINGS_VTABLE + 0xc, CAPTURE),
        (SETTINGS_VTABLE + 0x14, RESTART),
        (STREAM, VTABLE),
        (OTHER_STREAM, VTABLE),
        (VTABLE, SEND),
        (VTABLE + 4, RELEASE),
        (VTABLE + 0xc, STATUS),
        (VTABLE + 0x10, PROCESS),
        (VTABLE + 0x14, START),
        (VTABLE + 0x18, READY),
        (VTABLE + 0x2c, ATTACH),
        (VTABLE + 0x30, DETACH),
        // The sink is an object: its first word is a vtable.
        (SINK, VTABLE),
        (MIX + 4, LIST),
    ] {
        put(ram, at, value);
    }
    for i in 0..4 {
        put(ram, SETUP + 0x28 + 4 * i, rng.below(2));
    }
    for i in 0..16 {
        half(
            ram,
            MUTES + 2 * i,
            (rng.next_u64() & rng.next_u64() & rng.next_u64()) as u16,
        );
    }
    half(ram, PRESENT, rng.next_u64() as u16);
    put(ram, GAME + 0x10d0, rng.next_u64() as u32);
    for i in 0..16 {
        byte(ram, PLAYERS + 0x124 + 0x13c * i, team(rng));
        byte(ram, GAME + 0x10d4 + 0x124 + 0x13c * i, team(rng));
    }
    let player = if rng.below(4) == 0 {
        u32::MAX
    } else {
        rng.next_u64() as u32 >> 1
    };
    put(ram, RECORD + 0x24, player);
    half(ram, RECORD + 0x28, [0xffff, 0, 1, 0x8000][rng.below(4) as usize]);
}

fn maybe(rng: &mut Rng, at: u32) -> u32 {
    if rng.below(4) == 0 { 0 } else { at }
}

fn pick<const N: usize>(rng: &mut Rng, from: [u32; N]) -> u32 {
    from[rng.below(N as u32) as usize]
}

/// Whether the body's string writes miss the stack, so DF may be set.
fn any_direction(entry: u32) -> bool {
    matches!(
        entry,
        0x5_6ae0 | 0x33_56e8 | 0x33_586d | 0x33_599e | 0x33_4eaf | 0x33_5017 | 0x33_5345 | 0x33_5bd6 | 0x33_5c63
    )
}

/// Registers, stack arguments and object fields for one port.
fn inputs(entry: u32, rng: &mut Rng, ram: &mut FlatMemory) -> (CpuAbi, [u32; 3]) {
    let direction = if any_direction(entry) { rng.below(2) << 10 } else { 0 };
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: rng.below(4),
        ecx: THIS,
        edx: rng.below(4),
        ebx: rng.below(4),
        esi: rng.below(4),
        edi: rng.below(4),
        ebp: 0x6666,
        eflags: 2 | direction | (rng.next_u64() as u32 & 0x8d5),
        eflags_defined: 0x8d5,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut args = [rng.below(4), rng.below(4), rng.below(4)];
    let mut fields: Vec<(u32, u32)> = Vec::new();
    match entry {
        0x5_6ae0 => cpu.edx = THIS,
        0x5_6c60 => {
            cpu.eax = FLAG;
            byte(ram, FLAG, u8::from(rng.below(8) != 0));
            args[0] = rng.below(16);
        }
        0x5_6df0 => {
            byte(ram, THIS, u8::from(rng.below(8) != 0));
            args = [THIS, rng.below(16), rng.below(16)];
        }
        0x5_7360 | 0x5_77d0 | 0x5_7960 => args[0] = THIS,
        0x5_7d60 => {
            (cpu.eax, cpu.edx) = (rng.below(5), rng.below(16));
            args[0] = rng.below(16);
        }
        0x5_83c0 => {
            cpu.edx = THIS;
            args = [rng.next_u64() as u32, rng.below(16), 0];
        }
        0x33_4b8b => {
            let current = pick(rng, [STREAM, OTHER_STREAM]);
            fields = vec![(0x1c, current)];
            args[0] = pick(rng, [STREAM, OTHER_STREAM]);
        }
        0x33_4ca5 => fields = vec![(0, rng.below(4)), (4, STREAM)],
        0x33_4d1f => fields = vec![(8, STREAM), (0x1c, STREAM), (0x2c, rng.below(0x200) * 4)],
        0x33_4e0a => {
            fields = vec![(0x1c, STREAM), (0x24, rng.below(2)), (0x28, rng.below(2))];
            args[0] = OTHER_STREAM;
        }
        0x33_4eaf => {
            fields = vec![
                (0x34, RING),
                // An empty ring divides by zero.
                (0x38, rng.below(6)),
                (0x3c, rng.below(5)),
                (0x40, rng.below(8)),
            ]
        }
        0x33_4fd2 => {
            fields = vec![(0x34, RING), (0x38, rng.below(5)), (0x40, rng.below(6))];
            args[0] = SINK;
        }
        0x33_5017 => {
            fields = vec![(0x64, rng.below(3))];
            args = [rng.next_u64() as u32, rng.below(0x200), BUFFER];
        }
        0x33_5345 => {
            let stream = maybe(rng, OTHER_STREAM);
            fields = vec![(0, rng.next_u64() as u32), (8, stream), (0x1c, STREAM)];
        }
        0x33_53bb => {
            fields = vec![
                (0x18, rng.next_u64() as u32),
                (0x64, rng.below(2)),
                (0x68, BUFFER),
                (0x6c, rng.below(8) * 0x10),
                (0x70, rng.below(8) * 0x10),
                (0x74, rng.below(4)),
                (0x78, rng.below(4)),
            ]
        }
        0x33_56e8 => {
            let stream = maybe(rng, STREAM);
            fields = vec![(0x10, stream), (0x20, RING), (0x24, BUFFER)];
        }
        0x33_572e => {
            let stream = maybe(rng, STREAM);
            fields = vec![(0x18, stream), (0x1c, BUFFER), (0x3c, BINS)];
        }
        // The flag byte of a deleting destructor.
        0x33_578e | 0x33_57ae | 0x33_5818 => args[0] = rng.below(4),
        0x33_5838 => args = [DATA, rng.below(60), 0],
        0x33_586d => {
            fields = vec![(0x1c, BUFFER)];
            args = [OUT, rng.below(3), 0];
        }
        0x33_58e5 => {
            fields = vec![
                (0x18, STREAM),
                (0x24, SCRATCH),
                (0x58, rng.below(3)),
                (0x5c, pick(rng, [2, 2, 2, 1])),
            ]
        }
        0x33_599e => fields = vec![(0x24, SCRATCH)],
        0x33_59d0 => {
            for i in 0..5 {
                fields.push((0x28 + 4 * i, rng.next_u64() as u32 >> rng.below(32)));
            }
        }
        0x33_59ea => {
            fields = vec![(0x3c, BINS), (0x40, 4 + rng.below(5))];
            // Slots 5 and 6 alias the bins pointer and count.
            for i in 0..9 {
                if i != 5 && i != 6 {
                    fields.push((0x28 + 4 * i, pick(rng, [u32::MAX, 0, 5])));
                }
            }
            args = [rng.below(9), pick(rng, [u32::MAX, 0, 7]), 0];
        }
        0x33_5a93 => {
            fields = vec![(0x3c, BINS)];
            put(ram, MIX, pick(rng, [0, 1, 1, 2, 4, 5]));
            args = [rng.below(7), MIX, 0];
        }
        0x33_5b34 => {
            fields = vec![(0x3c, BINS)];
            args[0] = rng.below(5);
        }
        0x33_5b9e => fields = vec![(0x3c, BINS)],
        0x33_5bd6 => fields = vec![(0x18, STREAM), (0x1c, BUFFER)],
        0x33_5c63 => {
            fields = vec![(0x18, STREAM), (0x24, SCRATCH), (0x44, MIX)];
            args[2] = rng.below(2);
        }
        0x33_5cf1 => fields = vec![(0x5c, 1 + rng.below(2))],
        0x33_5d22 => fields = vec![(0x5c, 2 + rng.below(2))],
        0x33_5d38 => fields = vec![(0x18, STREAM), (0x24, SCRATCH)],
        0x33_5d82 | 0x33_5d99 => args = [THIS, DATA, rng.below(2)],
        0x33_5db0 => {
            put(ram, MIX, rng.below(5));
            args = [MIX, 1 + rng.below(6), 1 + rng.below(4)];
        }
        0x33_5ef0 | 0x33_6116 => args[0] = MIX,
        0x33_5fc8 => {
            let output = maybe(rng, STREAM);
            fields = vec![(0x54, output), (0x20, RING), (0x24, BUFFER)];
        }
        0x33_6000 => {
            fields = vec![(0x18, STREAM), (0x1c, BUFFER)];
            args[0] = MIX;
        }
        _ => {}
    }
    for (offset, value) in fields {
        put(ram, THIS + offset, value);
    }
    (cpu, args)
}

#[test]
fn the_ports_are_ordered_apart_and_name_their_resumes() {
    for pair in PORTS.windows(2) {
        assert!(
            pair[0].entry + pair[0].len as u32 <= pair[1].entry,
            "{:#x}",
            pair[1].entry
        );
    }
    for port in PORTS {
        let body = port.entry..port.entry + port.len as u32;
        assert!(port.resumes.iter().all(|pc| body.contains(pc)), "{:#x}", port.entry);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_voice_participant_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut ram = image.fixture_ram(ARENA..ARENA_END);
    let pristine = ram.bytes.clone();
    let regions: Vec<_> = PAGES
        .iter()
        .map(|&page| (page, PAGE))
        .chain([(ARENA, ARENA_END - ARENA)])
        .collect();
    let mut rng = Rng(0x5_6ae0);
    for port in PORTS {
        let entry = port.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );

        let mut mem = Guest::new();
        mem.map_zeroed(0x1_0000, THUNKS - 0x1_0000, Permissions::RX).unwrap();
        for &(start, len) in &regions {
            let permissions = if start == THUNKS {
                Permissions::RWX
            } else {
                Permissions::RW
            };
            mem.map_zeroed(start, len, permissions).unwrap();
        }
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let stubbed: Vec<u32> = port.calls.iter().copied().chain(INDIRECT).collect();
        let seed = Arc::new(AtomicU32::new(0));
        let calls = Arc::new(Mutex::new(Vec::<Call>::new()));
        for &target in &stubbed {
            let (seed, calls) = (seed.clone(), calls.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut mem = ctx.memory();
                let mut stack = [0; 4];
                for (i, value) in (1..).zip(&mut stack) {
                    *value = mem.u32(cpu.esp + 4 * i)?;
                }
                let mut calls = calls.lock().unwrap();
                let index = calls.len();
                calls.push(record(target, cpu, stack));
                for (at, value) in answer(target, seed.load(Ordering::Relaxed), index, stack, cpu) {
                    mem.write_bytes(at, &value.to_le_bytes(), 1)?;
                }
                mem.ret(cpu, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut resumed = BTreeSet::new();

        let mut divide_faults = 0;
        for round in 0..ROUNDS * 16 {
            if round >= ROUNDS && port.resumes.iter().all(|pc| resumed.contains(pc)) {
                break;
            }
            let tag = format!("{entry:#x} round {round}");
            ram.bytes.copy_from_slice(&pristine);
            world(&mut ram, &mut rng);
            let (mut cpu, args) = inputs(entry, &mut rng, &mut ram);
            put(&mut ram, SP, HARNESS_EXIT);
            for (i, &value) in (1..).zip(&args) {
                put(&mut ram, SP + 4 * i, value);
            }
            for &(start, len) in &regions {
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            seed.store(round, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut state = cpu;
            let mut expected_calls = Vec::new();
            let mut divided = None;
            loop {
                let mut oracle = lifted::cpu::to_interp(&state);
                let ran = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stubbed.contains(&c.eip)
                });
                match ran {
                    Ok(_) => {}
                    Err(StepError::Exit(Left::Fault {
                        pc,
                        fault: ir::Fault::DivideError,
                        ..
                    })) => divided = Some(pc),
                    Err(error) => panic!("{tag}: {error:?}"),
                }
                state = lifted::cpu::from_interp(&oracle);
                if divided.is_some() {
                    break;
                }
                let target = state.eip;
                if target == HARNESS_EXIT {
                    break;
                }
                let stack = [1, 2, 3, 4].map(|i| ram.read_u32(state.esp + 4 * i).unwrap());
                let index = expected_calls.len();
                assert!(index < 4_096, "{tag}: the body does not finish");
                expected_calls.push(record(target, &state, stack));
                for (at, value) in answer(target, round, index, stack, &mut state) {
                    put(&mut ram, at, value);
                }
                state.eip = ram.read_u32(state.esp).unwrap();
                state.esp += 4 + popped(target);
                if state.eip != HARNESS_EXIT {
                    resumed.insert(state.eip);
                }
            }

            let result = Runner { max_transfers: 10_000 }.run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            let same = match divided {
                None => matches!(&event, Some(Event::HarnessExit)),
                Some(pc) => {
                    divide_faults += 1;
                    matches!(&event, Some(Event::GuestException {
                        pc: at,
                        exception: runtime::events::GuestException::DivideError,
                        ..
                    }) if *at == pc)
                }
            };
            assert!(same, "{tag}: {divided:?}, {event:?}");
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{tag}");
            assert_eq!(
                [cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi],
                [
                    state.eax, state.ecx, state.edx, state.ebx, state.esp, state.ebp, state.esi, state.edi
                ],
                "{tag}"
            );
            assert_eq!(cpu.eflags & 0x400, state.eflags & 0x400, "{tag}");
            assert_eq!(cpu.eflags_defined, state.eflags_defined, "{tag}");
            let defined = cpu.eflags_defined;
            assert_eq!(cpu.eflags & defined, state.eflags & defined, "{tag}");
            assert_eq!(cpu.xmm, state.xmm, "{tag}");
            assert_eq!(cpu.x87, state.x87, "{tag}");
            assert_eq!(cpu.mxcsr, state.mxcsr, "{tag}");
            for &(start, len) in &regions {
                let want = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &tag);
            }
        }
        let divides = matches!(entry, 0x33_4d1f | 0x33_4eaf);
        assert_eq!(divide_faults > 0, divides, "{entry:#x} divide faults");
        // A body whose only calls are tail jumps resumes nowhere.
        let want: BTreeSet<_> = port.resumes.iter().copied().collect();
        assert_eq!(resumed, want, "{entry:#x} resume coverage");
    }
}
