use super::*;
use lifted::image::Image;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

#[test]
fn the_startup_and_exit_tables_are_disjoint_and_ordered() {
    assert_eq!(entries().count(), 153);
    let all: BTreeSet<_> = entries().collect();
    assert_eq!(all.len(), 153);
    assert!(START.windows(2).all(|pair| pair[0].0 < pair[1].0));
    for &(_, group) in END {
        assert!(group.windows(2).all(|pair| pair[0] < pair[1]));
    }
    let mut resumes = BTreeSet::new();
    for &(entry, _, sites) in START {
        assert!(!sites.is_empty());
        for &pc in sites {
            assert!(pc > entry && resumes.insert(pc) && !all.contains(&pc));
        }
    }
    assert_eq!(resumes.len(), 116);
}

#[test]
fn a_changed_callback_or_stack_pop_refuses_the_initializer() {
    let entry = ATEXIT - 10;
    let bytes = [0x68, 4, 0, 0, 0, 0xe8, 0, 0, 0, 0, 0x59, 0xc3];
    assert!(startup(entry, 4, &[ATEXIT], &bytes).is_some());
    for i in [0, 1, 5, 6, 10, 11] {
        let mut bad = bytes;
        bad[i] ^= 1;
        assert!(startup(entry, 4, &[ATEXIT], &bad).is_none());
    }
}

const SP: u32 = 0x610800;

// Compare both calls before returning control to the initializer. Model
// the callee's register clobbers and stack cleanup identically on each side.
fn clobber(c: &mut CpuAbi) {
    c.eax = !c.eip;
    c.ecx = 0x1111;
    c.edx = c.esp;
    c.eflags = 0x293;
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn static_construction_registration_and_exit_match_retail() {
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x611000, 0);
    assert!(ram.load(SP, &HARNESS_EXIT.to_le_bytes()));
    let mut mem = Guest::new();
    mem.map_zeroed(0x100000, 0x280000, Permissions::RX).unwrap();
    mem.map_zeroed(0x460000, 0x20000, Permissions::RW).unwrap();
    mem.map_zeroed(0x610000, 0x1000, Permissions::RW).unwrap();
    mem.write_bytes(0x460000, &ram.bytes[0x460000..0x480000], 1)
        .unwrap();
    mem.set_u32(SP, HARNESS_EXIT).unwrap();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    for (target, pop) in [(CONSTRUCT, 32), (ATEXIT, 0)] {
        let seen = calls.clone();
        dispatch.register_override(target, "CRT test callee", move |c, ctx, _| {
            let m = ctx.memory();
            seen.lock()
                .unwrap()
                .push((c.clone(), m.read::<40>(SP - 36)?));
            clobber(c);
            m.ret(c, pop)
        });
    }
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let seed = |entry| CpuAbi {
        eip: entry,
        esp: SP,
        eax: !entry,
        ebx: 0x7654,
        ecx: 0x1357,
        edx: 0x4567,
        eflags: 0xad7,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let crt: Vec<_> = crate::static_initializers::CRT_SLOTS
        .step_by(4)
        .map(|p| image.xbe.read_u32(p).unwrap())
        .collect();
    for &(entry, _, sites) in START {
        assert_eq!(
            crt.iter().filter(|&&slot| slot == entry).count(),
            1,
            "{entry:#x} in CRT table"
        );
        let mut cpu = seed(entry);
        let mut expected = cpu.clone();
        let mut original = Vec::new();
        for &site in sites {
            let mut oracle = lifted::cpu::to_interp(&expected);
            let call = lifted::code::segment(&mut code, &mut oracle, &mut ram, 12).unwrap();
            let target = if site == *sites.last().unwrap() {
                ATEXIT
            } else {
                CONSTRUCT
            };
            assert_eq!(call, TransferAbi::call(target, site));
            expected = lifted::cpu::from_interp(&oracle);
            let args: [u8; 40] = ram.bytes[(SP - 36) as usize..(SP + 4) as usize]
                .try_into()
                .unwrap();
            original.push((expected.clone(), args));
            clobber(&mut expected);
            expected.eip = site;
            expected.esp += if target == ATEXIT { 4 } else { 36 };
        }
        let mut oracle = lifted::cpu::to_interp(&expected);
        let ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 2).unwrap();
        assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT));
        let result = Runner { max_transfers: 10 }.run(&mut cpu, &mut ctx, entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{entry:#x} {result:?}"
        );
        assert_eq!(
            std::mem::take(&mut *calls.lock().unwrap()),
            original,
            "{entry:#x} calls"
        );
        assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x} return");
    }
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    for &(exit, group) in END {
        for &entry in group {
            let mut cpu = seed(entry);
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let finish = Finish::bind(entry, exit, image.xbe.bytes_at(entry, 11).unwrap()).unwrap();
            let (stop, transfer) = match exit {
                Exit::Destroy(addr) => (addr, TransferAbi::jump(addr)),
                _ => (HARNESS_EXIT, TransferAbi::ret(HARNESS_EXIT)),
            };
            assert!(
                graph
                    .functions
                    .values()
                    .any(|node| node.refs.contains(&entry)),
                "{entry:#x} has no code reference"
            );
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 3, |c| c.eip == stop)
                .unwrap();
            let result = finish.run(&mut cpu, &mut rt.memory()).unwrap();
            assert_eq!(result, transfer);
            cpu.eip = result.target_pc;
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x} exit");
            if let Finish::Store { at, .. } = finish {
                assert_eq!(Some(rt.memory().u32(at).unwrap()), ram.read_u32(at));
            }
        }
    }
}
