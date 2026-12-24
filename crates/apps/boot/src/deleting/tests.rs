use super::*;
use lifted::image::Image;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn the_complete_destructor_and_both_returns_are_bound() {
    assert_eq!(SITES.len(), 144);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].size as u32 <= p[1].entry)
    );
    let target: BTreeSet<_> = targets().collect();
    assert!(entries().all(|e| !target.contains(&e)));
    // Each layout's resume offsets, spelled out by hand.
    for (size, destroy, release) in [(28, 8, 21), (30, 10, 23), (37, 8, 31), (40, 8, 34)] {
        let s = site(0x1000, 0x2000, size);
        assert_eq!(s.resumes, [0x1000 + destroy, 0x1000 + release], "size {size}");
    }
    let s = site(DELETE - 21, DELETE - 13, 28);
    let code = [
        0x56, 0x8b, 0xf1, 0xe8, 0, 0, 0, 0, 0xf6, 0x44, 0x24, 8, 1, 0x74, 7, 0x56, 0xe8, 0, 0, 0,
        0, 0x59, 0x8b, 0xc6, 0x5e, 0xc2, 4, 0,
    ];
    assert_eq!(
        s.bind(&code),
        Some(Body {
            edi: false,
            via_eax: false,
            release: Release::Delete
        })
    );
    for i in 0..code.len() {
        assert_eq!(s.bind(&code[..i]), None);
        let mut bad = code;
        bad[i] ^= 1;
        assert_eq!(s.bind(&bad), None, "byte {i}");
    }
}

// Stop the original at each call and return the same effects to both
// wrappers. Change the flag during destruction and overwrite the argument
// of plain delete. Both reads must happen after the respective calls.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_deleting_destructor_matches_the_original_at_both_calls_and_return() {
    const SP: u32 = 0x610800;
    const OBJECT: u32 = 0x611000;
    const HEAP: u32 = 0x612000;
    const VTABLE: u32 = 0x612100;
    const FREE: u32 = 0x147320;
    const EDIT: u32 = 0xbaad_0501;
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x613000, 0);
    let mut mem = Guest::new();
    mem.map_zeroed(0x0d0000, 0x2b0000, Permissions::RX).unwrap();
    mem.map_zeroed(0x480000, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(0x610000, 0x3000, Permissions::RW).unwrap();
    for (a, value) in [
        (SYSTEM, HEAP),
        (HEAP, VTABLE),
        (VTABLE + 0x14, FREE),
        (SP, HARNESS_EXIT),
    ] {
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
    let mut counts = [0; 3];
    for s in SITES {
        for flag in [0xffff_fffeu32, 0xffff_ffff] {
            for (addr, v) in [(SP + 4, flag ^ 1), (OBJECT + 4, 0)] {
                assert!(ram.load(addr, &v.to_le_bytes()));
                rt.memory().set_u32(addr, v).unwrap();
            }
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                ecx: OBJECT,
                eax: !s.entry,
                edi: 0xabcdef01,
                esi: 0x12345678,
                edx: 0x2222,
                eflags: 0xad7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let destroy = lifted::code::segment(&mut code, &mut oracle, &mut ram, 4).unwrap();
            assert_eq!(destroy, TransferAbi::call(s.destructor, s.resumes[0]));
            let start = lifted::cpu::from_interp(&oracle);
            let words = |ram: &[u8]| -> [u8; 28] {
                ram[(SP - 20) as usize..(SP + 8) as usize]
                    .try_into()
                    .unwrap()
            };
            let stack = words(&ram.bytes);
            let clobber = |c: &mut CpuAbi| {
                c.eax = 0xcccc;
                c.ecx = 0x4444;
                c.edx = 0xdead;
                c.eflags = 0xad7;
            };
            let mut returned = start.clone();
            clobber(&mut returned);
            returned.eip = s.resumes[0];
            returned.esp += 4;
            assert!(ram.load(SP + 4, &flag.to_le_bytes()));
            assert!(ram.load(OBJECT + 4, &EDIT.to_le_bytes()));
            rt.edit_dispatch(|d| {
                d.register_override(s.destructor, "test destruction", move |c, ctx, _| {
                    assert_eq!(c, &start, "{:#x} destructor", s.entry);
                    let mut m = ctx.memory();
                    assert_eq!(m.read::<28>(SP - 20)?, stack);
                    m.set_u32(SP + 4, flag)?;
                    m.set_u32(OBJECT + 4, EDIT)?;
                    clobber(c);
                    m.ret(c, 0)
                });
            });
            let mut oracle = lifted::cpu::to_interp(&returned);
            let mut ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 12).unwrap();
            if flag & 1 != 0 {
                let (target, pop) = if s.size <= 30 {
                    counts[1] += 1;
                    (DELETE, 0)
                } else {
                    counts[2] += 1;
                    (FREE, 12)
                };
                assert_eq!(ret, TransferAbi::call(target, s.resumes[1]));
                let releasing = lifted::cpu::from_interp(&oracle);
                let stack = words(&ram.bytes);
                let mut finished = releasing.clone();
                clobber(&mut finished);
                finished.eip = s.resumes[1];
                finished.esp += 4 + pop;
                assert!(ram.load(releasing.esp + 4, &EDIT.to_le_bytes()));
                rt.edit_dispatch(|d| {
                    d.register_override(target, "test release", move |c, ctx, _| {
                        assert_eq!(c, &releasing, "{:#x} release", s.entry);
                        let mut m = ctx.memory();
                        assert_eq!(m.read::<28>(SP - 20)?, stack);
                        m.set_u32(c.esp + 4, EDIT)?;
                        clobber(c);
                        m.ret(c, pop)
                    });
                });
                oracle = lifted::cpu::to_interp(&finished);
                ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 4).unwrap();
            } else {
                counts[0] += 1;
            }
            assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT));
            let result = Runner { max_transfers: 10 }.run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{:#x}: {result:?}",
                s.entry
            );
            assert_eq!(
                cpu,
                lifted::cpu::from_interp(&oracle),
                "{:#x} flag {flag:#x}",
                s.entry
            );
            assert_eq!(rt.memory().read::<28>(SP - 20).unwrap(), words(&ram.bytes));
        }
    }
    assert_eq!(counts, [144, 87, 57]);
}
