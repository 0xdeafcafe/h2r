use super::*;
use crate::callback_abi::{assert_memory, check_snapshot, snapshot};
use runtime::{Event, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

const WORLD: u32 = 0x800000;
const LIMIT: u32 = WORLD + 0x10000;
const SP: u32 = WORLD + 0xf000;
const COMMANDS: u32 = WORLD + 0x1000;
const PEOPLE: u32 = WORLD + 0x2000;
const THREAD: u32 = WORLD + 0x4000;
const LEVEL: u32 = WORLD + 0x5000;
const STATES: u32 = WORLD + 0x6000;
const SET: u32 = WORLD + 0x7000;
const POINTS: u32 = WORLD + 0x8000;
const REGIONS: &[(u32, usize)] = &[
    (WORLD, (LIMIT - WORLD) as usize),
    (0x4e0000, 4096),
    (0x4f5000, 4096),
    (0x502000, 4096),
];

#[test]
fn sites_are_ordered_and_disjoint() {
    assert_eq!(SITES.len(), 20);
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
fn approach_stops_at_unmasked_invalid_before_updating_the_command() {
    let mut m = Guest::new();
    m.map_zeroed(0x502000, 4096, Permissions::RW).unwrap();
    m.map_zeroed(WORLD, 0x2000, Permissions::RW).unwrap();
    m.set_u32(SCRIPTS, WORLD).unwrap();
    m.set_u32(WORLD + 0x44, COMMANDS).unwrap();
    let rt = Runtime::new(m, Dispatch::default());
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let mut c = CpuAbi {
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    c.xmm[0] = 0x7f800001_u128.to_le_bytes();
    let result = execute(movement::approach, 0x276d50, &mut c, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(result.event_id),
        Some(Event::GuestException {
            pc: 0x276d73,
            exception: runtime::events::GuestException::SimdException,
            ..
        })
    ));
    assert_eq!(c.mxcsr & 1, 1);
    assert_eq!(rt.memory().u32(COMMANDS + 4).unwrap(), 0);
}

fn fixture(entry: u32, n: u32, mut write: impl FnMut(u32, u32)) -> CpuAbi {
    let seed = entry.wrapping_mul(0x9e3779b9) ^ n.wrapping_mul(0x1234567);
    let active = if n == 0 { NONE } else { 0xb1230001 };
    let actor = if n == 1 { NONE } else { 0x81230001 };
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: seed,
        ebx: if n % 5 == 1 {
            NONE
        } else {
            seed.rotate_left(3)
        },
        ecx: 0x82230000 | [0, 1, 2, 5, 6, 7, 0x8000, 0xffff][(n % 8) as usize],
        edx: [0, 1, 0x45670000, 0x45670080, NONE][(n % 5) as usize],
        edi: seed.rotate_left(7),
        esi: if n % 4 == 0 {
            NONE
        } else {
            seed.rotate_left(13)
        },
        ebp: seed.rotate_left(9),
        eflags: if n & 1 == 0 { 0x2d7 } else { 2 },
        mxcsr: 0x1f80 | ((n & 3) << 13),
        xmm: [[0xa5; 16]; 8],
        ..CpuAbi::default()
    };
    cpu.xmm[0][..4]
        .copy_from_slice(&[0x40100000, 0x7f800001, 1, seed][(n % 4) as usize].to_le_bytes());
    if entry == 0x2769d0 {
        cpu.ecx = match n % 10 {
            0 => NONE,
            1 => 0x20000,
            _ => 0x10023,
        };
    }
    for i in (0..0x300).step_by(4) {
        write(COMMANDS + i, seed.rotate_left(i));
    }
    for i in (0..0x100).step_by(4) {
        write(SP - 0xc0 + i, seed.rotate_right(i));
    }
    for (address, value) in [
        (SP, HARNESS_EXIT),
        (SP + 4, if n % 4 == 0 { 0 } else { seed | 1 }),
        (SP + 8, seed.rotate_left(2)),
        (SP + 12, seed.rotate_left(5)),
        (ACTOR, actor),
        (CURRENT, active),
        (SCRIPTS, WORLD),
        (WORLD + 0x44, COMMANDS),
        (ACTORS, WORLD + 0x100),
        (WORLD + 0x144, PEOPLE),
        (THREADS, WORLD + 0x200),
        (WORLD + 0x244, THREAD),
        (SCENARIO, LEVEL),
        (
            COMMANDS + 0xd4 + 0x40,
            if n % 9 == 2 { NONE } else { 0xa0000000 },
        ),
        (
            THREAD + 8,
            [0xffff, 0x8000, 2, 1, 1, 1, 1, 1][(n % 8) as usize],
        ),
        (LEVEL + 0x170, 2),
        (LEVEL + 0x174, LEVEL + 0x300),
        (LEVEL + 0x328, if n % 11 == 4 { 0 } else { 3 }),
        (LEVEL + 0x32c, STATES),
        (STATES, seed),
        (STATES + 0x10, 0x777),
        (STATES + 0x20, if n % 2 == 0 { cpu.ebx } else { 0x3399 }),
        (LEVEL + 0x1d8, u32::from(n != 2)),
        (LEVEL + 0x1dc, LEVEL + 0x400),
        (LEVEL + 0x400, 2),
        (LEVEL + 0x404, SET),
        (SET + 0x30 + 0x20, if n == 3 { 0 } else { 3 }),
        (SET + 0x30 + 0x24, POINTS),
    ] {
        write(address, value);
    }
    for i in 0..3 {
        write(
            PEOPLE + 0x888 + 0x238 + i * 4,
            if n % 8 == 4 {
                0x7fc00000
            } else {
                (i as f32 + 0.25).to_bits()
            },
        );
        let p = POINTS + 0x3c * i;
        write(p + 0x2c, if i == 1 && n % 2 == 0 { 1 } else { 0xffff });
        for j in 0..3 {
            write(p + 0x20 + j * 4, ((j + 2 - i) as f32).to_bits());
        }
    }
    cpu
}

/// Deterministic callee effects for both executions. The iterator publishes
/// its current actor index, and the coordinate resolver fills its out vector.
fn callee(
    target: u32,
    c: &mut CpuAbi,
    n: u32,
    next: &mut u32,
    mut write: impl FnMut(u32, u32),
) -> u32 {
    c.eax = match target {
        NEXT => {
            *next += 1;
            write(c.esi + 8, 0x81230000 | *next);
            if *next <= n % 4 { PEOPLE } else { 0 }
        }
        PLAYER => {
            if n % 5 == 2 {
                NONE
            } else {
                0x81230001
            }
        }
        RESOLVE => {
            for i in 0..3 {
                write(c.eax + i * 4, (i as f32 + 0.125).to_bits());
            }
            c.eax
        }
        _ => 0xc123aa77,
    };
    c.ecx = 0xbeeffeed;
    c.edx = 0x1234bb66;
    c.eflags = 0x2d7;
    c.eflags_defined = u32::MAX;
    match target {
        QUEUE | STACK | SWITCH | GO_TO => 4,
        ATTACH => 8,
        JOINT | TRANSFER => 12,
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
fn every_ai_command_matches_the_original() {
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
        m.protect_range(0x210000, 0x1000, Permissions::RX).unwrap();
        m.protect_range(0x257000, 0x3000, Permissions::RX).unwrap();
        m.protect_range(0x272000, 0x6000, Permissions::RX).unwrap();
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
            dispatch.register_override(target, "command dependency", move |cpu, ctx, _| {
                let call = expected
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("unexpected call");
                assert_eq!(*cpu, call.before, "{entry:#x} calls {target:#x}");
                let mut m = ctx.memory();
                check_snapshot(REGIONS, &m, &call.bytes, "AI command callee");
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
                match lifted::code::step_original(&mut code, &mut oracle, &mut ram).unwrap() {
                    ir::interp::Flow::Return { target } => {
                        assert_eq!(target, HARNESS_EXIT, "{label}");
                        break;
                    }
                    ir::interp::Flow::Call {
                        target,
                        continuation,
                    } => {
                        assert!(site.calls.contains(&target), "{label} calls {target:#x}");
                        assert!(
                            site.resumes.contains(&continuation),
                            "{label} resumes {continuation:#x}"
                        );
                        reached.insert(continuation);
                        let before = lifted::cpu::from_interp(&oracle);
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
                        after.eip = continuation;
                        after.esp += 4 + cleanup;
                        oracle = lifted::cpu::to_interp(&after);
                    }
                    _ => {}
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
        for &pc in site.resumes {
            if !matches!(pc, 0x276960 | 0x276a70) {
                assert!(reached.contains(&pc), "{entry:#x} missed return to {pc:#x}");
            }
        }
    }
}
