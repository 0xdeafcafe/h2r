//! Every port against the lifted retail body, through the installed override,
//! each callee replaced by the same recording fake on both sides. Cases run
//! clean, with unmasked or pending x87 exceptions, with unmasked SSE
//! exceptions, on a shallow stack and through wild pointers.

use super::*;
use ir::interp::Exit as Left;
use lifted::code::StepError;
use runtime::{
    Runner, Runtime,
    events::{GuestException, StopReason},
    guest::Permissions,
    runner::HARNESS_EXIT,
};
use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const TALKERS: u32 = WORLD + 0x100;
const REMOTE: u32 = WORLD + 0x200;
const RECORD: u32 = WORLD + 0x1400;
const CLOCK_DATA: u32 = WORLD + 0x1500;
const TUNING_DATA: u32 = WORLD + 0x1600;
const BLOCK: u32 = WORLD + 0x2000;
const THIS: u32 = WORLD + 0x3000;
const TIMERS: u32 = WORLD + 0x3400;
const RECORDS: u32 = WORLD + 0x3800;
const SETTINGS: u32 = WORLD + 0x3a00;
const COUNT: u32 = WORLD + 0x3c00;
const PAIRS: u32 = WORLD + 0x3d00;
const SP: u32 = WORLD + 0x1_8000;
/// A warning's jump-table entry that is none of the four cases.
const DYNAMIC: u32 = WORLD + 0x1_f000;
const WILD: u32 = 0xfff0_0000;
const DF: u32 = 0x400;

/// What a case may write: the low stack, the jump table, the globals and the
/// fixture.
const REGIONS: [(u32, u32); 7] = [
    (0, 0x1000),
    (0x0005_7000, 0x1000),
    (0x0047_6000, 0x1000),
    (0x004c_9000, 0x1000),
    (0x004c_f000, 0x1000),
    (0x004e_6000, 0x1000),
    (WORLD, SIZE - WORLD),
];
const TUNING_PAGE: (u32, u32) = (0x0051_0000, 0x1000);

#[test]
fn the_ports_are_ordered_apart_and_name_their_resumes() {
    assert_eq!(PORTS.len(), 8);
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

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn pick<const N: usize>(&mut self, from: [u32; N]) -> u32 {
        from[self.next() as usize % N]
    }

    /// Mostly ordinary distances, with the values that raise exceptions.
    fn single(&mut self) -> u32 {
        if self.next() % 4 != 0 {
            return ((self.next() % 4001) as f32 / 100.0 - 20.0).to_bits();
        }
        self.pick([
            0,
            0x8000_0000,
            1.0f32.to_bits(),
            0x0000_0001,
            0x7f80_0000,
            0xff80_0000,
            0x7fc0_0000,
            0x7f80_0001,
            0x7f7f_ffff,
            0x5f00_0000,
        ])
    }
}

fn put(ram: &mut ir::interp::FlatMemory, at: u32, value: u32) {
    assert!(ram.load(at, &value.to_le_bytes()), "{at:#x}");
}

fn byte(ram: &mut ir::interp::FlatMemory, at: u32, value: u32) {
    assert!(ram.load(at, &[value as u8]), "{at:#x}");
}

/// The globals and structures every body reads.
fn world(ram: &mut ir::interp::FlatMemory, r: &mut Random) {
    for at in (WORLD..WORLD + 0x4000).step_by(4) {
        put(ram, at, r.single());
    }
    for at in (SP - 0x200..SP + 0x100).step_by(4) {
        put(ram, at, r.single());
    }
    byte(ram, ENABLED, r.pick([0, 1, 1, 1]));
    byte(ram, STARTED, r.pick([0, 1, 1, 1]));
    put(ram, SERVICE, r.next());
    put(ram, HANDLE, r.next());
    for i in 0..4 {
        put(ram, CHANNELS + 4 * i, r.pick([0, 1, 2, 3]));
        put(ram, EFFECTS + 4 * i, r.pick([0, 1, 1, 1]));
    }
    assert!(ram.load(PRESENT, &(r.next() as u16).to_le_bytes()));
    byte(ram, OVERRIDDEN, r.pick([0, 1]));
    for effect in (0..4).map(|i| EFFECT_DEFINITIONS + i * 72).chain([OVERRIDE_EFFECT]) {
        byte(ram, effect + 0x15, r.pick([0, 0, 1, 0x80]));
        byte(ram, effect + 0x18, r.pick([0, 0, 1, 0x80]));
    }
    put(ram, CLOCK, CLOCK_DATA);
    put(ram, PLAYER_BLOCK, BLOCK);
    put(ram, TUNING, r.pick([0, TUNING_DATA]));
    put(ram, TUNING_DATA + 0x290, r.single());
    let ticks = r.pick([1000, 100_000, 0x8000_0000, 0x7fff_ffff]);
    let interval = r.single();
    put(ram, CLOCK_DATA + 4, r.pick([(1.0f32 / 30.0).to_bits(), interval]));
    put(ram, CLOCK_DATA + 8, ticks);
    for i in 0..8 {
        for timer in [0x194, 0x1d4] {
            let recent = ticks.wrapping_sub(r.next() % 600);
            let arbitrary = r.next();
            let value = r.pick([0, recent, ticks, arbitrary]);
            put(ram, TIMERS + timer + 4 * i, value);
        }
    }
    for limit in [0x4c_f734, 0x4c_f738] {
        put(ram, limit, ((r.next() % 200) as f32 / 10.0).to_bits());
    }
    for i in 0..4 {
        byte(ram, BLOCK + 0x88 + i * 72 + 6, r.pick([0, 1, 1, 1]));
    }
    for i in 0..12 {
        let record = RECORDS + i * 0xc;
        put(ram, record, r.next() & 0xf);
        put(ram, record + 4, r.pick([0, 1, 2, 3, 3, 4]));
        put(ram, record + 8, r.single());
    }
    put(ram, SETTINGS + 0x188, r.pick([100, 0, u32::MAX, 0x0100_0001]));
    put(ram, SETTINGS + 0x18c, r.pick([10_000, 0, u32::MAX, 0x7fff_ffff]));
}

fn case_of(entry: u32, case: u32, ram: &mut ir::interp::FlatMemory, r: &mut Random) -> (CpuAbi, [u32; 4]) {
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: r.next(),
        ecx: r.next(),
        edx: r.next(),
        ebx: r.next(),
        ebp: r.next(),
        esi: r.next(),
        edi: r.next(),
        eflags: if case & 1 == 0 { 2 } else { 0x8d7 },
        ..CpuAbi::default()
    };
    for register in &mut cpu.xmm {
        *register = [0x55; 16];
        register[..4].copy_from_slice(&r.single().to_le_bytes());
    }
    let rounding = r.next() & 3;
    cpu.mxcsr = 0x1f80 | rounding << 13;
    cpu.x87.control = 0x037f | (rounding as u16) << 10;
    cpu.x87.tag = r.pick([0xffff, 0xffff, 0xffff, 0]) as u16;

    let mut args = [r.next(), r.next(), r.next(), r.next()];
    match entry {
        0x5_7080 => args[0] = r.pick([TALKERS, TALKERS, TALKERS, SIZE - 0x28]),
        0x5_7530 => {
            cpu.ebx = r.pick([0, 1, 2, 3, 31, 33]);
            if case % 5 == 0 {
                put(ram, WARNINGS + 4 * (r.next() & 3), DYNAMIC);
            }
        }
        0x5_7620 => {
            cpu.eax = r.pick([0, 1, 2, 3, 5]);
            cpu.edi = TIMERS;
            args[0] = r.pick([0, 1, 2, 3, 0x1_0001]);
        }
        0x5_7790 => (cpu.eax, cpu.ecx) = (TIMERS, r.next() & 7),
        0x5_7a80 => (cpu.eax, cpu.edi) = (r.next() & 0xf, r.next() & 0xf),
        0x5_7eb0 => {
            cpu.eax = THIS;
            args[0] = r.pick([0, 1, 2, 15, 31, 33]);
            args[1] = RECORDS;
            args[2] = r.pick([0, 1, 2, 3, 4, 5, 6, 7, 8, 11, u32::MAX]);
        }
        0x5_8590 => {
            cpu.eax = r.pick([0, 2, 3, 3, 3, 1]);
            cpu.edi = r.next() & 0xf;
        }
        _ => {
            cpu.eax = r.next() & 0xf;
            args = [SETTINGS, COUNT, PAIRS, r.single()];
        }
    }
    (cpu, args)
}

/// How a case is made to fail: not at all, x87, SSE, stack or a wild pointer.
fn disturb(
    entry: u32,
    mode: u32,
    cpu: &mut CpuAbi,
    args: &mut [u32; 4],
    ram: &mut ir::interp::FlatMemory,
    r: &mut Random,
) {
    match mode {
        1 => {
            cpu.x87.control &= !(r.next() as u16 & 0x3f);
            cpu.x87.status = r.pick([0, 0, 0, 0x8081]) as u16;
        }
        2 => cpu.mxcsr &= !r.pick([0x80, 0x1000, 0x1f80]),
        // Every depth a body reaches, down to a stack with no room at all.
        3 => cpu.esp = (r.next() % 0xc0) & !3,
        4 => match entry {
            0x5_7080 => put(ram, TUNING, WILD),
            0x5_7620 => {
                if r.next() & 1 == 0 {
                    cpu.edi = WILD;
                } else {
                    put(ram, CLOCK, WILD);
                }
            }
            0x5_7790 => {
                if r.next() & 1 == 0 {
                    cpu.eax = WILD;
                } else {
                    put(ram, CLOCK, WILD);
                }
            }
            0x5_7eb0 => {
                if r.next() & 1 == 0 {
                    cpu.eax = WILD;
                } else {
                    args[1] = r.pick([WILD, SIZE - 0x10, SIZE - 0x34]);
                }
            }
            0x5_86f0 => match r.next() & 3 {
                0 => args[0] = WILD,
                1 => args[1] = WILD,
                2 => args[2] = r.pick([WILD, SIZE - 0x10]),
                _ => put(ram, TUNING, WILD),
            },
            _ => cpu.esp = (r.next() % 0x80) & !3,
        },
        _ => {}
    }
}

fn popped(target: u32) -> u32 {
    match target {
        0x18_96c0 | 0x5_74e0 => 4,
        0x5_83c0 | 0x5_8590 | 0x19_2d40 => 8,
        0x5_5250 => 0xc,
        0x5_86f0 => 0x10,
        0x33_2e34 | 0x33_2e58 => 0x18,
        _ => 0,
    }
}

/// What a fake callee does on a case's `n`th call: the registers it leaves
/// and the dwords it writes. Both sides run this one.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> Vec<(u32, u32)> {
    let mut r = Random((seed.wrapping_mul(0x9e37_79b9) ^ n.wrapping_mul(0x85eb_ca6b) ^ target) | 1);
    let inputs = *cpu;
    cpu.eax = r.next();
    cpu.ecx = r.next();
    cpu.edx = r.next();
    cpu.eflags = r.pick([2, 0x8d7]) | (inputs.eflags & DF);
    cpu.eflags_defined = u32::MAX;
    let mut writes = Vec::new();
    let mut singles = |at: u32, count: u32, r: &mut Random| {
        for i in 0..count {
            writes.push((at.wrapping_add(4 * i), r.single()));
        }
    };
    match target {
        0x5_3de0 => cpu.eax = r.pick([0, REMOTE]),
        0x5_4d20 => cpu.eax = r.next() & r.pick([0, 3, 0xffff]),
        0x5_4df0 | 0x19_06da | 0x5_3750 | 0x5_89e0 => cpu.eax = r.next() & !0xff | r.pick([0, 1, 1]),
        0x5_4c20 => cpu.eax = r.pick([u32::MAX, 0, 1, 2, 3]),
        0x5_4e60 => {
            cpu.eax = r.pick([0, RECORD, RECORD, RECORD]);
            writes.push((RECORD + 0x28, r.pick([0, 1, 2, 3, 0xffff, 0xffff_0001])));
            writes.push((RECORD + 0x2c, r.pick([u32::MAX, 5, 5])));
            writes.push((RECORD + 0x30, r.pick([u32::MAX, 6])));
        }
        0x0c_af90 => singles(inputs.esi, 3, &mut r),
        0x14_2700 => singles(inputs.edx, 3, &mut r),
        0x03_0bf0 => singles(inputs.eax, 3, &mut r),
        0x19_2d40 => singles(inputs.ebx, 5, &mut r),
        _ => {}
    }
    writes
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_voice_observer_method_matches_retail_cpu_memory_events_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let regions: Vec<_> = REGIONS.into_iter().chain([TUNING_PAGE]).collect();
    for port in PORTS {
        let entry = port.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        assert_eq!(
            fnv32(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );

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
        for pc in std::iter::once(&entry)
            .chain(port.resumes)
            .chain(port.calls)
            .chain([&DYNAMIC])
        {
            mem.protect_range(*pc & !0xfff, 0x1000, Permissions::RWX).unwrap();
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
                let mut mem = ctx.memory();
                for (at, value) in callee(target, cpu, n, seed.load(Ordering::Relaxed)) {
                    mem.write_bytes(at, &value.to_le_bytes(), 1)?;
                }
                mem.ret(cpu, popped(target))
            });
        }
        // The unknown warning case ends the run where retail would go on.
        let jumped = calls.clone();
        dispatch.register_override(DYNAMIC, "test jump target", move |cpu, _, _| {
            jumped.lock().unwrap().push(*cpu);
            Ok(TransferAbi::ret(HARNESS_EXIT))
        });
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);

        let mut resumed = BTreeSet::new();
        let (mut memory_faults, mut x87_faults, mut simd_faults, mut jumps) = (0, 0, 0, 0);
        let cases = if entry == 0x5_7080 { 1_000u32 } else { 4_000 };
        for case in 1..=cases {
            let tag = format!("{entry:#x} case {case}");
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            for &(start, len) in &regions {
                let range = start as usize..(start + len) as usize;
                ram.bytes[range.clone()].copy_from_slice(&pristine[range]);
            }
            world(&mut ram, &mut r);
            let (mut cpu, mut args) = case_of(entry, case, &mut ram, &mut r);
            disturb(entry, case % 5, &mut cpu, &mut args, &mut ram, &mut r);
            if entry == 0x5_7080 && case % 7 == 0 {
                cpu.eflags |= DF;
                args[0] = TALKERS + 0x40;
            }
            put(&mut ram, cpu.esp, HARNESS_EXIT);
            for (i, &value) in (1..).zip(&args) {
                put(&mut ram, cpu.esp + 4 * i, value);
            }
            for &(start, len) in &regions {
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
                let step = lifted::code::step_original(&mut code, &mut oracle, &mut ram);
                let mut at = lifted::cpu::from_interp(&oracle);
                let flow = match step {
                    Ok(flow) => flow,
                    Err(StepError::Exit(Left::UnknownTarget { target: DYNAMIC, .. })) => {
                        at.eip = DYNAMIC;
                        seen.push(at);
                        jumps += 1;
                        at.eip = HARNESS_EXIT;
                        break at;
                    }
                    Err(StepError::Exit(exit)) => {
                        left = Some(exit);
                        break at;
                    }
                    Err(error) => panic!("{tag}: {error:?}"),
                };
                let target = match flow {
                    ir::interp::Flow::Return { target } if target == HARNESS_EXIT => break at,
                    ir::interp::Flow::Call { target, .. } => target,
                    flow if flow.target() == DYNAMIC => {
                        at.eip = DYNAMIC;
                        seen.push(at);
                        jumps += 1;
                        at.eip = HARNESS_EXIT;
                        break at;
                    }
                    _ => continue,
                };
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                let n = seen.len() as u32;
                seen.push(at);
                for (address, value) in callee(target, &mut at, n, case) {
                    put(&mut ram, address, value);
                }
                at.eip = resume;
                at.esp = at.esp.wrapping_add(4 + popped(target));
                resumed.insert(resume);
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 4_000 }.run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            let same = match &left {
                None => matches!(event, Some(Event::HarnessExit)),
                Some(Left::Memory { fault, .. }) => {
                    memory_faults += 1;
                    // A memory fault does not publish EIP.
                    expected.eip = cpu.eip;
                    matches!(&event, Some(Event::MemoryFault { fault: got, .. }) if got.addr == fault.addr)
                }
                Some(Left::Fault {
                    pc,
                    fault: ir::Fault::FpError,
                    ..
                }) => {
                    x87_faults += 1;
                    matches!(&event, Some(Event::GuestException {
                        pc: at,
                        exception: GuestException::FpError { status },
                        ..
                    }) if at == pc && *status == expected.x87.status)
                }
                Some(Left::Fault {
                    pc,
                    fault: ir::Fault::SimdException,
                    ..
                }) => {
                    simd_faults += 1;
                    matches!(&event, Some(Event::GuestException {
                        pc: at,
                        exception: GuestException::SimdException,
                        ..
                    }) if at == pc)
                }
                Some(Left::Stop { pc, .. }) => matches!(&event, Some(Event::GeneratedStop {
                    pc: at,
                    reason: StopReason::Unmodelled,
                    ..
                }) if at == pc),
                Some(_) => false,
            };
            assert!(same, "{tag}: {left:?}, {event:?}");
            assert_eq!(cpu, expected, "{tag}: {left:?}");
            assert_eq!(*calls.lock().unwrap(), seen, "{tag} calls");
            for &(start, len) in &regions {
                let want = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &tag);
            }
        }

        let want: BTreeSet<_> = port.resumes.iter().copied().collect();
        assert_eq!(resumed, want, "{entry:#x} resume coverage");
        assert!(memory_faults > 0, "{entry:#x} memory faults");
        let x87 = matches!(entry, 0x5_7080 | 0x5_7790 | 0x5_7a80 | 0x5_86f0);
        assert_eq!(x87_faults > 0, x87, "{entry:#x} x87 faults");
        let simd = matches!(entry, 0x5_7080 | 0x5_7620 | 0x5_7eb0 | 0x5_86f0);
        assert_eq!(simd_faults > 0, simd, "{entry:#x} SIMD faults");
        assert_eq!(jumps > 0, entry == 0x5_7530, "{entry:#x} jumps");
    }
}
