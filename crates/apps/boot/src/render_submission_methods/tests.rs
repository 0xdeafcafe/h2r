use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[test]
fn the_sites_are_ordered_and_resume_inside_their_bodies() {
    assert_eq!(SITES.len(), 31);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3989);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in SITES {
        for &pc in s.pcs {
            assert!(s.entry < pc && pc < s.entry + s.len as u32, "{pc:#x}");
        }
    }
}

/// The palette pointer is a physical address read through its mirror, which
/// the fixture does not map.
#[test]
fn a_palette_entry_is_read_through_the_physical_mirror() {
    let mut mem = Guest::new();
    for page in [0x48_4000, 0x50_9000, 0x8000_1000, 0x62_f000] {
        mem.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
    }
    mem.set_u32(0x50_93ac, 3).unwrap();
    mem.set_u32(0x48_4de0, 0x1000).unwrap();
    mem.set_u32(0x8000_1008, 0x1234_5678).unwrap();
    mem.set_u32(0x62_f800, HARNESS_EXIT).unwrap();
    let mut cpu = CpuAbi {
        ecx: 1,
        edx: 0x102,
        esp: 0x62_f800,
        ..CpuAbi::default()
    };
    rasterizer::hack_palette(&mut cpu, &mut mem).unwrap();
    assert_eq!(
        (cpu.eax, cpu.ecx, cpu.edx, cpu.esp),
        (0x1234_5678, 0x8000_1000, 2, 0x62_f804)
    );
}

/// Globals and `.rdata`, copied from the image.
const DATA: u32 = 0x40_0000;
const DATA_LEN: usize = 0x16_0000;
/// Every table and object the routines touch.
const ARENA: u32 = 0x61_0000;
const ARENA_LEN: usize = 0x1_0000;
const SP: u32 = 0x62_f000;
/// The stack window compared, from `SP - 0x200`.
const STACK_LEN: usize = 0x300;

const fn a(offset: u32) -> u32 {
    ARENA + offset
}

const fn f(value: f32) -> u32 {
    value.to_bits()
}

/// The tag data of tags 1 and 2.
const TAG1: u32 = a(0x1000);
const TAG2: u32 = a(0x1400);
/// Light datum `i`, of 0x110 bytes.
const fn light(i: u32) -> u32 {
    a(0x3000) + i * 0x110
}

#[derive(Clone)]
struct Case {
    regs: CpuAbi,
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What each stubbed call returns in EAX; the last one repeats.
    answers: Vec<u32>,
    /// The type a geometry callee writes.
    kind: u32,
}

fn case() -> Case {
    Case {
        regs: CpuAbi {
            eax: 1,
            ecx: a(0x700),
            edx: a(0x700),
            ebx: 1,
            esi: a(0x800),
            edi: a(0x900),
            ebp: 0x8888_8888,
            ..CpuAbi::default()
        },
        words: vec![],
        args: vec![1, 2, 3, 4, 5],
        answers: vec![0],
        kind: 0,
    }
}

/// The tables every case starts from.
fn world() -> Vec<(u32, u32)> {
    let mut words = vec![
        (0x4e_3b44, a(0x100)),
        (a(0x118), TAG1),
        (a(0x128), TAG2),
        (0x4e_030c, a(0x2000)),
        (a(0x2024), 0x110),
        (a(0x2038), 3),
        (a(0x2044), light(0)),
        (a(0x2048), a(0x2100)),
        (a(0x2100), 0b101),
        (light(0), 1),
        (light(0) + 4, 1),
        (light(0) + 8, u32::MAX),
        (light(0) + 0x4c, u32::MAX),
        (light(0) + 0x58, 1),
        (light(1) + 4, 1),
        (light(2), 2),
        (light(2) + 4, 1),
        (light(2) + 0x4c, 7),
        (light(2) + 0x58, 9),
        (0x4e_0350, a(0x2200)),
        (a(0x22e8), 3),
        (a(0x22ec), a(0x5000)),
        (a(0x22f0), 2),
        (a(0x22f4), a(0x5800)),
        (a(0x5000), 0x0003_ffff),
        (a(0x506c), 0x0003_0000),
        (a(0x50d8), 0x0003_0005),
        (a(0x5804), 9),
        (0x4e_0300, a(0x2600)),
        (a(0x2644), a(0x2700)),
        (a(0x2714), a(0x900)),
        (0x4e_0308, 5),
        (0x4e_0310, a(0x6000)),
        (0x4e_0314, a(0x2440)),
        (0x4e_0318, a(0x2400)),
        (0x51_07e8, a(0x2480)),
        (0x4e_6948, a(0x2500)),
        (0x48_5a80, a(0x2800)),
        (a(0x2864), 0x77),
        (a(0x286c), 2),
        (0x4e_6488, 10),
        (0x40_7488, a(0x8000)),
        (0x46_8788, a(0x2900)),
        (a(0x2900), f(1.0)),
        (a(0x2904), f(2.0)),
        (a(0x2908), f(3.0)),
    ];
    // A pattern for the vectors and records the routines copy.
    for i in 0..0x20u32 {
        words.push((a(0x900) + 0x18 + 4 * i, 0x100 + i));
        words.push((light(1) + 0x18 + 4 * i, 0x200 + i));
    }
    words
}

/// A two-level pass table whose every level spans two entries from zero.
fn pass_tables() -> Vec<(u32, u32)> {
    let span = 2 << 9;
    vec![
        (a(0xa0c), a(0xb00)),
        (a(0xb1c), 2),
        (a(0xb20), a(0xc00)),
        (a(0xb28), a(0xd00)),
        (a(0xb30), a(0xd40)),
        (a(0xb38), a(0xd80)),
        (a(0xc00), 1),
        (a(0xc04), span),
        (a(0xd00), span | span << 16),
        (a(0xd40), span | span << 16),
    ]
}

fn cases(entry: u32) -> Vec<Case> {
    let with = |edit: &dyn Fn(&mut Case)| {
        let mut c = case();
        edit(&mut c);
        c
    };
    match entry {
        0x012310 => [(5, 0, 0), (5, 0, 1), (20, 1, 0), (20, 0, 0)]
            .map(|(age, loaded, answer)| {
                with(&|c| {
                    c.regs.eax = a(0x900);
                    c.answers = vec![answer];
                    c.words = vec![(a(0x970), age), (a(0x950), loaded)];
                })
            })
            .into(),
        0x014280 => [(5, 0), (6, u32::MAX), (6, 3)]
            .map(|(frame, low)| {
                with(&|c| {
                    c.regs.ecx = a(0x900);
                    c.words = vec![(a(0x904), frame), (0x55_e6b8, 5), (0x48_5ab0, low)];
                })
            })
            .into(),
        0x0142f0 => [0xa, 2, 0].map(|mode| with(&|c| c.regs.eax = mode)).into(),
        0x014390 => [0, a(0x900)]
            .map(|bitmap| {
                with(&|c| {
                    (c.regs.edi, c.regs.esi) = (bitmap, 2);
                    c.words = vec![(a(0x904), 0x0040_fff0)];
                })
            })
            .into(),
        0x014480 | 0x0144f0 | 0x014560 => {
            let mut all = vec![];
            for handle in [1, u32::MAX] {
                for frames in [0, 3] {
                    for frame in [5, 0xfffe] {
                        for answers in [vec![a(0x900), 1, 0], vec![a(0x900), 0], vec![0]] {
                            for sequence in [1, 9] {
                                all.push(with(&|c| {
                                    c.regs.eax = handle;
                                    c.answers = answers.clone();
                                    c.args = match entry {
                                        0x014480 => vec![7, frame],
                                        0x0144f0 => vec![7, frame, f(0.5)],
                                        _ => vec![1, 7, frame],
                                    };
                                    c.words =
                                        vec![(TAG1 + 0x44, frames), (a(0x908), sequence << 16)];
                                }));
                            }
                        }
                    }
                }
            }
            all
        }
        0x015180 => [0, 0x1234].map(|v| with(&|c| c.regs.edx = v)).into(),
        0x015680 => [0, 1, 2, 3, 0xffff]
            .map(|mode| with(&|c| c.regs.eax = mode))
            .into(),
        0x0152a0 => [u32::MAX, 1]
            .map(|node| {
                with(&|c| {
                    (c.regs.esi, c.regs.ecx) = (node, 0x100);
                    c.words = vec![(0x48_7c24, 0x0002_0001)];
                })
            })
            .into(),
        0x015cd0 => [u32::MAX, 3, 9]
            .map(|index| {
                with(&|c| {
                    c.regs.ecx = index;
                    c.words = vec![(0x50_93ac, 3)];
                })
            })
            .into(),
        0x016ae0 => [2.5, -2.5, -3.0, 0.0, f32::NAN, 1e20]
            .map(|x| with(&|c| c.args = vec![f(x)]))
            .into(),
        0x016f60 => [0, 2]
            .map(|count| {
                with(&|c| {
                    c.regs.esi = a(0x4000);
                    c.args = vec![a(0xe00)];
                    c.words = vec![
                        (a(0x400c), a(0xa00)),
                        (a(0xa08), a(0xb00)),
                        (a(0x4010), a(0xc00)),
                        (a(0xc24), a(0xd00)),
                        (a(0xd00), 0),
                        (a(0xd04), 0x0100_0001),
                        (a(0xb00), 5),
                        (a(0xb04), 3),
                        (a(0xb08), 7),
                        (a(0xb0c), u32::MAX),
                        (a(0xe00), count << 9),
                    ];
                })
            })
            .into(),
        0x017420 | 0x0174d0 => [
            [0, 0, 0, 0],
            [2, 0, 0, 0],
            [0, 1, 0, 0],
            [1, 0, 0, 0],
            [0, 0, 2, 0],
            [0, 0, 0, 2],
            [0, 0, 1, 1],
        ]
        .map(|[pass, bit, third, fourth]| {
            with(&|c| {
                (c.regs.eax, c.regs.ecx) = (pass, bit);
                c.words = pass_tables();
                if entry == 0x017420 {
                    c.regs.ebx = fourth;
                    c.args = vec![a(0xa00), third];
                } else {
                    (c.regs.esi, c.regs.edi) = (third, fourth);
                    c.args = vec![a(0xa00)];
                }
            })
        })
        .into(),
        0x0189a0 => [0, 2]
            .map(|count| {
                with(&|c| {
                    c.regs.edx = a(0xa00);
                    c.args = vec![a(0xe00)];
                    c.words = vec![
                        (a(0xa20), a(0xa40)),
                        (a(0xa5c), a(0x4000)),
                        (a(0xe00), count << 9),
                    ];
                    for i in 0..12 {
                        c.words.push((a(0x4000) + 4 * i, 0x89ab_cdef ^ i));
                    }
                })
            })
            .into(),
        0x018e80 => [0, 0b1010, 0x8000_0001]
            .map(|dirty| {
                with(&|c| {
                    c.regs.esi = a(0x4000);
                    c.words = vec![(a(0x5734), dirty)];
                })
            })
            .into(),
        0x019be0 => [0, 2]
            .map(|count| {
                with(&|c| {
                    c.args = vec![a(0x4000), a(0xe00)];
                    c.words = vec![
                        (a(0x4020), a(0xa00)),
                        (a(0xa3c), a(0xb00)),
                        (a(0xb00), 0x0100_2035),
                        (a(0xb04), 0x0200_0002),
                        (a(0xe00), count << 9),
                    ];
                })
            })
            .into(),
        0x01bd50 => [(0, 0), (5, 5), (5, 0), (0, 5)]
            .map(|(mode, current)| {
                with(&|c| {
                    c.regs.eax = mode;
                    c.words = (0..0x20)
                        .map(|i| (0x48_5060 + 4 * i, 1 << i))
                        .chain([(0x48_5a58, current), (0x48_5b78, 0x100)])
                        .collect();
                })
            })
            .into(),
        0x01be50 => vec![with(&|c| {
            c.words = (0..0x20).map(|i| (0x48_5060 + 4 * i, 3 << i)).collect();
        })],
        0x01c0d0 => {
            let mut all = vec![with(&|c| c.regs.eax = u32::MAX)];
            all.push(with(&|c| c.words = vec![(TAG1 + 4, u32::MAX)]));
            for (flag, stage) in [(0, 0xf), (1, 0xf), (1, 3)] {
                for (first, second) in [(u32::MAX, u32::MAX), (4, u32::MAX), (u32::MAX, 4), (4, 4)]
                {
                    for answer in [stage, 99] {
                        all.push(with(&|c| {
                            c.regs.edi = stage;
                            c.answers = vec![answer];
                            c.words = vec![
                                (TAG1 + 4, 2),
                                (TAG2 + 0xc, flag << 16),
                                (TAG2 + 0x44, first),
                                (TAG2 + 0x50, second),
                                (0x48_58b4, first),
                                (0x48_58b8, 0x4321),
                            ];
                        }));
                    }
                }
            }
            all
        }
        0x0c0040 | 0x0c01c0 => vec![case()],
        0x0c0230 => {
            let mut all = vec![];
            for mode in [0, 4, 5] {
                for (flags, filter, kind) in [(0, 0, 0), (1, u32::MAX, 0), (1, 3, 2), (0, 0, 2)] {
                    for handle in [u32::MAX, 0x0001_0001] {
                        all.push(with(&|c| {
                            c.args = vec![1, 0x11, 0x22, 0x33, 0x44];
                            c.answers = vec![handle, 0];
                            c.words = vec![
                                (a(0x2508), mode),
                                (TAG1, flags),
                                (TAG1 + 0x94, filter),
                                (TAG1 + 0xa4, kind),
                            ];
                        }));
                    }
                }
            }
            all
        }
        0x0c09c0 => [0, 4, 5]
            .iter()
            .flat_map(|&mode| [0, 3].map(|count| (mode, count)))
            .map(|(mode, count)| {
                with(&|c| {
                    c.regs.eax = mode;
                    c.words = vec![(a(0x22e8), count)];
                })
            })
            .collect(),
        0x0c1670 => [0, 0x40, 0xc0]
            .map(|flags| {
                with(&|c| {
                    c.args = vec![1];
                    c.words = vec![(a(0x904), flags)];
                })
            })
            .into(),
        0x0c1930 => [0, 2, 0xffff]
            .map(|kind| {
                with(&|c| {
                    (c.regs.eax, c.regs.edx) = (a(0x900), a(0xa00));
                    c.words = vec![(a(0x904), kind)];
                })
            })
            .into(),
        0x0c1980 => [(0, 0.0), (0, 2.0), (0, f32::NAN), (2, 1.0)]
            .map(|(kind, length)| {
                with(&|c| {
                    (c.regs.esi, c.regs.edx, c.regs.ebx) = (a(0x900), a(0xa00), a(0xb00));
                    c.words = vec![
                        (a(0x93c), kind),
                        (a(0x968), f(1.5)),
                        (a(0xb18), f(4.0)),
                        (a(0xb1c), f(length)),
                    ];
                })
            })
            .into(),
        0x0c19f0 => {
            let mut all = vec![];
            for (index, bits) in [(u32::MAX, 0), (0, 0), (0, 1)] {
                for kind in 0..4 {
                    all.push(with(&|c| {
                        c.kind = kind;
                        c.words = vec![(light(1) + 8, index), (a(0x503c), bits << 16)];
                    }));
                }
            }
            all
        }
        0x0c2c50 => [(0, 0), (1, 0), (1, 1)]
            .map(|(kind, answer)| {
                with(&|c| {
                    c.kind = kind;
                    c.answers = vec![0, answer];
                })
            })
            .into(),
        0x0c38e0 => [
            (0xffff, vec![0]),
            (0x280, vec![0]),
            (3, vec![u32::MAX]),
            (3, vec![0, 1, u32::MAX]),
            (4, vec![1, u32::MAX]),
        ]
        .map(|(name, answers)| {
            with(&|c| {
                c.regs.ebx = name;
                c.answers = answers.clone();
                c.words = vec![(light(1) + 8, 0), (a(0x5000), 0x0003_ffff)];
            })
        })
        .into(),
        _ => panic!("no case for {entry:#x}"),
    }
}

/// The stack bytes a stubbed callee pops.
fn pops(target: u32) -> u32 {
    match target {
        0x0176a0 | 0x017550 | 0x3f5b20 | 0x3f7330 | 0x0c0c80 | 0x0c35a0 => 4,
        0x017960 | 0x017b60 | 0x018560 | 0x01b2c0 | 0x0c3260 => 8,
        0x012ce00 | 0x0352e0 | 0x014bc0 => 8,
        0x0c0520 => 0xc,
        0x1df080 => 0x10,
        0x016610 => 0x18,
        _ => 0,
    }
}

/// The dwords a callee leaves behind.
fn outputs(target: u32, cpu: &CpuAbi, kind: u32) -> Vec<(u32, u32)> {
    match target {
        0x0c1930 | 0x0c1980 | 0x0c19f0 => vec![(cpu.edi, kind)],
        _ => vec![],
    }
}

fn effect(target: u32, c: &mut CpuAbi, answer: u32) {
    c.eax = answer;
    c.ecx = 0x4444;
    // The datum allocator preserves EDX, which its caller reads back.
    if target != 0x16b840 {
        c.edx = 0xdead;
    }
    c.eflags = 0xad7;
}

struct Boundary {
    target: u32,
    cpu: CpuAbi,
    memory: Vec<u8>,
    answer: u32,
    writes: Vec<(u32, u32)>,
}

const REGIONS: [(u32, usize); 4] = [
    (0, 0x1000),
    (DATA, DATA_LEN),
    (ARENA, ARENA_LEN),
    (SP - 0x200, STACK_LEN),
];

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_render_submission_routine_matches_the_original_at_every_call_and_return() {
    let _retail = sim_objects::object_names::at(sim_objects::limits::ObjectLimits::RETAIL.names);
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(ARENA..0x63_0000);
    let data = ram.bytes[DATA as usize..][..DATA_LEN].to_vec();
    for s in SITES {
        // One site a runtime, so its callees that are entries can be stubbed.
        let mut mem = Guest::new();
        // A null bitmap from the stub at 0x14525 still has its sequence
        // read at +0xa. Give both sides the oracle's zero page.
        mem.map_zeroed(0, 0x1000, Permissions::RW).unwrap();
        mem.write_bytes(0, &ram.bytes[..0x1000], 1).unwrap();
        mem.protect(0, Permissions::READ).unwrap();
        mem.map_zeroed(0x1_0000, DATA - 0x1_0000, Permissions::RW)
            .unwrap();
        mem.protect(0x1_0000, Permissions::RX).unwrap();
        mem.map_zeroed(DATA, DATA_LEN as u32, Permissions::RW)
            .unwrap();
        mem.map_zeroed(ARENA, 0x2_0000, Permissions::RW).unwrap();
        let roots = [Root {
            entry: s.entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let expected: Arc<Mutex<VecDeque<Boundary>>> = Arc::default();
        for &target in s.targets {
            let expected = expected.clone();
            rt.edit_dispatch(|d| {
                d.register_override(target, "test callee", move |c, ctx, _| {
                    let b = expected.lock().unwrap().pop_front().expect("extra call");
                    assert_eq!(b.target, target);
                    assert_eq!(c, &b.cpu, "{target:#x}");
                    let mut m = ctx.memory();
                    crate::callback_abi::check_snapshot(&REGIONS, &m, &b.memory, &format!("call {target:#x}"));
                    for (address, value) in b.writes {
                        m.set_u32(address, value)?;
                    }
                    effect(target, c, b.answer);
                    m.ret(c, pops(target))
                });
            });
        }
        for (number, case) in cases(s.entry).into_iter().enumerate() {
            let label = format!("{:#x} case {number}", s.entry);
            // The same start in both memories.
            ram.bytes[DATA as usize..][..DATA_LEN].copy_from_slice(&data);
            ram.bytes[ARENA as usize..][..0x2_0000].fill(0);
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
            }
            let mut cpu = case.regs.clone();
            cpu.eip = s.entry;
            cpu.esp = SP;
            cpu.eflags = if number % 2 == 0 { 0xad7 } else { 2 };
            for x in &mut cpu.xmm {
                *x = [0x55; 16];
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut segments = 0;
            loop {
                segments += 1;
                assert!(segments <= 64, "{label}: no return");
                // The pixel shader setter tail-jumps to the device on
                // both paths. Observe that boundary before running its stub.
                let step = lifted::code::segment_with_tails(
                    &mut code,
                    &mut oracle,
                    &mut ram,
                    20_000,
                    &|target| s.targets.contains(&target),
                )
                .unwrap_or_else(|e| panic!("{label}: {e:?}"));
                if step == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                let called = lifted::cpu::from_interp(&oracle);
                let target = called.eip;
                if !s.targets.contains(&target) || step == TransferAbi::ret(target) {
                    continue;
                }
                let resume =
                    u32::from_le_bytes(ram.bytes[called.esp as usize..][..4].try_into().unwrap());
                let memory = crate::callback_abi::snapshot(&REGIONS, &ram.bytes);
                let writes = outputs(target, &called, case.kind);
                for &(address, value) in &writes {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                let answer = case.answers[(segments - 1).min(case.answers.len() - 1)];
                let mut back = called.clone();
                effect(target, &mut back, answer);
                back.eip = resume;
                back.esp += 4 + pops(target);
                oracle = lifted::cpu::to_interp(&back);
                expected.lock().unwrap().push_back(Boundary {
                    target,
                    cpu: called,
                    memory,
                    answer,
                    writes,
                });
                // A tail call returns straight to the harness.
                if resume == HARNESS_EXIT {
                    break;
                }
            }
            let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}, {:?}", ctx.event(result.event_id)
            );
            assert!(expected.lock().unwrap().is_empty(), "{label}: missing call");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{label}");
            let mem = rt.memory();
            for (base, len) in REGIONS {
                crate::callback_abi::assert_memory(&mem, base, &ram.bytes[base as usize..][..len], &label);
            }
        }
    }
}
