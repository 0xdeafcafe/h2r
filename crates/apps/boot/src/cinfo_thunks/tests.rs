use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn only_the_whole_forwarder_with_its_pinned_member_binds() {
    assert_eq!(SITES.len(), 41);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + SIZE as u32 <= p[1].entry)
    );
    let target: BTreeSet<_> = targets().collect();
    assert_eq!(target.len(), SITES.len());
    assert!(entries().all(|e| !target.contains(&e)));
    // The first retail body: call back to 0x2d9570.
    let code = [
        0x8b, 0x44, 0x24, 8, 0x8b, 0x4c, 0x24, 4, 0x50, 0xe8, 0x62, 0xf5, 0xff, 0xff, 0xc3,
    ];
    let s = site(0x2da000, 0x2d9570);
    assert_eq!(s.resumes, [0x2da00e]);
    assert!(s.bind(&code));
    for i in 0..code.len() {
        assert!(!s.bind(&code[..i]));
        let mut bad = code;
        bad[i] ^= 1;
        assert!(!s.bind(&bad), "byte {i}");
    }
}

// Stop the original at the call, give both the same effects from the member
// function, and compare every register and the stack at each boundary.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_cinfo_forwarder_matches_the_original_at_the_call_and_return() {
    const SP: u32 = 0x610800;
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x611000, 0);
    let mut mem = Guest::new();
    mem.map_zeroed(0x0d0000, 0x2b0000, Permissions::RX).unwrap();
    mem.map_zeroed(0x610000, 0x1000, Permissions::RW).unwrap();
    for (a, value) in [(SP, HARNESS_EXIT), (SP + 4, 0x1111), (SP + 8, 0x2222)] {
        mem.set_u32(a, value).unwrap();
        assert!(ram.load(a, &value.to_le_bytes()));
    }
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
        let mut cpu = CpuAbi {
            eip: s.entry,
            esp: SP,
            eax: !s.entry,
            ecx: 0x3333,
            edx: 0x4444,
            ebx: 0x5555,
            ebp: 0x6666,
            esi: 0x7777,
            edi: 0x8888,
            eflags: 0xad7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let call = lifted::code::segment(&mut code, &mut oracle, &mut ram, 4).unwrap();
        assert_eq!(call, TransferAbi::call(s.target, s.resumes[0]));
        let start = lifted::cpu::from_interp(&oracle);
        let words = |ram: &[u8]| -> [u8; 20] {
            ram[(SP - 8) as usize..(SP + 12) as usize]
                .try_into()
                .unwrap()
        };
        let stack = words(&ram.bytes);
        let clobber = |c: &mut CpuAbi| {
            c.eax = 0xcccc;
            c.ecx = 0xdddd;
            c.edx = 0xeeee;
            c.eflags = 0x246;
        };
        let mut returned = start.clone();
        clobber(&mut returned);
        returned.eip = s.resumes[0];
        // The member pops its return address and one argument.
        returned.esp += 8;
        rt.edit_dispatch(|d| {
            d.register_override(s.target, "test member", move |c, ctx, _| {
                assert_eq!(c, &start, "{:#x} call", s.entry);
                let m = ctx.memory();
                assert_eq!(m.read::<20>(SP - 8)?, stack);
                clobber(c);
                m.ret(c, 4)
            });
        });
        let mut oracle = lifted::cpu::to_interp(&returned);
        let ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 4).unwrap();
        assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT));
        let result = Runner { max_transfers: 6 }.run(&mut cpu, &mut ctx, s.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{:#x}: {result:?}",
            s.entry
        );
        assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{:#x}", s.entry);
        assert_eq!(rt.memory().read::<20>(SP - 8).unwrap(), words(&ram.bytes));
    }
}

// 0x2df3e0 calls a member that is itself a direct tail to 0x2fc4e0.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_cinfo_call_through_a_direct_tail_reaches_the_member_and_resumes() {
    use crate::direct_tails;

    const SP: u32 = 0x610800;
    const ENTRY: u32 = 0x2df3e0;
    const TAIL: u32 = 0x2decc0;
    const MEMBER: u32 = 0x2fc4e0;
    const AFTER: u32 = ENTRY + RESUME;
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x611000, 0);
    let mut mem = Guest::new();
    mem.map_zeroed(0x0d0000, 0x2b0000, Permissions::RX).unwrap();
    mem.map_zeroed(0x610000, 0x1000, Permissions::RW).unwrap();
    for (a, value) in [(SP, HARNESS_EXIT), (SP + 4, 0x1111), (SP + 8, 0x2222)] {
        mem.set_u32(a, value).unwrap();
        assert!(ram.load(a, &value.to_le_bytes()));
    }
    let root = |entry, feature: &str, point: &str| Root {
        entry,
        feature: feature.into(),
        point: point.into(),
    };
    let roots = [
        root(ENTRY, FEATURE, NAME),
        root(TAIL, direct_tails::FEATURE, direct_tails::NAME),
    ];
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    direct_tails::install(&mut dispatch, image.xbe, &roots).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let mut cpu = CpuAbi {
        eip: ENTRY,
        esp: SP,
        eax: !ENTRY,
        ecx: 0x3333,
        edx: 0x4444,
        ebx: 0x5555,
        ebp: 0x6666,
        esi: 0x7777,
        edi: 0x8888,
        eflags: 0xad7,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let words = |ram: &[u8]| -> [u8; 20] {
        ram[(SP - 8) as usize..(SP + 12) as usize]
            .try_into()
            .unwrap()
    };

    // The original up to the member: the call, then the tail's jump.
    let mut oracle = lifted::cpu::to_interp(&cpu);
    let call = lifted::code::segment(&mut code, &mut oracle, &mut ram, 4).unwrap();
    assert_eq!(call, TransferAbi::call(TAIL, AFTER));
    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 2, |c| c.eip == MEMBER).unwrap();
    let start = lifted::cpu::from_interp(&oracle);
    let stack = words(&ram.bytes);
    let clobber = |c: &mut CpuAbi| {
        c.eax = 0xcccc;
        c.ecx = 0xdddd;
        c.edx = 0xeeee;
        c.eflags = 0x246;
    };
    let mut returned = start.clone();
    clobber(&mut returned);
    returned.eip = AFTER;
    // The member pops its return address and one argument.
    returned.esp += 8;
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let seen = calls.clone();
    rt.edit_dispatch(|d| {
        d.register_override(MEMBER, "test member", move |c, ctx, _| {
            seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(c, &start);
            let m = ctx.memory();
            assert_eq!(m.read::<20>(SP - 8)?, stack);
            clobber(c);
            m.ret(c, 4)
        });
    });
    let mut oracle = lifted::cpu::to_interp(&returned);
    let ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 4).unwrap();
    assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT));
    let result = Runner { max_transfers: 6 }.run(&mut cpu, &mut ctx, ENTRY);
    assert!(
        matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
        "{result:?}"
    );
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert_eq!(cpu, lifted::cpu::from_interp(&oracle));
    assert_eq!(rt.memory().read::<20>(SP - 8).unwrap(), words(&ram.bytes));
}
