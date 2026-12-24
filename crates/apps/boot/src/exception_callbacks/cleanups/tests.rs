use super::*;
use lifted::image::Image;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn the_calls_have_distinct_returns_and_checked_stack_cleanup() {
    assert_eq!(SITES.len(), 108);
    assert!(
        SITES
            .windows(2)
            .all(|pair| pair[0].resume[0] < pair[1].entry)
    );
    assert_eq!(targets().collect::<BTreeSet<_>>().len(), 18);
    let s = site(0, 9, 9);
    let code = [0x8b, 0x45, 4, 0x50, 0xe8, 0, 0, 0, 0, 0x59, 0xc3];
    assert_eq!(s.bind(&code), Some(Args::One(4)));
    for len in 0..code.len() {
        assert_eq!(s.bind(&code[..len]), None);
    }
    for i in [1, 3, 4, 5, 9, 10] {
        let mut bad = code;
        bad[i] ^= 1;
        assert_eq!(s.bind(&bad), None);
    }
}

// Compare both halves at the real call boundary. Give the destructor the
// same observable effects on both sides, including a changed argument
// slot that the single-argument form must pop back into ECX.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn cleanup_calls_and_native_resumes_match_retail() {
    const SP: u32 = 0x610800;
    const BP: u32 = 0x611800;
    const OBJECT: u32 = 0x612000;
    const EDIT: u32 = 0xabcdef12;
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x613000, 0);
    let mut mem = Guest::new();
    mem.map_zeroed(0x100000, 0x280000, Permissions::RX).unwrap();
    mem.map_zeroed(0x610000, 0x3000, Permissions::RW).unwrap();
    for at in (BP - 0x400..BP + 0x40)
        .step_by(4)
        .chain((OBJECT..OBJECT + 0x100).step_by(4))
    {
        let value = if at < OBJECT {
            OBJECT + (at & 0x7c)
        } else {
            !at
        };
        mem.set_u32(at, value).unwrap();
        assert!(ram.load(at, &value.to_le_bytes()));
    }
    mem.set_u32(SP, HARNESS_EXIT).unwrap();
    assert!(ram.load(SP, &HARNESS_EXIT.to_le_bytes()));
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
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
            ebp: BP,
            eax: !s.entry,
            ebx: 0x3333,
            ecx: !s.target,
            edx: 0x4567,
            eflags: 0xad7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let call = lifted::code::segment(&mut code, &mut oracle, &mut ram, 8).unwrap();
        assert_eq!(
            call,
            TransferAbi::call(s.target, s.resume[0]),
            "{:#x}",
            s.entry
        );
        let expected = lifted::cpu::from_interp(&oracle);
        let words: [u8; 16] = ram.bytes[(SP - 12) as usize..(SP + 4) as usize]
            .try_into()
            .unwrap();
        let mut returned = expected.clone();
        returned.eip = s.resume[0];
        returned.esp += 4;
        returned.eax = 0x9876;
        returned.ecx = 0x5432;
        returned.eflags = 0x203;
        assert!(ram.load(returned.esp, &EDIT.to_le_bytes()));
        let mut oracle = lifted::cpu::to_interp(&returned);
        let ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 3).unwrap();
        assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT));
        rt.edit_dispatch(|d| {
            d.register_override(s.target, "test destructor", move |c, ctx, _| {
                assert_eq!(c, &expected, "{:#x} call", s.entry);
                let mut m = ctx.memory();
                assert_eq!(m.read::<16>(SP - 12)?, words);
                m.set_u32(c.esp + 4, EDIT)?;
                c.eax = 0x9876;
                c.ecx = 0x5432;
                c.eflags = 0x203;
                m.ret(c, 0)
            });
        });
        let result = Runner { max_transfers: 8 }.run(&mut cpu, &mut ctx, s.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{:#x}: {result:?}",
            s.entry
        );
        assert_eq!(
            cpu,
            lifted::cpu::from_interp(&oracle),
            "{:#x} resume",
            s.entry
        );
        assert_eq!(
            &rt.memory().read::<16>(SP - 12).unwrap(),
            &ram.bytes[(SP - 12) as usize..(SP + 4) as usize]
        );
    }
}
