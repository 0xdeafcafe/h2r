use super::*;
use runtime::events::GuestException;
use runtime::guest::{Access, FaultReason, Permissions};
use runtime::{Event, ExecCtx, Runtime};
use std::collections::BTreeSet;

#[test]
fn ports_are_ordered_and_disjoint() {
    assert_eq!(PORTS.len(), 8);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert!(targets().all(|t| entries().all(|e| e != t)));
    let resumes: Vec<_> = PORTS.iter().flat_map(|p| p.resumes).collect();
    assert_eq!(resumes.len(), resumes.iter().collect::<BTreeSet<_>>().len());
}

#[test]
fn an_unmasked_x87_exception_leaves_the_stack_and_memory() {
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    // A signalling NaN as the value to load, with the invalid case unmasked.
    mem.set_u32(SP, SIGNALLING).unwrap();
    mem.set_u32(SP + 4, 0x1234_5678).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    cpu.x87.control = 0x037e;
    cpu.x87.tag = 0xffff;
    // The load is suppressed; the store finds the exception pending.
    let at = cpu::at(0, 0xd9, 0x04);
    cpu::fld(&mut cpu, &mem, SP, 0, at).unwrap();
    assert_eq!(cpu.x87.tag, 0xffff);
    let fault = cpu::fistp(&mut cpu, &mut mem, SP, 4, at).unwrap_err();
    assert_eq!(fault, cpu::raise(0, FaultReason::UnsupportedDevice));
    assert_eq!(mem.u32(SP + 4).unwrap(), 0x1234_5678);
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x70_0000;
const HEADER_TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const OPTIONS: u32 = WORLD + 0x500;
const TIME: u32 = WORLD + 0x800;
const SEED: u32 = WORLD + 0x900;
const BODIES: u32 = WORLD + 0x1_0000;
const DEFS: u32 = WORLD + 0x2_0000;
/// Sound state, animation entries and out words.
const RECORDS: u32 = WORLD + 0x3_0000;
const SP: u32 = WORLD + 0x8_0000;
const STOP: u32 = 0x0001_2344;
const UNMAPPED: u32 = 0x7000_0000;
const SIGNALLING: u32 = 0x7f80_0001;
const NONE: u32 = u32::MAX;
const UNITS: [u32; 3] = [0xe000_0000, 0xe000_0001, 0xe000_0002];
const FLOATS: &[u32] = &[
    0,
    0x8000_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x3dcc_cccd,
    0x4120_0000,
    0x4f00_0000,
    0x7f7f_ffff,
    0x0000_0001,
    0x7fc0_0000,
    SIGNALLING,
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
}

/// The words a case pokes, over zeroed world memory.
fn world(r: &mut Random) -> Vec<(u32, u32)> {
    let mut w = vec![
        (0x004e_0300, HEADER_TABLE),
        (0x004e_3b44, TAG_TABLE),
        (0x004e_6948, OPTIONS),
        (0x004e_7408, SEED),
        (0x0051_0c54, TIME),
        (HEADER_TABLE + 0x44, HEADERS),
        (OPTIONS + 8, r.pick(&[1, 2])),
        (OPTIONS + 0x130, r.pick(&[0, 2, 3, 0xffff]) << 16),
        // Ticks per second, in the high half of the first word.
        (TIME, r.pick(&[30, 60, 0, 0x7fff, 0xffff]) << 16),
        (SEED, r.next()),
    ];
    for i in 0..4 {
        let (body, def) = (BODIES + i * 0x1000, DEFS + i * 0x1000);
        w.push((HEADERS + 12 * i + 8, body));
        w.push((TAG_TABLE + 16 * i + 8, def));
        for off in (0..0x800).step_by(4) {
            w.push((body + off, r.pick(FLOATS)));
        }
        for (off, value) in [
            (0, r.pick(&[0, 1, 2])),
            (0xb0, r.pick(&[0, 0, 0x0100_0000])),
            (0x128, 0x0400_0000),
            (0x12c, r.pick(&[NONE, 0])),
            (0x134, r.pick(&[0, 0, 0x20_0000, 0x1000])),
            (
                0x2bc,
                r.pick(&[0, 1, 2]) | r.pick(&[0, 1, 30, 0xffff]) << 16,
            ),
            (0x33c, 0x0600_0000),
            (0x340, 0x0600_0000),
            (0x3dc, r.pick(&[0, 3])),
            (0x468, r.pick(&[NONE, 0, 1])),
            (0x610, r.pick(&[NONE, 5])),
        ] {
            w.push((body + off, value));
        }
        w.push((def + 0x1f0, r.pick(&[0, 0x400])));
        w.push((def + 0x214, r.pick(FLOATS)));
    }
    for off in (0..0x400).step_by(4) {
        w.push((RECORDS + off, r.pick(&[0, 1, 0x0001_0000, NONE, 45])));
    }
    // Stale stack words the range query may read as out pointers.
    for i in 1..0x40 {
        w.push((SP - 4 * i, RECORDS + 0x200 + 4 * i));
    }
    w
}

/// The registers and stack arguments each entry reads.
fn inputs(entry: u32, r: &mut Random) -> (CpuAbi, [u32; 6]) {
    let unit = r.pick(&UNITS);
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: unit,
        ecx: r.next(),
        edx: r.next(),
        ebx: unit,
        ebp: r.next(),
        esi: r.next(),
        edi: r.next(),
        xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
        mxcsr: r.pick(&[0x1f80, 0x1f80, 0x1f80, 0x7f80, 0x9fc0, 0x1f00, 0x0000]),
        ..CpuAbi::default()
    };
    // Every rounding and precision, then invalid and inexact unmasked.
    cpu.x87.control = r.pick(&[0x037f, 0x037f, 0x027f, 0x0f7f, 0x007f, 0x037e, 0x035f]) as u16;
    cpu.x87.status = r.pick(&[0, 0, 0, 0x2800, 0x8081]) as u16;
    // Empty, one free register, and full.
    cpu.x87.tag = r.pick(&[0xffff, 0xffff, 0xffff, 0xc000, 0]) as u16;
    cpu.x87.st = std::array::from_fn(|i| [i as u8 + 0x11; 10]);
    let mut args = std::array::from_fn(|i| RECORDS + 0x100 + 4 * i as u32);
    match entry {
        0x000e_57e0 => cpu.ecx = unit,
        0x0010_fa80 => {
            cpu.eax = r.pick(&[NONE, unit, unit]);
            args[0] = r.pick(&[0, 1]);
        }
        0x0011_45f0 => {
            cpu.eax = r.pick(&[NONE, 5]);
            args[0] = r.pick(&[0xc, 0]);
        }
        0x0011_4710 => {
            args[0] = unit;
            args[1] = r.pick(&[5, 9]);
            cpu.eflags = if r.next() % 8 == 0 { 0x400 } else { 0 };
        }
        _ => {}
    }
    (cpu, args)
}

struct Stub {
    writes: Vec<(u32, u32)>,
    pop: u32,
}

/// What a fake callee does; both sides run the same one.
fn stub(target: u32, cpu: &mut CpuAbi, seed: u32) -> Stub {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9) ^ target | 1);
    cpu.eax = match target {
        0x001d_aea0 | 0x001c_6440 => r.pick(&[0, RECORDS + 0x40, RECORDS + 0x80]),
        0x001c_b3b0 => RECORDS + 0xc0,
        0x001d_ae20 => r.pick(&[0, 30, NONE]),
        0x000c_5340 => r.pick(&[0, 90, 0x7fff, 0x1234_ffff]),
        _ => r.pick(&[0, 1, NONE, 0x100]),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7 | cpu.eflags & 0x400;
    cpu.eflags_defined = NONE;
    if matches!(target, 0x0020_b3c0) {
        cpu.xmm[0][..4].copy_from_slice(&r.pick(FLOATS).to_le_bytes());
    }
    let pop = match target {
        0x000b_9b90 | 0x001e_54d0 | 0x001d_aea0 | 0x001c_b3b0 | 0x001c_6560 => 4,
        0x0011_4b60 | 0x0020_d220 | 0x001d_acb0 => 0xc,
        0x001c_6470 => 0x14,
        0x001c_c3f0 => 0x18,
        0x001d_bc80 => 0x20,
        _ => 0,
    };
    // The locals of the caller each callee fills, from the stack as it
    // returns.
    let esp = cpu.esp.wrapping_add(4 + pop);
    let high = [0xffff_0000, 0x0001_0000, 0];
    let writes = match target {
        0x001c_c3f0 => vec![(esp + 0x14, r.pick(&high))],
        0x001d_bc80 => vec![(esp + 0x4c, r.pick(&high))],
        0x001c_6470 | 0x001c_6560 => vec![
            (esp + 0x28, r.pick(&[NONE, 0x400])),
            (esp + 0x2c, r.pick(&high)),
        ],
        _ => vec![],
    };
    Stub { writes, pop }
}

type Seen = (u32, [u32; 8], [[u8; 16]; 8], u32, [u32; 12]);

fn seen(cpu: &CpuAbi, target: u32, word: impl Fn(u32) -> u32) -> Seen {
    let registers = [
        cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi,
    ];
    let frame = std::array::from_fn(|i| word(cpu.esp.wrapping_add(4 * i as u32)));
    (target, registers, cpu.xmm, cpu.eflags, frame)
}

/// How a run ended other than by returning.
#[derive(Debug, PartialEq)]
enum Raised {
    /// The address, and whether it was a write.
    Memory(u32, bool),
    Guest(u32, GuestException),
    Unmodelled(u32),
}

/// What the lifted original raised, under the x87 status word it left.
fn retail_raised(error: lifted::StepError, status: u16) -> Raised {
    use ir::interp::Exit;
    let lifted::StepError::Exit(exit) = error else {
        panic!("{error}");
    };
    match exit {
        Exit::Memory { fault, .. } => Raised::Memory(fault.addr, fault.write),
        Exit::Fault {
            pc,
            fault: ir::Fault::SimdException,
            ..
        } => Raised::Guest(pc, GuestException::SimdException),
        Exit::Fault {
            pc,
            fault: ir::Fault::FpError,
            ..
        } => Raised::Guest(pc, GuestException::FpError { status }),
        Exit::Stop {
            pc,
            reason: ir::StopReason::Unmodelled,
        } => Raised::Unmodelled(pc),
        other => panic!("{other:?}"),
    }
}

/// What the port raised, reported as its installed override reports it.
fn port_raised(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Exit) -> Option<Raised> {
    let transfer = match cpu::finish(cpu, ctx, step) {
        Ok(transfer) => transfer,
        Err(fault) => {
            return Some(Raised::Memory(fault.addr, fault.access == Access::Write));
        }
    };
    match ctx.event(transfer.event_id) {
        None => None,
        Some(Event::GuestException {
            pc,
            saved_eip,
            exception,
            ..
        }) => {
            assert_eq!((pc, cpu.eip), (saved_eip, *pc));
            Some(Raised::Guest(*pc, *exception))
        }
        Some(Event::GeneratedStop {
            pc,
            saved_eip,
            reason: runtime::events::StopReason::Unmodelled,
            ..
        }) => {
            assert_eq!((pc, cpu.eip), (saved_eip, *pc));
            Some(Raised::Unmodelled(*pc))
        }
        other => panic!("{other:?}"),
    }
}

// Every register, flag, MXCSR, XMM, call and byte against the lifted
// original, guest faults and exceptions included.
/// Compare every byte of the guest with retail's memory, then put the pages
/// the case changed back in both.
fn check_and_restore(mem: &mut Guest, retail: &mut [u8], pristine: &[u8], tag: &str) {
    const PAGE: usize = 0x1000;
    let mut buffer = [0; PAGE];
    let pages = retail.chunks_mut(PAGE).zip(pristine.chunks(PAGE));
    for (i, (retail, pristine)) in pages.enumerate() {
        let start = (i * PAGE) as u32;
        let actual = &mut buffer[..retail.len()];
        mem.read_bytes(start, actual, 1).unwrap();
        if actual != retail {
            let at = actual
                .iter()
                .zip(&*retail)
                .position(|(a, b)| a != b)
                .unwrap();
            panic!(
                "{tag}: memory at {:#x} is {:#04x}, retail {:#04x}",
                start as usize + at,
                actual[at],
                retail[at]
            );
        }
        // The guest equals retail here, so both changed or neither did.
        if retail != pristine {
            retail.copy_from_slice(pristine);
            mem.write_bytes(start, pristine, 1).unwrap();
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_unit_float_action_matches_retail() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    // The scratch world sits above every section. Every case runs on this
    // one pair of memories, restored page by page afterwards.
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &pristine, 1).unwrap();
    let mut compared = BTreeSet::new();
    let (mut faults, mut simd, mut pending) = (0, 0, 0);
    let mut ctx = ExecCtx::new(Runtime::new(Guest::new(), Dispatch::default()), 1);
    for port in PORTS {
        let entry = port.entry;
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );
        for case in 0..512u32 {
            let tag = format!("{entry:#x} case {case}");
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (mut cpu, args) = inputs(entry, &mut r);
            cpu.eflags |= if case & 1 == 0 { 2 } else { 0x8d7 };
            let mut pokes = world(&mut r);
            // Every sixteenth case loses the object or the tag table.
            match case % 16 {
                1 => pokes.push((0x004e_0300, UNMAPPED)),
                2 => pokes.push((0x004e_3b44, UNMAPPED)),
                _ => {}
            }
            pokes.push((SP, STOP));
            pokes.extend(
                args.iter()
                    .enumerate()
                    .map(|(i, &v)| (SP + 4 + 4 * i as u32, v)),
            );
            for (at, value) in pokes {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let retail = loop {
                let run = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| {
                    c.eip == STOP || port.calls.contains(&c.eip)
                });
                if let Err(error) = run {
                    break Some(retail_raised(error, oracle.x87.status));
                }
                let mut state = lifted::cpu::from_interp(&oracle);
                if state.eip == STOP {
                    break None;
                }
                let target = state.eip;
                let word = |at: u32| {
                    let i = at as usize;
                    u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap())
                };
                expected_calls.push(seen(&state, target, word));
                let resume = word(state.esp);
                let fake = stub(target, &mut state, case + expected_calls.len() as u32);
                for (at, value) in fake.writes {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                state.esp += 4 + fake.pop;
                state.eip = resume;
                assert!(expected_calls.len() < 32, "{tag}: runaway");
                oracle = lifted::cpu::to_interp(&state);
            };
            let expected = lifted::cpu::from_interp(&oracle);

            let mut calls = Vec::new();
            let mut result = (port.body)(&mut cpu, &mut mem);
            while let Ok(transfer) = result
                && transfer != TransferAbi::ret(STOP)
            {
                let (target, resume) = port
                    .calls
                    .iter()
                    .flat_map(|&t| port.resumes.iter().map(move |&r| (t, r)))
                    .find(|&(t, r)| transfer == TransferAbi::call(t, r))
                    .unwrap_or_else(|| panic!("{tag}: unexpected transfer {transfer:?}"));
                let word = |at: u32| mem.u32(at).unwrap();
                calls.push(seen(&cpu, target, word));
                let fake = stub(target, &mut cpu, case + calls.len() as u32);
                for (at, value) in fake.writes {
                    mem.set_u32(at, value).unwrap();
                }
                cpu.esp += 4 + fake.pop;
                assert!(calls.len() < 32, "{tag}: runaway");
                result = (port.resume)(&mut cpu, &mut mem, resume);
            }

            let raised = port_raised(&mut cpu, &mut ctx, result);
            assert_eq!(raised, retail, "{tag}");
            match raised {
                Some(Raised::Memory(..)) => faults += 1,
                Some(Raised::Guest(_, GuestException::SimdException)) => simd += 1,
                Some(Raised::Guest(_, GuestException::FpError { .. })) => pending += 1,
                _ => {}
            }
            assert_eq!(calls, expected_calls, "{tag}");
            assert_eq!(
                [
                    cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi
                ],
                [
                    expected.eax,
                    expected.ecx,
                    expected.edx,
                    expected.ebx,
                    expected.esp,
                    expected.ebp,
                    expected.esi,
                    expected.edi
                ],
                "{tag}"
            );
            assert_eq!(cpu.xmm, expected.xmm, "{tag}");
            assert_eq!(cpu.x87, expected.x87, "{tag}");
            assert_eq!(cpu.mxcsr, expected.mxcsr, "{tag}");
            assert_eq!(cpu.eflags, expected.eflags, "{tag}");
            assert_eq!(cpu.eflags_defined, expected.eflags_defined, "{tag}");
            check_and_restore(&mut mem, &mut ram.bytes, &pristine, &tag);
            compared.insert(entry);
        }
    }
    assert!(faults > 0 && simd > 0 && pending > 0);
    assert_eq!(compared, entries().collect());
}
