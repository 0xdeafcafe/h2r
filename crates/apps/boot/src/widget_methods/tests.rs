use super::*;
use ir::interp::Exit;
use lifted::code::StepError;
use runtime::events::GuestException;
use runtime::{Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 34);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 4074);
    let mut resumes = BTreeSet::new();
    for s in SITES {
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < s.entry + s.len as u32, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

/// A one-frame animation divides by zero; no retail image needed.
#[test]
fn a_one_frame_animation_raises_the_guest_divide_error() {
    const WIDGET: u32 = 0x60_0000;
    let mut mem = Guest::new();
    for (start, len) in [(0x54_d000, 0x1000), (WIDGET, 0x1000), (0x60_f000, 0x2000)] {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    // One frame, due now.
    mem.set_u32(WIDGET + 0x3c, 1).unwrap();
    mem.set_u32(WIDGET + 0x54, 100).unwrap();
    mem.map_zeroed(0x22_e000, 0x1000, Permissions::RX).unwrap();
    let mut dispatch = Dispatch::default();
    let index = SITES.binary_search_by_key(&0x22_e3cd, |s| s.entry).unwrap();
    register(&mut dispatch, &SITES[index]);
    let mut ctx = ExecCtx::new(Runtime::new(mem, dispatch), 1);
    let mut cpu = CpuAbi {
        eip: 0x22_e3cd,
        esp: SP,
        esi: WIDGET,
        ..CpuAbi::default()
    };
    let result = Runner { max_transfers: 10 }.run(&mut cpu, &mut ctx, 0x22_e3cd);
    let Some(Event::GuestException {
        pc,
        saved_eip,
        exception,
        ..
    }) = ctx.event(result.event_id)
    else {
        panic!("{result:?}");
    };
    assert_eq!(
        (*pc, *saved_eip, *exception),
        (0x22_e405, 0x22_e405, GuestException::DivideError)
    );
    // At the IDIV: the period in EAX, its sign in EDX, no steps in EDI.
    assert_eq!((cpu.eip, cpu.eax, cpu.edx, cpu.edi), (0x22_e405, 100, 0, 0));
    assert_eq!(cpu.esp, SP - 0x1c);
}

#[test]
fn projected_depth_reports_pending_and_new_x87_exceptions_at_the_waiting_instruction() {
    let entry = 0x22_ea81;
    for (pending, pc, esp) in [(true, 0x22_eacc, SP - 28), (false, 0x22_eb03, SP - 32)] {
        let mut mem = Guest::new();
        mem.map_zeroed(WIDGETS, 0x2000, Permissions::RW).unwrap();
        mem.map_zeroed(SP & !0xfff, 0x1000, Permissions::RW)
            .unwrap();
        mem.set_u32(WIDGETS + 0x60, 0x7f80_0001).unwrap();
        mem.map_zeroed(entry & !0xfff, 0x1000, Permissions::RX)
            .unwrap();
        let mut dispatch = Dispatch::default();
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        register(&mut dispatch, site);
        let mut ctx = ExecCtx::new(Runtime::new(mem, dispatch), 1);
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            eax: WIDGETS,
            ebx: OUT,
            ..CpuAbi::default()
        };
        cpu.x87.control &= !1;
        if pending {
            cpu.x87.status = 0x8081;
        }
        let result = Runner { max_transfers: 10 }.run(&mut cpu, &mut ctx, entry);
        let Some(Event::GuestException {
            pc: at,
            saved_eip,
            exception,
            ..
        }) = ctx.event(result.event_id)
        else {
            panic!("{result:?}");
        };
        assert_eq!((*at, *saved_eip, cpu.eip, cpu.esp), (pc, pc, pc, esp));
        assert_eq!(*exception, GuestException::FpError { status: 0x8081 });
        assert_eq!(cpu.x87.tag, 0xffff);
        assert_eq!(
            cpu.x87.instruction_pointer,
            if pending { 0 } else { 0x22_eacc }
        );
        assert_eq!(cpu.x87.data_pointer, if pending { 0 } else { SP - 8 });
    }
}

// Widgets: 0 parents the siblings 1 to 4, and 1 parents 5 to 7.
const WIDGETS: u32 = 0x60_0000;
const FRAMES: u32 = 0x60_1000;
const STATE: u32 = 0x60_1400;
const OUT: u32 = 0x60_1600;
const GLOBALS: u32 = 0x60_1800;
const ELEMENTS: u32 = 0x60_1a00;
const TAGS: u32 = 0x60_1c00;
const TAG: u32 = 0x60_1d00;
const TEXT_BLOCKS: u32 = 0x60_1e00;
const BITMAP_BLOCKS: u32 = 0x60_1f00;
const LIST: u32 = 0x60_2000;
const CELLS: u32 = 0x60_2100;
const TEXT: u32 = 0x60_2500;
const VTABLE: u32 = 0x60_2600;
const TEXT_VTABLE: u32 = 0x60_2700;
const SP: u32 = 0x61_0800;
const NOW: u32 = 10_000;
/// Stand-ins for the virtual methods, by slot, with the bytes each pops.
const VIRTUAL: u32 = 0x70_0000;
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
const SLOTS: [(u32, u32); 11] = [
    (4, 4),
    (0x14, 4),
    (0x18, 0),
    (0x1c, 4),
    (0x2c, 0),
    (0x30, 0),
    (0x34, 0),
    (0x38, 0),
    (0x3c, 0),
    (0x50, 0),
    (0x54, 0),
];
const REGIONS: [(u32, u32); 6] = [
    (0x45_d000, 0x2000),
    (0x46_8000, 0x1000),
    (0x4e_3000, 0x1000),
    (0x54_d000, 0x1000),
    (WIDGETS, 0x4000),
    (0x60_f000, 0x2000),
];

fn widget(i: u32) -> u32 {
    WIDGETS + 0x100 * i
}

/// Every stand-in callee and the bytes of arguments it pops.
fn stubs() -> Vec<(u32, u32)> {
    CALLEES
        .into_iter()
        .chain(SLOTS.map(|(slot, pops)| (VIRTUAL + slot, pops)))
        .collect()
}

/// What a callee leaves in the registers, and the dword it stores, if any.
fn answer(entry: u32, target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mix = (cpu.eax ^ cpu.ecx.rotate_left(7) ^ cpu.esi.rotate_left(13) ^ target ^ k)
        .wrapping_mul(0x9e37_79b9)
        >> 27;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    let mut store = None;
    let eax = match target {
        0x22eeee => match entry {
            0x22e3cd if k % 2 == 0 => cpu.esi,
            0x22ec9e if k % 2 == 0 => 0,
            _ => widget(2),
        },
        0x148d91 => pick(&[0, widget(0), widget(1), widget(3), widget(5), cpu.esi]),
        0x22edb8 => pick(&[0, widget(0), widget(0)]),
        0x148350 => [0, GLOBALS][usize::from(k % 9 != 0)],
        0x24bd3b => STATE,
        0x7f720 => STATE + 0x80,
        // The direction of the screen transition.
        0x234d9e => {
            store = Some((cpu.esi, pick(&[0, 1, 0xffff])));
            mix
        }
        0x2bafa4 => {
            store = Some((cpu.ecx, mix.wrapping_mul(0x0101_0101)));
            mix
        }
        0x1490ec => u32::from(mix % 4 == 0),
        0x2b016d => pick(&[0xffff, 1]),
        0x2b014f | 0x2b015b | 0x2b0180 | 0x2b0191 | 0x2b01c7 | 0x2b01da => {
            pick(&[0, u32::MAX, STATE, 2])
        }
        t if t == VIRTUAL + 0x3c => TEXT,
        t if t == VIRTUAL + 0x50 => mix % 8,
        _ => pick(&[0, 1, 0x1200, 0x3401]),
    };
    cpu.eax = eax;
    // The cell getters keep ECX and EDX, which their callers rely on.
    if !(0x2b_0000..0x2c_0000).contains(&target) {
        cpu.ecx = 0x4444;
        cpu.edx = 0xdead;
    }
    store
}

/// The words the bodies follow or divide by, over noise.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) {
    let player = matches!(entry, 0x22f042 | 0x2afeae);
    for i in 0..8 {
        let at = widget(i);
        let next = if matches!(i, 1..=3 | 5 | 6) {
            widget(i + 1)
        } else {
            0
        };
        let previous = if matches!(i, 2..=4 | 6 | 7) {
            widget(i - 1)
        } else {
            0
        };
        let kind = if player && i != 0 {
            [6, 8, 9, 1][((i + k) % 4) as usize]
        } else {
            (i + k) % 8
        };
        put(at, VTABLE);
        put(at + 4, kind);
        let index = [0, 1, 2, 0xffff][((i + k / 4) % 4) as usize];
        put(at + 8, index << 16 | (k & 0xffff));
        put(at + 0xc, 0x100 + i);
        put(
            at + 0x10,
            match i {
                0 => 0,
                1..=4 => widget(0),
                _ => widget(1),
            },
        );
        let child = match i {
            0 => widget(1),
            1 if k % 5 != 4 => widget(5),
            _ => 0,
        };
        put(at + 0x14, child);
        put(at + 0x18, next);
        put(at + 0x1c, previous);
        put(at + 0x74, LIST);
    }
    put(VTABLE, VTABLE);
    for (slot, _) in SLOTS {
        put(VTABLE + slot, VIRTUAL + slot);
    }
    put(TEXT, TEXT_VTABLE);
    put(TEXT_VTABLE + 4, VIRTUAL + 4);

    put(0x54_d5b8, NOW);
    for (i, at) in [0x54_d9a4, 0x54_d9a8].into_iter().enumerate() {
        put(at, u32::from((k >> (2 + i)) % 4 == 0));
    }
    put(0x46_8710, STATE + 0x80);
    put(GLOBALS + 0x120, 3);
    put(GLOBALS + 0x124, ELEMENTS);
    for i in 0..3 {
        put(ELEMENTS + 0x2c * i + 0x20, (k / 6 + i) % 6);
        // Frame counts of each form.
        for offset in [8, 0x14] {
            put(ELEMENTS + 0x2c * i + offset, (k / 3 + i) % 3);
        }
    }
    put(0x4e_3b44, TAGS);
    put(TAGS + 0x78, TAG);
    put(TAG + 0x20, TEXT_BLOCKS);
    put(TAG + 0x28, BITMAP_BLOCKS);
    for i in 0..3 {
        let names = [0x0900_069c, 0x0e00_069b, 0x1400_069a, 0x0b00_0698, 5];
        put(TEXT_BLOCKS + 0x2c * i + 0x24, names[((k + i) % 5) as usize]);
        put(
            BITMAP_BLOCKS + 0x38 * i + 0x2c,
            names[((k / 2 + i) % 5) as usize],
        );
    }
    put(LIST + 8, [7, 7, 7, u32::MAX][(k % 4) as usize]);
    // By-rows byte, then columns and rows.
    put(LIST + 0x10, (k / 2) % 2 | ((k % 4) << 16) | ((k % 5) << 24));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_widget_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(0x60_0000..0x61_2000);
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
        .unwrap();
    // The virtual and loader stand-ins.
    mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let stubs = stubs();
    for s in SITES {
        assert!(!graph.interior.contains_key(&s.entry), "{:#x}", s.entry);
        let body = image.xbe.bytes_at(s.entry, s.len).unwrap();
        for &pc in s.resumes {
            let end = (pc - s.entry) as usize;
            // `call rel32` or `call [reg + disp8]`.
            assert!(
                body[end - 5] == 0xe8 || body[end - 3] == 0xff,
                "{pc:#x} follows no call"
            );
        }
        // The second half unmasks every SIMD exception.
        for k in 0..192u32 {
            for (start, len) in REGIONS {
                let bytes = &mut ram.bytes[start as usize..(start + len) as usize];
                for (offset, word) in bytes.chunks_exact_mut(4).enumerate() {
                    let at = start + 4 * offset as u32;
                    let value = (at ^ k).wrapping_mul(0x9e37_79b9).rotate_left(k);
                    word.copy_from_slice(&value.to_le_bytes());
                }
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            let mut put = |at: u32, value: u32| {
                assert!(ram.load(at, &value.to_le_bytes()));
                rt.memory().set_u32(at, value).unwrap();
            };
            world(s.entry, k, &mut put);
            let chosen = widget(1 + k % 7);
            let mut arguments = [k, k + 1, k % 3];
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                ebp: 0x2000,
                eax: chosen,
                ebx: CELLS,
                ecx: chosen,
                edx: widget(k % 2),
                esi: chosen,
                edi: 0x100 + k % 10,
                xmm: [[0x55; 16]; 8],
                mxcsr: if k < 96 { 0x1f80 } else { 0 },
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            match s.entry {
                0x22e3cd => {
                    let frames = [0, 1, 2, 3, 5][(k % 5) as usize];
                    let start = if k % 13 == 0 {
                        NOW + 1
                    } else {
                        NOW - k * 37 % 900
                    };
                    let current = (k / 4) % frames.max(1);
                    let direction = [1, 0xffff, 0][(k / 3 % 3) as usize];
                    put(chosen + 4, u32::from(k % 3 != 0) * 2);
                    put(chosen + 0x38, FRAMES + 0x100);
                    put(chosen + 0x3c, frames | current << 16);
                    put(chosen + 0x40, direction | (k / 2 % 16) << 16);
                    put(chosen + 0x48, k / 8 % 4);
                    put(chosen + 0x50, start);
                    put(chosen + 0x54, 100 * (1 + k % 3));
                    arguments[0] = start + k * 53 % 700;
                }
                0x22e65e => {
                    cpu.ebx = OUT;
                    put(widget(2) + 0x70, [5, 1][(k / 2 % 2) as usize]);
                    arguments = [[0, 1, 2, 3, 0xffff][(k % 5) as usize], k % 7, 0];
                }
                0x22e89c => cpu.ecx = STATE,
                0x22e930 => arguments[0] = STATE,
                0x22e9ff => cpu.eax = OUT,
                0x22ea81 => {
                    cpu.ebx = OUT;
                    match k % 8 {
                        1 => cpu.x87.status = 0x8081,
                        2 => {
                            cpu.x87.control &= !1;
                            put(chosen + 0x60, 0x7f80_0001);
                        }
                        3 => {
                            cpu.x87.control &= !2;
                            put(chosen + 0x60, 1);
                        }
                        _ => {}
                    }
                }
                0x22eb43 => cpu.eax = widget(k % 8),
                0x22eb8c => arguments[0] = if k % 9 == 0 { 0 } else { chosen },
                0x22ecb4 => arguments[0] = k % 2,
                0x22ee64 => {
                    cpu.ecx = widget(k % 2);
                    arguments[0] = 0x100 + k % 10;
                }
                0x22f042 => {
                    cpu.eax = CELLS;
                    arguments = [widget(0), k % 7, 0];
                }
                0x2afdbc => {
                    put(chosen + 0x70, k % 23);
                    arguments[0] = STATE + 0x40;
                }
                0x2afeae => arguments[0] = widget(0),
                _ => {}
            }
            put(SP, HARNESS_EXIT);
            for (i, argument) in (1..).zip(arguments) {
                put(SP + 4 * i, argument);
            }
            let entry = s.entry;
            rt.edit_dispatch(|d| {
                for &(target, pops) in &stubs {
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        if let Some((at, value)) = answer(entry, target, k, c) {
                            ctx.memory().set_u32(at, value)?;
                        }
                        ctx.memory().ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut steps = 0;
            let raised = loop {
                steps += 1;
                assert!(steps <= 1024, "{:#x} case {k} did not return", s.entry);
                let run = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stubs.iter().any(|&(t, _)| t == c.eip)
                });
                match run {
                    Ok(_) if oracle.eip == HARNESS_EXIT => break None,
                    Ok(_) => {}
                    Err(StepError::Exit(Exit::Fault { pc, fault, .. })) => {
                        break Some((pc, fault));
                    }
                    Err(error) => panic!("{:#x} case {k}: {error}", s.entry),
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = *stubs.iter().find(|&&(t, _)| t == at.eip).unwrap();
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + pops;
                if let Some((address, value)) = answer(entry, target, k, &mut at) {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                oracle = lifted::cpu::to_interp(&at);
            };
            let result = Runner {
                max_transfers: 10_000,
            }
            .run(&mut cpu, &mut ctx, s.entry);
            match (raised, ctx.event(result.event_id)) {
                (None, Some(Event::HarnessExit)) => {}
                (
                    Some((at, fault)),
                    Some(Event::GuestException {
                        pc,
                        saved_eip,
                        exception,
                        ..
                    }),
                ) => {
                    let expected = match fault {
                        ir::Fault::DivideError => GuestException::DivideError,
                        ir::Fault::SimdException => GuestException::SimdException,
                        ir::Fault::FpError => GuestException::FpError {
                            status: oracle.x87.status,
                        },
                        other => panic!("{:#x} case {k}: {other:?}", s.entry),
                    };
                    assert_eq!((*pc, *saved_eip, *exception), (at, at, expected));
                }
                other => panic!("{:#x} case {k}: {other:?} {result:?}", s.entry),
            }
            assert_eq!(
                cpu,
                lifted::cpu::from_interp(&oracle),
                "{:#x} case {k}",
                s.entry
            );
            let label = format!("{:#x} case {k}", s.entry);
            for (start, len) in REGIONS {
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&rt.memory(), start, bytes, &label);
            }
        }
    }
}
