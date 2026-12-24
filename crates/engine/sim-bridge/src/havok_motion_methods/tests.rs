use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::*;
use ir::interp::{Exit, Flow, MemFault, Memory};
use lifted::code::StepError;
use lifted::image::Image;
use runtime::{
    Guest, Runner, Runtime, events::GuestException, guest::Permissions, runner::HARNESS_EXIT,
};

const SP: u32 = 0x61_f000;
const DATA: std::ops::Range<u32> = 0x61_0000..0x62_0000;
/// The image's constants the bodies read.
const IMAGE: std::ops::Range<u32> = 0x41_0000..0x49_0000;

const THIS: u32 = 0x61_2000;
const A: u32 = 0x61_3000;
const B: u32 = 0x61_3200;
const C: u32 = 0x61_3400;
const OUT: u32 = 0x61_3600;
const FS: u32 = 0x61_3900;
const OTHER: u32 = 0x61_4000;
const VTABLE: u32 = 0x61_8000;
const VIRTUAL: u32 = 0x70_0000;

/// The pages of the ports, resumes and callees: the runner only enters
/// executable pages.
const CODE: &[(u32, u32)] = &[
    (0x001d_8000, 0x1000),
    (0x002d_a000, 0x2000),
    (0x0031_1000, 0x1000),
    (0x0031_9000, 0x3000),
    (0x0037_2000, 0x1000),
    (VIRTUAL, 0x1000),
];

/// The callees outside this module and the argument bytes each pops.
const EXTERNAL: &[(u32, u32)] = &[
    (0x001d_8d60, 0),
    (0x002d_a2d0, 4),
    (0x002d_a610, 8),
    (0x002d_a7a0, 4),
    (0x002d_a930, 8),
    (0x002d_a9a0, 4),
    (0x002d_b7a0, 8),
    (0x0031_14d0, 8),
    (0x0037_2500, 4),
    (VIRTUAL, 4),
];

#[test]
fn ports_are_sorted_and_resumes_lie_inside_their_bodies() {
    assert_eq!(PORTS.len(), 59);
    assert!(PORTS.windows(2).all(|p| p[0].entry < p[1].entry));
    assert_eq!(PORTS.iter().map(|p| p.len).sum::<usize>(), 9272);
    let mut resumes = BTreeSet::new();
    for port in PORTS {
        let body = port.entry..port.entry + port.len as u32;
        for &pc in port.resumes {
            assert!(body.contains(&pc), "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
        for &target in port.calls {
            assert!(
                PORTS.iter().any(|p| p.entry == target) || EXTERNAL.iter().any(|e| e.0 == target),
                "{target:#x}"
            );
        }
    }
}

/// Every motion vtable that holds a mass setter at slot `0x1c`, and the
/// setter its slot `0x20` sends it to.
const MASS_TABLES: &[(u32, u32, u32)] = &[
    (0x0041_4328, 0x0031_9700, 0x0031_9740),
    (0x0041_43a8, 0x0031_9700, 0x0031_9740),
    (0x0041_4428, 0x0031_9700, 0x0031_9740),
    (0x0041_5130, 0x0031_9700, 0x0031_9740),
    (0x0041_51b0, 0x0031_9700, 0x0031_9740),
    (0x0041_5230, 0x0031_aaa0, 0x0031_ac80),
    (0x0041_52b0, 0x0031_aaa0, 0x0031_ac80),
];

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_mass_setters_dispatch_only_to_listed_targets() {
    let image = Image::require();
    let word = |at: u32| {
        let bytes = image.xbe.bytes_at(at, 4).unwrap();
        u32::from_le_bytes(bytes.try_into().unwrap())
    };
    for &(table, setter, target) in MASS_TABLES {
        assert_eq!(word(table + 0x1c), setter, "{table:#x}");
        assert_eq!(word(table + 0x20), target, "{table:#x}");
        let port = PORTS.iter().find(|port| port.entry == setter).unwrap();
        assert_eq!(port.calls, [target]);
        assert!(targets().any(|kept| kept == target));
    }
    // No other word of the image names either setter.
    for setter in [0x0031_9700u32, 0x0031_aaa0] {
        let found: Vec<u32> = image
            .ram
            .bytes
            .windows(4)
            .enumerate()
            .filter(|&(_, bytes)| bytes == setter.to_le_bytes())
            .map(|(at, _)| at as u32)
            .collect();
        let listed: Vec<u32> = MASS_TABLES
            .iter()
            .filter(|t| t.1 == setter)
            .map(|t| t.0 + 0x1c)
            .collect();
        assert_eq!(found, listed, "{setter:#x}");
    }
}

/// Every slot of each stored vtable is a kept target.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn stored_tables_match_the_image() {
    let image = Image::require();
    let kept: BTreeSet<_> = targets().collect();
    for &(table, slots) in TABLES {
        for (i, &slot) in slots.iter().enumerate() {
            assert!(kept.contains(&slot), "missing vtable target {slot:#x}");
            let at = table + 4 * i as u32;
            let bytes = image.xbe.bytes_at(at, 4).unwrap();
            assert_eq!(
                u32::from_le_bytes(bytes.try_into().unwrap()),
                slot,
                "{at:#x}"
            );
        }
    }
}

/// MXCSR with one more exception unmasked (invalid, denormal, overflow,
/// underflow), and the float that raises it wherever the world holds one.
const UNMASKED: &[(u32, u32)] = &[
    (0x1f00, 0x7f80_0001),
    (0x1e80, 0x0000_0001),
    (0x1b80, 0x7f7f_ffff),
    (0x1780, 0x0080_0001),
];

/// x87 control words with one pre-computation exception unmasked (invalid,
/// denormal, divide by zero), and the float that raises it.
const UNMASKED_X87: &[(u16, u32)] = &[
    (0x027e, 0x7f80_0001),
    (0x027d, 0x0000_0001),
    (0x027b, 0x8000_0000),
];

#[derive(Clone)]
struct Case {
    entry: u32,
    ecx: u32,
    args: [u32; 3],
    scene: u32,
    mxcsr: u32,
    /// The x87 control and status words.
    control: u16,
    status: u16,
    /// Nonzero: the word every float of the world holds.
    poison: u32,
}

/// The arguments a well-formed caller passes.
fn base(entry: u32) -> Case {
    let by_value = match entry {
        0x0031_9700 | 0x0031_aaa0 => Some([2.5f32.to_bits(), 0, 0]),
        0x0031_9740 | 0x0031_ac80 => Some([0.25f32.to_bits(), 0, 0]),
        0x0031_a2b0 | 0x0031_b700 => Some([0.033f32.to_bits(), 0.6f32.to_bits(), 0]),
        0x0031_a7b0 => Some([OTHER, 0, 0]),
        _ => None,
    };
    Case {
        entry,
        ecx: if entry == 0x0031_9300 { OUT } else { THIS },
        args: by_value.unwrap_or([A, B, C]),
        scene: 0,
        mxcsr: 0x1f80,
        control: 0x027f,
        status: 0,
        poison: 0,
    }
}

/// Floats in every word, then the fields that hold pointers.
fn world(scene: u32, poison: u32) -> Vec<(u32, u32)> {
    let mut seed = 0x9e37_79b9u32.wrapping_mul(scene + 1);
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let value = 0.05 + (seed >> 24) as f32 / 128.0;
        if seed & 0x10_0000 != 0 { -value } else { value }
    };
    let mut out: Vec<(u32, u32)> = (THIS..OTHER + 0x200)
        .step_by(4)
        .map(|at| {
            let value = next().to_bits();
            (at, if poison == 0 { value } else { poison })
        })
        .collect();
    out.extend([(THIS, VTABLE), (VTABLE + 0x20, VIRTUAL), (FS, 0x1234_5678)]);
    // `dt`, the second `dt` the steps may read, and a positive tensor.
    let dt = if scene == 1 { 100.0f32 } else { 0.033 };
    out.extend([(A, dt.to_bits())]);
    if scene != 3 {
        for (at, v) in [(0x14, 3.0f32), (0x28, 2.0)] {
            out.push((A + at, v.to_bits()));
        }
    }
    match scene {
        // No torque pending.
        2 => out.push((THIS + 0x10c, 0)),
        // A tensor with nothing positive.
        3 => out.extend([0, 0x14, 0x28].map(|at| (A + at, (-1.0f32).to_bits()))),
        // Largest entry first, then last.
        4 => out.push((A, 7.0f32.to_bits())),
        5 => out.push((A + 0x28, 7.0f32.to_bits())),
        _ => {}
    }
    out
}

/// Well-formed pointers in every scene, and the branches arguments pick.
fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for port in PORTS {
        for scene in 0..6 {
            out.push(Case {
                scene,
                ..base(port.entry)
            });
        }
    }
    for entry in [0x0031_9700, 0x0031_a7b0] {
        out.push(Case {
            args: [0; 3],
            ..base(entry)
        });
    }
    // Inexact results trap, naming the first instruction that rounds.
    for port in PORTS {
        out.push(Case {
            mxcsr: 0x0f80,
            ..base(port.entry)
        });
    }
    for port in PORTS {
        for scene in [0, 3] {
            let case = Case {
                scene,
                ..base(port.entry)
            };
            out.extend(UNMASKED.iter().map(|&(mxcsr, poison)| Case {
                mxcsr,
                poison,
                ..case.clone()
            }));
            out.extend(UNMASKED_X87.iter().map(|&(control, poison)| Case {
                control,
                poison,
                ..case.clone()
            }));
        }
        // An exception already pending: the first waiting instruction
        // raises it.
        out.push(Case {
            control: 0x027e,
            status: 0x8081,
            ..base(port.entry)
        });
    }
    out
}

/// Each pointer the caller supplies, four bytes off and unmapped.
fn spoiled_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let spoil: [fn(u32) -> u32; 2] = [|v| v + 4, |_| 0xf000_0000];
    let pointer = |v: u32| DATA.contains(&v);
    for port in PORTS {
        for scene in [0, 2] {
            let case = Case {
                scene,
                ..base(port.entry)
            };
            for spoil in spoil {
                if pointer(case.ecx) {
                    out.push(Case {
                        ecx: spoil(case.ecx),
                        ..case.clone()
                    });
                }
                for i in (0..3).filter(|&i| pointer(case.args[i])) {
                    let mut c = case.clone();
                    c.args[i] = spoil(c.args[i]);
                    out.push(c);
                }
            }
        }
    }
    out
}

/// What a callee sees.
type Seen = (u32, [u32; 8], u32, [u32; 4]);

fn seen(target: u32, c: &CpuAbi, read: impl Fn(u32) -> u32) -> Seen {
    (
        target,
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        c.eflags & c.eflags_defined,
        std::array::from_fn(|i| read(c.esp.wrapping_add(4 * i as u32))),
    )
}

/// Match the runner's RW data and zero-filled RX pages. Flat RAM would
/// let the original follow a null pointer or overwrite a code page.
struct Mapped<'a>(&'a mut ir::interp::FlatMemory);

impl Mapped<'_> {
    fn data(addr: u32, len: usize) -> bool {
        [IMAGE, DATA]
            .iter()
            .any(|r| addr >= r.start && u64::from(addr) + len as u64 <= u64::from(r.end))
    }
}

impl Memory for Mapped<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        if Self::data(addr, buf.len()) {
            self.0.read(addr, buf)
        } else if CODE.iter().any(|&(start, len)| {
            addr >= start && u64::from(addr) + buf.len() as u64 <= u64::from(start + len)
        }) {
            buf.fill(0);
            Ok(())
        } else {
            Err(MemFault { addr, write: false })
        }
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        if Self::data(addr, data.len()) {
            self.0.write(addr, data)
        } else {
            Err(MemFault { addr, write: true })
        }
    }
}

/// The stand-in: spoil the volatile registers.
fn stub(c: &mut CpuAbi) {
    c.eax = 2;
    c.ecx = 0xdddd;
    c.edx = 0xeeee;
    c.eflags = 0x246;
}

#[derive(Default)]
struct Ran {
    executed: BTreeSet<u32>,
    finished: usize,
    protection: usize,
    numeric: usize,
    other: usize,
}

/// Run each case through the ports and the lifted original, and compare.
fn compare(cases: &[Case]) -> Ran {
    let image = Image::require();
    let mut code = image.original();
    let pristine = image.fixture_ram(DATA);
    let bytes = |a: u32, n: usize| image.xbe.bytes_at(a, n).ok();
    let mut ran = Ran::default();
    let mut ram = pristine.clone();
    let written = IMAGE.start as usize..DATA.end as usize;
    for (n, case) in cases.iter().enumerate() {
        let label = format!(
            "case {n} {:#x} scene {} ecx {:#x} args {:x?} mxcsr {:#x} x87 {:#x}/{:#x} poison {:#x}",
            case.entry,
            case.scene,
            case.ecx,
            case.args,
            case.mxcsr,
            case.control,
            case.status,
            case.poison
        );
        ram.bytes[written.clone()].copy_from_slice(&pristine.bytes[written.clone()]);
        let stack = [(SP, HARNESS_EXIT)].into_iter().chain(
            case.args
                .iter()
                .enumerate()
                .map(|(i, &v)| (SP + 4 + 4 * i as u32, v)),
        );
        for (a, v) in world(case.scene, case.poison).into_iter().chain(stack) {
            assert!(ram.load(a, &v.to_le_bytes()));
        }
        let mut mem = Guest::new();
        for &(start, len) in CODE {
            mem.map_zeroed(start, len, Permissions::RX).unwrap();
        }
        for range in [IMAGE, DATA] {
            mem.map_zeroed(range.start, range.end - range.start, Permissions::RW)
                .unwrap();
            mem.write_bytes(
                range.start,
                &ram.bytes[range.start as usize..range.end as usize],
                1,
            )
            .unwrap();
        }

        let mut dispatch = Dispatch::default();
        install(&mut dispatch, bytes, entries()).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<Seen>::new()));
        for &(target, pop) in EXTERNAL {
            let calls = calls.clone();
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let m = ctx.memory();
                calls
                    .lock()
                    .unwrap()
                    .push(seen(target, c, |a| m.u32(a).unwrap_or(0)));
                stub(c);
                m.ret(c, pop)
            });
        }

        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = CpuAbi {
            eip: case.entry,
            esp: SP,
            eax: 1,
            ecx: case.ecx,
            edx: 3,
            ebx: 4,
            ebp: 0x6666,
            esi: 5,
            edi: 6,
            fs_base: FS,
            eflags: 0x246,
            eflags_defined: 0x8d5,
            mxcsr: case.mxcsr,
            ..CpuAbi::default()
        };
        cpu.x87.control = case.control;
        cpu.x87.status = case.status;
        cpu.x87.tag = 0xffff;
        for (i, register) in cpu.xmm.iter_mut().enumerate() {
            *register = [0x3f, i as u8, 0x80, 0x3f].repeat(4).try_into().unwrap();
        }

        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_calls = Vec::new();
        let mut steps = 0;
        let ended = loop {
            steps += 1;
            assert!(steps < 200_000, "{label}: the original runs on");
            ran.executed.insert(oracle.eip);
            let flow = match lifted::code::step(&mut code, &mut oracle, &mut Mapped(&mut ram)) {
                Ok(flow) => flow,
                Err(error) => break Err(error),
            };
            let target = match flow {
                Flow::Return {
                    target: HARNESS_EXIT,
                } => break Ok(()),
                Flow::Call { target, .. } => target,
                _ => oracle.eip,
            };
            // A call inside the module runs on in the interpreter.
            let Some(&(_, pop)) = EXTERNAL.iter().find(|x| x.0 == target) else {
                continue;
            };
            let mut c = lifted::cpu::from_interp(&oracle);
            let word = |a: u32| {
                ram.bytes
                    .get(a as usize..a as usize + 4)
                    .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
            };
            expected_calls.push(seen(target, &c, word));
            let back = word(c.esp);
            stub(&mut c);
            c.eip = back;
            c.esp = c.esp.wrapping_add(4 + pop);
            oracle = lifted::cpu::to_interp(&c);
            if back == HARNESS_EXIT {
                break Ok(());
            }
        };

        let result = Runner {
            max_transfers: 100_000,
        }
        .run(&mut cpu, &mut ctx, case.entry);
        let event = ctx.event(result.event_id);
        match ended {
            Ok(()) => {
                assert!(
                    matches!(event, Some(Event::HarnessExit)),
                    "{label}: {event:?}"
                );
                ran.finished += 1;
            }
            Err(StepError::Exit(Exit::Fault {
                pc,
                fault: ir::Fault::GeneralProtection,
                ..
            })) => {
                assert!(
                    matches!(event, Some(Event::GuestException {
                        pc: at,
                        exception: GuestException::GeneralProtection,
                        ..
                    }) if *at == pc),
                    "{label}: #GP at {pc:#x}, got {event:?}"
                );
                ran.protection += 1;
            }
            Err(StepError::Exit(Exit::Memory { fault, .. })) => {
                assert!(
                    matches!(event, Some(Event::MemoryFault { fault: got, .. })
                    if got.addr == fault.addr && (got.access == runtime::guest::Access::Write) == fault.write),
                    "{label}: expected {fault:?}, got {event:?}"
                );
                ran.other += 1;
            }
            Err(StepError::Exit(Exit::Fault { pc, fault, .. })) => {
                let expected = match fault {
                    ir::Fault::SimdException => GuestException::SimdException,
                    ir::Fault::FpError => GuestException::FpError {
                        status: oracle.x87.status,
                    },
                    _ => panic!("{label}: unexpected retail fault {fault:?}"),
                };
                assert!(
                    matches!(event, Some(Event::GuestException {pc: at, saved_eip, exception, ..})
                    if *at == pc && *saved_eip == pc && *exception == expected),
                    "{label}: expected {expected:?} at {pc:#x}, got {event:?}"
                );
                ran.numeric += 1;
            }
            Err(error) => panic!("{label}: {error}, got {event:?}"),
        }
        // Faulted or not, the state and every write up to there match.
        assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        for range in [IMAGE, DATA] {
            let mut after = vec![0; (range.end - range.start) as usize];
            rt.memory().read_bytes(range.start, &mut after, 1).unwrap();
            let original = &ram.bytes[range.start as usize..range.end as usize];
            if let Some(i) = (0..after.len()).find(|&i| after[i] != original[i]) {
                panic!("{label}: memory differs at {:#x}", range.start + i as u32);
            }
        }
    }
    eprintln!(
        "{} comparisons: {} returned, {} #GP, {} numeric, {} other faults",
        cases.len(),
        ran.finished,
        ran.protection,
        ran.numeric,
        ran.other
    );
    ran
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_motion_method_matches_the_original() {
    let ran = compare(&cases());
    assert!(ran.finished > 0 && ran.numeric > 0);
    let missed: Vec<_> = PORTS
        .iter()
        .flat_map(|p| std::iter::once(&p.entry).chain(p.resumes))
        .filter(|pc| !ran.executed.contains(pc))
        .map(|pc| format!("{pc:#x}"))
        .collect();
    assert!(missed.is_empty(), "entries and resumes not run: {missed:?}");
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_motion_method_faults_as_the_original_on_a_spoiled_pointer() {
    let ran = compare(&spoiled_cases());
    assert!(ran.protection > 0 && ran.other > 0);
}
