use super::*;
use crate::callback_abi::{assert_memory, check_snapshot, snapshot};
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The image words the bodies read and write.
const REGIONS: [(u32, usize); 4] = [
    (0x51_0000, 0x1000),
    (0x54_7000, 0x1000),
    (0x54_e000, 0x4000),
    HEAP,
];
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
const REQUEST: u32 = 0x60_0000;
const OBJECT: u32 = 0x60_1000;
const LIST: u32 = 0x60_2000;
const GAME: u32 = 0x60_3000;
const HANDLE: u32 = 0x60_4000;
const CHAIN: u32 = 0x60_5000;
const VTABLE: u32 = 0x60_6000;
const BUILT: u32 = 0x60_7000;
const ITEM: u32 = 0x60_8000;
const EVENT: u32 = 0x60_9000;
const SP: u32 = 0x60_f000;
/// The virtual slots `+0x50` and `+0x54` and the bound loader.
const VIRTUALS: [(u32, u32); 3] = [(0x30_0000, 0), (0x30_0010, 0), (0x30_0020, 4)];
const CASES: u32 = 40;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 756);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc < end));
    }
}

#[test]
fn faults_report_the_instruction_and_keep_the_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    mem.set_u32(SP + 0xc, REQUEST).unwrap();
    // A failed allocation faults on the first screen write.
    for entry in [0x23_1db5, 0x23_20c4] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            ..CpuAbi::default()
        };
        let fault = (site.run)(entry + 0xc, &mut cpu, &mut mem).unwrap_err();
        assert_eq!((fault.addr, fault.len), (0x6c, 1));
        assert_eq!((cpu.eip, cpu.esp, cpu.ebx), (entry + 0x2e, SP, REQUEST));
    }
    for (pc, run) in [
        (0x23_206a, pause_screen as Run),
        (0x23_1e60, handle_event as Run),
    ] {
        let mut cpu = CpuAbi {
            esp: SP,
            edi: 0x7000_0000,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        mem.set_u32(SP + 4, 0x7000_0000).unwrap();
        let from = if pc == 0x23_1e60 { 0x23_1e5c } else { pc };
        run(from, &mut cpu, &mut mem).unwrap_err();
        assert_eq!((cpu.eip, cpu.esp, cpu.eflags), (pc, SP, 0x8d7));
    }
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let write = (target == BIND_LOADER).then(|| (cpu.ecx.wrapping_add(0x1c), VIRTUALS[2].0));
    cpu.eax = match target {
        ALLOCATE => OBJECT,
        CONTROLS_CTOR | PAUSE_CTOR => BUILT,
        NEW_DATUMS => LIST,
        FIND_CHILD if k % 3 == 0 => 0,
        FIND_CHILD => ITEM,
        USER_OF => [u32::MAX, 0, 1, 2, 3][k as usize % 5],
        DIFFICULTY => 0xabcd_0000 | [0, 1, 2, 3, 0xffff][k as usize % 5],
        IS_NETWORKED => 0x1234_5600 | [0, 1, 0x80][k as usize % 3],
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    write
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    let n = k as usize;
    put(SP, HARNESS_EXIT);
    put(SP + 4, REQUEST);
    put(GAME, 0);
    put(PLAYERS, GAME);
    put(HANDLE, CHAIN);
    put(CHAIN + 4, [0, 1, 2, 31, 32, 33][n % 6]);
    put(OBJECT, VTABLE);
    put(VTABLE + 0x50, VIRTUALS[0].0);
    put(VTABLE + 0x54, VIRTUALS[1].0);
    put(LIST + 0x20, [0, 1, 3, u32::MAX][n % 4]);
    match entry {
        0x23_1e2e => cpu.ecx = OBJECT,
        0x23_1e5c => {
            put(SP + 4, EVENT);
            put(EVENT, if k % 4 == 0 { 4 } else { 5 });
            put(EVENT + 8, if k % 2 == 0 { 0xc } else { 0xb });
        }
        0x23_1e88 => cpu.esi = OBJECT,
        0x23_203e => cpu.edi = OBJECT,
        0x23_217b => cpu.eax = HANDLE,
        0x23_21ab => {
            cpu.esi = OBJECT;
            put(SP + 4, HANDLE);
        }
        0x23_21fc => put(SP + 8, HANDLE),
        0x23_2371 => cpu.eax = [0, 1, 2, 3, 4, 5, 9, u32::MAX][n % 8],
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_pause_screen_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP.0..HEAP.0 + HEAP.1 as u32);
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    for s in &SITES {
        let entry = s.entry;
        assert!(graph.functions.contains_key(&entry), "{entry:#x}");
        assert!(
            graph.interior.get(&entry).is_none_or(|&o| o == entry),
            "{entry:#x}"
        );
        let node = &graph.functions[&entry];
        for &pc in node.targets.union(&node.refs) {
            assert!(
                entries().chain(targets()).any(|target| target == pc),
                "{entry:#x} lost target {pc:#x}"
            );
        }
        let body = image.xbe.bytes_at(entry, s.len).unwrap();
        let returns: Vec<_> =
            iced_x86::Decoder::with_ip(32, body, entry.into(), iced_x86::DecoderOptions::NONE)
                .into_iter()
                .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
                .map(|ins| ins.next_ip32())
                .collect();
        assert_eq!(returns.as_slice(), s.resumes, "{entry:#x}");

        // The entry under test keeps its native body even when another
        // body calls it.
        let stubs: Vec<(u32, u32)> = CALLEES
            .into_iter()
            .chain(VIRTUALS)
            .filter(|&(target, _)| target != entry)
            .collect();
        let mut mem = Guest::new();
        for (start, len) in REGIONS {
            mem.map_zeroed(start, len as u32, Permissions::RW).unwrap();
        }
        mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
            .unwrap();
        let case_number = Arc::new(Mutex::new(0));
        let expected = Arc::new(Mutex::new(VecDeque::<(CpuAbi, Vec<u8>)>::new()));
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        for &(target, pops) in &stubs {
            let (case_number, expected) = (case_number.clone(), expected.clone());
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut memory = ctx.memory();
                let (want, bytes) = expected.lock().unwrap().pop_front().expect("extra call");
                assert_eq!(*c, want, "call to {target:#x}");
                check_snapshot(&REGIONS, &memory, &bytes, "at a call");
                if let Some((at, value)) = answer(target, *case_number.lock().unwrap(), c) {
                    memory.set_u32(at, value)?;
                }
                memory.ret(c, pops)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut resumed = BTreeSet::new();
        for k in 0..CASES {
            let case = format!("{entry:#x} case {k}");
            *case_number.lock().unwrap() = k;
            let mut regions = REGIONS.map(|(start, len)| {
                let noise: Vec<u8> = (start..start + len as u32)
                    .step_by(4)
                    .flat_map(|at| {
                        (at ^ k)
                            .wrapping_mul(0x9e37_79b9)
                            .rotate_left(k)
                            .to_le_bytes()
                    })
                    .collect();
                (start, noise)
            });
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: SP + 0x100,
                eax: k,
                ebx: 0x1111,
                ecx: 0x5555,
                edx: 0x2222,
                esi: 0x3333,
                edi: 0x4444,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            world(entry, k, &mut cpu, &mut |at, value| {
                let (start, bytes) = regions
                    .iter_mut()
                    .find(|(start, bytes)| (*start..*start + bytes.len() as u32).contains(&at))
                    .unwrap();
                let offset = (at - *start) as usize;
                bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            });
            for (start, bytes) in &regions {
                assert!(ram.load(*start, bytes));
                rt.memory().write_bytes(*start, bytes, 1).unwrap();
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            for n in 0.. {
                assert!(n <= 16, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 1_000, |c| {
                    c.eip == HARNESS_EXIT || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                expected
                    .lock()
                    .unwrap()
                    .push_back((at.clone(), snapshot(&REGIONS, &ram.bytes)));
                let (target, pops) = *stubs.iter().find(|&&(t, _)| t == at.eip).unwrap();
                let back = ram.read_u32(at.esp).unwrap();
                resumed.insert(back);
                at.eip = back;
                at.esp = at.esp.wrapping_add(4 + pops);
                if let Some((to, value)) = answer(target, k, &mut at) {
                    assert!(ram.load(to, &value.to_le_bytes()));
                }
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?}"
            );
            assert!(expected.lock().unwrap().is_empty(), "{case} missed a call");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, bytes) in &regions {
                let retail = &ram.bytes[*start as usize..*start as usize + bytes.len()];
                assert_memory(&rt.memory(), *start, retail, &case);
            }
        }
        assert_eq!(
            resumed,
            s.resumes.iter().copied().collect::<BTreeSet<_>>(),
            "{entry:#x}"
        );
    }
}
