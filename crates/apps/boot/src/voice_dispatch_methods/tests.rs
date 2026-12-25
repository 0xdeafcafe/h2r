//! Every port against the lifted retail body, each callee replaced by the
//! same recording stub on both sides. Some cases start with no stack below
//! `ESP` or follow a pointer to unmapped memory.

use super::*;
use iced_x86::{Decoder, DecoderOptions};
use ir::interp::{Exit as Left, FlatMemory, Flow};
use lifted::code::StepError;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x61_0000;
const ENGINE: u32 = 0x60_1000;
const TALKER: u32 = 0x60_2000;
const MODE: u32 = 0x60_3000;
const VTABLE: u32 = 0x60_4000;
const CELL: u32 = 0x60_5000;
const SP: u32 = 0x60_f000;
/// Unmapped on both sides.
const WILD: u32 = 0xf000_0000;
const VIRTUALS: u32 = 0x3_0000;
/// The vtable slots the ports call.
const SLOTS: [u32; 8] = [0x08, 0x0c, 0x1c, 0x20, 0x3c, 0x48, 0x4c, 0x58];
const CASES: u32 = 600;

/// The bytes each callee pops.
fn popped(target: u32) -> u32 {
    match target {
        0x33_4b8b | 0x33_54fe => 4,
        0x33_52e2 => 0,
        0x33_28ee | 0x33_291a | 0x33_299e => 0x10,
        0x33_296a => 0x18,
        _ => match target - VIRTUALS {
            0x08 => 0,
            0x0c => 4,
            0x1c | 0x20 | 0x48 => 0xc,
            _ => 0x14,
        },
    }
}

/// Garbage in the volatile registers and flags.
fn callee(cpu: &mut CpuAbi, seed: u32) {
    let mut rng = Rng(u64::from(seed) << 32 | u64::from(cpu.esp));
    let noise = rng.u32();
    cpu.eax = noise;
    cpu.ecx = noise.rotate_left(7);
    cpu.edx = noise.rotate_left(19);
    cpu.eflags = (cpu.eflags & !0x8d5) | (noise & 0x8d5);
    cpu.eflags_defined |= 0x8d5;
}

fn put(ram: &mut FlatMemory, at: u32, value: u32) {
    assert!(ram.load(at, &value.to_le_bytes()));
}

/// The objects the ports walk; `wild` sends one of the pointers away.
fn world(ram: &mut FlatMemory, rng: &mut Rng, wild: bool) {
    put(ram, TALKER + 0x48, if rng.below(4) == 0 { 0 } else { MODE });
    put(ram, MODE, VTABLE);
    for slot in SLOTS {
        put(ram, VTABLE + slot, VIRTUALS + slot);
    }
    put(ram, ENGINE, if rng.below(4) == 0 { 0 } else { CELL });
    put(ram, ENGINE + 8, rng.below(4));
    put(ram, ENGINE + 0x38, rng.u32());
    for i in 0..4 {
        let talker = TALKER + 0x100 * i;
        put(
            ram,
            ENGINE + 0x28 + 4 * i,
            if rng.below(4) == 0 { 0 } else { talker },
        );
        put(ram, talker, CELL + 4 * i);
    }
    for i in 0..5 {
        put(
            ram,
            ENGINE + 0x40 + 4 * i,
            if rng.below(3) == 0 { 0 } else { MODE },
        );
    }
    if wild {
        let at = [TALKER + 0x48, MODE, ENGINE + 0x28, ENGINE + 0x50, TALKER][rng.below(5) as usize];
        put(ram, at, WILD);
    }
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
        assert!(
            port.resumes.iter().all(|pc| body.contains(pc)),
            "{:#x}",
            port.entry
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_voice_dispatch_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let world_range = WORLD as usize..SIZE as usize;
    let mut memory_faults = 0;
    for port in PORTS {
        let entry = port.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let bytes = image.xbe.bytes_at(entry, port.len).unwrap();
        assert_eq!(fnv32(bytes), port.hash, "{entry:#x}");
        let instructions: Vec<_> = Decoder::with_ip(32, bytes, entry.into(), DecoderOptions::NONE)
            .into_iter()
            .collect();
        let returns: Vec<_> = instructions
            .iter()
            .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
            .map(|ins| ins.next_ip32())
            .collect();
        assert_eq!(returns.as_slice(), port.resumes, "{entry:#x}");

        let stubbed: BTreeSet<u32> = port
            .calls
            .iter()
            .copied()
            .chain(SLOTS.map(|slot| VIRTUALS + slot))
            .collect();
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &pristine, 1).unwrap();
        let pages: BTreeSet<_> = instructions
            .iter()
            .map(|ins| ins.ip32())
            .chain(stubbed.iter().copied())
            .map(|pc| pc & !0xfff)
            .collect();
        for page in pages {
            mem.protect_range(page, 0x1000, Permissions::RX).unwrap();
        }
        let mut dispatch = Dispatch::default();
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<CpuAbi>::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for &target in &stubbed {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                calls.lock().unwrap().push(*cpu);
                callee(cpu, seed.load(Ordering::Relaxed));
                ctx.memory().ret(cpu, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut rng = Rng(entry.into());
        let mut resumed = BTreeSet::new();
        let mut ran = BTreeSet::new();

        for case in 0..CASES {
            let tag = format!("{entry:#x} case {case}");
            ram.bytes[world_range.clone()].copy_from_slice(&pristine[world_range.clone()]);
            world(&mut ram, &mut rng, case % 7 == 6);
            let mut cpu = CpuAbi::xbox_thread();
            cpu.eip = entry;
            [
                cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esi, cpu.edi, cpu.ebp,
            ] = [0; 7].map(|_| rng.u32());
            cpu.ecx = if case % 11 == 10 { WILD } else { ENGINE };
            cpu.eflags = 2 | rng.u32() & 0xcd5;
            cpu.eflags_defined = 0x8d5;
            // No stack below ESP: the first push faults.
            cpu.esp = if case % 13 == 12 { 0 } else { SP };
            if cpu.esp == SP {
                put(&mut ram, SP, HARNESS_EXIT);
                let first = match entry {
                    0x33_2c6c => rng.below(4),
                    _ => TALKER,
                };
                put(&mut ram, SP + 4, first);
                for i in 2..8 {
                    put(&mut ram, SP + 4 * i, rng.u32());
                }
            }
            let bytes = &ram.bytes[world_range.clone()];
            rt.memory().write_bytes(WORLD, bytes, 1).unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let mut left = None;
            let mut steps = 0;
            let mut expected = loop {
                steps += 1;
                assert!(steps < 10_000, "{tag} runs on");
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
                    Flow::Call { target, .. } => target,
                    _ => continue,
                };
                assert!(stubbed.contains(&target), "{tag}: unexpected {target:#x}");
                let resume = ram.read_u32(at.esp).unwrap();
                seen.push(at);
                callee(&mut at, case);
                at.eip = resume;
                at.esp = at.esp.wrapping_add(4 + popped(target));
                resumed.insert(resume);
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, entry);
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
            let want = &ram.bytes[world_range.clone()];
            crate::callback_abi::assert_memory(&rt.memory(), WORLD, want, &tag);
        }

        let want: BTreeSet<_> = port.resumes.iter().copied().collect();
        assert_eq!(resumed, want, "{entry:#x} resume coverage");
        let missed: Vec<_> = instructions
            .iter()
            .map(|ins| ins.ip32())
            .filter(|pc| !ran.contains(pc))
            .collect();
        assert!(missed.is_empty(), "{entry:#x} never ran: {missed:x?}");
    }
    assert!(memory_faults > 0);
}
