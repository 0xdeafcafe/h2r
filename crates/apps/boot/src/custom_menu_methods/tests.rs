use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const REQUEST: u32 = 0x60_0000;
/// The screen the allocator hands back; its fields reach `+0x4fdd`.
const OBJECT: u32 = 0x60_1000;
const BUILT: u32 = 0x60_8000;
const SP: u32 = 0x60_f000;
const HEAP: (u32, u32) = (0x60_0000, 0x1_0000);
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);

#[test]
fn the_loaders_are_ordered_and_resumes_are_their_own() {
    assert_eq!(LOADERS.iter().map(|l| l.len).sum::<usize>(), 267);
    assert!(
        LOADERS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for l in &LOADERS {
        let end = l.entry + l.len as u32;
        assert!(l.resumes.iter().all(|&pc| pc > l.entry && pc < end));
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
fn failed_allocation_faults_on_the_first_screen_write() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1, Permissions::RW).unwrap();
    mem.set_u32(SP + 0xc, REQUEST).unwrap();
    for l in &LOADERS {
        let mut cpu = CpuAbi {
            esp: SP,
            edi: BUILT,
            ..CpuAbi::default()
        };
        let fault = run(l, l.resumes[0], &mut cpu, &mut mem).unwrap_err();
        assert_eq!(fault.access, runtime::guest::Access::Write);
        assert_eq!((fault.addr, fault.len), (0x6c, 1));
        assert_eq!((cpu.edi, cpu.ebx, cpu.esp), (0, REQUEST, SP));
    }
}

fn answer(target: u32, cpu: &mut CpuAbi) {
    cpu.eax = match target {
        ALLOCATE => OBJECT,
        CONSTRUCT => BUILT,
        _ => 0x3401,
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_custom_menu_loader_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP.0..HEAP.0 + HEAP.1);
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1, Permissions::RW).unwrap();
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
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
    for (target, pops) in CALLEES {
        dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
            answer(target, cpu);
            ctx.memory().ret(cpu, pops)
        });
    }
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    for l in &LOADERS {
        assert!(graph.functions.contains_key(&l.entry), "{:#x}", l.entry);
        assert!(
            graph.interior.get(&l.entry).is_none_or(|&o| o == l.entry),
            "{:#x}",
            l.entry
        );
        for k in 0..16u32 {
            let case = format!("{:#x} case {k}", l.entry);
            let mut bytes: Vec<u8> = (HEAP.0..HEAP.0 + HEAP.1)
                .step_by(4)
                .flat_map(|at| {
                    (at ^ k)
                        .wrapping_mul(0x9e37_79b9)
                        .rotate_left(k)
                        .to_le_bytes()
                })
                .collect();
            for (at, value) in [(SP, HARNESS_EXIT), (SP + 4, REQUEST)] {
                let offset = (at - HEAP.0) as usize;
                bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
            assert!(ram.load(HEAP.0, &bytes));
            rt.memory().write_bytes(HEAP.0, &bytes, 1).unwrap();
            let mut cpu = CpuAbi {
                eip: l.entry,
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

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut n = 0;
            loop {
                assert!(n <= 3, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 1_000, |c| {
                    c.eip == HARNESS_EXIT || CALLEES.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = *CALLEES.iter().find(|&&(t, _)| t == at.eip).unwrap();
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp = at.esp.wrapping_add(4 + pops);
                answer(target, &mut at);
                oracle = lifted::cpu::to_interp(&at);
                n += 1;
            }
            let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, l.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?}"
            );
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            let retail = &ram.bytes[HEAP.0 as usize..(HEAP.0 + HEAP.1) as usize];
            crate::callback_abi::assert_memory(&rt.memory(), HEAP.0, retail, &case);
        }
    }
}
