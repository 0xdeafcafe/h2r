use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.len(), 68);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 5009);
    let mut resumes = BTreeSet::new();
    for s in &SITES {
        let end = s.entry + s.len as u32;
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < end, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
    for l in &LOADERS {
        assert!(entries().any(|e| e == l.entry), "{:#x}", l.entry);
    }
}

const SCREEN: u32 = 0x60_0000;
/// What the allocator and the constructors hand back.
const OBJECT: u32 = 0x60_1000;
/// Four child widgets of 0x100 bytes.
const WIDGETS: u32 = 0x60_2000;
const WIDGET_VTABLE: u32 = 0x60_2400;
const TEXT: u32 = 0x60_2500;
const TEXT_VTABLE: u32 = 0x60_2600;
const SCREEN_VTABLE: u32 = 0x60_2700;
/// The two option tables, their rows, the list widget and its items.
const OPTIONS: u32 = 0x60_2800;
const CHOICES: u32 = 0x60_2840;
const ROWS: u32 = 0x60_2900;
const LIST: u32 = 0x60_2a00;
const ITEMS: u32 = 0x60_2b00;
/// A highlighted list row, its descriptor, a named option and a variant.
const ROW: u32 = 0x60_2c00;
const DESCRIPTOR: u32 = 0x60_2c20;
const OPTION: u32 = 0x60_2c40;
const VARIANT: u32 = 0x60_2d00;
const TAGS: u32 = 0x60_3000;
const EVENT: u32 = 0x60_3100;
const CONTROLLER: u32 = 0x60_3120;
const SELECTED: u32 = 0x60_3130;
const REQUEST: u32 = 0x60_3140;
const SP: u32 = 0x60_f000;
const HEAP: (u32, u32) = (0x60_0000, 0x1_0000);
/// The text getter and setter, the binder's callback and the list hook.
const VIRTUAL: [(u32, u32); 4] = [
    (0x70_0000, 0),
    (0x70_0010, 4),
    (0x70_0020, 4),
    (0x70_0030, 4),
];
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
const DATA: [(u32, u32); 4] = [
    (0x4e_3000, 0x1000),
    (0x54_d000, 0x1000),
    (0x54_e000, 0x1000),
    HEAP,
];

/// Every stand-in callee and the bytes of arguments it pops.
fn callees() -> impl Iterator<Item = (u32, u32)> {
    CALLEES.into_iter().chain(VIRTUAL)
}

/// Sets what a callee leaves in the registers and memory.
fn answer(entry: u32, target: u32, k: u32, n: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mix = (k.wrapping_mul(31) ^ n.wrapping_mul(7) ^ target).wrapping_mul(0x9e37_79b9) >> 24;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    let mut write = None;
    cpu.eax = match target {
        // A failed allocation faults in retail too, so it always succeeds.
        0x1a_47fd | 0x2b_441a | 0x2b_4508 | 0x2b_4729 | 0x2b_482a | 0x2b_b477 | 0x2c_7e5b
        | 0x2c_8252 => OBJECT,
        0x12_1100 => {
            write = Some((cpu.eax, k % 4));
            0
        }
        0x22_edb8 => pick(&[0, WIDGETS, WIDGETS + 0x100, WIDGETS + 0x200]),
        0x16_bae0 => pick(&[0, ROW, ROW, ROW]),
        // The squad announcement reads the variant unchecked.
        0x6_49c0 if entry == 0x2b_b978 => VARIANT,
        0x6_49c0 => pick(&[0, VARIANT, VARIANT]),
        0x23_6a3a => pick(&[0, OPTIONS, OPTIONS, OPTIONS]),
        0x23_69b3 => pick(&[0, CHOICES, CHOICES, CHOICES]),
        0x23_6aa9 => pick(&[0, OPTION]),
        0x23_74f0 => pick(&[5, 6]),
        0x1a_480d => LIST,
        0x16_b840 => pick(&[0, 1, 2, 0x1_0003]),
        // The row iterator fills its slot and runs out after a few rows.
        0x2b_2327 => {
            write = Some((cpu.edi, ROW));
            u32::from(n < 2 + k % 6)
        }
        // Fills the binder's callback slot and hands the block back in ECX.
        0x14_9f49 => {
            write = Some((cpu.ecx + 0x1c, VIRTUAL[2].0));
            0
        }
        t if t == VIRTUAL[0].0 => TEXT,
        t if t == VIRTUAL[2].0 => OBJECT,
        _ => pick(&[0, 1, 0x1200, 0x3401]),
    };
    if target != 0x14_9f49 {
        cpu.ecx = 0x4444;
        cpu.edx = 0xdead;
    }
    write
}

/// The words the bodies follow or count by, over noise.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) {
    for i in 0..4 {
        let widget = WIDGETS + 0x100 * i;
        put(widget, WIDGET_VTABLE);
        put(widget + 0x70, if (k + i) % 5 == 0 { u32::MAX } else { i });
    }
    put(WIDGET_VTABLE + 0x3c, VIRTUAL[0].0);
    put(TEXT, TEXT_VTABLE);
    put(TEXT_VTABLE + 4, VIRTUAL[1].0);
    put(SCREEN, SCREEN_VTABLE);
    put(SCREEN_VTABLE + 0x1c, VIRTUAL[3].0);

    put(SCREEN + 0x70, LIST);
    put(SCREEN + 0x3a4, if k % 5 == 0 { 0 } else { CHOICES });
    put(SCREEN + 0x3a8, k / 2 % 2);
    put(SCREEN + 0x6a8, k / 2 % 2);
    for flag in [0x8b4, 0x9bc, 0xcbc, 0xdb8] {
        put(SCREEN + flag, k % 2);
    }

    let count = [0, 1, 3, u32::MAX][(k / 3 % 4) as usize];
    let title = if k % 7 == 0 { u32::MAX } else { 7 };
    put(OPTIONS + 8, count);
    put(OPTIONS + 0xc, ROWS);
    put(CHOICES + 0xc, title);
    put(CHOICES + 0x1c, count);
    put(CHOICES + 0x20, ROWS);
    for i in 0..4 {
        let handle = if (k + i) % 3 == 0 { u32::MAX } else { i };
        put(ROWS + 8 * i + 4, handle);
        put(TAGS + 16 * i + 8, 0x0900_0000 + i);
    }
    put(0x4e_3b44, TAGS);
    put(LIST + 0x20, [0, 1, 3, u32::MAX][(k % 4) as usize]);
    put(LIST + 0x44, ITEMS);

    put(ROW + 4, if k % 9 == 8 { 0 } else { DESCRIPTOR });
    put(DESCRIPTOR + 4, 5);
    put(DESCRIPTOR + 0xc, title);
    put(VARIANT + 0x44, k % 12);
    put(0x54_e4a0 + 0x44, k / 2 % 12);

    put(0x54_d5a0, k % 2);
    put(ROW, (k % 5 | 0x8000 * (k % 2)) << 16);
    let kind = match entry {
        0x2b_b7dd => [6, 3][(k % 2) as usize],
        _ => [5, 5, 3][(k % 3) as usize],
    };
    put(EVENT, kind);
    put(EVENT + 4, k % 4);
    let button = match entry {
        0x2b_bed0 => [2, 2, 1],
        _ => [1, 13, 2],
    };
    put(EVENT + 8, button[(k / 3 % 3) as usize]);
    put(SELECTED, CONTROLLER);
    put(CONTROLLER + 4, k % 40);

    let choice = [0, 1, 5, 10, 11, 0xff][(k % 6) as usize];
    put(0x54_e6d4, k / 3);
    put(0x54_e6d8, (k % 6) << 8 | choice << 16);
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 5] {
    let widget = WIDGETS + 0x100 * (k % 4);
    match entry {
        0x2b_42ff | 0x2b_45f0 => {
            cpu.ebx = OBJECT;
            [k, k % 6, 3, 0, 0]
        }
        0x2b_b7dd | 0x2b_bed0 | 0x2c_7ec0 => [EVENT, 0, 0, 0, 0],
        0x2b_b29f => {
            cpu.edi = OBJECT;
            [k, 1, 2, 3, k % 2]
        }
        0x2b_ba01 => {
            cpu.eax = SELECTED;
            [k, 0, 0, 0, 0]
        }
        0x2b_baad => {
            cpu.eax = SCREEN;
            [0; 5]
        }
        0x2b_bf06 => {
            cpu.ecx = k;
            [k % 2, 0, 0, 0, 0]
        }
        0x2c_83e6 => [0x16 + k % 11, 1, 2, 3, 0],
        0x2b_b8ac | 0x2b_b8df | 0x2b_b912 | 0x2b_b945 | 0x2b_b9ce => {
            cpu.eax = SELECTED;
            [0; 5]
        }
        0x2b_b978 => [SELECTED, 0, 0, 0, 0],
        0x2b_bb07 => {
            cpu.eax = OBJECT;
            [1, 2, 3, 0, 0]
        }
        0x2c_7c56 | 0x2c_803b => [widget, k, 0, 0, 0],
        0x2c_7d86 | 0x2c_8159 => [SELECTED, SELECTED, 0, 0, 0],
        0x2c_80c6 => {
            cpu.ebx = SCREEN;
            [0; 5]
        }
        0x2c_8349 => [k ^ 0x5a, 0, 0, 0, 0],
        0x2c_7ac7 | 0x2c_7f1d => {
            cpu.esi = OBJECT;
            [k, 0, 0, 0, 0]
        }
        0x2c_7b47 | 0x2c_7eab | 0x2b_b3a2 | 0x2b_b3d8 | 0x2b_bb58 => {
            cpu.eax = OBJECT;
            [0; 5]
        }
        0x2c_8474 => [k, 1, 2, 3, k % 2],
        _ => [REQUEST, 0, 0, 0, 0],
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_settings_screen_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP.0..HEAP.0 + HEAP.1);
    let mut mem = Guest::new();
    for (start, len) in DATA {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
        .unwrap();
    mem.map_zeroed(VIRTUAL[0].0, 0x1000, Permissions::RX)
        .unwrap();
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
    for s in &SITES {
        assert!(graph.functions.contains_key(&s.entry), "{:#x}", s.entry);
        assert!(
            graph.interior.get(&s.entry).is_none_or(|&o| o == s.entry),
            "{:#x}",
            s.entry
        );
        let node = &graph.functions[&s.entry];
        for &pc in node.targets.union(&node.refs) {
            assert!(
                entries().chain(targets()).any(|target| target == pc),
                "{:#x} lost target {pc:#x}",
                s.entry
            );
        }
        let body = image.xbe.bytes_at(s.entry, s.len).unwrap();
        let returns: Vec<_> =
            iced_x86::Decoder::with_ip(32, body, s.entry.into(), iced_x86::DecoderOptions::NONE)
                .into_iter()
                .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
                .map(|ins| ins.next_ip32())
                .collect();
        assert_eq!(returns.as_slice(), s.resumes, "{:#x}", s.entry);
        let entry = s.entry;
        for k in 0..128u32 {
            let case = format!("{entry:#x} case {k}");
            let mut regions: Vec<(u32, Vec<u8>)> = DATA
                .into_iter()
                .map(|(start, len)| {
                    let noise = (start..start + len).step_by(4).flat_map(|at| {
                        (at ^ k)
                            .wrapping_mul(0x9e37_79b9)
                            .rotate_left(k)
                            .to_le_bytes()
                    });
                    (start, noise.collect())
                })
                .collect();
            let mut put = |at: u32, value: u32| {
                let (start, bytes) = regions
                    .iter_mut()
                    .find(|(start, bytes)| (*start..*start + bytes.len() as u32).contains(&at))
                    .unwrap();
                let offset = (at - *start) as usize;
                bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            };
            world(entry, k, &mut put);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: SP + 0x100,
                eax: k,
                ebx: 0x1111,
                ecx: SCREEN,
                edx: 0x2222,
                esi: 0x3333,
                edi: 0x4444,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            let stack = arguments(entry, k, &mut cpu);
            put(SP, HARNESS_EXIT);
            for (i, argument) in (1..).zip(stack) {
                put(SP + 4 * i, argument);
            }
            for (start, bytes) in &regions {
                assert!(ram.load(*start, bytes));
                rt.memory().write_bytes(*start, bytes, 1).unwrap();
            }
            let calls = Arc::new(Mutex::new(Vec::new()));
            rt.edit_dispatch(|d| {
                for (target, pops) in callees() {
                    let calls = calls.clone();
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        let mut memory = ctx.memory();
                        let mut trace = calls.lock().unwrap();
                        let n = trace.len() as u32;
                        trace.push((target, memory.u32(c.esp)?, c.ecx));
                        if let Some((at, value)) = answer(entry, target, k, n, c) {
                            memory.set_u32(at, value)?;
                        }
                        memory.ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let mut n = 0;
            loop {
                assert!(n <= 256, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || callees().any(|(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = callees()
                    .find(|&(t, _)| t == at.eip)
                    .unwrap_or_else(|| panic!("{case}: stopped at {:#x}", at.eip));
                at.eip = ram.read_u32(at.esp).unwrap();
                expected_calls.push((target, at.eip, at.ecx));
                at.esp = at.esp.wrapping_add(4).wrapping_add(pops);
                if let Some((to, value)) = answer(entry, target, k, n, &mut at) {
                    assert!(ram.load(to, &value.to_le_bytes()));
                }
                n += 1;
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 1_000,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?} {:?}",
                ctx.event(result.event_id)
            );
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{case}");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, bytes) in &regions {
                let retail = &ram.bytes[*start as usize..*start as usize + bytes.len()];
                crate::callback_abi::assert_memory(&rt.memory(), *start, retail, &case);
            }
        }
    }
}
