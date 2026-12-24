//! Every port against the lifted retail body, through the installed override,
//! each callee replaced by the same recording fake on both sides. Cases run
//! clean, with the direction flag set, on a shallow or missing stack and
//! through wild pointers, and every retail instruction must have run.

use super::*;
use iced_x86::{Decoder, DecoderOptions};
use ir::interp::{Exit as Left, FlatMemory, Flow};
use lifted::code::StepError;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const THIS: u32 = WORLD + 0x1000;
const A: u32 = WORLD + 0x2000;
const B: u32 = WORLD + 0x3000;
const C: u32 = WORLD + 0x4000;
const NODES: u32 = WORLD + 0x5000;
const SP: u32 = WORLD + 0x1_8000;
const WILD: u32 = 0xfff0_0000;

/// What a case may write: the low stack, the voice globals, the fixture, the
/// stack and the end of memory.
const REGIONS: [(u32, u32); 5] = [
    (0, 0x1000),
    (0x0048_4000, 0x1000),
    (WORLD, 0x6000),
    (SP - 0x1000, 0x2000),
    (SIZE - 0x1000, 0x1000),
];

#[test]
fn the_ports_are_ordered_apart_and_name_their_resumes() {
    assert_eq!(PORTS.len(), 42);
    let bytes: usize = PORTS
        .iter()
        .map(|p| p.len + tail(p.entry).map_or(0, |(_, len, _)| len))
        .sum();
    assert_eq!(bytes, 2570);
    let mut claimed: BTreeSet<_> = entries().collect();
    assert_eq!(claimed.len(), PORTS.len());
    for pair in PORTS.windows(2) {
        assert!(
            pair[0].entry + pair[0].len as u32 <= pair[1].entry,
            "{:#x}",
            pair[1].entry
        );
    }
    for port in PORTS {
        for &pc in port.resumes {
            assert!(claimed.insert(pc), "duplicate resume {pc:#x}");
        }
        let body = port.entry..port.entry + port.len as u32;
        assert!(
            port.resumes.iter().all(|pc| body.contains(pc)
                || tail(port.entry)
                    .is_some_and(|(start, len, _)| (start..start + len as u32).contains(pc))),
            "{:#x}",
            port.entry
        );
    }
    assert_eq!(claimed.len(), 42 + 27);
}

#[test]
fn talker_status_resumes_after_the_call_in_the_shared_tail() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, SIZE - WORLD, Permissions::RW)
        .unwrap();
    for (addr, value) in [
        (SP, HARNESS_EXIT),
        (SP + 4, THIS),
        (SP + 8, 2),
        (SP + 12, B),
        (THIS + 0x30, A),
    ] {
        mem.set_u32(addr, value).unwrap();
    }
    let mut cpu = CpuAbi {
        esp: SP,
        ..Default::default()
    };
    let call = talker_status(&mut cpu, &mut mem, 0x33_2db2).unwrap();
    assert_eq!(call, TransferAbi::call(0x33_4e49, 0x33_28e4));
    assert_eq!((cpu.ecx, cpu.esp), (A, SP - 8));
    assert_eq!(mem.u32(SP - 4).unwrap(), B);
    let resume = mem.ret(&mut cpu, 4).unwrap().target_pc;
    assert_eq!(resume, call.resume_pc);
    cpu.eax = 0x1234;
    let ret = talker_status(&mut cpu, &mut mem, resume).unwrap();
    assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT));
    assert_eq!((cpu.eax, cpu.esp), (0x1234, SP + 16));
}

/// Xorshift, shared so that a pick may draw while listing its choices.
struct Random(Cell<u32>);

impl Random {
    fn new(seed: u32) -> Self {
        Self(Cell::new(seed | 1))
    }

    fn next(&self) -> u32 {
        let mut x = self.0.get();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0.set(x);
        x
    }

    fn pick<const N: usize>(&self, from: [u32; N]) -> u32 {
        from[self.next() as usize % N]
    }
}

fn put(ram: &mut FlatMemory, at: u32, value: u32) {
    assert!(ram.load(at, &value.to_le_bytes()), "{at:#x}");
}

fn put16(ram: &mut FlatMemory, at: u32, value: u16) {
    assert!(ram.load(at, &value.to_le_bytes()), "{at:#x}");
}

fn get(ram: &FlatMemory, at: u32) -> u32 {
    let at = at as usize;
    u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap())
}

/// A pointer a case may replace with a wild one.
#[derive(Clone, Copy)]
enum Slot {
    Ecx,
    Arg(usize),
    Field(u32),
}

fn node(i: u32) -> u32 {
    NODES + i * 0x40
}

/// A list of `count` buffers linked through `+0xc` and `+0x10`, with times
/// from a small set so that they collide.
fn list(ram: &mut FlatMemory, count: u32, r: &mut Random) {
    for i in 0..8 {
        put(ram, node(i), r.pick([0, 1, 2]));
        put(ram, node(i) + 4, r.pick([0, 0, 1]));
        put(
            ram,
            node(i) + 0xc,
            if i > 0 && i < count { node(i - 1) } else { 0 },
        );
        put(
            ram,
            node(i) + 0x10,
            if i + 1 < count { node(i + 1) } else { 0 },
        );
    }
}

/// A header `read_wav_header` accepts, half the time with one field spoiled.
fn header(ram: &mut FlatMemory, at: u32, r: &mut Random) {
    let size = r.pick([0x55, 0x100, 0x4000, 0x41]);
    for (offset, value) in [
        (0, get(ram, RIFF_TAG)),
        (4, size),
        (8, get(ram, WAVE_TAG)),
        (0xc, get(ram, FORMAT_TAG)),
        (0x10, 0x40),
        (0x28, 4),
        (0x54, get(ram, DATA_TAG)),
        (0x58, size.wrapping_sub(0x54)),
    ] {
        put(ram, at + offset, value);
    }
    for (offset, value) in [(0, 0xa), (2, 1), (0xe, 0x10), (0x10, 0x2e), (0x12, 0x10)] {
        put16(ram, at + 0x14 + offset, value);
    }
    if r.next() & 1 == 0 {
        let offset = r.pick([
            0, 4, 8, 0xc, 0x10, 0x14, 0x16, 0x22, 0x24, 0x26, 0x28, 0x54, 0x58,
        ]);
        let value = r.pick([0, 0x40, r.next()]);
        put(ram, at + offset, value);
    }
}

fn case_of(
    entry: u32,
    case: u32,
    ram: &mut FlatMemory,
    r: &mut Random,
) -> (CpuAbi, [u32; 4], Vec<Slot>) {
    let cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: r.next(),
        ecx: THIS,
        edx: r.next(),
        ebx: r.next(),
        ebp: r.next(),
        esi: r.next(),
        edi: r.next(),
        eflags: if case & 1 == 0 { 2 } else { 0x8d7 },
        ..CpuAbi::default()
    };
    let mut args = [r.next(), r.next(), r.next(), r.next()];
    let mut slots = vec![Slot::Ecx];
    let t = |offset: u32| THIS + offset;
    match entry {
        0x33_2706 => put(ram, t(0x14), r.pick([0, r.next()])),
        0x33_2b62 => args[0] = r.pick([0, 1, 2, 3, r.next()]),
        0x33_2c9c => {
            put(ram, A + 8, B);
            args[1] = r.pick([0, C]);
            args[2] = r.pick([0, C + 4]);
            args[3] = r.pick([0, C + 8]);
            slots = vec![Slot::Arg(1), Slot::Arg(2), Slot::Arg(3), Slot::Field(A + 8)];
        }
        0x33_2d94 => {
            args[0] = C;
            slots = vec![Slot::Arg(0)];
        }
        0x33_2da3 | 0x33_2db2 => {
            let index = r.next() % 4;
            args = [THIS, index, B, 0];
            put(ram, THIS, r.pick([0, 1, 1, 1]));
            put(ram, t(8), r.pick([0, 2, 3]));
            put(ram, t(0x28 + index * 4), r.pick([0, 0, A]));
            put(ram, t(0x38), A);
            put(ram, t(0x3c), r.next() % 3);
            for i in 0..3 {
                put(ram, A + 0x7c * i, r.pick([i, u32::MAX]));
            }
            // The second argument is a controller index, not a pointer.
            slots = vec![Slot::Arg(0), Slot::Field(t(0x38))];
        }
        0x33_48ac => {
            args[0] = B;
            slots.push(Slot::Arg(0));
        }
        0x33_3130 => {
            put(ram, SETTINGS, A);
            slots = vec![Slot::Field(SETTINGS)];
        }
        0x33_3230 => {
            put(ram, t(0xc), r.pick([0, 1, 3]));
            put(ram, t(8), A);
            slots.push(Slot::Field(t(8)));
        }
        0x33_325b | 0x33_330f | 0x33_4127 => put(ram, SETTINGS, r.next()),
        0x33_40a4 => put(ram, t(0x64), r.pick([0, 1, 2])),
        0x33_40bf => {
            put(ram, t(0x74), r.pick([0x13, 0x14, 1000, r.next()]));
            put(ram, t(0x78), r.pick([0, 0x20, 980, 1000, r.next()]));
        }
        0x33_40f3 => {
            put(ram, t(0x98), r.pick([0, 1, 4, 8]));
            for i in 0..8 {
                put(ram, t(0x18 + 8 * i), r.pick([1, 2]));
                put(ram, t(0x1c + 8 * i), r.pick([1, 2]));
            }
            (args[0], args[1]) = (r.pick([1, 2]), r.pick([1, 2]));
        }
        0x33_43ae | 0x33_43ec => put(ram, t(0x98), r.pick([0, 1, 7, 8, 9])),
        0x33_44bc => {
            put(ram, t(0x98), r.pick([0, 3, 7, 8]));
            args[0] = A;
            put(ram, A + 0x64, r.pick([0, 1, 1, 2]));
            slots.push(Slot::Arg(0));
        }
        0x33_46cf | 0x33_47ce | 0x33_48f9 => {
            let length = r.pick([0, 1, 3, 4, 7, 0x40, 0xa3]);
            put(ram, t(0x2c), length);
            match entry {
                0x33_46cf => {
                    put(ram, t(0x1c), r.pick([0, 1]));
                    put(ram, t(0), A + 0x200);
                    put(ram, t(0xc), A + 0x400);
                    put(ram, t(0x24), B + 0x200);
                    slots.extend([Slot::Field(t(0)), Slot::Field(t(0xc)), Slot::Field(t(0x24))]);
                }
                0x33_47ce => {
                    put(ram, t(0x88), r.pick([0, 1, 2, 3]));
                    put(ram, t(0x24), A + 0x200);
                    slots.push(Slot::Field(t(0x24)));
                    for i in 0..4 {
                        put(ram, t(0x4c + 0xc * i), B + 0x200 + 0x100 * i);
                        slots.push(Slot::Field(t(0x4c + 0xc * i)));
                    }
                }
                _ => {
                    put(ram, t(0x20), r.pick([0, A]));
                    put(ram, A + 0xc, r.pick([0, 1]));
                    put(ram, t(0x24), B + 0x200);
                    slots.extend([Slot::Field(t(0x20)), Slot::Field(t(0x24))]);
                }
            }
        }
        0x33_4796 => {
            put(ram, t(0x44), r.pick([0, 1]));
            put(ram, t(0x20), A);
            slots.push(Slot::Field(t(0x20)));
        }
        0x33_48c8 => {
            put(ram, t(0x20), r.pick([0, A]));
            slots.push(Slot::Field(t(0x20)));
        }
        0x33_6236 => {
            put(ram, ACTIVATION, r.pick([0, 0, r.next()]));
            put(ram, ACTIVATION + 4, r.pick([0, 0, r.next()]));
        }
        0x33_626e => {
            let period = r.pick([0, 1, 2, 3, r.next()]);
            let high = r.pick([0, 1, r.next()]);
            put(ram, ACTIVATION + 0xc, high);
            put(ram, ACTIVATION + 8, period);
            args[0] = r.pick([period >> 1 | high << 31, 0, r.next()]);
            args[1] = r.pick([high >> 1, high >> 1, r.next()]);
        }
        0x33_6384 => {
            put(ram, t(0xc), r.pick([1, 2, 0x140, r.next()]));
            put(ram, t(0x30), r.next() & 0xfff);
            put(
                ram,
                t(0x4c),
                r.pick([0, 0x10, 0x100, 0x800, 0xf00, r.next()]),
            );
            args[0] = r.next() & r.pick([0xfff, 0xfff, 0x1fff, u32::MAX]);
            args[1] = C;
            slots.push(Slot::Arg(1));
        }
        0x33_6431 => {
            list(ram, r.pick([1, 2, 3]), r);
            put(ram, C, node(0));
            put(ram, C + 4, r.pick([0, node(1)]));
            args[0] = C;
            // Sometimes the tail is the head, which empties it.
            args[1] = r.pick([0, C, C + 4]);
            slots = vec![
                Slot::Arg(0),
                Slot::Arg(1),
                Slot::Field(C),
                Slot::Field(node(0) + 0x10),
            ];
        }
        0x33_645b => {
            list(ram, r.pick([1, 2, 5]), r);
            put(ram, t(0x18), r.pick([0, node(0), node(0), node(0)]));
            (args[0], args[1]) = (r.pick([0, 1, 2]), r.pick([0, 0, 1]));
            slots.extend([Slot::Field(t(0x18)), Slot::Field(node(1) + 0x10)]);
        }
        0x33_6494 => {
            let count = r.pick([0, 1, 2, 4]);
            list(ram, count, r);
            // Ascending from the head, as the queue keeps them.
            for i in 0..count {
                put(ram, node(i), i);
                put(ram, node(i) + 4, i / 2);
            }
            put(ram, node(7), r.pick([0, 1, 2, 3, 4]));
            put(ram, node(7) + 4, r.pick([0, 0, 1, 2]));
            put(ram, t(0x18), if count == 0 { 0 } else { node(0) });
            let tail = if count == 0 { 0 } else { node(count - 1) };
            put(ram, t(0x1c), if r.next() % 8 == 0 { 0 } else { tail });
            args[0] = node(7);
            slots.extend([Slot::Arg(0), Slot::Field(t(0x18)), Slot::Field(t(0x1c))]);
        }
        0x33_65a1 | 0x33_6bd9 => {
            list(ram, 2, r);
            put(ram, t(0x14), r.pick([0, node(0)]));
            args[0] = node(1);
            slots.push(Slot::Field(t(0x14)));
            if entry == 0x33_65a1 {
                slots.push(Slot::Arg(0));
            }
        }
        0x33_6a85 => put(ram, t(0x54), r.pick([0, 1, 2, 5])),
        0x33_6d64 => {
            let mask = r.pick([0x1f, 0x7f, 0xffff]);
            for i in 0..0x140 {
                put16(ram, A + 2 * i, (r.next() & mask) as u16);
            }
            args[0] = A;
            args[1] = r.pick([0, 0x1f, 0x7f, 0x7fff, 0x8000, r.next()]);
            slots = vec![Slot::Arg(0)];
        }
        0x33_6ea6 => {
            put(ram, t(4), r.pick([0, 0x7f, 0xff, r.next()]));
            put(ram, t(8), r.pick([0, 0x751c, 0x7530, 0x7531, r.next()]));
            put(ram, t(0xc), r.pick([0, 1]));
            put(ram, t(0x14), r.pick([0, 0xb4, 0xc8, 0xdc, r.next()]));
        }
        0x33_7004 => {
            args[0] = B + 0x200;
            slots.push(Slot::Arg(0));
        }
        0x33_739f => {
            header(ram, B + 0x200, r);
            args[0] = B + 0x200;
            slots.push(Slot::Arg(0));
        }
        _ => {}
    }
    (cpu, args, slots)
}

/// How a case is made to fail or vary: not at all, the direction flag, the
/// stack or a wild pointer.
fn disturb(
    mode: u32,
    cpu: &mut CpuAbi,
    args: &mut [u32; 4],
    slots: &[Slot],
    ram: &mut FlatMemory,
    r: &mut Random,
) {
    match mode {
        1 => cpu.eflags |= DF,
        // Every depth a body reaches, down to no stack at all.
        2 => cpu.esp = r.pick([(r.next() % 0x40) & !3, SIZE - 4, SIZE - 8, SIZE - 0xc, WILD]),
        3 if !slots.is_empty() => {
            let wild = r.pick([
                WILD,
                SIZE - 4,
                SIZE - 0x10,
                SIZE - 0x38,
                SIZE - 0x58,
                SIZE - 0x90,
            ]);
            match slots[r.next() as usize % slots.len()] {
                Slot::Ecx => cpu.ecx = wild,
                Slot::Arg(i) => args[i] = wild,
                Slot::Field(at) => put(ram, at, wild),
            }
        }
        _ => {}
    }
}

fn popped(target: u32) -> u32 {
    match target {
        0x33_2706 | 0x33_2b62 | 0x33_65a1 | 0x33_6ea6 | 0x33_4e41 | 0x33_43ec | 0x33_4e49 => 4,
        0x33_6431 | 0x33_6d64 | 0x33_40f3 => 8,
        0x32_0d00 | 0x37_2c70 => 0x10,
        _ => 0,
    }
}

/// The registers a fake callee leaves on a case's `n`th call. Both sides run
/// this one.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) {
    let r = Random::new(seed.wrapping_mul(0x9e37_79b9) ^ n.wrapping_mul(0x85eb_ca6b) ^ target);
    let inputs = *cpu;
    cpu.eax = r.next();
    cpu.ecx = r.next();
    cpu.edx = r.next();
    cpu.eflags = r.pick([2, 0x8d7]) | (inputs.eflags & DF);
    cpu.eflags_defined = u32::MAX;
    match target {
        0x33_2706 => cpu.eax = r.pick([0, A, A, A, A, A, A, WILD]),
        0x33_2b62 => cpu.eax = r.pick([inputs.esi, r.next()]),
        0x33_46cf | 0x33_47ce | 0x33_40f3 | 0x33_6d64 => cpu.eax = r.pick([0, 1, 1, r.next()]),
        0x32_0d00 => cpu.eax = r.pick([r.next() & 0xfff, r.next()]),
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_voice_stream_method_matches_retail_cpu_memory_events_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    for port in PORTS {
        let entry = port.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let bytes = image.xbe.bytes_at(entry, port.len).unwrap();
        assert_eq!(fnv32(bytes), port.hash, "{entry:#x}");
        let mut instructions: Vec<_> =
            Decoder::with_ip(32, bytes, entry.into(), DecoderOptions::NONE)
                .into_iter()
                .collect();
        if let Some((pc, len, hash)) = tail(entry) {
            let body = image.xbe.bytes_at(pc, len).unwrap();
            assert_eq!(fnv32(body), hash);
            assert_eq!(
                instructions.last().unwrap().near_branch_target(),
                u64::from(pc)
            );
            instructions.extend(Decoder::with_ip(32, body, pc.into(), DecoderOptions::NONE));
        }
        let returns: Vec<_> = instructions
            .iter()
            .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
            .map(|ins| ins.next_ip32())
            .collect();
        assert_eq!(returns.as_slice(), port.resumes, "{entry:#x}");

        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &pristine, 1).unwrap();
        let mut dispatch = Dispatch::default();
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let pages: BTreeSet<_> = instructions
            .iter()
            .map(|ins| ins.ip32())
            .chain(port.calls.iter().copied())
            .map(|pc| pc & !0xfff)
            .collect();
        for page in pages {
            mem.protect_range(page, 0x1000, Permissions::RX).unwrap();
        }
        let calls = Arc::new(Mutex::new(Vec::<CpuAbi>::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for &target in port.calls {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let n = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(*cpu);
                    calls.len() as u32 - 1
                };
                callee(target, cpu, n, seed.load(Ordering::Relaxed));
                ctx.memory().ret(cpu, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);

        let mut resumed = BTreeSet::new();
        let mut ran = BTreeSet::new();
        let mut memory_faults = 0;
        for case in 1..=4_000u32 {
            let tag = format!("{entry:#x} case {case}");
            let mut r = Random::new(entry ^ case.wrapping_mul(0x9e37_79b9));
            for (start, len) in REGIONS {
                let range = start as usize..(start + len) as usize;
                ram.bytes[range.clone()].copy_from_slice(&pristine[range]);
            }
            for at in (WORLD..WORLD + 0x6000)
                .chain(SP - 0x200..SP + 0x100)
                .step_by(4)
            {
                put(&mut ram, at, r.next());
            }
            let (mut cpu, mut args, slots) = case_of(entry, case, &mut ram, &mut r);
            disturb(case % 4, &mut cpu, &mut args, &slots, &mut ram, &mut r);
            for (i, value) in std::iter::once(HARNESS_EXIT).chain(args).enumerate() {
                let at = cpu.esp.wrapping_add(4 * i as u32);
                if at <= SIZE - 4 {
                    put(&mut ram, at, value);
                }
            }
            for (start, len) in REGIONS {
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let mut left = None;
            let mut steps = 0;
            let mut expected = loop {
                steps += 1;
                assert!(steps < 200_000, "{tag} runs on");
                ran.insert(lifted::cpu::from_interp(&oracle).eip);
                let step = lifted::code::step_original(&mut code, &mut oracle, &mut ram);
                let mut at = lifted::cpu::from_interp(&oracle);
                let flow = match step {
                    Ok(flow) => flow,
                    Err(StepError::Exit(exit)) => {
                        left = Some(exit);
                        break at;
                    }
                    Err(error) => panic!("{tag}: {error:?}"),
                };
                let target = match flow {
                    Flow::Return { target } if target == HARNESS_EXIT => break at,
                    Flow::Call {
                        target,
                        continuation,
                    } => {
                        assert!(
                            port.calls.contains(&target),
                            "{tag}: unexpected {target:#x}"
                        );
                        assert_eq!(get(&ram, at.esp), continuation, "{tag}");
                        target
                    }
                    _ => continue,
                };
                let resume = get(&ram, at.esp);
                let n = seen.len() as u32;
                seen.push(at);
                callee(target, &mut at, n, case);
                at.eip = resume;
                at.esp = at.esp.wrapping_add(4 + popped(target));
                resumed.insert(resume);
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner {
                max_transfers: 4_000,
            }
            .run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            let same = match &left {
                None => matches!(event, Some(Event::HarnessExit)),
                Some(Left::Memory { fault, .. }) => {
                    memory_faults += 1;
                    // A memory fault does not publish EIP.
                    expected.eip = cpu.eip;
                    matches!(&event, Some(Event::MemoryFault { fault: got, .. })
                        if got.addr == fault.addr && (got.access == runtime::guest::Access::Write) == fault.write)
                }
                Some(_) => false,
            };
            assert!(same, "{tag}: {left:?}, {event:?}");
            assert_eq!(cpu, expected, "{tag}: {left:?}");
            assert_eq!(*calls.lock().unwrap(), seen, "{tag} calls");
            for (start, len) in REGIONS {
                let want = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &tag);
            }
        }

        let want: BTreeSet<_> = port.resumes.iter().copied().collect();
        assert_eq!(resumed, want, "{entry:#x} resume coverage");
        let missed: Vec<_> = instructions
            .into_iter()
            .map(|instruction| instruction.ip32())
            .filter(|pc| !ran.contains(pc))
            .collect();
        assert!(
            missed.is_empty(),
            "{entry:#x} instructions never ran: {missed:x?}"
        );
        assert!(memory_faults > 0, "{entry:#x} memory faults");
    }
}
