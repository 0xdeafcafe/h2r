use super::*;
use ir::interp::Exit;
use lifted::code::StepError;
use runtime::events::GuestException;
use runtime::{Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 13);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 5103);
    let mut resumes = BTreeSet::new();
    for s in &SITES {
        let end = s.entry + s.len as u32;
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < end, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

/// The screen or report object; its fields reach `+0x5ef4`.
const SCREEN: u32 = 0x60_0000;
/// Four child widgets of 0x100 bytes.
const WIDGETS: u32 = 0x60_6000;
const WIDGET_VTABLE: u32 = 0x60_6400;
const TEXT: u32 = 0x60_6500;
const TEXT_VTABLE: u32 = 0x60_6600;
/// The variant list, its twelve-byte rows and what callees hand back.
const LIST: u32 = 0x60_6700;
const ROWS: u32 = 0x60_6800;
const SCRATCH: u32 = 0x60_6900;
const EVENT: u32 = 0x60_6a00;
const CONTROLLER: u32 = 0x60_6a10;
const SELECTED: u32 = 0x60_6a20;
/// The stack has room below for the variant fill's 0x42d4 bytes of locals.
const SP: u32 = 0x61_8000;
const HEAP: (u32, u32) = (0x60_0000, 0x1_9000);
/// Stand-ins for the text getter, the text setter and the dialog's callback.
const VIRTUAL: [(u32, u32); 3] = [(0x70_0000, 0), (0x70_0010, 4), (0x70_0020, 4)];
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
const DATA: [(u32, u32); 8] = [
    (0x44_5000, 0x1000),
    (0x45_d000, 0x2000),
    (0x50_2000, 0x1000),
    (0x50_9000, 0x1000),
    (0x51_e000, 0x1000),
    (0x54_e000, 0x1000),
    (0x55_c000, 0x3000),
    HEAP,
];
/// Float constants the bodies read.
const CONSTANTS: [u32; 6] = [
    0x44_5420, 0x45_dbc0, 0x45_dc38, 0x45_e198, 0x45_e19c, 0x45_e4f0,
];
const CHKSTK: u32 = 0x32_0560;

/// Every stand-in callee and the bytes of arguments it pops.
fn callees() -> impl Iterator<Item = (u32, u32)> {
    CALLEES.into_iter().chain(VIRTUAL)
}

/// Sets what a callee leaves in the registers and memory.
fn answer(target: u32, k: u32, n: u32, cpu: &mut CpuAbi, args: [u32; 4]) -> Vec<(u32, u32)> {
    let mix = (k.wrapping_mul(31) ^ n.wrapping_mul(7) ^ target).wrapping_mul(0x9e37_79b9) >> 24;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    let none = u32::MAX;
    let mut writes = Vec::new();
    let eax = match target {
        0x15_dea0 => u32::from(k % 7 != 0),
        0x19_90b0 => {
            writes.extend([(cpu.eax, k % 4), (cpu.esi, k / 2 % 4)]);
            for i in 0..4 {
                writes.extend([(cpu.ecx + 4 * i, i), (args[0] + 4 * i, i)]);
            }
            0
        }
        0x19_6a90 => k / 4 % 11,
        0x19_6a10 => pick(&[0, 1, 2, none]),
        0x19_6ce0 | 0x7_f720 => SCRATCH,
        0x19_6d20 => pick(&[none, 0, 3]),
        0x7_5890 => pick(&[0, 1999, 2000, 2001, 2500, 3999, 4000, 9000, none]),
        // Both calls of the versus columns must select the same player.
        0x24_c447 => [none, 0, 1, 2, 0x1_0001][(k % 5) as usize],
        0x22_edb8 => pick(&[0, WIDGETS, WIDGETS + 0x100, WIDGETS + 0x200]),
        0x1a_480d => LIST,
        0x16_b840 => pick(&[0, 1, 2, 0x1_0003]),
        0x21_5900 => {
            writes.push((args[2], k % 5));
            for i in 0..4 {
                writes.push((args[3] + 4 * i, pick(&[0x20_0001, 0x1234, 7]) + i));
            }
            0
        }
        // The file's first word; its top byte is the handicap level.
        0x21_2bc0 => {
            let level = [0, 50, 100, 101, 0x80, 0xff][(mix % 6) as usize];
            writes.push((cpu.eax, level << 24 | (mix & 3)));
            u32::from(mix % 5 != 0)
        }
        0x21_2380 => pick(&[none, 0x20_0002, 9]),
        // Fills the callback block at ECX.
        0x14_9f49 => {
            writes.push((cpu.ecx + 0x1c, VIRTUAL[2].0));
            0
        }
        t if t == VIRTUAL[0].0 => TEXT,
        _ => pick(&[0, 1, 0x1200, 0x3401]),
    };
    cpu.eax = eax;
    // The filled block's address comes back in ECX, and the game mode query
    // keeps EDX, the player count its caller tests next. The stack probe keeps
    // both: its caller moves its own ECX into EBX afterwards.
    if target != 0x14_9f49 && target != CHKSTK {
        cpu.ecx = 0x4444;
    }
    if target != 0x19_6a90 && target != CHKSTK {
        cpu.edx = 0xdead;
    }
    writes
}

/// The words the bodies follow or count by, over noise.
fn world(k: u32, put: &mut impl FnMut(u32, u32)) {
    for i in 0..4 {
        let widget = WIDGETS + 0x100 * i;
        put(widget, WIDGET_VTABLE);
        put(widget + 0x70, [none_or(k + i, 5), k % 4][(k & 1) as usize]);
    }
    put(WIDGET_VTABLE + 0x3c, VIRTUAL[0].0);
    put(TEXT, TEXT_VTABLE);
    put(TEXT_VTABLE + 4, VIRTUAL[1].0);

    put(SCREEN + 8, k % 40);
    put(SCREEN + 0x70, LIST);
    put(SCREEN + 0x684, if k % 6 == 0 { 0 } else { LIST });
    put(SCREEN + 0x499c, k % 6);
    put(SCREEN + 0x49a8, (k / 2 & 1) | ((k / 4 & 1) << 8));
    put(SCREEN + 0x5ef0, u32::from(k % 5 == 0));
    put(LIST + 0x44, ROWS);
    for i in 0..8 {
        let row = ROWS + 12 * i;
        put(row, if (k / 8 + i) % 3 == 0 { 0xffff_0000 } else { i });
        put(
            row + 4,
            [u32::MAX, 0x20_0001, 0x1234][((k + i) % 3) as usize],
        );
        put(row + 8, 0x0900_0000 + i);
    }
    put(EVENT, CONTROLLER);
    put(CONTROLLER + 4, k % 4);
    put(SELECTED, [u32::MAX, 0, 1, 2][(k % 4) as usize]);

    put(0x50_224c, k % 11);
    for player in 0..16 {
        let row = 0x55_caf0 + 0x114 * player;
        let seed = k + player;
        put(
            row + 0x80,
            [0, 1, 0x3f, 0xff_ffff, u32::MAX][(seed % 5) as usize],
        );
        put(row + 0x84, [0, 1, 7, 100, u32::MAX][(k % 5) as usize]);
        put(row + 0x88, [0, 3, 100, 0x7fff_ffff][(seed % 4) as usize]);
        put(row + 0x10c, seed.wrapping_mul(37).wrapping_sub(100));
    }
}

fn none_or(k: u32, every: u32) -> u32 {
    if k % every == 0 { u32::MAX } else { k % 4 }
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 2] {
    let widget = WIDGETS + 0x100 * (k % 4);
    let mut stack = [widget, k % 16];
    match entry {
        0x23_370e => stack = [k, 0],
        0x23_418a => stack[1] = k % 8,
        0x2c_9eb4 => cpu.esi = SCREEN,
        0x2c_a284 => stack = [EVENT, SELECTED],
        0x2c_af0f => cpu.eax = SCREEN,
        _ => {}
    }
    stack
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_postgame_method_matches_retail_cpu_and_memory() {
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
        // The second half unmasks every SIMD exception.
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
            world(k, &mut put);
            for at in CONSTANTS {
                let bytes = image.xbe.bytes_at(at, 4).unwrap();
                put(at, u32::from_le_bytes(bytes.try_into().unwrap()));
            }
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
                mxcsr: if k < 96 { 0x1f80 } else { 0 },
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            // A pending x87 exception reaches the fade's FLD.
            if entry == 0x23_370e && k % 16 == 7 {
                cpu.x87.control &= !1;
                cpu.x87.status = 0x8081;
            }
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
                        let mut args = [0; 4];
                        for (i, argument) in (1..).zip(&mut args) {
                            *argument = memory.u32(c.esp + 4 * i)?;
                        }
                        // The stack probe moves ESP down by EAX.
                        let cleanup = if target == CHKSTK {
                            pops.wrapping_sub(c.eax)
                        } else {
                            pops
                        };
                        let mut trace = calls.lock().unwrap();
                        let n = trace.len() as u32;
                        trace.push((target, memory.u32(c.esp)?, c.ecx));
                        for (at, value) in answer(target, k, n, c, args) {
                            memory.set_u32(at, value)?;
                        }
                        memory.ret(c, cleanup)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let mut n = 0;
            let raised = loop {
                assert!(n <= 2048, "{case} did not return");
                let run = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || callees().any(|(t, _)| t == c.eip)
                });
                match run {
                    Ok(_) if oracle.eip == HARNESS_EXIT => break None,
                    Ok(_) => {}
                    Err(StepError::Exit(Exit::Fault { pc, fault, .. })) => break Some((pc, fault)),
                    Err(error) => panic!("{case}: {error}"),
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = callees()
                    .find(|&(t, _)| t == at.eip)
                    .unwrap_or_else(|| panic!("{case}: stopped at {:#x}", at.eip));
                let args =
                    std::array::from_fn(|i| ram.read_u32(at.esp + 4 + 4 * i as u32).unwrap());
                let cleanup = if target == CHKSTK {
                    pops.wrapping_sub(at.eax)
                } else {
                    pops
                };
                at.eip = ram.read_u32(at.esp).unwrap();
                expected_calls.push((target, at.eip, at.ecx));
                at.esp = at.esp.wrapping_add(4).wrapping_add(cleanup);
                for (to, value) in answer(target, k, n, &mut at, args) {
                    assert!(ram.load(to, &value.to_le_bytes()));
                }
                n += 1;
                oracle = lifted::cpu::to_interp(&at);
            };
            let result = Runner {
                max_transfers: 10_000,
            }
            .run(&mut cpu, &mut ctx, entry);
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
                        ir::Fault::SimdException => GuestException::SimdException,
                        ir::Fault::FpError => GuestException::FpError {
                            status: oracle.x87.status,
                        },
                        other => panic!("{case}: {other:?}"),
                    };
                    assert_eq!((*pc, *saved_eip, *exception), (at, at, expected), "{case}");
                }
                other => panic!("{case}: {other:?} {result:?}"),
            }
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{case}");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, bytes) in &regions {
                let retail = &ram.bytes[*start as usize..*start as usize + bytes.len()];
                crate::callback_abi::assert_memory(&rt.memory(), *start, retail, &case);
            }
        }
    }
}
