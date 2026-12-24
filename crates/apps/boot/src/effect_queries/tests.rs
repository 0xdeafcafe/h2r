use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

#[test]
fn the_sites_are_ordered_and_callees_are_listed() {
    assert_eq!(SITES.len(), 63);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    // Only the recursive walk is both an entry and a callee.
    let targets: BTreeSet<_> = targets().collect();
    let both: Vec<_> = entries().filter(|e| targets.contains(e)).collect();
    assert_eq!(both, [NEAREST_ANCESTOR]);
    for s in SITES {
        if let Some(r) = &s.resume {
            for &pc in r.pcs {
                assert!(s.entry < pc && pc < s.entry + s.len as u32, "{pc:#x}");
            }
        }
    }
}

#[test]
fn dec_keeps_the_carry() {
    let mut cpu = CpuAbi {
        eflags: 1,
        ..CpuAbi::default()
    };
    assert_eq!(dec(&mut cpu, 1), 0);
    assert_eq!(cpu.eflags & 0x41, 0x41);
}

/// A stack page and one data page, with the word at `global` pointing at
/// `block`.
fn page(global: u32, block: u32) -> (CpuAbi, Guest) {
    let mut mem = Guest::new();
    mem.map_zeroed(global & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(0x61_0000, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(0x62_f000, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(global, block).unwrap();
    let cpu = CpuAbi {
        esp: 0x62_f800,
        edi: 0x7777_7777,
        ..CpuAbi::default()
    };
    (cpu, mem)
}

#[test]
fn a_faulting_fill_leaves_edi_and_ecx_where_it_stopped() {
    // Forward: two dwords fit below the end of the page.
    // Reverse: three fit above its start.
    for (eflags, block, edi, ecx) in [
        (0, 0x61_0ff8, 0x61_1000, 0x107e),
        (0x400, 0x61_0008, 0x60_fffc, 0x107d),
    ] {
        let (mut cpu, mut mem) = page(BREAKABLE, block);
        cpu.eflags = eflags;
        assert!(breakable_initialize_for_new_map(&mut cpu, &mut mem).is_err());
        assert_eq!(
            (cpu.edi, cpu.ecx, cpu.eax, cpu.esp),
            (edi, ecx, u32::MAX, 0x62_f7fc)
        );
        assert_eq!(cpu.eflags & 0x400, eflags);
        assert_eq!(mem.u32(block).unwrap(), u32::MAX);
    }
}

#[test]
fn a_reverse_fill_writes_below_its_start_and_stosb_follows_it() {
    // `[esp]` is the saved EDI; the STOSB lands below the dwords.
    let mut mem = Guest::new();
    mem.map_zeroed(BREAKABLE & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(0x61_0000, 0x6000, Permissions::RW).unwrap();
    mem.map_zeroed(0x62_f000, 0x1000, Permissions::RW).unwrap();
    let block = 0x61_5000;
    mem.set_u32(BREAKABLE, block).unwrap();
    mem.set_u32(0x62_f800, HARNESS_EXIT).unwrap();
    let mut cpu = CpuAbi {
        esp: 0x62_f800,
        edi: 0x7777_7777,
        eflags: 0x400,
        ..CpuAbi::default()
    };
    breakable_initialize_for_new_map(&mut cpu, &mut mem).unwrap();
    assert_eq!((cpu.edi, cpu.ecx), (0x7777_7777, 0));
    assert_eq!(mem.u32(block).unwrap(), u32::MAX);
    assert_eq!(mem.u32(block + 4).unwrap(), 0);
    assert_eq!(mem.u32(block - 0x41fc).unwrap(), u32::MAX);
    assert_eq!(mem.u32(block - 0x4200).unwrap(), 0x0000_00ff);
}

/// Every global, table and object the sites touch.
const ARENA: u32 = 0x61_0000;
const ARENA_LEN: usize = 0x1_0000;
const SP: u32 = 0x62_f000;
const STACK_LEN: usize = 0x200;
const DATA: u32 = 0x45_0000;
const DATA_LEN: usize = 0xe_0000;

const fn at(offset: u32) -> u32 {
    ARENA + offset
}

#[derive(Clone, Copy)]
struct Regs {
    eax: u32,
    ecx: u32,
    edx: u32,
    esi: u32,
}

/// One run: the registers, extra words, three stack arguments and what the
/// stubbed callee returns in EAX.
struct Case {
    regs: Regs,
    words: Vec<(u32, u32)>,
    args: [u32; 4],
    answer: u32,
}

/// The stack bytes a stubbed callee pops.
fn pops(target: u32) -> u32 {
    match target {
        CRC | OBJECT_GET => 4,
        PARTICLE_SUBMIT => 0x14,
        _ => 0,
    }
}

fn effect(c: &mut CpuAbi, answer: u32) {
    c.eax = answer;
    c.ecx = 0x4444;
    c.edx = 0xdead;
    c.eflags = 0xad7;
}

/// The words every case starts from: each table pointer and the few fields
/// that bound a loop.
fn world() -> Vec<(u32, u32)> {
    let mut words = vec![
        (LIQUIDS, at(0x100)),
        (EFFECTS, at(0x200)),
        (EFFECT_LOCATIONS, at(0x300)),
        (CONTRAIL_POINTS, at(0x340)),
        (CONTRAILS, at(0x380)),
        (PARTICLE_SYSTEMS, at(0x3c0)),
        (PARTICLES, at(0x400)),
        (PARTICLE_LOCATIONS, at(0x440)),
        (PARTICLE_EMITTERS, at(0x480)),
        (OBJECTS, at(0x500)),
        (at(0x544), at(0x3000)),
        (TAGS, at(0x600)),
        (GAME_STATE_BASE, at(0x700)),
        (GAME_STATE_USED, 0x100),
        (PLAYER_EFFECTS, at(0x800)),
        (PLAYERS, at(0x900)),
        (at(0x944), at(0x6000)),
        (PLAYER_GLOBALS, at(0x980)),
        (SCENARIO, at(0xa00)),
        (STRUCTURE, at(0xb00)),
        (GAME_GLOBALS, at(0xc00)),
        (RUMBLE, at(0x1000)),
        (SOUND_EFFECTS, at(0x1300)),
        (0x510c54, at(0x1400)),
        (at(0x1408), 0x1000),
        (RANDOM_SEED, 0x1234_5678),
        (BREAKABLE, at(0x8000)),
        (BREAKABLE_BSP, 1),
        (at(0x224), 0x190),
        (at(0x238), 4),
        (at(0x244), at(0x2000)),
    ];
    for i in 0..8 {
        words.push((
            DAMAGED_GROUPS + 4 * i,
            if i % 2 == 0 { i } else { u32::MAX },
        ));
    }
    words
}

/// The cases that reach each branch of `entry`.
fn cases(entry: u32) -> Vec<Case> {
    let base = Regs {
        eax: 1,
        ecx: at(0x40),
        edx: at(0x1800),
        esi: at(0x1900),
    };
    let case = |regs: Regs, words: Vec<(u32, u32)>, args: [u32; 4], answer: u32| Case {
        regs,
        words,
        args,
        answer,
    };
    let plain = |words: Vec<(u32, u32)>| case(base, words, [1, 2, 3, 4], 0);
    let eax = |eax| Regs { eax, ..base };
    match entry {
        0x0c3ab0 => vec![plain(vec![]), plain(vec![(LIQUIDS, 0)])],
        0x0c3cc0 => vec![
            plain(vec![(LIQUIDS, 0)]),
            plain(vec![(at(0x128), 0)]),
            plain(vec![(at(0x128), 0x100)]),
            case(base, vec![(at(0x128), 0x100)], [u32::MAX, 0, 0, 0], 0),
        ],
        // Objects 0 (child 1, sibling 2), 1 and 2, of 12-byte headers.
        0x0c4280 => {
            let words = vec![
                (at(0x3008), at(0x3100)),
                (at(0x3014), at(0x3140)),
                (at(0x3020), at(0x3180)),
                (at(0x310c), 2),
                (at(0x3110), 1),
                (at(0x314c), u32::MAX),
                (at(0x3150), u32::MAX),
                (at(0x318c), u32::MAX),
                (at(0x3190), u32::MAX),
            ];
            [0, 1, 2, 7]
                .map(|wanted| case(base, words.clone(), [0, wanted, 0, 0], 0))
                .into()
        }
        0x153b80 => vec![
            case(eax(u32::MAX), vec![], [0; 4], 0),
            case(
                eax(2),
                vec![(at(0x800 + 0x140 + 0x30 + 0x88), 0xff)],
                [0; 4],
                0,
            ),
        ],
        0x173b80 | 0x247120 => [0, 0x84]
            .map(|v| case(eax(at(0x40)), vec![(at(0x56), v)], [0; 4], 0))
            .into(),
        0x173b90 | 0x247130 => [0, 0x600]
            .map(|v| case(eax(at(0x40)), vec![(at(0x4c), v)], [0; 4], 0))
            .into(),
        0x175bd0 => vec![
            plain(vec![]),
            plain(vec![(EFFECTS, 0), (EFFECT_LOCATIONS, 0)]),
        ],
        0x175f50 => {
            let object = at(0x2400);
            let words = |flags: u32, age: u32| {
                vec![
                    (object + 0x108, flags << 16),
                    (object + 0x2e0, age),
                    (at(0x1400), 30 << 16),
                ]
            };
            vec![
                case(base, vec![], [0; 4], 0),
                case(base, words(0, 0), [0; 4], object),
                case(base, words(4, u32::MAX), [0; 4], object),
                case(base, words(4, 0x10), [0; 4], object),
                case(base, words(4, 0x2000), [0; 4], object),
            ]
        }
        0x177590 => {
            let object = at(0x2400);
            let effect = |index: u32, salt: u32| Regs {
                esi: salt << 16 | index,
                ..base
            };
            let words = vec![
                (at(0x2000 + 0x190), 5),
                (at(0x2000 + 0x190 + 0x48), 9),
                (object + 0x11c, 0x20_0018),
                (object + 0x20, 0),
                (object + 0x24, 0x0005_0001),
                (object + 0x28, 2),
                (object + 0x2c, 0x0005_0001),
            ];
            vec![
                case(
                    Regs {
                        esi: u32::MAX,
                        ..base
                    },
                    vec![],
                    [0; 4],
                    0,
                ),
                case(effect(8, 5), words.clone(), [0; 4], object),
                case(effect(0, 5), words.clone(), [0; 4], object),
                case(effect(1, 6), words.clone(), [0; 4], object),
                case(effect(1, 5), words.clone(), [0; 4], 0),
                case(effect(1, 5), words, [0; 4], object),
                case(
                    effect(1, 5),
                    vec![(at(0x2190), 5), (object + 0x11c, 0)],
                    [0; 4],
                    object,
                ),
            ]
        }
        0x177c20 => [0, 4]
            .map(|flags| {
                case(
                    eax(3),
                    vec![(at(0x638), at(0x1a00)), (at(0x1a00), flags)],
                    [0; 4],
                    0,
                )
            })
            .into(),
        0x178ad0 => vec![case(eax(at(0x2000)), vec![], [0; 4], 0)],
        // Effect 1's slots start at +0x110 of its 0x190-byte record.
        0x178af0 | 0x178b30 | 0x178b80 => {
            let slots = at(0x2000 + 0x190 + 0x110);
            let full = |free: Option<u32>| -> Vec<(u32, u32)> {
                (0..16)
                    .flat_map(|i| {
                        let (system, location) = if Some(i) == free {
                            (0, u32::MAX)
                        } else {
                            (1, i)
                        };
                        [(slots + 8 * i, system), (slots + 8 * i + 4, location)]
                    })
                    .collect()
            };
            let regs = Regs { edx: 3, ..base };
            [None, Some(0), Some(15)]
                .map(|free| case(regs, full(free), [0x11, 0x22, 0, 0], 0))
                .into()
        }
        0x1794a0 => [(0, 0), (1, 0), (1, 1)]
            .map(|(flags, hidden)| {
                case(
                    base,
                    vec![(at(0x3000 + 12), flags << 16)],
                    [0x77, 0, 0, 0],
                    hidden,
                )
            })
            .into(),
        0x179810 => [(0, 0), (0x40, u32::MAX), (0x40, 7)]
            .map(|(flags, part)| {
                case(
                    base,
                    vec![(at(0x2190), flags << 16), (at(0x228c), part)],
                    [0; 4],
                    1,
                )
            })
            .into(),
        0x17afd0 => {
            let object = at(0x2400);
            let words = |unit: u32| vec![(object + 0x13c, unit), (at(0x6000 + 0x21c + 0x28), 3)];
            vec![
                case(base, vec![], [3, 0, 0, 0], 0),
                case(base, words(u32::MAX), [3, 0, 0, 0], object),
                case(base, words(1), [3, 0, 0, 0], object),
                case(base, words(1), [2, 0, 0, 0], object),
            ]
        }
        0x17b270 => {
            let mut all = vec![];
            for flags in [0u32, 0x20] {
                for (environment, view) in [(0u32, 0), (1, 1), (1, 2), (2, 2), (3, 1)] {
                    for players in [1, 2] {
                        for esi in [0, 1, 2] {
                            let words = vec![
                                (at(0x1800), flags << 16),
                                (at(0x50), environment | view << 16),
                                (at(0x988), players),
                            ];
                            all.push(case(Regs { esi, ..base }, words, [0; 4], 0));
                        }
                    }
                }
            }
            all
        }
        0x17b850 => vec![
            plain(vec![]),
            plain(vec![(CONTRAIL_POINTS, 0), (CONTRAILS, 0)]),
        ],
        0x183f50 => {
            let words = vec![
                (at(0xa28), 4),
                (at(0xa2c), at(0x1c00)),
                (at(0x1c08 + 4), 0x0308),
                (at(0xb00 + 0x140), 2),
                (at(0xb00 + 0x144), at(0x1e00)),
                (at(0xb00 + 0x13c), at(0x2800)),
                (at(0x1e00 + 0x34), 0),
                (at(0x2800 + 0x70 + 0x28), 4),
                (at(0x2800 + 0x70 + 0x2c), at(0x1c00)),
            ];
            let mut all = vec![];
            for ecx in [u32::MAX, 0, 1, 2, 0x8000_0000] {
                for esi in [u32::MAX, 1, 2, 4] {
                    for group in [3, 9] {
                        let regs = Regs { ecx, esi, ..base };
                        all.push(case(regs, words.clone(), [group, 0, 0, 0], 0));
                    }
                }
            }
            all
        }
        0x184000 => {
            let mut all = vec![];
            for eax in [u32::MAX, 0, 33] {
                for ecx in [u32::MAX, 0, 2] {
                    for word in [0u32, u32::MAX] {
                        let words = (0..0x900).map(|i| (at(0x8000 + 4 * i), word)).collect();
                        all.push(case(Regs { eax, ecx, ..base }, words, [0; 4], 0));
                    }
                }
            }
            all
        }
        0x185a30 => [0, 4].map(|engine| plain(vec![(at(0xc0c), engine)])).into(),
        0x224260 | 0x224d40 => vec![case(base, vec![], [3, 0, 0, 0], 0)],
        0x175c10 | 0x175c70 | 0x17b870 | 0x17b8a0 | 0x0c3a80 => vec![plain(vec![])],
        _ => vec![
            plain(vec![]),
            case(eax(0xffff_fff0), vec![], [9, 8, 7, 6], 0),
        ],
    }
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
fn each_effect_query_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x63_0000, 0);
    let data = ram.bytes[DATA as usize..][..DATA_LEN].to_vec();
    let mut mem = Guest::new();
    mem.map_zeroed(0x0b_0000, 0x1c_0000, Permissions::RX)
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
    let stubs: BTreeSet<_> = targets().filter(|&t| t != NEAREST_ANCESTOR).collect();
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
        // The string fills also run with DF set.
        let directions: &[u32] = match s.entry {
            0x175ee0 | 0x183ec0 | 0x185a70 | 0x222a10 => &[0, 0x400],
            _ => &[0],
        };
        let runs = directions
            .iter()
            .flat_map(|&df| cases(s.entry).into_iter().map(move |case| (df, case)));
        for (number, (df, case)) in runs.enumerate() {
            let label = format!("{:#x} case {number}", s.entry);
            // The same start in both memories.
            ram.bytes[DATA as usize..][..DATA_LEN].copy_from_slice(&data);
            ram.bytes[ARENA as usize..][..0x2_0000].fill(0);
            // Definitions read by the accessors: patterned words.
            for i in 0..0x400u32 {
                let word = i.wrapping_mul(0x0101_0307) ^ 0x8000_1280;
                ram.load(at(0x4000 + 4 * i), &word.to_le_bytes());
            }
            let mut words = vec![(at(0x48), at(0x4000))];
            words.extend(world());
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
            }
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                eax: case.regs.eax,
                ecx: case.regs.ecx,
                edx: case.regs.edx,
                esi: case.regs.esi,
                ebx: 0x5555_5555,
                edi: 0x7777_7777,
                ebp: 0x8888_8888,
                eflags: df | if number % 2 == 0 { 0xad7 } else { 2 },
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            loop {
                let step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 20_000)
                    .unwrap_or_else(|e| panic!("{label}: {e:?}"));
                if step == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                let called = lifted::cpu::from_interp(&oracle);
                let target = called.eip;
                // Recursion and inner returns run on in the original.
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
            }
            let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, s.entry);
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
