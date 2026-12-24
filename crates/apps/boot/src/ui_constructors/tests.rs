use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn the_sites_are_ordered_and_their_callees_are_kept() {
    assert_eq!(SITES.len(), 33);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    let targets: BTreeSet<_> = targets().collect();
    assert!(entries().all(|e| !targets.contains(&e)));
    // The plain body, spelled out.
    let body = SITES[0].body();
    assert_eq!(body.len(), 53);
    assert_eq!(SITES[0].resumes, [0x147459 + 32, 0x147459 + 47]);
    // The second call of each site is where the encoded body puts it.
    for s in SITES {
        let code = s.body();
        let late: u32 = encoded_len(s.late);
        let after = s.entry + code.len() as u32 - 6 - late;
        assert_eq!(s.resumes[1], after, "{:#x}", s.entry);
    }
}

// Stop the original at both calls and require the same registers, stack and
// screen at each, then at the return.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_ui_constructor_matches_the_original_at_both_calls_and_return() {
    const SP: u32 = 0x610800;
    const SCREEN_AT: u32 = 0x611000;
    const LEN: usize = 0x3000;
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x614000, 0);
    let mut mem = Guest::new();
    mem.map_zeroed(0x140000, 0x190000, Permissions::RX).unwrap();
    mem.map_zeroed(0x610000, 0x4000, Permissions::RW).unwrap();
    let args = [HARNESS_EXIT, 0x1111_1111, 0x2222_2222, 0x3333_3333];
    let fill = [0xa5; LEN];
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
    for s in SITES {
        for (i, v) in args.iter().enumerate() {
            let at = SP + 4 * i as u32;
            assert!(ram.load(at, &v.to_le_bytes()));
            rt.memory().set_u32(at, *v).unwrap();
        }
        assert!(ram.load(SCREEN_AT, &fill));
        rt.memory().write(SCREEN_AT, fill).unwrap();
        let resumes = s.resumes;
        let mut cpu = CpuAbi {
            eip: s.entry,
            esp: SP,
            eax: !s.entry,
            ebx: 0x5555_5555,
            ecx: 0x4444_4444,
            edx: 0x2222_2222,
            esi: 0x1234_5678,
            edi: SCREEN_AT,
            eflags: 0xad7,
            ..CpuAbi::default()
        };
        let view = |ram: &[u8]| {
            (
                ram[(SP - 0x40) as usize..(SP + 0x10) as usize].to_vec(),
                ram[SCREEN_AT as usize..SCREEN_AT as usize + LEN].to_vec(),
            )
        };
        // What each callee changes and pops.
        let clobber = |c: &mut CpuAbi| {
            c.eax = 0xcccc;
            c.ecx = 0x4444;
            c.edx = 0xdead;
            c.eflags = 0xad7;
        };
        let build_pops = if s.takes_ebx { 8 } else { 4 };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut at = s.entry;
        for (target, resume, pops) in [
            (SCREEN, resumes[0], 0x14),
            (s.build, resumes[1], build_pops),
        ] {
            let ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 16).unwrap();
            assert_eq!(ret, TransferAbi::call(target, resume), "{at:#x}");
            let called = lifted::cpu::from_interp(&oracle);
            let before = view(&ram.bytes);
            let mut back = called.clone();
            clobber(&mut back);
            back.eip = resume;
            back.esp += 4 + pops;
            oracle = lifted::cpu::to_interp(&back);
            rt.edit_dispatch(|d| {
                d.register_override(target, "test callee", move |c, ctx, _| {
                    assert_eq!(c, &called, "{target:#x}");
                    let m = ctx.memory();
                    assert_eq!(m.read::<0x50>(SP - 0x40)?.as_slice(), before.0);
                    assert_eq!(m.read::<LEN>(SCREEN_AT)?.as_slice(), before.1);
                    clobber(c);
                    m.ret(c, pops)
                });
            });
            at = resume;
        }
        let ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 16).unwrap();
        assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT), "{:#x}", s.entry);
        let result = Runner { max_transfers: 10 }.run(&mut cpu, &mut ctx, s.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{:#x}: {result:?}",
            s.entry
        );
        assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{:#x}", s.entry);
        let after = view(&ram.bytes);
        assert_eq!(
            rt.memory().read::<0x50>(SP - 0x40).unwrap().as_slice(),
            after.0
        );
        assert_eq!(
            rt.memory().read::<LEN>(SCREEN_AT).unwrap().as_slice(),
            after.1
        );
    }
}
