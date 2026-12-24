//! Every port against the lifted retail body, each callee replaced by the
//! same recording stub on both sides.

use super::*;
use ir::interp::FlatMemory;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

const PAGE: u32 = 0x1000;
/// Kernel thunks share their page with code, so it stays executable.
const THUNKS: u32 = 0x41_1000;
const PAGES: [u32; 5] = [THUNKS, 0x41_7000, 0x47_6000, 0x48_4000, 0x4c_9000];
const ARENA: u32 = 0x60_0000;
const ARENA_END: u32 = 0x61_0000;
/// The object under test: a local talker, the mode, or the peer queues.
const THIS: u32 = 0x60_0800;
/// The player queue, and the packet and stream buffers.
const QUEUE: u32 = 0x60_3000;
const DATA: u32 = 0x60_4000;
const OUT: u32 = 0x60_5000;
const SETUP: u32 = 0x60_6000;
const OBJECT: u32 = 0x60_6100;
const VTABLE: u32 = 0x60_6200;
const DEVICE: u32 = 0x60_6400;
const LOCALS: u32 = 0x60_6600;
const LOCAL: u32 = 0x60_6800;
const TALKERS: u32 = 0x60_6a00;
const RECORD: u32 = 0x60_7000;
const LEVELS: u32 = 0x60_8000;
const SLOTS: u32 = 0x60_a000;
const BUFFER: u32 = 0x60_b000;
const SP: u32 = 0x60_f000;
const ROUNDS: u32 = 256;

/// Stand-ins for the imports and virtual methods.
const RAISE: u32 = 0x3_0010;
const LOWER: u32 = 0x3_0020;
const ARM: u32 = 0x3_0030;
const CANCEL: u32 = 0x3_0040;
const TIMER: u32 = 0x3_0050;
const DPC: u32 = 0x3_0060;
const RELEASE: u32 = 0x3_0070;
const METHOD: u32 = 0x3_0080;
const PROCESS: u32 = 0x3_0090;
const CLEANUP: u32 = 0x3_00a0;
const FEED: u32 = 0x3_00b0;
const NOTIFY: u32 = 0x3_00c0;
/// A talker's stream and the controller, whose slots take fewer and more
/// arguments than the same slots of `OBJECT`.
const STREAM: u32 = 0x60_c000;
const STREAM_VTABLE: u32 = 0x60_c100;
const CONTROLLER: u32 = 0x60_c200;
const CONTROLLER_VTABLE: u32 = 0x60_c300;
const INDIRECT: [u32; 12] = [
    RAISE, LOWER, ARM, CANCEL, TIMER, DPC, RELEASE, METHOD, PROCESS, CLEANUP, FEED, NOTIFY,
];

type Call = [u32; 16];

/// The bytes each callee pops.
fn popped(target: u32) -> u32 {
    match target {
        0x41_1143 => 28,
        ARM | PROCESS => 16,
        0x5_5b40 | 0x5_5e10 | 0x37_b827 | 0x02_0670 | 0x03_18d0 => 16,
        0x5_6df0 | 0x5_65c0 | 0x5_5c40 | 0x33_365f | 0x33_36a2 | 0x33_478e | DPC | FEED | NOTIFY => 12,
        0x5_3890 | 0x33_463f | 0x33_4677 | 0x33_48ac | 0x33_4c43 | 0x33_5838 | 0x33_5a93 | 0x33_59ea | 0x37_b81d
        | 0x37_c70a | 0x33_7550 | TIMER => 8,
        0x5_3720 | 0x5_5130 | 0x5_6000 | 0x33_4b8b | 0x33_4ca5 | 0x33_4d1f | 0x33_52c2 | 0x33_50e8 | 0x33_340a
        | 0x33_34ed | 0x33_3515 | 0x33_2b62 | 0x33_2706 | 0x33_37bc | 0x33_3cb7 | 0x33_3b72 | 0x33_5b34 | 0x33_5b9e
        | 0x33_3139 | 0x33_3d58 | 0x33_3c3c | 0x33_3d31 | 0x33_3171 | 0x37_9f2a | CANCEL | RELEASE => 4,
        _ => 0,
    }
}

/// What a callee leaves: its answer in EAX, and garbage in the volatile
/// registers and flags. `count` is the mode's talker count.
fn answer(target: u32, seed: u32, index: usize, count: u32, cpu: &mut CpuAbi) {
    let mut rng = Rng(u64::from(seed) << 32 | (index as u64) << 24 | u64::from(target));
    let noise = rng.next_u64() as u32;
    let some = rng.below(4) != 0;
    let pointer = |at: u32| if some { at } else { 0 };
    cpu.eax = match target {
        0x33_463f => pointer(BUFFER),
        0x33_365f => {
            if some {
                0
            } else {
                RECORD
            }
        }
        0x33_36d9 => pointer(RECORD),
        0x33_2706 => RECORD + 0x100,
        0x33_36a2 => rng.below(count + 1),
        0x33_59d0 => rng.below(4),
        0x5_4a20 => rng.below(5).wrapping_sub(1),
        0x5_5c40 => [u32::MAX, 0, 13, 15, 28][rng.below(5) as usize],
        0x5_5e10 => [u32::MAX, 0, 11, 13][rng.below(4) as usize],
        0x33_48c8 | 0x33_47b2 | 0x33_48f9 | 0x33_6525 | 0x5_3720 | 0x5_5130 | 0x5_49d0 => noise << 8 | u32::from(some),
        _ if some => noise,
        _ => 0,
    };
    (cpu.ecx, cpu.edx) = (rng.next_u64() as u32, rng.next_u64() as u32);
    cpu.eflags = (cpu.eflags & !0x8d5) | (noise & 0x8d5);
    cpu.eflags_defined |= 0x8d5;
}

fn record(target: u32, cpu: &CpuAbi, stack: [u32; 5]) -> Call {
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
        stack[4],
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
    for (at, value) in [
        (SERVER_PLAYER, rng.below(4)),
        (SETTINGS, SETUP),
        (CAPTURE_UP, rng.below(2)),
        (DEFAULT_LEVEL, rng.next_u64() as u32),
        (RAISE_IRQL, RAISE),
        (LOWER_IRQL, LOWER),
        (SET_TIMER, ARM),
        (CANCEL_TIMER, CANCEL),
        (INIT_TIMER, TIMER),
        (INIT_DPC, DPC),
        (SETUP, OBJECT),
        (SETUP + 4, rng.below(20)),
        (SETUP + 0x24, rng.below(2)),
        (OBJECT, VTABLE),
        (VTABLE + 4, RELEASE),
        (VTABLE + 8, METHOD),
        (VTABLE + 0x10, PROCESS),
        (STREAM, STREAM_VTABLE),
        (STREAM_VTABLE + 4, RELEASE),
        (STREAM_VTABLE + 0x10, FEED),
        (CONTROLLER, CONTROLLER_VTABLE),
        (CONTROLLER_VTABLE + 4, NOTIFY),
        (RECORD + 0x108, RECORD + 0x140),
        (RECORD + 0x154, rng.next_u64() as u32),
    ] {
        put(ram, at, value);
    }
}

fn maybe(rng: &mut Rng, at: u32) -> u32 {
    if rng.below(4) == 0 { 0 } else { at }
}

/// A local talker at `THIS`.
fn talker(entry: u32, rng: &mut Rng, ram: &mut FlatMemory) {
    let device = if matches!(entry, 0x33_4b23 | 0x33_4e41 | 0x33_52fc) {
        DEVICE
    } else {
        maybe(rng, DEVICE)
    };
    if entry == 0x33_4e41 {
        put(ram, DEVICE + 0x20, maybe(rng, BUFFER));
    }
    let written = rng.below(8);
    for (offset, value) in [
        (0, if entry == 0x33_4abf { BUFFER } else { rng.below(4) }),
        (4, OBJECT),
        (8, maybe(rng, OBJECT)),
        (0x10, maybe(rng, BUFFER)),
        (0x14, maybe(rng, BUFFER)),
        (0x18, device),
        (0x24, rng.below(2)),
        (0x28, rng.below(5)),
        (0x30, [0, 0x14, 0x140, 0x154, 0x168][rng.below(5) as usize]),
        (0x38, rng.below(3)),
        (0x64, rng.below(6)),
        (0x68, maybe(rng, BUFFER)),
        (0x6c, rng.below(8)),
        (0x70, written),
    ] {
        put(ram, THIS + offset, value);
    }
    if entry == 0x33_4bc6 || entry == 0x33_54fe || entry == 0x33_52e2 || entry == 0x33_542e {
        put(ram, THIS + 4, maybe(rng, OBJECT));
    }
    if entry == 0x33_52fc {
        put(ram, THIS + 4, STREAM);
    }
    if entry == 0x33_5466 {
        put(ram, THIS + 4, if rng.below(2) == 0 { 0 } else { OBJECT });
    }
}

/// The voice chat mode at `THIS`, with its lists and event queue.
fn mode(rng: &mut Rng, ram: &mut FlatMemory) -> u32 {
    let count = 1 + rng.below(4);
    let locals = rng.below(4);
    for (offset, value) in [
        (0, VTABLE),
        (8, LOCALS),
        (0xc, locals),
        (0x10, maybe(rng, SLOTS)),
        (0x14, count),
        (0x18, count),
        (0x1c, rng.below(4)),
        (0x20, TALKERS),
        (0x24, maybe(rng, BUFFER)),
        (0xfc, rng.below(5)),
        (0x100, rng.below(40)),
    ] {
        put(ram, THIS + offset, value);
    }
    for i in 0..5 {
        put(ram, THIS + 0x6c + 8 * i, rng.below(4));
        put(ram, THIS + 0x70 + 8 * i, rng.below(4));
        let (local, talker) = (LOCAL + 0x20 * i, RECORD + 0x200 + 0x80 * i);
        put(ram, LOCALS + 4 * i, local);
        put(ram, local + 0x18, DEVICE);
        put(ram, TALKERS + 4 * i, talker);
        for (offset, value) in [
            (0, rng.below(2)),
            (4, rng.below(2)),
            (0x14, rng.below(2)),
            (0x24, LEVELS + 0x400 * i),
        ] {
            put(ram, talker + offset, value);
        }
        put(ram, SLOTS + 0x50 + 0x60 * i, rng.below(2).wrapping_sub(1));
    }
    count
}

/// The packet queues: one player's at `QUEUE`, a peer's sixteen at `THIS`.
fn queues(rng: &mut Rng, ram: &mut FlatMemory) {
    byte(ram, QUEUE, u8::from(rng.below(8) != 0));
    put(ram, QUEUE + 4, rng.below(4));
    half(ram, QUEUE + 8, rng.next_u64() as u16);
    for i in 0..4 {
        half(ram, QUEUE + 0x16 + 0x12 * i, rng.next_u64() as u16 & 0x800f);
        half(ram, QUEUE + 0x12 + 0x12 * i, rng.below(2) as u16);
    }
    for player in 0..16 {
        put(ram, QUEUE + 0x130 + 4 * player, rng.below(4));
    }
    byte(ram, THIS, u8::from(rng.below(8) != 0));
    for player in 0..16 {
        let at = THIS + 4 + 0x170 * player;
        byte(ram, at, u8::from(rng.below(4) == 0));
        half(ram, at + 8, rng.next_u64() as u16 & 0xf);
        for listener in 0..16 {
            put(ram, at + 0x130 + 4 * listener, rng.below(4));
        }
    }
}

/// An incoming stream: a count, then short records of small values.
fn stream(rng: &mut Rng, ram: &mut FlatMemory, at: u32) {
    byte(ram, at, rng.below(2) as u8);
    byte(ram, at + 1, [0, 1, 2, 3, 5, 17][rng.below(6) as usize]);
    for offset in 2..0x200 {
        byte(ram, at + offset, rng.below(3) as u8);
    }
}

/// Registers and up to five stack arguments for one port.
fn inputs(entry: u32, rng: &mut Rng, ram: &mut FlatMemory) -> (CpuAbi, [u32; 5]) {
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
        eflags: 2 | (rng.below(2) << 10) | (rng.next_u64() as u32 & 0x8d5),
        eflags_defined: 0x8d5,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut args = [OUT, rng.below(2), rng.below(2), rng.below(4), rng.below(4)];
    queues(rng, ram);
    if (0x33_4ab2..0x33_5700).contains(&entry) {
        talker(entry, rng, ram);
    } else if entry >= 0x33_0000 {
        let count = mode(rng, ram);
        match entry {
            // The mode's cleanup at slot +8 takes no arguments. The
            // device method at the same offset pops three words.
            0x33_3fa1 => {
                put(ram, THIS, VTABLE + 0x40);
                put(ram, VTABLE + 0x48, CLEANUP);
            }
            0x33_37bc => args[0] = rng.below(count),
            0x33_3c3c | 0x33_3cb7 => args[0] = rng.below(4),
            0x33_3b72 => args[0] = rng.below(2),
            0x33_353c => args[0] = OUT,
            0x33_3553 => args[0] = DEVICE,
            // Ids to match against the talkers'.
            0x33_365f | 0x33_36a2 => args = [rng.below(2), rng.below(2), 0, 0, 0],
            0x33_36d9 => {
                put(ram, THIS + 0x10, SLOTS);
                put(ram, THIS + 0x14, rng.below(count + 1));
            }
            0x33_378b => args = [OUT, OUT + 0x100, 0, 0, 0],
            _ => {}
        }
    }
    match entry {
        0x33_4c43 | 0x33_4c74 => args[1] = rng.below(2),
        0x33_51a9 | 0x33_51c0 => args = [THIS, OUT, rng.below(2), 0, 0],
        0x33_52c2 => args[0] = rng.below(2),
        0x33_54fe => args[0] = CONTROLLER,
        0x33_3d31 | 0x33_3d58 => args[0] = OUT,
        0x5_5b40 => {
            cpu.ebx = OUT;
            put(ram, QUEUE + 4, rng.below(17));
            args = [QUEUE, DATA, rng.below(9), OUT + 8, 0];
        }
        0x5_5c40 => {
            (cpu.eax, cpu.esi, cpu.edx) = (rng.below(19).wrapping_sub(1), QUEUE, OUT);
            put(ram, QUEUE + 4, rng.below(4));
            args = [OUT + 0x800, rng.below(80), rng.below(2), 0, 0];
            // A packet that only this listener still waits for drains its
            // mask, which alone reaches the call that compacts the queue.
            if cpu.eax < 16 && rng.below(4) == 0 {
                let listener = 1u16 << cpu.eax;
                byte(ram, QUEUE, 1);
                half(ram, QUEUE + 8, listener);
                for i in 0..4 {
                    half(ram, QUEUE + 0x16 + 0x12 * i, listener);
                }
            }
        }
        0x5_5e10 => {
            put(ram, DATA + 0xc, rng.below(4));
            stream(rng, ram, OUT);
            args = [DATA, OUT, rng.below(120), rng.below(2), 0];
        }
        0x5_6000 => (cpu.eax, args[0]) = (QUEUE, rng.below(16)),
        0x5_6080 => args[0] = THIS,
        0x5_60e0 => cpu.eax = THIS,
        0x5_6130 => {
            cpu.eax = rng.below(16);
            args = [DATA, [9, 10][rng.below(2) as usize], OUT, 0, 0];
        }
        0x5_6160 => (cpu.ecx, cpu.edx) = (rng.below(4), THIS),
        0x5_6220 => (cpu.eax, cpu.esi) = (THIS, rng.below(4)),
        0x5_6380 => {
            cpu.eax = OUT;
            args = [THIS, rng.below(4), [0, 15, 200][rng.below(3) as usize], 0, 0];
        }
        0x5_64c0 => {
            cpu.eax = rng.below(200);
            stream(rng, ram, OUT);
            args = [THIS, OUT, 0, 0, 0];
        }
        _ => {}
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
    let mut resumes = BTreeSet::new();
    for port in PORTS {
        let body = port.entry..port.entry + port.len as u32;
        for &pc in port.resumes {
            assert!(resumes.insert(pc) && !entries().any(|entry| entry == pc), "{pc:#x}");
            assert!(
                body.contains(&pc)
                    || tails(port.entry)
                        .iter()
                        .any(|&(at, len, _)| (at..at + len as u32).contains(&pc)),
                "{pc:#x}"
            );
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_voice_chat_method_matches_retail_cpu_memory_and_calls() {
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
    let mut rng = Rng(0x33_4ab2);
    for port in PORTS {
        let entry = port.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let node = &graph.functions[&entry];
        for &pc in node.targets.union(&node.refs) {
            assert!(
                entries().chain(targets()).any(|target| target == pc),
                "{:#x} lost target {pc:#x}",
                entry
            );
        }
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );

        let mut mem = Guest::new();
        mem.map_zeroed(0x2_0000, THUNKS - 0x2_0000, Permissions::RX).unwrap();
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
        let count = Arc::new(AtomicU32::new(0));
        let calls = Arc::new(Mutex::new(Vec::<Call>::new()));
        for &target in &stubbed {
            let (seed, count, calls) = (seed.clone(), count.clone(), calls.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mem = ctx.memory();
                let mut stack = [0; 5];
                for (i, value) in (0..).zip(&mut stack) {
                    *value = mem.u32(cpu.esp + 4 * i)?;
                }
                let mut calls = calls.lock().unwrap();
                let index = calls.len();
                calls.push(record(target, cpu, stack));
                let (seed, count) = (seed.load(Ordering::Relaxed), count.load(Ordering::Relaxed));
                answer(target, seed, index, count, cpu);
                mem.ret(cpu, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut resumed = BTreeSet::new();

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
            let talkers = ram.read_u32(THIS + 0x14).unwrap().min(4);
            count.store(talkers, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut state = cpu;
            let mut expected_calls = Vec::new();
            loop {
                let mut oracle = lifted::cpu::to_interp(&state);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stubbed.contains(&c.eip)
                })
                .unwrap_or_else(|error| panic!("{tag}: {error:?}"));
                state = lifted::cpu::from_interp(&oracle);
                let target = state.eip;
                if target == HARNESS_EXIT {
                    break;
                }
                let stack = [0, 1, 2, 3, 4].map(|i| ram.read_u32(state.esp + 4 * i).unwrap());
                let index = expected_calls.len();
                assert!(index < 512, "{tag}: the body does not finish");
                expected_calls.push(record(target, &state, stack));
                answer(target, round, index, talkers, &mut state);
                state.eip = ram.read_u32(state.esp).unwrap();
                state.esp += 4 + popped(target);
                if state.eip != HARNESS_EXIT {
                    resumed.insert(state.eip);
                }
            }

            let result = Runner { max_transfers: 2_000 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{tag}: {result:?}"
            );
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
        // A body whose only calls are tail jumps resumes nowhere.
        let want: BTreeSet<_> = port.resumes.iter().copied().collect();
        assert_eq!(resumed, want, "{entry:#x} resume coverage");
    }
}
