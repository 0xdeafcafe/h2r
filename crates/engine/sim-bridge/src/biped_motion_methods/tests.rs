use super::*;
use lifted::image::Image;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

#[test]
fn ports_are_ordered_and_disjoint() {
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert!(targets().all(|t| entries().all(|e| e != t)));
    let resumes: Vec<_> = PORTS.iter().flat_map(|p| p.resumes).collect();
    assert_eq!(resumes.len(), resumes.iter().collect::<BTreeSet<_>>().len());
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x70_0000;
const HEADER_TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const VECTORS: u32 = WORLD + 0x800;
const BODY: u32 = WORLD + 0x1_0000;
/// Points, sweeps and outs.
const RECORDS: u32 = WORLD + 0x3_0000;
const SP: u32 = WORLD + 0x8_0000;
const STOP: u32 = 0x0001_2344;
const UNMAPPED: u32 = 0x7000_0000;
const SIGNALLING: u32 = 0x7f80_0001;
const NONE: u32 = u32::MAX;
const UNIT: u32 = 0xe000_0000;
const CASES: u32 = 1024;
const MAX_CALLS: usize = 8;
const FLOATS: &[u32] = &[
    0,
    0x8000_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x3dcc_cccd,
    0x4120_0000,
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
        (0x0046_87b0, VECTORS),
        (0x0046_87bc, VECTORS + 0x10),
        (HEADER_TABLE + 0x44, HEADERS),
        (HEADERS + 8, BODY),
    ];
    w.extend((0..8).map(|i| (VECTORS + 4 * i, r.pick(FLOATS))));
    w.extend(
        (0..0x400)
            .step_by(4)
            .map(|off| (BODY + off, r.pick(FLOATS))),
    );
    w.push((BODY + 0x12c, r.pick(&[NONE, 1])));
    w.push((BODY + 0x348, r.pick(&[0, 0x1000, 0xffff_efff, NONE])));
    w.push((BODY + 0x3dc, r.pick(&[0, 1, 5])));
    w.extend(
        (0..0x100)
            .step_by(4)
            .map(|off| (RECORDS + off, r.pick(FLOATS))),
    );
    w
}

/// The registers and stack arguments each entry reads.
fn inputs(entry: u32, r: &mut Random) -> (CpuAbi, Vec<u32>) {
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
        xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
        mxcsr: r.pick(&[0x1f80, 0x1f80, 0x1f80, 0x7f80, 0x9fc0, 0x1f00, 0x0000]),
        ..CpuAbi::default()
    };
    let mut out = |i: u32| r.pick(&[0, RECORDS + 0x100 + 0x10 * i]);
    let args = if entry == 0x000d_f880 {
        let outs: [u32; 6] = std::array::from_fn(|i| out(i as u32));
        cpu.eax = r.pick(&[0, RECORDS]);
        cpu.ebx = r.pick(&[NONE, UNIT]);
        cpu.ecx = RECORDS + 0x10;
        let mut args = vec![UNIT, r.pick(&[NONE, UNIT]), r.pick(FLOATS)];
        args.extend(outs);
        args
    } else {
        cpu.edi = UNIT;
        // The last five are outs, and a miss writes four of them.
        let mut args = vec![r.next(), r.next()];
        args.extend((0..5).map(|i| RECORDS + 0x100 + 0x10 * i));
        args
    };
    (cpu, args)
}

struct Stub {
    writes: Vec<(u32, u32)>,
    pop: u32,
}

/// What a fake callee does; both sides run the same one.
fn stub(target: u32, cpu: &mut CpuAbi, seed: u32, word: impl Fn(u32) -> u32) -> Stub {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9) ^ target | 1);
    let arg = |i: u32| word(cpu.esp.wrapping_add(4 + 4 * i));
    let (out, words, pop) = match target {
        0x000b_9dd0 => (cpu.esi, 3, 0),
        0x0016_9430 => (cpu.edi, 0x14, 0xc),
        0x0016_96d0 => (cpu.edi, 0x14, 0x14),
        0x0016_97c0 => (arg(5), 0x14, 0x18),
        0x000d_df60 => (0, 0, 0),
        0x001f_55e0 => (cpu.ebx, 3, 0),
        0x000d_f880 => (cpu.ecx, 3, 0x24),
        _ => panic!("unexpected callee {target:#x}"),
    };
    let writes = (0..words)
        .map(|i| (out.wrapping_add(4 * i), r.pick(FLOATS)))
        .collect();
    cpu.eax = r.pick(&[0, 1, NONE, 0x100, 0x80]);
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = NONE;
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

// Every register, flag, MXCSR, XMM, call and byte against the lifted
// original, guest faults and SIMD exceptions included.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_biped_motion_method_matches_retail() {
    let image = Image::require();
    let mut code = image.original();
    // The scratch world sits above every section. Every case runs on this
    // one pair of memories, restored page by page afterwards.
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &pristine, 1).unwrap();
    mem.protect_range(0xb_0000, 0x15_0000, Permissions::RX)
        .unwrap();
    let (mut faults, mut exceptions) = (0, 0);
    for port in PORTS {
        let entry = port.entry;
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );
        let mut called = BTreeSet::new();
        for case in 0..CASES {
            let tag = format!("{entry:#x} case {case}");
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (mut cpu, args) = inputs(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0x8d7 };
            let mut pokes = world(&mut r);
            // Some cases lose the object table or the up vector.
            match case % 16 {
                1 => pokes.push((0x004e_0300, UNMAPPED)),
                2 => pokes.push((0x0046_87b0, UNMAPPED)),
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
                    break Err(error);
                }
                let mut state = lifted::cpu::from_interp(&oracle);
                if state.eip == STOP {
                    break Ok(());
                }
                let target = state.eip;
                assert!(port.calls.contains(&target), "{tag}: out of steps");
                let word = |at: u32| {
                    let i = at as usize;
                    u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap())
                };
                expected_calls.push(seen(&state, target, word));
                called.insert(target);
                let resume = word(state.esp);
                let fake = stub(target, &mut state, case + expected_calls.len() as u32, word);
                for (at, value) in fake.writes {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                state.esp += 4 + fake.pop;
                state.eip = resume;
                assert!(expected_calls.len() < MAX_CALLS, "{tag}: runaway");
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
                let fake = stub(target, &mut cpu, case + calls.len() as u32, word);
                for (at, value) in fake.writes {
                    mem.set_u32(at, value).unwrap();
                }
                cpu.esp += 4 + fake.pop;
                assert!(calls.len() < MAX_CALLS, "{tag}: runaway");
                result = (port.resume)(&mut cpu, &mut mem, resume);
            }

            {
                use ir::interp::Exit as ExitKind;
                use lifted::code::StepError::Exit as Left;
                match (&result, &retail) {
                    (Ok(_), Ok(_)) => {}
                    (Err(Trap::Memory(a)), Err(Left(ExitKind::Memory { fault, .. })))
                        if a.addr == fault.addr
                            && (a.access == runtime::guest::Access::Write) == fault.write => {}
                    (
                        Err(Trap::Simd(at)),
                        Err(Left(ExitKind::Fault {
                            pc,
                            fault: ir::Fault::SimdException,
                            ..
                        })),
                    ) if at == pc => {}

                    _ => panic!("{tag}: {result:?} {retail:?}"),
                }
            }
            faults += u32::from(result.is_err());
            exceptions += u32::from(matches!(result, Err(Trap::Simd(_))));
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
        }
        assert_eq!(called, port.calls.iter().copied().collect(), "{entry:#x}");
    }
    assert!(faults > 0 && exceptions > 0);
}

#[test]
fn sweep_reports_the_first_unmasked_multiply() {
    let mut m = Guest::new();
    m.map_zeroed(0x45_d000, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(WORLD, 0x1000, Permissions::RW).unwrap();
    m.set_u32(0x45_dd30, 1.0f32.to_bits()).unwrap();
    m.set_u32(VECTORS, SIGNALLING).unwrap();
    let mut cpu = CpuAbi {
        esp: WORLD,
        edi: VECTORS,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    let step = surface::find_resume(&mut cpu, &mut m, 0xdf8b9);
    let mut ctx = ExecCtx::new(runtime::Runtime::new(m, Dispatch::default()), 1);
    let transfer = finish(&mut cpu, &mut ctx, step).unwrap();
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: 0xdf8cf,
            saved_eip: 0xdf8cf,
            exception: GuestException::SimdException,
            ..
        })
    ));
    assert_eq!((cpu.esp, cpu.mxcsr), (WORLD + 4, 0x1f01));
    assert_eq!(cpu.xmm[1], u128::from(SIGNALLING).to_le_bytes());
}
