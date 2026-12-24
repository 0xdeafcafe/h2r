use super::*;
use ir::interp::Exit as Left;
use lifted::code::StepError;
use runtime::{Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 7);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 1796);
    for site in SITES.iter() {
        assert!(
            site.resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
}

const FISTP: u32 = 0x1004;
const STACK: u32 = 0x2000;

fn instruction_memory() -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(STACK, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(FISTP & !0xfff, 0x1000, Permissions::RX)
        .unwrap();
    mem
}

/// `fld dword [esp+4]; fistp dword [esp+8]` run as a body does, then reported,
/// with what reached memory and any fault left for the dispatcher.
fn convert(
    control: u16,
    status: u16,
    value: u32,
) -> (CpuAbi, Option<Event>, u32, Option<GuestFault>) {
    let mut mem = instruction_memory();
    mem.set_u32(STACK, HARNESS_EXIT).unwrap();
    mem.set_u32(STACK + 4, value).unwrap();
    mem.set_u32(STACK + 8, 0x5555_5555).unwrap();
    let fault = Arc::new(Mutex::new(None));
    let seen = fault.clone();
    let mut dispatch = Dispatch::default();
    dispatch.register_override(FISTP, "convert", move |cpu, ctx, _| {
        let step = {
            let mut m = ctx.memory();
            x87_esp(cpu, &mut m, FISTP - 4, [0xd9, 0x44], 4)
                .and_then(|()| x87_esp(cpu, &mut m, FISTP, [0xdb, 0x5c], 8))
                .and_then(|()| m.ret(cpu, 0))
        };
        finish(cpu, ctx, step).or_else(|f| {
            *seen.lock().unwrap() = Some(f);
            Ok(TransferAbi::fault(0))
        })
    });
    let mut cpu = CpuAbi {
        esp: STACK,
        ..CpuAbi::default()
    };
    (cpu.x87.control, cpu.x87.status, cpu.x87.tag) = (control, status, 0xffff);
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let result = Runner { max_transfers: 1 }.run(&mut cpu, &mut ctx, FISTP);
    let event = ctx.event(result.event_id).cloned();
    let stored = rt.memory().u32(STACK + 8).unwrap();
    let fault = fault.lock().unwrap().take();
    (cpu, event, stored, fault)
}

#[test]
fn a_pending_x87_exception_comes_before_the_operand() {
    let (cpu, event, stored, fault) = convert(0x37f, 0x81, 1f32.to_bits());
    assert!(matches!(
        event,
        Some(Event::GuestException {
            pc,
            exception: GuestException::FpError { status: 0x81 },
            ..
        }) if pc == FISTP - 4
    ));
    assert_eq!(
        (cpu.eip, cpu.x87.status, cpu.x87.tag),
        (FISTP - 4, 0x81, 0xffff)
    );
    assert_eq!((stored, fault), (0x5555_5555, None));

    // Even where the operand itself would fault.
    let mut m = Guest::new();
    let mut cpu = CpuAbi::default();
    cpu.x87.status = 0x81;
    assert_eq!(
        x87_esp(&mut cpu, &mut m, FISTP, [0xd9, 0x44], 0),
        Err(raised(FISTP, X87))
    );
}

#[test]
fn unmasked_invalid_is_reported_by_the_next_instruction() {
    let (cpu, event, stored, _) = convert(0x37e, 0, 0x7f80_0001);
    let status = cpu.x87.status;
    assert_eq!(status & 0x81, 0x81);
    assert!(matches!(
        event,
        Some(Event::GuestException {
            pc: FISTP,
            exception: GuestException::FpError { status: s },
            ..
        }) if s == status
    ));
    assert_eq!(stored, 0x5555_5555);
}

#[test]
fn unmasked_precision_is_an_unmodelled_stop() {
    let (cpu, event, stored, _) = convert(0x35f, 0, 2.5f32.to_bits());
    assert!(matches!(
        event,
        Some(Event::GeneratedStop {
            pc: FISTP,
            reason: StopReason::Unmodelled,
            ..
        })
    ));
    assert_eq!((cpu.eip, cpu.x87.instruction_pointer), (FISTP, FISTP - 4));
    assert_ne!(cpu.x87.tag, 0xffff);
    assert_eq!(stored, 0x5555_5555);
}

#[test]
fn an_unmasked_sse_exception_keeps_the_destination() {
    let mem = instruction_memory();
    let mut dispatch = Dispatch::default();
    dispatch.register_override(FISTP, "compare", |cpu, ctx, _| {
        let step =
            comiss(cpu, FISTP, 0, f32::NAN.to_bits()).and_then(|()| ctx.memory().ret(cpu, 0));
        finish(cpu, ctx, step)
    });
    let mut cpu = CpuAbi {
        esp: STACK,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt, 1);
    let result = Runner { max_transfers: 1 }.run(&mut cpu, &mut ctx, FISTP);
    assert!(matches!(
        ctx.event(result.event_id),
        Some(Event::GuestException {
            pc: FISTP,
            exception: GuestException::SimdException,
            ..
        })
    ));
    assert_eq!((cpu.eip, cpu.mxcsr, cpu.eflags), (FISTP, 0x1f01, 2));
}

// Above the image: pools, records and stack.
const WORLD: u32 = 0x80_0000;
const SIZE: u32 = 0x82_0000;
const OBJECT_POOL: u32 = WORLD + 0x100;
const HEADER_POOL: u32 = WORLD + 0x200;
const LIST_POOL: u32 = WORLD + 0x280;
const ACTOR_POOL: u32 = WORLD + 0x300;
const THREAD_POOL: u32 = WORLD + 0x380;
const PLAYER_POOL: u32 = WORLD + 0x400;
const PROP_POOL: u32 = WORLD + 0x480;
const ORPHAN_POOL: u32 = WORLD + 0x500;
const TIME: u32 = WORLD + 0xf00;
const BITS: u32 = WORLD + 0xf10;
const HEADERS: u32 = WORLD + 0x1600;
const NODES: u32 = WORLD + 0x1700;
const RECORDS: u32 = WORLD + 0x1800;
const CANDIDATES: u32 = WORLD + 0x1a00;
const PLAYER_RECORDS: u32 = WORLD + 0x1b00;
const PROP_RECORDS: u32 = WORLD + 0x1c00;
const ORPHAN_RECORDS: u32 = WORLD + 0x1e00;
const OBJECTS_AT: u32 = WORLD + 0x2000;
const THREAD_RECORDS: u32 = WORLD + 0x4000;
const ACTOR_RECORDS: u32 = WORLD + 0x6000;
const SP: u32 = WORLD + 0x1_8000;

/// The bodies and their callees.
const CODE: (u32, u32) = (0x0b_0000, 0x25_0000);
/// The image pages that hold the globals a case writes.
const DATA: [u32; 9] = [
    0x43_f000, 0x44_4000, 0x44_a000, 0x45_d000, 0x4e_0000, 0x4e_8000, 0x4f_5000, 0x50_2000,
    0x51_0000,
];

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

    fn real(&mut self) -> u32 {
        self.pick(&[0.0_f32, -1.0, 0.5, 2.5, 30.0, 1.0e9, f32::NAN].map(f32::to_bits))
    }
}

type Writes = Vec<(u32, Vec<u8>)>;

fn word(at: u32, v: u32) -> (u32, Vec<u8>) {
    (at, v.to_le_bytes().to_vec())
}

fn half(at: u32, v: u16) -> (u32, Vec<u8>) {
    (at, v.to_le_bytes().to_vec())
}

fn byte(at: u32, v: u32) -> (u32, Vec<u8>) {
    (at, vec![v as u8])
}

/// An object's handle: its header's salt and index.
fn handle(index: u32) -> u32 {
    (0x1001 + index) << 16 | index
}

/// An AI reference of each of the four kinds.
fn reference(r: &mut Random) -> u32 {
    r.pick(&[0, 1, 0x4000_0000, 0x8000_0001, 0xc001_0000])
}

/// The globals and records one case reads.
fn world(r: &mut Random) -> Writes {
    let mut w: Writes = Vec::new();
    for (global, value) in [
        (OBJECTS, OBJECT_POOL),
        (PLAYERS, PLAYER_POOL),
        (THREAD_STATES, THREAD_POOL),
        (GAME_TIME, TIME),
        (LIST_HEADERS, HEADER_POOL),
        (LISTS, LIST_POOL),
        (ACTORS, ACTOR_POOL),
        (PROPS, PROP_POOL),
        (ORPHANS, ORPHAN_POOL),
        (OBJECT_POOL + 0x24, 12),
        (OBJECT_POOL + 0x38, r.next() % 5),
        (OBJECT_POOL + 0x44, HEADERS),
        (HEADER_POOL + 0x24, 12),
        (HEADER_POOL + 0x44, NODES),
        (LIST_POOL + 0x44, RECORDS),
        (ACTOR_POOL + 0x44, ACTOR_RECORDS),
        (THREAD_POOL + 0x44, THREAD_RECORDS),
        (PLAYER_POOL + 0x24, 0x40),
        (PLAYER_POOL + 0x38, r.next() % 4),
        (PLAYER_POOL + 0x44, PLAYER_RECORDS),
        (PLAYER_POOL + 0x48, BITS),
        (PROP_POOL + 0x44, PROP_RECORDS),
        (ORPHAN_POOL + 0x44, ORPHAN_RECORDS),
        (BITS, r.next() & 7),
        (CURRENT_THREAD, r.pick(&[u32::MAX, 0, 1])),
        (CURRENT_ACTOR, r.pick(&[u32::MAX, 0, 1])),
        (SOUND_SCALE, r.next()),
        (SEARCH_RANGE, r.real()),
        (SPEED_LIMIT, r.real()),
        (SPEED_ZERO, r.real()),
        (FORWARD, 0),
        (FORWARD + 4, 0x3ff0_0000),
        (BACKWARD, 0),
        (BACKWARD + 4, 0xbff0_0000),
    ] {
        w.push(word(global, value));
    }
    w.push(half(TIME + 2, r.pick(&[30, 60, 0x8000]) as u16));
    // Only the last header may name no object, and then nothing links to it.
    let absent = r.next() & 1 == 0;
    for i in 0..4 {
        let object = OBJECTS_AT + 0x400 * i;
        let header = HEADERS + 12 * i;
        let salt = r.pick(&[0, 0x1001 + i, 0x1001 + i]);
        w.push(word(header, salt | r.pick(&[0, 1, 3]) << 24));
        let pointer = if i == 3 && absent { 0 } else { object };
        w.push(word(header + 8, pointer));
        // Siblings and children come later, so every walk ends.
        let next = |r: &mut Random| {
            let linked = i < 3 && !(i == 2 && absent) && r.next() & 1 == 0;
            if linked { handle(i + 1) } else { u32::MAX }
        };
        w.push(word(object + 0xc, next(r)));
        w.push(word(object + 0x10, next(r)));
        w.push(byte(object + 0xaa, r.pick(&[0, 1, 2])));
        w.push(word(object + 0x12c, r.pick(&[u32::MAX, 0, 1])));
        // The object's position.
        for axis in 0..3 {
            w.push(word(object + 0x30 + 4 * axis, r.real()));
        }
        // List nodes, props and threads: each leads only to a later one.
        let mut after = || {
            if i < 3 {
                r.pick(&[u32::MAX, i + 1])
            } else {
                u32::MAX
            }
        };
        let (node, prop_after) = (after(), after());
        w.push(word(NODES + 12 * i + 4, handle(r.next() % 4)));
        w.push(word(NODES + 12 * i + 8, node));
        w.push(word(RECORDS + 12 * i + 8, r.pick(&[u32::MAX, 0, 1])));
        let player = PLAYER_RECORDS + 0x40 * i;
        let unit = r.pick(&[u32::MAX, handle(0), handle(1)]);
        w.push(word(player + 0x2c, unit));
        let prop = PROP_RECORDS + 0x3c * i;
        w.push(word(prop + 8, r.next() % 4));
        w.push(word(prop + 0x20, r.next()));
        w.push(half(prop + 0x24, r.pick(&[0, 1, 2, 0x8000]) as u16));
        w.push(word(prop + 0x28, r.real()));
        w.push(word(prop + 0x2c, prop_after));
        w.push(byte(ORPHAN_RECORDS + 0xc4 * i + 0x25, r.next() % 2));
    }
    for i in 0..4 {
        let actor = ACTOR_RECORDS + ACTOR_STRIDE * i;
        w.push(byte(actor + 7, r.next() % 2));
        w.push(word(actor + 0x18, r.next()));
        w.push(word(actor + 0x1c, r.pick(&[u32::MAX, 0])));
        w.push(word(actor + 0x58, r.pick(&[u32::MAX, 0, 1])));
        w.push(half(actor + 0x84, r.next() as u16 % 2));
        for offset in [0x22c, 0x230, 0x234, 0x238, 0x23c, 0x240] {
            w.push(word(actor + offset, r.real()));
        }
        w.push(byte(actor + 0x266, r.next() % 2));
        w.push(word(actor + 0x26c, handle(r.next() % 3)));
        w.push(half(actor + 0x270, r.pick(&[3, 4, 5]) as u16));
        w.push(half(actor + 0x620, r.pick(&[0, 100, 0x8000]) as u16));
    }
    for i in 0..2 {
        let candidate = CANDIDATES + 16 * i;
        w.push(word(candidate + 4, r.real()));
        w.push(byte(candidate + 8, r.next() % 2));
    }
    w
}

/// The registers and arguments of one case of `entry`.
fn case_of(entry: u32, r: &mut Random) -> (Writes, CpuAbi) {
    let mut w = world(r);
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
    }
    for at in (SP - 0x100..SP + 0x40).step_by(4) {
        w.push(word(at, r.next()));
    }
    let mut args = [r.next(), r.next(), r.next(), r.next()];
    match entry {
        0x27_2c40 => {
            cpu.eax = reference(r);
            cpu.ecx = r.pick(&[0, 1, cpu.eax & 0xffff]);
        }
        0x27_4a10 => args = [CANDIDATES, CANDIDATES + 16, args[2], args[3]],
        0x27_4f30 => {
            cpu.ecx = r.pick(&[u32::MAX, 0, 1]);
            args[0] = r.next() % 2;
        }
        0x27_60a0 => {
            cpu.edx = r.next() % 4;
            cpu.eax = r.pick(&[u32::MAX, 0, 1]);
            (args[1], args[2]) = (r.real(), r.real());
        }
        0x27_65e0 => cpu.xmm[3] = u128::from(r.real()).to_le_bytes(),
        0x27_6dd0 => cpu.eax = r.next() % 4,
        0x27_7680 => args[0] = r.real(),
        _ => {}
    }
    w.push(word(SP, HARNESS_EXIT));
    for (i, v) in args.into_iter().enumerate() {
        w.push(word(SP + 4 + 4 * i as u32, v));
    }
    (w, cpu)
}

/// The bytes a callee pops.
fn popped(target: u32) -> u32 {
    match target {
        UNIT_STOP => 8,
        SOUND_PLAY => 0x1c,
        OBJECT_LOCATION => 0xc,
        _ => 0,
    }
}

/// What a fake callee does on its `n`th call of a case: registers, and the
/// words it writes. Both sides run the same one. Iterators end.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> Vec<(u32, u32)> {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let mut writes = Vec::new();
    cpu.eax = match target {
        AI_ITERATOR_NEXT if n < 8 => r.pick(&[0, ACTOR_RECORDS, ACTOR_RECORDS + ACTOR_STRIDE]),
        AI_ITERATOR_NEXT => 0,
        LIST_FIRST => {
            writes.push((cpu.ebx, r.pick(&[u32::MAX, 0, 1])));
            r.pick(&[u32::MAX, handle(0), handle(1)])
        }
        SOUND_PLAY => {
            writes.push((cpu.esp.wrapping_add(0x1c), r.real()));
            r.next()
        }
        OBJECT_LOCATION => {
            for axis in 0..3 {
                writes.push((cpu.ebx + 4 * axis, r.real()));
            }
            r.next()
        }
        _ => r.next(),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x2d7;
    cpu.eflags_defined = u32::MAX;
    writes
}

/// Whether the override reported what the original left with.
fn same_outcome(left: &Option<Left>, event: Option<&Event>, cpu: &CpuAbi) -> bool {
    match left {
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
            }) if at == pc && *status == cpu.x87.status
        ),
        Some(Left::Fault {
            pc,
            fault: ir::Fault::SimdException,
            ..
        }) => matches!(
            event,
            Some(Event::GuestException {
                pc: at,
                exception: GuestException::SimdException,
                ..
            }) if at == pc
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
    }
}

// Every register and flag, callee boundary, byte of RAM and way out against the
// lifted original, run through the installed override. The later cases unmask
// x87 and SSE exceptions, some with one already pending.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_ai_script_runtime_routine_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; SIZE as usize];
    // One runtime a site, so that a site which calls another meets a fake.
    for site in SITES.iter() {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &pristine, 1).unwrap();
        mem.protect_range(CODE.0, CODE.1, Permissions::RX).unwrap();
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
                let writes = callee(target, cpu, n, seed.load(Ordering::Relaxed));
                let mut mem = ctx.memory();
                for (at, value) in writes {
                    mem.set_u32(at, value)?;
                }
                mem.ret(cpu, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut resumes = std::collections::BTreeSet::new();
        for case in 1..=2048u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (writes, mut cpu) = case_of(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0x2d7 };
            if case > 1024 {
                cpu.x87.control &= !(r.next() as u16 & 0x3f);
                cpu.x87.status = r.pick(&[0, 0, 0, 0x8081]) as u16;
                cpu.mxcsr &= !(r.next() & 0x1f80);
            }
            ram.bytes.copy_from_slice(&pristine);
            for (at, bytes) in writes {
                assert!(at >= WORLD || DATA.contains(&(at & !0xfff)), "{at:#x}");
                assert!(ram.load(at, &bytes), "{at:#x}");
            }
            // The code pages are read-only; only data is written.
            for page in DATA {
                let range = page as usize..page as usize + 0x1000;
                rt.memory().write_bytes(page, &ram.bytes[range], 1).unwrap();
            }
            rt.memory()
                .write_bytes(WORLD, &ram.bytes[WORLD as usize..], 1)
                .unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let mut steps = 0;
            let mut left = None;
            let expected = loop {
                steps += 1;
                assert!(steps < 200_000, "{entry:#x} case {case} runs on");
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
                    ir::interp::Flow::Call { target, .. } if fakes.contains(&target) => target,
                    _ => continue,
                };
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                assert!(
                    site.resumes.contains(&resume),
                    "{entry:#x} returned to {resume:#x}"
                );
                resumes.insert(resume);
                let n = seen.len() as u32;
                at.eip = target;
                seen.push(at);
                for (address, value) in callee(target, &mut at, n, case) {
                    assert!(ram.load(address, &value.to_le_bytes()), "{address:#x}");
                }
                at.eip = resume;
                at.esp += 4 + popped(target);
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 200 }.run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            assert!(
                same_outcome(&left, event, &expected),
                "{entry:#x} case {case}: {left:?}, {result:?}"
            );
            assert_eq!(cpu, expected, "{entry:#x} case {case}");
            assert_eq!(*calls.lock().unwrap(), seen, "{entry:#x} case {case} calls");
            rt.memory().read_bytes(0, &mut actual, 1).unwrap();
            assert!(actual == ram.bytes, "{entry:#x} case {case} memory");
        }
        // Three list walks can yield at a loop head without a call.
        let missing: Vec<_> = site
            .resumes
            .iter()
            .copied()
            .filter(|pc| !matches!(*pc, 0x27_4f70 | 0x27_5060 | 0x27_6e16) && !resumes.contains(pc))
            .collect();
        assert!(missing.is_empty(), "{entry:#x} missed resumes {missing:x?}");
    }
}
