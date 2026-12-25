use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const STACK: u32 = 0x610000;

#[test]
fn sites_are_disjoint_and_both_item_callbacks_are_kept() {
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len() as u32 <= p[1].entry)
    );
    let calls: BTreeSet<_> = targets().collect();
    assert!(calls.contains(&ITEM) && calls.contains(&ALT_ITEM));
    assert_eq!(SITES.iter().map(|s| s.returns().len()).sum::<usize>(), 111);
}

#[test]
fn a_short_stack_commits_only_the_completed_pushes() {
    let mut m = Guest::new();
    m.map_zeroed(STACK, 4096, Permissions::RW).unwrap();
    for site in SITES {
        let Body::List {
            items,
            destroy,
            count,
            ..
        } = site.body
        else {
            continue;
        };
        let esi = 0x12340000;
        let args = [destroy, count, 0x80, esi + items];
        // The last case faults pushing the return address itself.
        for space in 0..=4 {
            let mut cpu = CpuAbi {
                esi,
                esp: STACK + space * 4,
                eax: 1,
                ..CpuAbi::default()
            };
            let fault = site.run(site.resumes[0], &mut cpu, &mut m).unwrap_err();
            assert_eq!(fault.addr, STACK - 4);
            assert_eq!(cpu.eip, site.entry + [23, 28, 30, 41, 42][space as usize]);
            assert_eq!(cpu.esp, STACK);
            assert_eq!(cpu.eax, if space >= 3 { esi + items } else { 1 });
            for i in 0..space {
                assert_eq!(
                    m.u32(STACK + 4 * i).unwrap(),
                    args[(space - 1 - i) as usize]
                );
            }
        }
    }
}

fn clobber(c: &mut CpuAbi, target: u32) {
    c.eax = !target;
    c.ecx = target.rotate_left(8);
    c.edx = target;
    c.eflags ^= 0x8d5;
    c.eflags_defined ^= 0x10;
}

#[test]
#[ignore = "needs the retail default.xbe in H2_XBE"]
fn destructors_match_retail_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(STACK..STACK + 4096);
    let bytes = STACK as usize..STACK as usize + 4096;
    for site in SITES {
        // Install one entry at a time so calls into other destructors are
        // observable at exactly the same boundary as any external call.
        let entry = site.entry;
        let mut dispatch = Dispatch::default();
        install(
            &mut dispatch,
            image.xbe,
            &[Root {
                entry,
                feature: FEATURE.into(),
                point: NAME.into(),
            }],
        )
        .unwrap();
        let mut m = Guest::new();
        m.map_zeroed(0x30000, 0x2a0000, Permissions::RX).unwrap();
        m.map_zeroed(STACK, 4096, Permissions::RW).unwrap();
        let rt = Runtime::new(m, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let offset = match site.body {
            Body::Screen { list, .. } => list,
            Body::List { link, .. } => link,
        };
        // Include null before the adjustment and wrap to zero after it.
        for member in [0u32, 1, 0x630000, 0x7ffffffc, 0xfffffffc, u32::MAX] {
            let mut cpu = CpuAbi {
                eax: member.wrapping_sub(offset),
                esi: !entry,
                edi: member,
                eip: entry,
                esp: STACK + 0x100,
                eflags: 0xed7,
                ..CpuAbi::default()
            };
            ram.bytes[bytes.clone()].fill(0xa5);
            assert!(ram.load(cpu.esp, &HARNESS_EXIT.to_le_bytes()));
            rt.memory()
                .write_bytes(STACK, &ram.bytes[bytes.clone()], 1)
                .unwrap();
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let seen = Arc::new(AtomicUsize::new(0));
            for (index, &resume) in site.returns().iter().enumerate() {
                let call = lifted::code::segment(&mut code, &mut oracle, &mut ram, 16).unwrap();
                let target = call.target_pc;
                assert_eq!(call, TransferAbi::call(target, resume), "{entry:#x}");
                assert!(targets().any(|a| a == target));
                let pop = if target == DESTROY_ARRAY { 16 } else { 0 };
                let expected = lifted::cpu::from_interp(&oracle);
                let mut back = expected.clone();
                clobber(&mut back, target);
                back.esp += 4 + pop;
                back.eip = resume;
                oracle = lifted::cpu::to_interp(&back);
                let stack = ram.bytes[bytes.clone()].to_vec();
                let visits = seen.clone();
                rt.edit_dispatch(|d| {
                    d.register_override(target, "test destructor callee", move |c, ctx, _| {
                        assert_eq!(visits.fetch_add(1, Ordering::Relaxed), index);
                        assert_eq!(*c, expected, "{entry:#x} -> {target:#x}");
                        let m = ctx.memory();
                        crate::callback_abi::assert_memory(&m, STACK, &stack, "at call");
                        clobber(c, target);
                        m.ret(c, pop)
                    });
                });
            }
            let ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 16).unwrap();
            assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT));
            let out = Runner { max_transfers: 12 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(out.event_id), Some(Event::HarnessExit)),
                "{entry:#x}: {out:?}"
            );
            assert_eq!(seen.load(Ordering::Relaxed), site.returns().len());
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x}");
            crate::callback_abi::assert_memory(
                &rt.memory(),
                STACK,
                &ram.bytes[bytes.clone()],
                "at return",
            );
        }
    }
}
