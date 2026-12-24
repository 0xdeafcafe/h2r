use super::*;
use crate::callback_abi::{assert_memory, check_snapshot, snapshot};
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

const WORLD: u32 = 0x800000;
const LIMIT: u32 = WORLD + 0x10000;
const SP: u32 = WORLD + 0xf000;
const LEVEL: u32 = WORLD + 0x1000;
const SETTINGS: u32 = WORLD + 0x2000;
const PEOPLE: u32 = WORLD + 0x3000;
const SQUAD: u32 = WORLD + 0x6000;
const HEADER: u32 = WORLD + 0x7000;
const UNIT: u32 = WORLD + 0x8000;
const NODES: u32 = WORLD + 0x9000;
const ITER: u32 = WORLD + 0xa000;
const REGIONS: &[(u32, usize)] = &[
    (WORLD, (LIMIT - WORLD) as usize),
    (0x468000, 4096),
    (0x46f000, 4096),
    (0x4e0000, 4096),
    (0x4f5000, 4096),
    (0x502000, 4096),
    (0x504000, 4096),
    (0x51e000, 4096),
];

#[test]
fn sites_are_ordered_and_disjoint() {
    assert_eq!(SITES.len(), 24);
    assert!(
        SITES
            .windows(2)
            .all(|s| s[0].entry + s[0].len as u32 <= s[1].entry)
    );
    let mut resumes = BTreeSet::new();
    for site in SITES {
        for &pc in site.resumes {
            assert!((site.entry + 1..site.entry + site.len as u32).contains(&pc));
            assert!(resumes.insert(pc));
        }
    }
}

#[test]
fn member_lookup_fault_keeps_the_masked_index_and_flags() {
    let mut m = Guest::new();
    m.map_zeroed(WORLD, 4096, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        edi: 0xc0020000,
        esp: WORLD + 0x800,
        ..CpuAbi::default()
    };
    let fault = squads::place(0x273480, &mut c, &mut m).unwrap_err();
    assert_eq!(fault.addr, SCENARIO);
    assert_eq!((c.eax, c.esp), (2, WORLD + 0x800 - 0x28));
    assert_eq!(c.eflags & 0x8d5, 0);
    assert_eq!(c.eflags_defined & 0x8d5, 0x8c5);
}

#[test]
fn cyclic_target_lists_yield_without_losing_the_cursor() {
    let mut m = Guest::new();
    m.map_zeroed(WORLD, LIMIT - WORLD, Permissions::RW).unwrap();
    m.set_u32(WORLD + 0x24, 12).unwrap();
    m.set_u32(WORLD + 0x44, NODES).unwrap();
    m.set_u32(NODES + 4, 0x8abc0001).unwrap();
    let mut c = CpuAbi {
        ebx: HEADER,
        ebp: WORLD,
        esi: 0x8abc0001,
        esp: SP,
        ..CpuAbi::default()
    };
    for _ in 0..2 {
        assert_eq!(
            objects::target_preference(0x2751b0, &mut c, &mut m).unwrap(),
            TransferAbi::resume(0x2751b0)
        );
        assert_eq!((c.esi, c.eax, c.esp), (0x8abc0001, 0, SP));
    }
}

#[test]
fn an_actor_reference_yields_no_squad() {
    let mut m = Guest::new();
    m.map_zeroed(WORLD, 4096, Permissions::RW).unwrap();
    m.set_u32(WORLD, HARNESS_EXIT).unwrap();
    let mut c = CpuAbi {
        ecx: WORLD + 16,
        eax: 0x80000001,
        esp: WORLD,
        ..CpuAbi::default()
    };
    assert_eq!(
        squads::iterator(0x272d50, &mut c, &mut m).unwrap(),
        TransferAbi::ret(HARNESS_EXIT)
    );
    assert_eq!(m.u32(WORLD + 16 + 0x14).unwrap(), NONE);
    assert_eq!(m.u32(WORLD + 16 + 0x1c).unwrap(), NONE);
}

fn fixture(entry: u32, n: u32, mut write: impl FnMut(u32, u32)) -> CpuAbi {
    let seed = entry.wrapping_mul(0x9e3779b9) ^ n.wrapping_mul(0x1234567);
    let ai = [
        1, 0x40000001, 0x80000001, 0xc0010001, NONE, 0, 0x40000000, 0xc001ffff,
    ][(n % 8) as usize];
    let mut c = CpuAbi {
        eip: entry,
        esp: SP,
        eax: ai,
        ecx: if n % 9 == 0 { NONE } else { 1 },
        edx: seed.rotate_left(5),
        ebx: [0, 1, NONE, 0x33440080, 0x12340000][(n % 5) as usize],
        edi: if n % 10 == 0 { NONE } else { 0x8abc0001 },
        esi: seed.rotate_left(17),
        ebp: seed.rotate_left(9),
        eflags: if n & 1 == 0 { 0x2d7 } else { 2 },
        xmm: [[0xaa; 16]; 8],
        ..CpuAbi::default()
    };
    match entry {
        0x272d50 => c.ecx = ITER,
        0x273040 => c.eax = [0, 1, 2, NONE][(n % 4) as usize],
        0x273480 => c.edi = ai,
        0x2735c0 => {
            c.ebx = ai;
            c.eax = if n % 7 == 0 { 0x40000000 } else { 1 };
        }
        0x275ad0 => c.eax = if n % 7 == 0 { NONE } else { 0x8abc0001 },
        0x275cb0 => c.ecx = [0, 1, 0x12340001, 2, NONE][(n % 5) as usize],
        _ => {}
    }
    for i in (0..0x100).step_by(4) {
        write(SP - 0xc0 + i, seed.rotate_right(i));
    }
    for (a, v) in [
        (SP, HARNESS_EXIT),
        (SP + 4, if n % 3 == 0 { seed & !0xff } else { seed | 1 }),
        (ACTORS, WORLD),
        (WORLD + 0x44, PEOPLE),
        (SQUADS, WORLD + 0x100),
        (WORLD + 0x144, SQUAD),
        (OBJECTS, WORLD + 0x200),
        (WORLD + 0x224, 12),
        (WORLD + 0x238, 3),
        (WORLD + 0x244, HEADER),
        (LISTS, WORLD + 0x300),
        (WORLD + 0x344, NODES + 0x100),
        (NODES + 0x114, 0x81110000),
        (LINKS, WORLD + 0x400),
        (WORLD + 0x424, 12),
        (WORLD + 0x444, NODES),
        (NODES + 4, 0x8abc0000),
        (NODES + 8, 0x81110001),
        (NODES + 16, 0x8abc0001),
        (NODES + 20, 0x81110002),
        (NODES + 28, 0x8abc0002),
        (NODES + 32, NONE),
        (SWARMS, WORLD + 0x500),
        (WORLD + 0x544, NODES + 0x200),
        (NODES + 0x218, 0x8abc0000),
        (DISPOSABLES, WORLD + 0x600),
        (WORLD + 0x644, NODES + 0x300),
        (SCRIPT_ACTOR, 0x81110001),
        (SCENARIO, LEVEL),
        (AI, SETTINGS),
        (SETTINGS, u32::from(n % 7 != 0) << 8),
        (LEVEL + 0x160, 2),
        (LEVEL + 0x164, LEVEL + 0x400),
        (LEVEL + 0x17c, LEVEL + 0x600),
        (LEVEL + 0x240, 2),
        (LEVEL + 0x354, LEVEL + 0x700),
        (LEVEL + 0x784, if n % 3 == 0 { 2 } else { 1 }),
        (BSP, 1),
        (LEVEL + 0x604, if n % 5 == 1 { NONE } else { 0x77110002 }),
        (LEVEL + 0x436, if n % 4 == 0 { NONE } else { 0 }),
        (LEVEL + 0x4aa, 0),
        (LEVEL + 0x420, seed),
        (LEVEL + 0x494, seed.rotate_right(3)),
        (LEVEL + 0x4bc, 2),
        (SQUAD, seed),
        (SQUAD + 0x98, seed.rotate_right(3)),
    ] {
        write(a, v);
    }
    for i in 0..3 {
        let record = PEOPLE + i * 0x888;
        let swarm = entry != 0x274da0 && i == 1;
        let body = UNIT + 0x400 * i;
        let salt = if n % 6 == 4 && i == 0 { 0x8abd } else { 0x8abc };
        for (a, v) in [
            (record + 4, u32::from(swarm) << 24),
            (record + 8, u32::from(n % 3 != 0) << 16),
            (record + 0x18, if swarm { NONE } else { 0x8abc0000 | i }),
            (record + 0x1c, if swarm { 0x87230000 } else { NONE }),
            (record + 0x7c, if i == 0 { NONE } else { 1 }),
            (record + 0x84, n % 2),
            (record + 0x26c, if i == 1 { NONE } else { 0x80000001 }),
            (HEADER + 12 * i, (i << 24) | salt),
            (HEADER + 12 * i + 8, body),
            (body + 0x14, 0x80000001),
            (body + 0x1fc, if n % 8 == 5 { NONE } else { 1 }),
            (body + 0x108, seed),
            (
                body + 0x12c,
                if i == 0 || n % 7 == 4 {
                    NONE
                } else {
                    0x81110000 | i
                },
            ),
            (body + 0x134, if i == 0 { 0 } else { seed }),
            (body + 0x138, 0x02000000),
            (body + 0x20c, 0x8abc0001),
        ] {
            write(a, v);
        }
    }
    c
}

/// Shared outcomes for the original and the installed method. A fake
/// iterator writes the same cursor fields that the caller subsequently reads.
fn callee(
    target: u32,
    c: &mut CpuAbi,
    n: u32,
    step: &mut u32,
    mut write: impl FnMut(u32, u32),
) -> u32 {
    c.eax = match target {
        ACTOR_NEXT => {
            let i = *step;
            *step += 1;
            write(c.esi + 8, 0x81110000 | i);
            if i < n % 4 { PEOPLE + i * 0x888 } else { 0 }
        }
        GROUP_NEXT => {
            let i = *step;
            *step += 1;
            write(c.ecx + 8, i);
            if i < 2 { SQUAD + 0x98 * i } else { 0 }
        }
        GROUP_NEW => {
            write(c.ecx + 0x1c, NONE);
            0
        }
        SQUAD_NEW => {
            write(
                c.ecx + 0x14,
                if c.eax >> 30 == 1 {
                    c.eax & 0xffff
                } else {
                    NONE
                },
            );
            write(
                c.ecx + 0x1c,
                if c.eax >> 30 == 0 {
                    c.eax & 0xffff
                } else {
                    NONE
                },
            );
            0
        }
        LIST_NEXT => {
            write(c.ebx, if n % 5 == 3 { NONE } else { 0x81110001 });
            if n % 7 == 3 { NONE } else { 0x8abc0000 }
        }
        0x291790 | 0x295860 | ACTOR_OF => {
            if n % 5 == 0 {
                NONE
            } else {
                0x81110001
            }
        }
        0x211830 => n & 1,
        _ => 0xc123aa77,
    };
    c.ecx = 0xbeeffeed;
    c.edx = 0x1234bb66;
    c.eflags = 0x2d7;
    c.eflags_defined = u32::MAX;
    match target {
        0x1e2a00 | 0x1e32e0 | 0x211830 | 0x204010 => 4,
        0x1e0160 | 0x1e1a00 | 0x202e90 | 0x290e20 => 8,
        0x203120 => 12,
        PLACE_SQUAD => 16,
        _ => 0,
    }
}

struct Boundary {
    before: CpuAbi,
    bytes: Vec<u8>,
    after: CpuAbi,
    writes: Vec<(u32, u32)>,
    cleanup: u32,
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_ai_script_state_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..LIMIT);
    let pristine = ram.bytes.clone();
    let mut actual = vec![0; LIMIT as usize];
    for site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut m = Guest::new();
        m.map_zeroed(0, LIMIT, Permissions::RW).unwrap();
        m.write_bytes(0, &pristine, 1).unwrap();
        let pages: BTreeSet<_> = site
            .calls
            .iter()
            .copied()
            .chain([entry, entry + site.len as u32 - 1])
            .map(|va| va & !0xfff)
            .collect();
        for page in pages {
            m.protect_range(page, 4096, Permissions::RX).unwrap();
        }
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
        let expected = Arc::new(Mutex::new(VecDeque::<Boundary>::new()));
        for &target in site.calls {
            let expected = expected.clone();
            dispatch.register_override(target, "AI state dependency", move |cpu, ctx, _| {
                let call = expected
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("unexpected call");
                assert_eq!(*cpu, call.before, "{entry:#x} calls {target:#x}");
                let mut m = ctx.memory();
                check_snapshot(REGIONS, &m, &call.bytes, "AI script state callee");
                *cpu = call.after;
                for (a, v) in call.writes {
                    m.set_u32(a, v)?;
                }
                m.ret(cpu, call.cleanup)
            });
        }
        let rt = Runtime::new(m, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut reached = BTreeSet::new();
        let mut called = BTreeSet::new();
        for n in 0..40 {
            let label = format!("{entry:#x} case {n}");
            for &(base, size) in REGIONS {
                let range = base as usize..base as usize + size;
                ram.bytes[range.clone()].copy_from_slice(&pristine[range]);
            }
            let mut cpu = fixture(entry, n, |a, v| assert!(ram.load(a, &v.to_le_bytes())));
            for &(base, size) in REGIONS {
                rt.memory()
                    .write_bytes(base, &ram.bytes[base as usize..][..size], 1)
                    .unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut next = 0;
            let mut steps = 0;
            loop {
                steps += 1;
                assert!(steps < 10000, "{label}");
                let (target, resume) =
                    match lifted::code::step_original(&mut code, &mut oracle, &mut ram).unwrap() {
                        ir::interp::Flow::Return { target } => {
                            assert_eq!(target, HARNESS_EXIT, "{label}");
                            break;
                        }
                        ir::interp::Flow::Call {
                            target,
                            continuation,
                        } => {
                            assert!(
                                site.resumes.contains(&continuation),
                                "{label} resumes {continuation:#x}"
                            );
                            reached.insert(continuation);
                            (target, continuation)
                        }
                        ir::interp::Flow::Jump { target, .. } if site.calls.contains(&target) => {
                            (target, HARNESS_EXIT)
                        }
                        _ => continue,
                    };
                assert!(site.calls.contains(&target), "{label} calls {target:#x}");
                called.insert(target);
                let before = lifted::cpu::from_interp(&oracle);
                let sp = before.esp as usize;
                assert_eq!(
                    u32::from_le_bytes(ram.bytes[sp..sp + 4].try_into().unwrap()),
                    resume,
                    "{label}"
                );
                let bytes = snapshot(REGIONS, &ram.bytes);
                let mut after = before;
                let mut writes = Vec::new();
                let cleanup = callee(target, &mut after, n, &mut next, |a, v| {
                    writes.push((a, v));
                    assert!(ram.load(a, &v.to_le_bytes()));
                });
                expected.lock().unwrap().push_back(Boundary {
                    before,
                    bytes,
                    after,
                    writes,
                    cleanup,
                });
                after.eip = resume;
                after.esp += 4 + cleanup;
                oracle = lifted::cpu::to_interp(&after);
                if resume == HARNESS_EXIT {
                    break;
                }
            }
            let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label} {result:?}"
            );
            assert!(expected.lock().unwrap().is_empty(), "{label} missing calls");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{label}");
            let m = rt.memory();
            m.read_bytes(0, &mut actual, 1).unwrap();
            if actual != ram.bytes {
                assert_memory(&m, 0, &ram.bytes, &label);
            }
        }
        for &target in site.calls {
            assert!(
                called.contains(&target),
                "{entry:#x} missed call to {target:#x}"
            );
        }
        for &pc in site.resumes {
            if !matches!(pc, 0x27318e | 0x273280 | 0x2751b0 | 0x2752c0) {
                assert!(reached.contains(&pc), "{entry:#x} missed return to {pc:#x}");
            }
        }
    }
}
