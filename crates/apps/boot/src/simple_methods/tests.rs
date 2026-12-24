use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

#[test]
fn sites_are_disjoint_and_encode_the_retail_forms() {
    assert_eq!(SITES.len(), 30);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].code().len() as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.code().len()).sum::<usize>(), 177);
    assert_eq!(targets().count(), 0);
    for (site, code) in [
        (byte(0, 0x5f4), &[0x8a, 0x81, 0xf4, 5, 0, 0, 0xc3][..]),
        (dword(0, 0x74), &[0x8b, 0x41, 0x74, 0xc3]),
        (dword(0, 0xc0), &[0x8b, 0x81, 0xc0, 0, 0, 0, 0xc3]),
        (dword(0, -4i32 as u32), &[0x8b, 0x41, 0xfc, 0xc3]),
        (
            global(0, 0x480118, Width::Dword, 0),
            &[0xa1, 0x18, 1, 0x48, 0, 0xc3],
        ),
        (
            global(0, 0x46fbe4, Width::Word, 8),
            &[0x66, 0xa1, 0xe4, 0xfb, 0x46, 0, 0xc2, 8, 0],
        ),
        (
            vtable(0, 0x1234_5678, false),
            &[0xc7, 0x01, 0x78, 0x56, 0x34, 0x12, 0xc3],
        ),
        (
            vtable(0, 0x1234_5678, true),
            &[0x8b, 0xc1, 0xc7, 0x00, 0x78, 0x56, 0x34, 0x12, 0xc3],
        ),
        (empty(0, 0), &[0xc3]),
        (empty(0, 0x104), &[0xc2, 4, 1]),
    ] {
        assert_eq!(site.code(), code, "{site:?}");
    }
}

#[test]
fn a_fault_leaves_the_state_retail_would() {
    let mut mem = Guest::new();
    let before = CpuAbi {
        esp: 0x61_0000,
        eax: 0xabcd_ef01,
        ecx: 0x60_0000,
        eflags: 0xad7,
        ..CpuAbi::default()
    };
    for &site in SITES {
        let mut cpu = before;
        assert!(site.run(&mut cpu, &mut mem).is_err(), "{site:?}");
        let mut expected = before;
        if matches!(
            site.op,
            Op::Vtable {
                returns_this: true,
                ..
            }
        ) {
            expected.eax = before.ecx;
        }
        assert_eq!(cpu, expected, "{site:?}");
    }
}

// Every register, flag and byte of memory against the lifted original, run
// through the installed overrides.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_the_original() {
    const OBJECT: u32 = 0x60_0000;
    const SP: u32 = 0x61_0800;
    const SIZE: u32 = 0x62_0000;
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(OBJECT..SIZE);
    // Distinct words around the object and the stack, so a wrong address,
    // return or stray write shows.
    for at in (OBJECT - 0x100..OBJECT + 0x1000)
        .chain(SP - 0x100..SP + 0x100)
        .step_by(4)
    {
        assert!(ram.load(at, &at.wrapping_mul(0x9e37_79b9).to_le_bytes()));
    }
    assert!(ram.load(SP, &HARNESS_EXIT.to_le_bytes()));
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    // Binds each site's whole body to the retail bytes.
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; SIZE as usize];
    for &site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let source = match site.op {
            Op::Field { offset, .. } => Some(OBJECT.wrapping_add(offset)),
            Op::Global { addr, .. } => Some(addr),
            Op::Vtable { vtable, .. } => {
                // The stored word is a table whose first slot is a function.
                let first = image.xbe.read_u32(vtable).unwrap();
                assert!(image.analysis.functions.contains_key(&first), "{vtable:#x}");
                None
            }
            Op::Nothing => None,
        };
        for value in [0, 0x1234_5678, 0x8000_8080, u32::MAX] {
            for eflags in [2, 0xad7] {
                if let Some(at) = source {
                    assert!(ram.load(at, &value.to_le_bytes()));
                    rt.memory().set_u32(at, value).unwrap();
                }
                let mut cpu = CpuAbi {
                    eip: entry,
                    esp: SP,
                    eax: !value,
                    ecx: OBJECT,
                    edx: 0x4444,
                    ebx: 0x5555,
                    ebp: 0x6666,
                    esi: 0x7777,
                    edi: 0x8888,
                    eflags,
                    xmm: [[0x55; 16]; 8],
                    ..CpuAbi::default()
                };
                let mut oracle = lifted::cpu::to_interp(&cpu);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 3, |c| {
                    c.eip == HARNESS_EXIT
                })
                .unwrap_or_else(|e| panic!("{entry:#x}: {e:?}"));
                let result = Runner { max_transfers: 2 }.run(&mut cpu, &mut ctx, entry);
                assert!(
                    matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                    "{entry:#x}: {result:?}"
                );
                assert_eq!(
                    cpu,
                    lifted::cpu::from_interp(&oracle),
                    "{entry:#x}, {value:#x}"
                );
            }
        }
        rt.memory().read_bytes(0, &mut actual, 1).unwrap();
        assert!(actual == ram.bytes, "{entry:#x} memory");
    }
}
