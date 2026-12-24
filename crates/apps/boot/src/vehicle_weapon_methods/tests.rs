use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

/// The entries the other methods here call.
const OWN_CALLEES: [u32; 2] = [0x0ee9b0, 0x104080];

#[test]
fn the_sites_are_ordered_and_callees_are_listed() {
    assert_eq!(SITES.len(), 20);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    let targets: BTreeSet<_> = targets().collect();
    let both: Vec<_> = entries().filter(|e| targets.contains(e)).collect();
    assert_eq!(both, OWN_CALLEES);
    for s in SITES {
        if let Some(r) = &s.resume {
            for &pc in r.pcs {
                assert!(s.entry < pc && pc < s.entry + s.len as u32, "{pc:#x}");
            }
        }
    }
}

#[test]
fn inc_and_dec_keep_the_carry() {
    let mut cpu = CpuAbi {
        eflags: 1,
        ..CpuAbi::default()
    };
    assert_eq!(inc(&mut cpu, u32::MAX), 0);
    assert_eq!(cpu.eflags & 0x41, 0x41);
    cpu.eflags = 0;
    assert_eq!(dec(&mut cpu, 1), 0);
    assert_eq!(cpu.eflags & 0x41, 0x40);
}

#[test]
fn comiss_sets_the_compare_flags_and_the_exception_bits() {
    let mut cpu = CpuAbi {
        eflags: 0x400 | 0x8d5,
        mxcsr: 0x1f80,
        ..CpuAbi::default()
    };
    let [one, two, nan] = [1.0f32, 2.0, f32::NAN].map(f32::to_bits);
    assert_eq!(comiss(&mut cpu, two, one), Some(true));
    assert_eq!(cpu.eflags, 0x400);
    assert_eq!(comiss(&mut cpu, one, two), Some(false));
    assert_eq!(cpu.eflags, 0x401);
    assert_eq!(comiss(&mut cpu, one, one), Some(false));
    assert_eq!((cpu.eflags, cpu.mxcsr), (0x440, 0x1f80));
    assert_eq!(comiss(&mut cpu, nan, one), Some(false));
    assert_eq!((cpu.eflags, cpu.mxcsr), (0x445, 0x1f81));
    // The guest CPU ignores DAZ even if bit 6 is present in a saved state.
    cpu.mxcsr |= 0x40;
    assert_eq!(comiss(&mut cpu, 1, 0), Some(true));
    assert_eq!((cpu.eflags, cpu.mxcsr), (0x400, 0x1fc3));
}

#[test]
fn weapon_comiss_traps_at_the_entry_and_resumed_comparisons() {
    for (entry, pc, operand, pushed) in [
        (0x101d20, 0x101d8f, BARRELS + 0xa8, 8),
        (0x101740, 0x10187f, OTHER + 0x184, 0x28),
    ] {
        for (bits, raised) in [(0x7fc0_0000, 1), (1, 2)] {
            let mut mem = Guest::new();
            // The runner checks that the entry, the callee and the resumes
            // are executable, though the handlers never read them.
            mem.map_zeroed(0x0a_0000, 0x1d_0000, Permissions::RX)
                .unwrap();
            mem.map_zeroed(DATA, DATA_LEN as u32, Permissions::RW)
                .unwrap();
            mem.map_zeroed(ARENA, 0x2_0000, Permissions::RW).unwrap();
            for (addr, value) in world() {
                mem.set_u32(addr, value).unwrap();
            }
            if entry == 0x101740 {
                mem.set_u32(DEFINITION + 0x2c0, 0).unwrap();
                mem.set_u32(WEAPON + 0x184, 1.0f32.to_bits()).unwrap();
            }
            mem.set_u32(operand, bits).unwrap();
            let mut dispatch = Dispatch::default();
            register(
                &mut dispatch,
                SITES.iter().find(|s| s.entry == entry).unwrap(),
            );
            dispatch.register_override(WEAPON_DIRTY, "dirty", |cpu, ctx, _| {
                ctx.memory().ret(cpu, 0)
            });
            let mut ctx = ExecCtx::new(Runtime::new(mem, dispatch), 1);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: 1,
                ecx: if entry == 0x101740 { 2 } else { 1 },
                mxcsr: 0x1f80 & !(raised << 7),
                ..CpuAbi::default()
            };
            let result = Runner { max_transfers: 10 }.run(&mut cpu, &mut ctx, entry);
            let Some(Event::GuestException {
                pc: at,
                saved_eip,
                exception,
                ..
            }) = ctx.event(result.event_id)
            else {
                panic!("{result:?}");
            };
            assert_eq!(
                (*at, *saved_eip, *exception),
                (pc, pc, GuestException::SimdException)
            );
            assert_eq!((cpu.eip, cpu.esp), (pc, SP - pushed));
            assert_eq!(cpu.mxcsr & 0x3f, raised);
            if entry == 0x101740 {
                assert_eq!(cpu.eflags & 0x8d5, 0x44);
                assert_eq!(ctx.memory().u32(WEAPON + 0x184).unwrap(), 1.0f32.to_bits());
                assert_eq!(ctx.memory().u32(OTHER + 0x184).unwrap(), bits);
            } else {
                assert_eq!(cpu.eflags & 0x8d5, 0);
                assert_eq!(cpu.eflags_defined & 0x8d5, 0x801);
                assert_eq!(cpu.xmm[1], u128::from(bits).to_le_bytes());
            }
        }
    }
}

/// Every global, table and object the sites touch.
const ARENA: u32 = 0x61_0000;
const ARENA_LEN: usize = 0x1_0000;
const SP: u32 = 0x62_f000;
const STACK_LEN: usize = 0x200;
const DATA: u32 = 0x4e_0000;
const DATA_LEN: usize = 0x1_0000;

const fn at(offset: u32) -> u32 {
    ARENA + offset
}

/// Objects 1 and 2, their definition (tag 1) and its model (tag 3).
const WEAPON: u32 = at(0x2000);
const OTHER: u32 = at(0x3000);
const DEFINITION: u32 = at(0x5000);
const MODEL: u32 = at(0x7000);
const MAGAZINES: u32 = at(0x8000);
const BARRELS: u32 = at(0x8800);
const PLACEMENT: u32 = at(0xa00);
const OUT: u32 = at(0xb00);
const AMOUNTS: u32 = at(0xc00);

#[derive(Clone, Copy)]
struct Regs {
    eax: u32,
    ecx: u32,
    edx: u32,
}

/// One run: the registers, extra words, the stack arguments and what a
/// stubbed callee returns in EAX.
struct Case {
    regs: Regs,
    words: Vec<(u32, u32)>,
    args: [u32; 8],
    answer: u32,
}

fn case(regs: Regs, words: Vec<(u32, u32)>, args: &[u32], answer: u32) -> Case {
    let mut all = [0; 8];
    all[..args.len()].copy_from_slice(args);
    Case {
        regs,
        words,
        args: all,
        answer,
    }
}

/// The stack bytes a stubbed callee pops.
fn pops(target: u32) -> u32 {
    match target {
        ATTACH_MARKER => 0x1c,
        TRICK_STARTED | BARREL_STATE_SET | WEAPON_CAN_RELOAD => 8,
        WEAPON_STATE_SET | PROJECTILE_AIM_BALLISTIC => 0xc,
        PROJECTILE_AIM => 0x2c,
        VEHICLE_PLACED
        | VEHICLE_ATTACH_PHYSICS
        | RELOAD_SOUND_STOP
        | RELOAD_EFFECT_STOP
        | BARREL_STOP
        | PROJECTILE_TIME_TO_TARGET
        | PLAYER_HAS_SKULL => 4,
        _ => 0,
    }
}

fn effect(c: &mut CpuAbi, answer: u32) {
    c.eax = answer;
    c.ecx = 0x4444;
    c.edx = 0xdead;
    c.eflags = 0xad7;
}

fn world() -> Vec<(u32, u32)> {
    let one = 1.0f32.to_bits();
    vec![
        (OBJECTS, at(0x100)),
        (at(0x144), at(0x200)),
        (TAGS, at(0x400)),
        (0x4e6948, at(0x900)),
        (at(0x908), 2),
        (at(0x200 + 12 + 8), WEAPON),
        (at(0x200 + 24 + 8), OTHER),
        (at(0x400 + 16 + 8), DEFINITION),
        (at(0x400 + 48 + 8), MODEL),
        (WEAPON, 1),
        (OTHER, 1),
        (DEFINITION + 0x38, 3),
        (DEFINITION + 0x2c0, 2),
        (DEFINITION + 0x2c4, MAGAZINES),
        (DEFINITION + 0x2c8, 2),
        (DEFINITION + 0x2d0, 2),
        (DEFINITION + 0x2d4, BARRELS),
        (MODEL + 0x24, 5),
        // Magazine definitions: +6, +0xa and +0xc.
        (MAGAZINES + 0x04, 0x0064_0000),
        (MAGAZINES + 0x08, 0x0024_0000),
        (MAGAZINES + 0x0c, 0x0024),
        (MAGAZINES + 0x60, 0x0010_0000),
        (MAGAZINES + 0x64, 0x0020_0000),
        (MAGAZINES + 0x68, 0x0008),
        // Barrel definitions: projectile and rate.
        (BARRELS + 0x90, 3),
        (BARRELS + 0xa8, 0),
        (BARRELS + 0xec + 0x90, u32::MAX),
        (BARRELS + 0xec + 0xa8, one),
        // Loaded and total rounds of each object's magazines.
        (WEAPON + 0x228, 0x0005_0000),
        (WEAPON + 0x22c, 10),
        (WEAPON + 0x238, 0x0002_0000),
        (WEAPON + 0x23c, 3),
        (OTHER + 0x228, 0x0014_0000),
        (OTHER + 0x22c, 0x14),
        (OTHER + 0x238, 0x0009_0000),
        (OTHER + 0x23c, 1),
        (AMOUNTS, 0x0050_0007),
    ]
}

/// The cases that reach each branch of `entry`.
fn cases(entry: u32) -> Vec<Case> {
    let base = Regs {
        eax: 1,
        ecx: 1,
        edx: 1,
    };
    let plain = |words: Vec<(u32, u32)>, args: &[u32]| case(base, words, args, 0);
    let mut all = vec![];
    match entry {
        0x0ee910 => {
            for flags in [0, 2] {
                for answer in [0, 1] {
                    let words = vec![(PLACEMENT + 0x50, flags), (WEAPON + 0x128, 0x0100_0000)];
                    all.push(case(base, words, &[1, PLACEMENT], answer));
                }
            }
        }
        0x0eeb80 => {
            all.push(plain(vec![(MODEL + 0x24, u32::MAX)], &[1]));
            for flags in [0, 1] {
                for body in [0xffff_0000, 0x0100_0000] {
                    for answer in [0, 1] {
                        let words = vec![(DEFINITION + 0x2ac, flags), (WEAPON + 0x128, body)];
                        all.push(case(base, words, &[1], answer));
                    }
                }
            }
        }
        0x0f0f90 => all.extend([0, 0x80].map(|v| plain(vec![(DEFINITION + 0x1ec, v)], &[]))),
        0x0f12e0 => all.extend([0, 6].map(|v| plain(vec![(DEFINITION + 0x1f0, v)], &[]))),
        0x0f5d10 => {
            for ecx in [u32::MAX, 0x20, 0, 31] {
                for reserve in [0, 1] {
                    let words = vec![(WEAPON + 0x3b4, 0x8000_0001)];
                    all.push(case(Regs { ecx, ..base }, words, &[reserve], 0));
                }
            }
        }
        0x0fdad0 => {
            all.push(plain(vec![], &[1, 2, 3]));
            all.push(plain(
                vec![
                    (DEFINITION + 0x2c0, 0),
                    (DEFINITION + 0x2c8, 0),
                    (DEFINITION + 0x2d0, 0),
                ],
                &[1],
            ));
        }
        0x100350 => all.extend([0, 0xa].map(|v| plain(vec![(WEAPON + 0x178, v)], &[]))),
        0x100dd0 => {
            for barrel in [0xffff, 2, 0, 1] {
                for out in [0, OUT] {
                    let args = [barrel, 2, 3, 4, 5, 6, 7, out];
                    let regs = Regs {
                        eax: 0x1234_5678,
                        edx: OUT + 0x40,
                        ..base
                    };
                    all.push(case(regs, vec![], &args, 1));
                }
            }
        }
        0x100ea0 => {
            all.extend([0xffff, 2, 0, 1].map(|edx| case(Regs { edx, ..base }, vec![], &[7], 0)))
        }
        0x101490 => {
            for ecx in [u32::MAX, 2, 0] {
                for answer in [0, 1] {
                    all.push(case(Regs { ecx, ..base }, vec![], &[1], answer));
                }
            }
            let words = vec![
                (DEFINITION + 0x290, 1 << 16),
                (DEFINITION + 0x2c8, 0),
                (WEAPON + 0x1a4, 0x100),
                (WEAPON + 0x1a8, 0xff),
                (WEAPON + 0x1dc, 0xff),
            ];
            all.push(case(Regs { ecx: 0, ..base }, words, &[1], 1));
            all.push(case(
                Regs { ecx: 0, ..base },
                vec![(DEFINITION + 0x2d0, 0)],
                &[1],
                1,
            ));
        }
        0x1015a0 => {
            all.push(plain(vec![(DEFINITION + 0x2c0, 0)], &[]));
            for timers in [0x0010_0001, 0x0001_0010] {
                for state in [0, 1] {
                    let words = vec![
                        (WEAPON + 0x224, state),
                        (WEAPON + 0x230, timers),
                        (WEAPON + 0x234, 1),
                        (WEAPON + 0x240, timers),
                    ];
                    all.push(plain(words, &[]));
                }
            }
        }
        0x101740 => {
            let regs = Regs { ecx: 2, ..base };
            for (mine, theirs) in [(0.5f32, 0.25f32), (0.25, 0.5), (f32::NAN, 0.5)] {
                let ages = vec![
                    (WEAPON + 0x184, mine.to_bits()),
                    (OTHER + 0x184, theirs.to_bits()),
                ];
                all.push(case(regs, ages, &[], 0));
            }
            all.push(case(regs, vec![(DEFINITION + 0x2c0, 0)], &[], 0));
            all.push(case(regs, vec![(OTHER, 2)], &[], 0));
        }
        0x1018b0 => {
            all.push(plain(vec![], &[1, AMOUNTS]));
            all.push(plain(vec![(DEFINITION + 0x2c0, 0)], &[1, AMOUNTS]));
        }
        0x101980 => {
            for ecx in [0xffff, 3, 0x7fff] {
                for magazine in [0, 1] {
                    for total in [5, 100] {
                        all.push(case(Regs { ecx, ..base }, vec![], &[magazine, total], 0));
                    }
                }
            }
        }
        0x101d20 => {
            for bits in [1, 0x7fc0_0000] {
                all.push(plain(vec![(BARRELS + 0xa8, bits)], &[]));
            }
            all.push(plain(vec![(DEFINITION + 0x2c0, 0)], &[]));
            for barrels in [0, 1, 2] {
                let words = vec![(DEFINITION + 0x2c0, 0), (DEFINITION + 0x2d0, barrels)];
                all.push(plain(words, &[]));
                all.push(plain(vec![(DEFINITION + 0x2d0, barrels)], &[]));
            }
            all.push(plain(vec![(DEFINITION + 0x2c0, 0)], &[]));
            all.push(plain(vec![(DEFINITION + 0x2c0, 1)], &[]));
        }
        0x102a00 => {
            all.push(case(
                Regs {
                    eax: u32::MAX,
                    ..base
                },
                vec![],
                &[1],
                0,
            ));
            for edx in [u32::MAX, 2, 0, 1] {
                for hold in [0, 1] {
                    let words = vec![(WEAPON + 0x210, 0x55), (WEAPON + 0x21c, 0xd5)];
                    all.push(case(Regs { edx, ..base }, words, &[hold], 0));
                }
            }
        }
        0x104080 => {
            for triggers in [0, 2] {
                for magazines in [0, 2] {
                    let words = vec![
                        (DEFINITION + 0x2c8, triggers),
                        (DEFINITION + 0x2c0, magazines),
                    ];
                    all.push(plain(words, &[1]));
                }
            }
        }
        0x106030 => {
            all.push(plain(vec![(at(0x908), 1)], &[]));
            for held in [0, 1] {
                for holder in [u32::MAX, 2] {
                    for player in [u32::MAX, 7] {
                        for answer in [0, 1] {
                            let words = vec![
                                (WEAPON + 0x12c, held),
                                (WEAPON + 0x154, holder),
                                (OTHER + 0x13c, player),
                            ];
                            all.push(case(base, words, &[], answer));
                        }
                    }
                }
            }
        }
        _ => all.push(plain(vec![], &[1])),
    }
    all
}

type Boundary = (u32, CpuAbi, Vec<u8>, u32);

fn snapshot(ram: &[u8]) -> Vec<u8> {
    let mut all = ram[DATA as usize..][..DATA_LEN].to_vec();
    all.extend_from_slice(&ram[ARENA as usize..][..ARENA_LEN]);
    all.extend_from_slice(&ram[(SP - 0x100) as usize..][..STACK_LEN]);
    all
}

fn guest_snapshot(m: &Guest) -> Vec<u8> {
    let mut all = vec![0; DATA_LEN + ARENA_LEN + STACK_LEN];
    let (data, rest) = all.split_at_mut(DATA_LEN);
    let (arena, stack) = rest.split_at_mut(ARENA_LEN);
    m.read_bytes(DATA, data, 1).unwrap();
    m.read_bytes(ARENA, arena, 1).unwrap();
    m.read_bytes(SP - 0x100, stack, 1).unwrap();
    all
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_vehicle_and_weapon_method_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x63_0000, 0);
    let data = ram.bytes[DATA as usize..][..DATA_LEN].to_vec();
    let mut mem = Guest::new();
    mem.map_zeroed(0x0a_0000, 0x1d_0000, Permissions::RX)
        .unwrap();
    mem.map_zeroed(DATA, DATA_LEN as u32, Permissions::RW)
        .unwrap();
    mem.map_zeroed(ARENA, 0x2_0000, Permissions::RW).unwrap();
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
    let expected: Arc<Mutex<VecDeque<(Boundary, u32)>>> = Arc::default();
    let stubs: BTreeSet<_> = targets().filter(|t| !OWN_CALLEES.contains(t)).collect();
    for &target in &stubs {
        let expected = expected.clone();
        rt.edit_dispatch(|d| {
            d.register_override(target, "test callee", move |c, ctx, _| {
                let ((at, cpu, memory, answer), pop) =
                    expected.lock().unwrap().pop_front().expect("extra call");
                assert_eq!(at, target);
                assert_eq!(c, &cpu, "{target:#x}");
                let m = ctx.memory();
                assert!(guest_snapshot(&m) == memory, "{target:#x} memory");
                effect(c, answer);
                m.ret(c, pop)
            });
        });
    }
    for s in SITES {
        for (number, case) in cases(s.entry).into_iter().enumerate() {
            let label = format!("{:#x} case {number}", s.entry);
            // The same start in both memories.
            ram.bytes[DATA as usize..][..DATA_LEN].copy_from_slice(&data);
            ram.bytes[ARENA as usize..][..0x2_0000].fill(0);
            ram.bytes[(SP - 0x100) as usize..][..STACK_LEN].fill(0);
            let mut words = world();
            words.extend(case.words.iter().copied());
            words.push((SP, HARNESS_EXIT));
            for (i, arg) in case.args.iter().enumerate() {
                words.push((SP + 4 + 4 * i as u32, *arg));
            }
            for (address, value) in words {
                assert!(ram.load(address, &value.to_le_bytes()));
            }
            {
                let mut m = rt.memory();
                m.write_bytes(DATA, &ram.bytes[DATA as usize..][..DATA_LEN], 1)
                    .unwrap();
                m.write_bytes(ARENA, &ram.bytes[ARENA as usize..][..0x2_0000], 1)
                    .unwrap();
                m.write_bytes(
                    SP - 0x100,
                    &ram.bytes[(SP - 0x100) as usize..][..STACK_LEN],
                    1,
                )
                .unwrap();
            }
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                eax: case.regs.eax,
                ecx: case.regs.ecx,
                edx: case.regs.edx,
                esi: 0x6666_6666,
                ebx: 0x5555_5555,
                edi: 0x7777_7777,
                ebp: 0x8888_8888,
                eflags: if number % 2 == 0 { 0xad7 } else { 2 },
                mxcsr: 0x1f80,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            loop {
                let step = lifted::code::segment_with_tails(&mut code, &mut oracle, &mut ram, 20_000, &|target| {
                    target == PROJECTILE_TIME_TO_TARGET
                })
                    .unwrap_or_else(|e| panic!("{label}: {e:?}"));
                if step == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                let called = lifted::cpu::from_interp(&oracle);
                let target = called.eip;
                // The methods here run on in the original.
                if !stubs.contains(&target) || step == TransferAbi::ret(target) {
                    continue;
                }
                let resume =
                    u32::from_le_bytes(ram.bytes[called.esp as usize..][..4].try_into().unwrap());
                let pop = pops(target);
                let mut back = called.clone();
                effect(&mut back, case.answer);
                back.eip = resume;
                back.esp += 4 + pop;
                oracle = lifted::cpu::to_interp(&back);
                expected
                    .lock()
                    .unwrap()
                    .push_back(((target, called, snapshot(&ram.bytes), case.answer), pop));
                // A tail jump's callee returns for the method.
                if resume == HARNESS_EXIT {
                    break;
                }
            }
            let result = Runner { max_transfers: 128 }.run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            assert!(expected.lock().unwrap().is_empty(), "{label}: missing call");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{label}");
            assert!(
                guest_snapshot(&rt.memory()) == snapshot(&ram.bytes),
                "{label} memory"
            );
        }
    }
}
