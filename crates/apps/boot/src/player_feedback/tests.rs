use super::*;
use ir::interp::Exit as Left;
use lifted::code::StepError;
use runtime::{
    Runner, Runtime,
    events::{GuestException, StopReason},
    guest::Permissions,
    runner::HARNESS_EXIT,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 16);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 2535);
    for site in SITES {
        assert!(
            site.resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
}

const STACK: u32 = 0x61_0000;

/// The `fistp` of the pair the tests put here.
const FISTP: u32 = STACK + 0x104;

/// `fld dword [esp]; fistp dword [esp+to]`.
fn map_pair(to: u8) -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(STACK, 0x1000, Permissions::RW).unwrap();
    let code = [0xd9, 0x44, 0x24, 0, 0xdb, 0x5c, 0x24, to];
    mem.write_bytes(FISTP - 4, &code, 1).unwrap();
    mem
}

/// `value` at `[esp]` converted into `[esp+4]`.
fn convert(control: u16, status: u16, value: u32) -> (CpuAbi, Guest, Sse) {
    let mut mem = map_pair(4);
    mem.set_u32(STACK, value).unwrap();
    mem.set_u32(STACK + 4, 0x5555_5555).unwrap();
    let mut cpu = CpuAbi {
        esp: STACK,
        ..CpuAbi::default()
    };
    (cpu.x87.control, cpu.x87.status, cpu.x87.tag) = (control, status, 0xffff);
    let outcome = fistp_single(&mut cpu, &mut mem, FISTP);
    (cpu, mem, outcome)
}

fn raised(outcome: Sse) -> (u32, u32, u32) {
    match outcome {
        Err(Trap::Event { pc, code, arg }) => (pc, code, arg),
        _ => panic!("no guest event"),
    }
}

#[test]
fn fistp_rounds_by_the_control_word_and_empties_the_register() {
    // Nearest goes down to even here, so only rounding up sets C1.
    for (rounding, expected, status) in [(0, 2, 0x20), (1, 2, 0x20), (2, 3, 0x220)] {
        let (cpu, mem, outcome) = convert(0x37f | rounding << 10, 0, 2.5f32.to_bits());
        assert!(outcome.is_ok());
        assert_eq!(mem.u32(STACK + 4).unwrap(), expected);
        assert_eq!(cpu.x87.tag, 0xffff);
        assert_eq!(cpu.x87.status, status, "rounding {rounding}");
    }
}

#[test]
fn unmasked_invalid_load_raises_at_the_fistp() {
    let (cpu, mem, outcome) = convert(0x37e, 0, 0x7f80_0001);
    let status = u32::from(cpu.x87.status);
    assert_eq!(raised(outcome), (FISTP, ShimEvent::FP_ERROR, status));
    assert_eq!(status & 0x81, 0x81);
    assert_eq!(cpu.x87.tag, 0xffff);
    assert_eq!(cpu.x87.instruction_pointer, FISTP - 4);
    assert_eq!(mem.u32(STACK + 4).unwrap(), 0x5555_5555);
}

#[test]
fn a_pending_exception_raises_at_the_fld_and_changes_nothing() {
    let (cpu, mem, outcome) = convert(0x37f, 0x81, 1f32.to_bits());
    assert_eq!(raised(outcome), (FISTP - 4, ShimEvent::FP_ERROR, 0x81));
    assert_eq!((cpu.x87.status, cpu.x87.tag), (0x81, 0xffff));
    assert_eq!(cpu.x87.instruction_pointer, 0);
    assert_eq!(mem.u32(STACK + 4).unwrap(), 0x5555_5555);
}

#[test]
fn unmasked_precision_stops_with_the_value_still_loaded() {
    let (cpu, mem, outcome) = convert(0x35f, 0, 2.5f32.to_bits());
    assert_eq!(raised(outcome), (FISTP, ShimEvent::UNMODELLED, 0));
    assert_ne!(cpu.x87.tag, 0xffff);
    assert_eq!(cpu.x87.instruction_pointer, FISTP - 4);
    assert_eq!(mem.u32(STACK + 4).unwrap(), 0x5555_5555);
}

#[test]
fn a_faulting_store_keeps_the_loaded_value() {
    let mut mem = map_pair(8);
    let mut cpu = CpuAbi {
        esp: STACK + 0xff8,
        ..CpuAbi::default()
    };
    cpu.x87.tag = 0xffff;
    let outcome = fistp_single(&mut cpu, &mut mem, FISTP);
    assert!(matches!(outcome, Err(Trap::Memory(_))));
    assert_ne!(cpu.x87.tag, 0xffff);
    assert_eq!(cpu.x87.status >> 11 & 7, 7);
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const PLAYER_DATA: u32 = WORLD + 0x100;
const PLAYER_RECORDS: u32 = WORLD + 0x200;
const OBJECT_DATA: u32 = WORLD + 0xc00;
const HEADERS: u32 = WORLD + 0xd00;
const OBJECT: u32 = WORLD + 0x1000;
const SCEN: u32 = WORLD + 0x1400;
const OPTION: u32 = WORLD + 0x1500;
const CLOCK_DATA: u32 = WORLD + 0x1600;
const COLOR: u32 = WORLD + 0x1700;
const EFFECT_DATA: u32 = WORLD + 0x2000;
const TRAINING_DATA: u32 = WORLD + 0x3000;
const RUMBLE_DATA: u32 = WORLD + 0x4000;
const TAG_TABLE: u32 = WORLD + 0x4800;
const DEFINITION: u32 = WORLD + 0x4900;
const ELEMENTS: u32 = WORLD + 0x4a00;
/// The record or source a case passes in a register.
const RECORD: u32 = WORLD + 0x5000;
const SOURCE: u32 = WORLD + 0x5400;
const SP: u32 = WORLD + 0x1_8000;

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.next() as usize % from.len()]
    }

    /// Ordinary, boundary and special singles.
    fn single(&mut self) -> u32 {
        let special = [
            0,
            0x8000_0000,
            1,
            0x7f80_0000,
            0xff80_0000,
            0x7fc0_0001,
            0x7f80_0001,
            1e30f32.to_bits(),
            (-1e30f32).to_bits(),
            1f32.to_bits(),
        ];
        match self.next() % 3 {
            0 => self.pick(&special),
            _ => ((self.next() % 4001) as f32 / 500.0 - 4.0).to_bits(),
        }
    }
}

type Writes = Vec<(u32, Vec<u8>)>;

fn word(at: u32, v: u32) -> (u32, Vec<u8>) {
    (at, v.to_le_bytes().to_vec())
}

fn half(at: u32, v: u32) -> (u32, Vec<u8>) {
    (at, (v as u16).to_le_bytes().to_vec())
}

/// The globals, records and registers one case of `entry` reads.
fn case_of(entry: u32, r: &mut Random) -> (Writes, CpuAbi) {
    let mut w: Writes = Vec::new();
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
        ..CpuAbi::default()
    };
    for register in &mut cpu.xmm {
        *register = [0x55; 16];
        register[..4].copy_from_slice(&r.single().to_le_bytes());
    }
    let rounding = r.pick(&[0, 1, 2, 3]);
    cpu.mxcsr = 0x1f80 | rounding << 13;
    cpu.x87.control = 0x037f | (rounding as u16) << 10;
    cpu.x87.tag = r.pick(&[0xffff, 0xffff, 0xffff, 0]) as u16;
    let mut args = [0; 4].map(|_: u32| r.next());

    // Distinct words around the stack show a stray write.
    for at in (SP - 0x200..SP + 0x40).step_by(4) {
        w.push(word(at, at.wrapping_mul(0x9e37_79b9)));
    }
    for at in (RECORD..RECORD + 0x400)
        .chain(SOURCE..SOURCE + 0x40)
        .step_by(4)
    {
        w.push(word(at, r.single()));
    }
    w.push(word(PLAYERS, PLAYER_DATA));
    w.push(word(PLAYER_DATA + 0x44, PLAYER_RECORDS));
    w.push(word(OBJECTS, OBJECT_DATA));
    w.push(word(OBJECT_DATA + 0x44, HEADERS));
    w.push(word(SCENARIO, SCEN));
    w.push((SCEN + 0x12, vec![r.pick(&[0, 1, 0x80]) as u8]));
    w.push(word(OPTIONS, OPTION));
    w.push(word(OPTION + 8, r.pick(&[1, 1, 2])));
    w.push(word(CLOCK, CLOCK_DATA));
    w.push(half(CLOCK_DATA + 2, r.pick(&[30, 60, 0, 0xffff])));
    w.push(word(CLOCK_DATA + 4, r.single()));
    w.push(word(CLOCK_DATA + 8, r.pick(&[0, 5, 100])));
    w.push(word(TRAINING, TRAINING_DATA));
    w.push(word(EFFECTS, EFFECT_DATA));
    w.push(word(RUMBLE, RUMBLE_DATA));
    w.push(word(TAGS, TAG_TABLE));
    w.push(word(0x46_8710, COLOR));
    w.push(word(0x46_8718, COLOR));
    for i in 0..3 {
        w.push(word(COLOR + 4 * i, r.single()));
        w.push(word(FADE_COLOR + 4 * i, r.single()));
    }
    for i in 0..4 {
        let player = PLAYER_RECORDS + i * 0x21c;
        w.push(half(player + 0x28, r.pick(&[0xffff, 0, 1, 3])));
        w.push((player + 0xc0, vec![r.pick(&[0, 1, 0xff]) as u8]));
        w.push(word(HEADERS + i * 12 + 8, OBJECT));
        w.push(word(TAG_TABLE + i * 16 + 8, DEFINITION));
    }
    w.push((OBJECT + 0xaa, vec![r.pick(&[0, 1, 2]) as u8]));
    w.push(half(OBJECT + 0x138, r.next()));
    for kind in 0..8 {
        w.push(half(PRIORITY + 2 * kind, r.pick(&[0, 1, 2])));
    }

    match entry {
        0x15_4310 => {
            cpu.esi = RECORD;
            cpu.eax = r.pick(&[u32::MAX, 0, 1, 3]);
            w.push(word(EFFECT_DATA, r.pick(&[0, 5, 100])));
            w.push(half(EFFECT_DATA + 4, r.pick(&[0xffff, 0, 1, 30])));
            w.push((EFFECT_DATA + 6, vec![r.pick(&[0, 1]) as u8]));
            w.push((FADE_OWNED, vec![r.pick(&[0, 1]) as u8]));
            for i in 0..4 {
                let flash = EFFECT_DATA + 0x30 + i * 0xa0;
                w.push(half(flash + 0x18, r.pick(&[0, 1, 7])));
                w.push(word(flash + 0x1c, r.single()));
                w.push(word(flash + 0x24, r.single()));
                w.push(half(flash + 0x7e, r.pick(&[0, 1, 30])));
                w.push((flash + 0x88, vec![r.pick(&[0, 1]) as u8]));
            }
        }
        0x15_4d70 => {
            (cpu.eax, cpu.ecx) = (RECORD, SOURCE);
            w.push(half(SOURCE, r.pick(&[0, 1, 7])));
            w.push(half(SOURCE + 2, r.pick(&[0, 1, 2])));
            w.push(half(RECORD + 0x1a, r.pick(&[0, 1, 2])));
            w.push(half(RECORD + 0x7e, r.pick(&[0, 1, 30])));
        }
        0x15_5240 => {
            (cpu.eax, cpu.ecx) = (RECORD, SOURCE);
            args[0] = r.single();
            w.push(half(RECORD + 0x82, r.pick(&[0, 1, 30])));
        }
        0x15_4220 | 0x15_42a0 => (args[0], args[1]) = (r.single(), r.single()),
        0x1e_6980 => cpu.eax = RECORD,
        0x1e_8fa0 => {
            cpu.eax = r.next() & !0xffff | r.pick(&[0, 1, 3]);
            cpu.ecx = r.next() & !0xffff | r.pick(&[0, 1, 3]);
            let kind = r.pick(&[2, 3, 4, 5, 0x13, 0x14, 0x15, 0x16, 0x27, 0x28, 0x29]);
            cpu.edx = r.next() & !0x3f | kind;
        }
        0x1e_9070 => cpu.eax = r.next() & !0xffff | r.pick(&[0, 1, 3]),
        0x22_2cb0 => {
            cpu.eax = r.pick(&[0, 1, 3]);
            cpu.esi = r.pick(&[u32::MAX, 7]);
            cpu.edi = r.pick(&[u32::MAX, 9]);
            args[0] = r.single();
            for at in (RUMBLE_DATA..RUMBLE_DATA + 0x220).step_by(4) {
                w.push(word(at, r.single()));
            }
        }
        0x22_2d80 => {
            for port in 0..4 {
                w.push(word(PORTS + port * 0xc70, r.pick(&[0, 0x10])));
                w.push(word(PORTS + port * 0xc70 + 0x114, r.pick(&[0, 2])));
            }
        }
        0x22_2e90 => {
            cpu.eax = RECORD;
            for slot in 0..8 {
                let tag = r.pick(&[u32::MAX, 0xabcd_0000, 0xabcd_0001]);
                w.push(word(RECORD + slot * 12, tag));
                w.push(word(
                    RECORD + slot * 12 + 4,
                    r.pick(&[u32::MAX, 0x8000_0000, 0, 1, 2]),
                ));
            }
            w.push(word(DEFINITION + 0x6c, r.pick(&[0, 1, 2])));
            w.push(word(DEFINITION + 0x70, ELEMENTS));
            for at in (ELEMENTS..ELEMENTS + 0x98).step_by(4) {
                w.push(word(at, r.single()));
            }
            for at in [0x220, 0x224, 0x228] {
                w.push(word(RUMBLE_DATA + at, r.single()));
            }
        }
        _ => {}
    }
    w.push(word(SP, HARNESS_EXIT));
    for (i, v) in args.into_iter().enumerate() {
        w.push(word(SP + 4 + 4 * i as u32, v));
    }
    (w, cpu)
}

/// What a fake callee does on its `n`th call of a case: registers and
/// argument bytes popped. Both sides run the same one.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> u32 {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    cpu.eax = r.pick(&[0, 0x1100, 0x1101]);
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x2d7;
    cpu.eflags_defined = u32::MAX;
    if matches!(target, TRANSITION | CURVE) {
        cpu.xmm[0] = u128::from(r.single()).to_le_bytes();
        cpu.xmm[1] = [0x33; 16];
        cpu.xmm[2] = [0x44; 16];
    }
    match target {
        SAVE_PROFILES => 4,
        FADE_OUT | CURVE => 8,
        TRAINS_TEAM | TRANSITION | CLEAR_RUMBLE => 0,
        _ => panic!("no callee {target:#x}"),
    }
}

// Every register, flag, FPU and SSE word, callee boundary and byte of RAM
// against the lifted original, run through the installed override. The sites
// that convert through the FPU also run with exceptions unmasked or pending.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_player_feedback_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; SIZE as usize];
    // One runtime a site, so that a site which calls another meets a fake.
    for site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
        let roots = [Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<CpuAbi>::new()));
        let seed = Arc::new(AtomicU32::new(0));
        let mut fakes = site.targets.to_vec();
        fakes.sort_unstable();
        fakes.dedup();
        for &target in &fakes {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let n = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(*cpu);
                    calls.len() as u32 - 1
                };
                let pop = callee(target, cpu, n, seed.load(Ordering::Relaxed));
                ctx.memory().ret(cpu, pop)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let converts = matches!(entry, 0x15_4220 | 0x15_42a0 | 0x15_5240 | 0x22_2e90);
        for case in 1..=if converts { 1024u32 } else { 256 } {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (writes, mut cpu) = case_of(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0x2d7 };
            if case > 256 {
                cpu.x87.control &= !(r.next() as u16 & 0x3f);
                cpu.x87.status = r.pick(&[0, 0, 0, 0x8081]) as u16;
            }
            ram.bytes.copy_from_slice(&pristine);
            for (at, bytes) in writes {
                assert!(ram.load(at, &bytes), "{at:#x}");
            }
            rt.memory().write_bytes(0, &ram.bytes, 1).unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let mut steps = 0;
            let mut left = None;
            let expected = loop {
                steps += 1;
                assert!(steps < 100_000, "{entry:#x} case {case} runs on");
                // A call, or a tail jump out of the method, reaches a fake.
                let step = lifted::code::step_original(&mut code, &mut oracle, &mut ram);
                let mut at = lifted::cpu::from_interp(&oracle);
                let flow = match step {
                    Ok(flow) => flow,
                    Err(StepError::Exit(exit)) => {
                        left = Some(exit);
                        break at;
                    }
                    Err(e) => panic!("{entry:#x} case {case}: {e:?}"),
                };
                let target = match flow {
                    ir::interp::Flow::Return { target } if target == HARNESS_EXIT => break at,
                    ir::interp::Flow::Call { target, .. } => target,
                    _ if site.targets.contains(&at.eip) => at.eip,
                    _ => continue,
                };
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                let n = seen.len() as u32;
                seen.push(at);
                let pop = callee(target, &mut at, n, case);
                at.eip = resume;
                at.esp += 4 + pop;
                if resume == HARNESS_EXIT {
                    break at;
                }
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 200 }.run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            let same = match &left {
                None => matches!(event, Some(Event::HarnessExit)),
                Some(Left::Fault {
                    pc,
                    fault: ir::Fault::FpError,
                    ..
                }) => matches!(
                    event,
                    Some(Event::GuestException {
                        pc: at,
                        exception: GuestException::FpError { status },
                        ..
                    }) if at == pc && *status == expected.x87.status
                ),
                Some(Left::Stop { pc, .. }) => matches!(
                    event,
                    Some(Event::GeneratedStop {
                        pc: at,
                        reason: StopReason::Unmodelled,
                        ..
                    }) if at == pc
                ),
                Some(_) => false,
            };
            assert!(same, "{entry:#x} case {case}: {left:?}, {result:?}");
            assert_eq!(cpu, expected, "{entry:#x} case {case}");
            assert_eq!(*calls.lock().unwrap(), seen, "{entry:#x} case {case} calls");
            rt.memory().read_bytes(0, &mut actual, 1).unwrap();
            assert!(actual == ram.bytes, "{entry:#x} case {case} memory");
        }
    }
}
