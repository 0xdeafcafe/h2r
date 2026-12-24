use super::*;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

#[test]
fn ports_are_ordered_and_disjoint() {
    assert_eq!(PORTS.len(), 4);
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
    cpu::fld(&mut cpu, (0xce884, 0x144), &mem, SP, 0).unwrap();
    assert_eq!(cpu.x87.tag, 0xffff);
    assert_eq!(
        (
            cpu.x87.instruction_pointer,
            cpu.x87.opcode,
            cpu.x87.data_pointer
        ),
        (0xce884, 0x144, SP)
    );
    assert!(matches!(
        cpu::fld(&mut cpu, (0xce890, 0x144), &mem, UNMAPPED, 0),
        Err(Trap::Exception(0xce890, GuestException::FpError { .. }))
    ));
    assert!(matches!(
        cpu::fst(&mut cpu, (0xc90dc, 0x154), &mut mem, SP, 4),
        Err(Trap::Exception(0xc90dc, GuestException::FpError { .. }))
    ));
    assert_eq!(mem.u32(SP + 4).unwrap(), 0x1234_5678);
}

#[test]
fn marker_compare_traps_at_comiss_after_resume() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(WORLD + 0xa0, 0x7fc0_0000).unwrap();
    let mut cpu = CpuAbi {
        esi: WORLD,
        ..CpuAbi::default()
    };
    cpu.mxcsr = 0x1f00;
    let flags = (cpu.eflags, cpu.eflags_defined);
    let result = seats::can_use_entry_marker_resume(&mut cpu, &mut mem, 0xc9158);
    let mut ctx = ExecCtx::new(runtime::Runtime::new(mem, Dispatch::default()), 1);
    let transfer = finish(&mut cpu, &mut ctx, result).unwrap();
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: 0xc9160,
            saved_eip: 0xc9160,
            exception: GuestException::SimdException,
            ..
        })
    ));
    assert_eq!(cpu.eip, 0xc9160);
    assert_eq!(cpu.mxcsr & 1, 1);
    assert_eq!((cpu.eflags, cpu.eflags_defined), flags);
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x70_0000;
const HEADER_TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const OPTIONS: u32 = WORLD + 0x500;
const SEED: u32 = WORLD + 0x900;
/// The zero and forward vectors the globals point at.
const VECTORS: u32 = WORLD + 0xa00;
const BODIES: u32 = WORLD + 0x1_0000;
const DEFS: u32 = WORLD + 0x2_0000;
/// Seat records, entry points and out words.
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
/// Ordinary magnitudes, so the comparisons go both ways.
const PLAIN: &[u32] = &[
    0,
    0x3f80_0000,
    0xbf80_0000,
    0x3f00_0000,
    0x4120_0000,
    0x4480_0000,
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

/// Mostly ordinary floats, now and then any.
fn float(r: &mut Random) -> u32 {
    let from = if r.next() % 8 == 0 { FLOATS } else { PLAIN };
    r.pick(from)
}

/// The words a case pokes, over zeroed world memory.
fn world(r: &mut Random) -> Vec<(u32, u32)> {
    let mut w = vec![
        (0x004e_0300, HEADER_TABLE),
        (0x004e_3b44, TAG_TABLE),
        (0x004e_6948, OPTIONS),
        (0x004e_7408, SEED),
        (0x0046_87a4, VECTORS),
        (0x0046_87b0, VECTORS + 0x10),
        (HEADER_TABLE + 0x44, HEADERS),
        (OPTIONS + 8, r.pick(&[1, 2])),
        (OPTIONS + 0xc, r.pick(&[0, 4])),
        (SEED, r.next()),
    ];
    for off in (0..0x20).step_by(4) {
        w.push((VECTORS + off, float(r)));
    }
    for i in 0..4 {
        let (body, def) = (BODIES + i * 0x1000, DEFS + i * 0x1000);
        w.push((HEADERS + 12 * i + 8, body));
        w.push((TAG_TABLE + 16 * i + 8, def));
        for off in (0..0x400).step_by(4) {
            w.push((body + off, float(r)));
        }
        for (off, value) in [
            (0, r.pick(&[0, 1, 2])),
            (0xc0, r.pick(&[0, 2])),
            (0xd4, r.pick(&[NONE, 0])),
            (0x128, 0x0400_0000),
            (0x12c, r.pick(&[NONE, UNITS[0], UNITS[1]])),
            (0x134, r.pick(&[0, 0, 0x1000])),
            (0x13c, r.pick(&[NONE, NONE, 0])),
            (0x248, r.pick(&[NONE, 0])),
        ] {
            w.push((body + off, value));
        }
        // The seat block and its seats.
        w.push((def + 0x1cc, def + 0x400));
        for off in (0x400..0x800).step_by(4) {
            w.push((def + off, float(r)));
        }
    }
    for off in (0..0x800).step_by(4) {
        w.push((RECORDS + off, float(r)));
    }
    // Seat definitions the listed seats point at.
    for i in 0..4 {
        let seat = RECORDS + 0x400 + 0x10 * i;
        w.push((seat, r.pick(&[0, 1 << 17, 1 << 9, 4, 0x1_0000])));
        w.push((seat + 4, r.pick(&[NONE, 7, 7])));
    }
    // The priority so far and the flag that favours a seat.
    w.push((RECORDS + 0x200, r.pick(&[0xffff, 0, 2, 3])));
    w.push((RECORDS + 0x204, r.pick(&[0xffff, 1, 2, 3])));
    w.push((RECORDS + 0x20c, r.pick(&[0, 1])));
    w
}

/// The registers and stack arguments each entry reads.
fn inputs(entry: u32, r: &mut Random) -> (CpuAbi, [u32; 6]) {
    let unit = r.pick(&UNITS);
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: unit,
        ecx: unit,
        edx: unit,
        ebx: r.pick(&UNITS),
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
    let args = match entry {
        0x000c_8bb0 => [
            unit,
            RECORDS + 0x1f0,
            RECORDS + 0x200,
            RECORDS + 0x204,
            RECORDS + 0x208,
            RECORDS + 0x20c,
        ],
        0x000c_9040 => {
            cpu.edi = RECORDS + 0x100;
            [unit, r.pick(&[0, 1]), RECORDS + 0x120, 0, 0, 0]
        }
        0x000c_e6b0 => {
            cpu.eax = r.pick(&[NONE, 0, 9]);
            [r.pick(&UNITS), float(r), 0, 0, 0, 0]
        }
        _ => {
            cpu.eax = RECORDS + 0x100;
            cpu.esi = RECORDS + 0x110;
            cpu.edi = RECORDS + 0x120;
            [
                r.pick(&[0, 1]),
                r.pick(&[0, RECORDS + 0x130, RECORDS + 0x100]),
                r.pick(&[0, RECORDS + 0x140]),
                0,
                0,
                0,
            ]
        }
    };
    (cpu, args)
}

struct Stub {
    writes: Vec<(u32, u32)>,
    pop: u32,
}

/// What a fake callee does; both sides run the same one.
fn stub(target: u32, cpu: &mut CpuAbi, seed: u32) -> Stub {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9) ^ target | 1);
    let (ecx, eax) = (cpu.ecx, cpu.eax);
    cpu.eax = match target {
        0x000c_7160 => r.pick(&[NONE, 0, 0, 0]),
        _ => r.pick(&[0, 1, 1, 0x101, 0x100]),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = NONE;
    if matches!(target, 0x0011_cf50 | 0x0003_0bf0) {
        cpu.xmm[0][..4].copy_from_slice(&float(&mut r).to_le_bytes());
    }
    let pop = match target {
        0x000c_8a40 => 0x10,
        0x000c_92c0 => 0x14,
        0x000c_7160 | 0x000b_8d30 | 0x000b_8ee0 => 0xc,
        0x000c_6fb0 | 0x001c_9500 | 0x0014_6320 | 0x0010_cf80 => 8,
        0x000b_a1d0 | 0x0010_b360 | 0x000b_c1d0 | 0x000b_8540 => 4,
        _ => 0,
    };
    // The caller's stack as each callee found it, past the return address.
    let at = |off: u32| cpu.esp.wrapping_add(4 + off);
    let writes = match target {
        // The seats listed: their count, then unit, priority and definition.
        0x000c_8a40 => {
            let (count, records) = (ecx, eax);
            let mut w = vec![(count, r.pick(&[0, 1, 3, 0x8000, 0x1_0002]))];
            for i in 0..3 {
                w.push((records + 12 * i, r.pick(&UNITS)));
                w.push((records + 12 * i + 4, r.pick(&[0, 1, 3])));
                w.push((
                    records + 12 * i + 8,
                    RECORDS + 0x400 + 0x10 * (r.next() % 4),
                ));
            }
            w
        }
        0x000c_7160 => (0..6)
            .map(|i| (at(pop + 0x38 + 4 * i), float(&mut r)))
            .collect(),
        0x000c_92c0 => vec![
            (at(pop + 0x10), r.pick(&[0, 0x0100_0000])),
            (at(pop + 0x14), r.pick(&[NONE, UNITS[0], UNITS[2]])),
        ],
        // A point at `ecx`, or a vector at `eax`.
        0x000b_a1d0 => (0..3).map(|i| (ecx + 4 * i, float(&mut r))).collect(),
        0x000c_afc0 | 0x0014_6320 | 0x0003_0bf0 => {
            (0..3).map(|i| (eax + 4 * i, float(&mut r))).collect()
        }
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

// Every register, flag, MXCSR, XMM, call and byte against the lifted
// original, guest faults and SIMD exceptions included.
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
fn every_unit_motion_action_matches_retail() {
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
    let (mut faults, mut exceptions) = (0, 0);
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
                if run.is_err() {
                    break false;
                }
                let mut state = lifted::cpu::from_interp(&oracle);
                if state.eip == STOP {
                    break true;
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

            assert_eq!(result.is_ok(), retail, "{tag}: {result:?}");
            if let Err(fault) = result {
                faults += 1;
                exceptions += u32::from(matches!(fault, Trap::Exception(..)));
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
    assert!(faults > 0 && exceptions > 0);
    assert_eq!(compared, entries().collect());
}
