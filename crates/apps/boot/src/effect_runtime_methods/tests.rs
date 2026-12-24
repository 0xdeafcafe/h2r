use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

#[test]
fn the_sites_are_ordered_and_callees_are_listed() {
    assert_eq!(SITES.len(), 19);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    // The entries other routines here call.
    let targets: BTreeSet<_> = targets().collect();
    let both: Vec<_> = entries().filter(|e| targets.contains(e)).collect();
    assert_eq!(both, [0x17aec0, 0x227600, 0x227640, 0x2276d0]);
    for s in SITES {
        for &pc in s.pcs {
            assert!(s.entry < pc && pc < s.entry + s.len as u32, "{pc:#x}");
        }
    }
}

#[test]
fn inc_and_dec_keep_the_carry() {
    let mut cpu = CpuAbi {
        eflags: 1,
        eflags_defined: 0,
        ..CpuAbi::default()
    };
    assert_eq!(dec(&mut cpu, 1), 0);
    assert_eq!(cpu.eflags & 0x41, 0x41);
    assert_eq!(cpu.eflags_defined & CF, 0);
    assert_eq!(inc(&mut cpu, u32::MAX), 0);
    assert_eq!(cpu.eflags & 0x41, 0x41);
    assert_eq!(cpu.eflags_defined & CF, 0);
}

#[test]
fn a_faulting_fill_stops_inside_the_tracer_block() {
    let mut mem = Guest::new();
    mem.map_zeroed(ONE & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(0x61_0000, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(0x62_f000, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        esp: 0x62_f800,
        edx: 0x61_0ff8,
        ..CpuAbi::default()
    };
    assert!(tracer_parameters(&mut cpu, &mut mem).is_err());
    assert_eq!((cpu.edi, cpu.ecx, cpu.esp), (0x61_1000, 0x16, 0x62_f7fc));
}

/// Globals and `.rdata`, copied from the image.
const DATA: u32 = 0x44_0000;
const DATA_LEN: usize = 0x12_0000;
/// Every table and object the routines touch.
const ARENA: u32 = 0x61_0000;
const ARENA_LEN: usize = 0x1_0000;
const SP: u32 = 0x62_f000;
/// The stack window compared, from `SP - 0x200`.
const STACK_LEN: usize = 0x300;

const fn at_(offset: u32) -> u32 {
    ARENA + offset
}

const fn f(value: f32) -> u32 {
    value.to_bits()
}

const ENTRY: u32 = at_(0xb00);
const OUT: u32 = at_(0xe00);
const VECTOR: u32 = at_(0x600);
const OBJECT: u32 = at_(0x3000);
const OTHER_OBJECT: u32 = at_(0x3400);
/// Location record 1, of 0xa0 bytes.
const RECORD: u32 = at_(0x20a0);
const HEADERS: u32 = at_(0x1000);

#[derive(Clone)]
struct Case {
    regs: CpuAbi,
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What a stubbed callee returns in EAX.
    answer: u32,
    /// The first float an inverted transform answers.
    scale: f32,
}

fn case() -> Case {
    Case {
        regs: CpuAbi {
            eax: 1,
            ecx: VECTOR,
            edx: at_(0x700),
            ebx: ENTRY,
            esi: at_(0xa00),
            edi: 0x7777_7777,
            ebp: 0x8888_8888,
            ..CpuAbi::default()
        },
        words: vec![],
        args: vec![1, 2, 3, 4],
        answer: 0,
        scale: 1.0,
    }
}

/// The tables every case starts from.
fn world() -> Vec<(u32, u32)> {
    let mut words = vec![
        (OBJECTS, at_(0x100)),
        (at_(0x144), HEADERS),
        (LOCATIONS, at_(0x200)),
        (at_(0x244), at_(0x2000)),
        (GAME_TIME, at_(0x300)),
        (at_(0x300), 30 << 16),
        (at_(0x308), 1000),
        (0x4687bc, at_(0x400)),
        (0x4687b0, at_(0x410)),
        (0x4687a4, at_(0x420)),
        (0x468710, at_(0x430)),
        // Object 1 is of kind 0 and object 2 of kind 1.
        (HEADERS + 12, 0),
        (HEADERS + 20, OBJECT),
        (HEADERS + 24, 1 << 24),
        (HEADERS + 32, OTHER_OBJECT),
        (RECORD + 8, 1),
        (RECORD + 0xa0 + 8, 2),
        (OBJECT + 0x28, 0x1111),
        (OBJECT + 0x2c, 0x2222),
    ];
    // Patterned floats for every vector read.
    for i in 0..0x40u32 {
        let value = f((i % 7) as f32 * 0.25 + 0.25);
        words.push((at_(0x400 + 4 * i), value));
        words.push((VECTOR + 4 * i, value));
    }
    words
}

fn cases(entry: u32) -> Vec<Case> {
    let with = |edit: &dyn Fn(&mut Case)| {
        let mut c = case();
        edit(&mut c);
        c
    };
    let words = |list: Vec<(u32, u32)>| with(&|c| c.words = list.clone());
    match entry {
        0x176330 => vec![with(&|c| c.regs.eax = OUT)],
        0x176a50 => [0, 1]
            .map(|kind| {
                with(&|c| {
                    c.regs.edx = OUT;
                    c.args = vec![0x11, 0x22, 0x33, kind];
                })
            })
            .into(),
        0x178020 => (0..4)
            .flat_map(|mode| [0, 0x41].map(|answer| (mode, answer)))
            .map(|(mode, answer)| {
                with(&|c| {
                    c.regs.eax = mode;
                    c.answer = answer;
                })
            })
            .collect(),
        0x178240 => [
            (0, 0),
            (VECTOR, 0),
            (0, VECTOR + 0x10),
            (VECTOR, VECTOR + 0x10),
        ]
        .map(|(point, direction)| {
            with(&|c| {
                c.regs.eax = OUT;
                c.regs.ecx = point;
                c.regs.edx = direction;
                c.args = vec![f(2.0)];
            })
        })
        .into(),
        0x17aec0 | 0x17af30 => [(0xffff, 1), (3, 1), (0x8003, u32::MAX), (0x8003, 1)]
            .iter()
            .flat_map(|&(node, remote)| [0u32, 1].map(|al| (node, remote, al)))
            .map(|(node, remote, al)| {
                with(&|c| {
                    c.words = vec![
                        (at_(0x848), 1),
                        (at_(0x858), remote),
                        (OBJECT + 0x114, 0x200 << 16),
                        (OBJECT + 0x200, 0xaaaa),
                        (OBJECT + 0x29c, 0xbbbb),
                        (OBJECT + 0x9ac, 0xcccc),
                    ];
                    c.regs.edx = at_(0x800);
                    c.regs.ecx = OUT;
                    c.regs.eax = if entry == 0x17aec0 { node } else { al };
                    c.args = vec![node];
                    c.answer = VECTOR;
                })
            })
            .collect(),
        0x227390 => [
            (u32::MAX, u32::MAX),
            (3, 7),
            (3, u32::MAX),
            (0x8000_0001, u32::MAX),
        ]
        .map(|(top, first)| {
            words(vec![
                (STACK_TOP, top),
                (STACK, first),
                (STACK + 4, u32::MAX),
                (STACK + 8, u32::MAX),
                (STACK + 12, u32::MAX),
            ])
        })
        .into(),
        0x2274f0 => {
            let mut all = vec![];
            for (answer, byte) in [(0, 1), (1, 0), (1, 1)] {
                for offset in [0.0f32, 0.3, 100.0] {
                    for facing in [1.0f32, -1.0] {
                        all.push(with(&|c| {
                            c.answer = answer;
                            c.args = vec![byte];
                            c.words = vec![
                                (at_(0xa04), 0x1234),
                                (at_(0xa1c), f(offset)),
                                (at_(0xa28), f(facing)),
                                (at_(0xa2c), f(facing)),
                                (at_(0xa30), f(facing)),
                                (ENTRY + 0x5c, f(1.0)),
                                (ENTRY + 0x60, f(1.0)),
                                (ENTRY + 0x64, f(1.0)),
                            ];
                        }));
                    }
                }
            }
            all
        }
        0x227600 => [[1, 2, 1, 2], [1, 2, 2, 1], [1, 2, 3, 4], [1, 2, 1, 3]]
            .map(|args| with(&|c| c.args = args.to_vec()))
            .into(),
        0x227640 => {
            let mut all = vec![];
            for clustered in [0, 1] {
                for al in [0, 1] {
                    for [a2, a3, a4, a5] in [[1, 2, 1, 2], [1, 2, 2, 1], [1, 2, 3, 4], [1, 2, 4, 1]]
                    {
                        for (edx, edi, ecx) in [(9, 5, 5), (6, 9, 6), (6, 5, 5)] {
                            for (answer, tail) in [(0, 0), (1, 0), (1, 1), (1, 2)] {
                                all.push(with(&|c| {
                                    c.regs.edx = edx;
                                    c.regs.edi = edi;
                                    c.regs.ecx = ecx;
                                    c.answer = answer;
                                    let left = u32::from(tail == 1);
                                    let right = u32::from(tail == 2);
                                    c.args =
                                        vec![9, a2, a3, a4, a5, right, 0, clustered, al, left, 0];
                                }));
                            }
                        }
                    }
                }
            }
            all
        }
        0x2276d0 => {
            let mut all = vec![];
            for first in [u32::MAX, 1, 2] {
                for second in [u32::MAX, 1, 2] {
                    for (a, b) in [(0, 0), (0x800, 0), (0, 0x800), (0x800, 0x800)] {
                        all.push(with(&|c| {
                            c.regs.eax = first;
                            c.args = vec![second];
                            c.words = vec![(RECORD + 4, a), (RECORD + 0xa4, b)];
                        }));
                    }
                }
            }
            all
        }
        0x227810 => [-1.0f32, 1.0, 0.01]
            .iter()
            .flat_map(|&x| [-1.0f32, 1.0].map(|y| (x, y)))
            .map(|(x, y)| {
                with(&|c| {
                    c.regs.esi = OUT;
                    c.args = vec![at_(0xd00)];
                    c.words = vec![
                        (at_(0xd5c), f(x)),
                        (at_(0xd60), f(0.0)),
                        (at_(0xd64), f(0.0)),
                        (OBJECT + 0x70, f(y)),
                        (OBJECT + 0x74, f(0.0)),
                        (OBJECT + 0x78, f(0.0)),
                        (OBJECT + 0x7c, f(0.5)),
                        (OBJECT + 0x80, f(0.25)),
                        (OBJECT + 0x84, f(0.75)),
                    ];
                })
            })
            .collect(),
        0x227990 => {
            let mut all = vec![];
            let record = |count: u32, byte: u32| {
                vec![
                    (ENTRY + 0x24, 1),
                    (RECORD + 0x18, byte),
                    (RECORD + 0x74, 4),
                    (RECORD + 0x7c, at_(0x4000)),
                    (RECORD + 0x80, count),
                    (RECORD + 0x88, at_(0x4100)),
                    (RECORD + 0x8c, count),
                    (at_(0x4000), 0x0002_0001),
                    (at_(0x400c), 0x0005_0004),
                    (at_(0x4018), 0x0002_0001),
                    (at_(0x4108), 7),
                    (at_(0x4114), 1),
                    (at_(0x4144), 0x0000_0503),
                    (at_(0x4150), 7),
                    (at_(0x415c), u32::MAX),
                    (at_(0x418c), 0x0000_0209),
                    (at_(0x4198), 7),
                    (at_(0x41a4), 1),
                    (at_(0x41d4), 0x0000_8001),
                ]
            };
            // A named sequence, an unnamed fixed sprite and an unnamed range.
            for (sequence, fixed) in [(1, 0), (4, 0), (0xffff, 0), (0xffff, 0xff)] {
                for count in [0, 3] {
                    for byte in [1, 5, 0x80] {
                        all.push(with(&|c| {
                            c.words = record(count, byte);
                            c.words.push((ENTRY + 0x9c, sequence | 2 << 16));
                            c.words.push((ENTRY + 0xc, fixed << 8));
                            c.args = vec![ENTRY, 7, OUT, OUT + 4];
                            c.answer = 3;
                        }));
                    }
                }
            }
            all
        }
        0x2281a0 => {
            let mut all = vec![];
            for kind in [0xffff, 3] {
                for parent in [u32::MAX, 2] {
                    for scale in [1.0, 2.0, f32::NAN] {
                        all.push(with(&|c| {
                            c.regs.eax = ENTRY;
                            c.scale = scale;
                            c.words = vec![
                                (ENTRY + 0x24, 1),
                                (ENTRY + 0x28, parent),
                                (ENTRY + 0x9c, kind),
                                (ENTRY + 0x68, f(1.0)),
                                (ENTRY + 0x6c, f(2.0)),
                                (ENTRY + 0x70, f(3.0)),
                            ];
                        }));
                    }
                }
            }
            all
        }
        0x2283e0 => [(u32::MAX, 1.0f32), (2, 0.5), (2, 4.0)]
            .map(|(second, x)| {
                with(&|c| {
                    c.regs.ecx = second;
                    c.words = vec![
                        (OBJECT + 0x88, f(1.0)),
                        (OBJECT + 0x8c, f(2.0)),
                        (OBJECT + 0x90, f(3.0)),
                        (OTHER_OBJECT + 0x88, f(x)),
                        (OTHER_OBJECT + 0x8c, f(x)),
                        (OTHER_OBJECT + 0x90, f(x)),
                    ];
                })
            })
            .into(),
        0x229430 => {
            let mut all = vec![];
            for held in [0, 1] {
                for stamp in [u32::MAX, 0, 999] {
                    for value in [0.1f32, 0.6, 2.0] {
                        all.push(with(&|c| {
                            c.regs.ecx = ENTRY;
                            c.regs.xmm[0] = u128::from(value.to_bits()).to_le_bytes();
                            c.words = vec![
                                (ENTRY + 0x10, held << 8),
                                (ENTRY + 0x18, f(0.5)),
                                (ENTRY + 0x94, stamp),
                                (ENTRY + 0x98, f(1.0)),
                            ];
                        }));
                    }
                }
            }
            all
        }
        0x22a0e0 => (0..5)
            .map(|set| {
                with(&|c| {
                    c.regs.eax = ENTRY;
                    c.words = (0..4)
                        .map(|i| (ENTRY + 0x30 + 4 * i, if i == set { 1 } else { u32::MAX }))
                        .collect();
                })
            })
            .collect(),
        0x22a440 => vec![with(&|c| {
            c.regs.eax = OUT;
            c.args = vec![f(2.5), 0x5a];
        })],
        0x22a110 => {
            let mut all = vec![];
            for attached in [0, 1] {
                for (count, parent, depth) in [
                    (0, 1, 0),
                    (1, u32::MAX, 0),
                    (1, u32::MAX, 4),
                    (1, 2, 0),
                    (1, 2, 4),
                ] {
                    for answer in [1, 0xffff] {
                        for (kind, fade) in [(3, -1.0f32), (0, 0.5), (0, 2.0)] {
                            all.push(with(&|c| {
                                c.args = vec![ENTRY, OUT, OUT + 0x80];
                                c.answer = answer;
                                c.words = vec![
                                    (ENTRY + 8, count),
                                    (ENTRY + 0xc, attached << 16),
                                    (ENTRY + 0x1c, kind << 8),
                                    (ENTRY + 0x24, 1),
                                    (ENTRY + 0x28, parent),
                                    (ENTRY + 0x48, f(fade)),
                                    (ENTRY + 0x4c, f(fade)),
                                    (ENTRY + 0x68, f(1.0)),
                                    (ENTRY + 0x6c, f(2.0)),
                                    (ENTRY + 0x70, f(3.0)),
                                    (RECORD + 0x1c, depth),
                                    (RECORD + 0x70, at_(0x5000)),
                                    (at_(0x5040), at_(0x5200)),
                                    (at_(0x50a0), at_(0x5200)),
                                    (at_(0x523c), VECTOR),
                                ];
                            }));
                        }
                    }
                }
            }
            all
        }
        _ => unreachable!("{entry:#x}"),
    }
}

/// The stack bytes a stubbed callee pops.
fn pops(target: u32) -> u32 {
    match target {
        PLACEMENT_QUERY | SAME_CLUSTER_AREA | DECAL_PERMUTATION => 4,
        COPY_PLACEMENT => 8,
        APPLY_PLACEMENT | MARKER_POINT => 0xc,
        PLACEMENT_PAIR => 0x10,
        PLACEMENT_MATCH => 0x2c,
        _ => 0,
    }
}

/// The dwords a callee leaves behind, by the register that points at them.
fn outputs(target: u32, cpu: &CpuAbi, scale: f32) -> Vec<(u32, u32)> {
    let (base, count) = match target {
        NODE_MATRIX => (cpu.esi, 13),
        INVERT_TRANSFORM => (cpu.eax, 13),
        MARKER_POINT => (cpu.ebx, 27),
        OBJECT_CENTER => (cpu.esi, 3),
        _ => return vec![],
    };
    (0..count)
        .map(|i| {
            let value = if i == 0 && target == INVERT_TRANSFORM {
                scale
            } else {
                (i % 5) as f32 * 0.5 + 0.5
            };
            (base + 4 * i, f(value))
        })
        .collect()
}

struct Boundary {
    target: u32,
    cpu: CpuAbi,
    memory: Vec<u8>,
    answer: u32,
    writes: Vec<(u32, u32)>,
}

fn effect(c: &mut CpuAbi, answer: u32) {
    c.eax = answer;
    c.ecx = 0x4444;
    c.edx = 0xdead;
    c.eflags = 0xad7;
}

fn snapshot(ram: &[u8]) -> Vec<u8> {
    let mut all = ram[DATA as usize..][..DATA_LEN].to_vec();
    all.extend_from_slice(&ram[ARENA as usize..][..ARENA_LEN]);
    all.extend_from_slice(&ram[(SP - 0x200) as usize..][..STACK_LEN]);
    all
}

fn guest_snapshot(m: &Guest) -> Vec<u8> {
    let mut all = vec![0; DATA_LEN + ARENA_LEN + STACK_LEN];
    let (data, rest) = all.split_at_mut(DATA_LEN);
    let (arena, stack) = rest.split_at_mut(ARENA_LEN);
    m.read_bytes(DATA, data, 1).unwrap();
    m.read_bytes(ARENA, arena, 1).unwrap();
    m.read_bytes(SP - 0x200, stack, 1).unwrap();
    all
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_effect_routine_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(ARENA..0x63_0000);
    let data = ram.bytes[DATA as usize..][..DATA_LEN].to_vec();
    for s in SITES {
        // One site a runtime, so its callees that are entries can be stubbed.
        let mut mem = Guest::new();
        mem.map_zeroed(NORMALIZE & !0xfff, 0x1000, Permissions::RX)
            .unwrap();
        mem.map_zeroed(0x0b_0000, 0x1c_0000, Permissions::RW)
            .unwrap();
        // The mode jump table.
        mem.write_bytes(0x17_8050, &ram.bytes[0x17_8050..0x17_8060], 1)
            .unwrap();
        mem.protect(0x0b_0000, Permissions::RX).unwrap();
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
                    assert!(guest_snapshot(&m) == b.memory, "{target:#x} memory");
                    for (address, value) in b.writes {
                        m.set_u32(address, value)?;
                    }
                    effect(c, b.answer);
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
            for x in &mut cpu.xmm[1..] {
                *x = [0x55; 16];
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut segments = 0;
            loop {
                segments += 1;
                assert!(segments <= 64, "{label}: no return");
                let step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 20_000)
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
                let memory = snapshot(&ram.bytes);
                let writes = outputs(target, &called, case.scale);
                for &(address, value) in &writes {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                let mut back = called.clone();
                effect(&mut back, case.answer);
                back.eip = resume;
                back.esp += 4 + pops(target);
                oracle = lifted::cpu::to_interp(&back);
                expected.lock().unwrap().push_back(Boundary {
                    target,
                    cpu: called,
                    memory,
                    answer: case.answer,
                    writes,
                });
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

// A pending exception stops at FLD. An unmasked precision exception
// stops at FISTP after the successful FLD has updated the x87 record.
#[test]
fn impact_lifetime_faults_before_writing_the_tick_count() {
    for pending in [true, false] {
        let mut mem = Guest::new();
        for page in [ARENA, SP - 0x1000, GAME_TIME & !0xfff, ONE & !0xfff] {
            mem.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
        }
        mem.set_u32(GAME_TIME, ARENA).unwrap();
        mem.set_u32(ARENA + 2, 3).unwrap();
        mem.set_u32(0x45dc5c, f(0.5)).unwrap();
        mem.set_u32(SP - 4, 0x1234_5678).unwrap();
        let mut cpu = CpuAbi {
            eip: 0x229430,
            ecx: ENTRY,
            esp: SP,
            mxcsr: 0x1f80,
            ..CpuAbi::default()
        };
        cpu.x87.control = if pending { 0x037e } else { 0x035f };
        cpu.x87.status = if pending { 0x8081 } else { 0 };
        cpu.x87.tag = 0xffff;
        cpu.x87.instruction_pointer = 0x1111;
        cpu.x87.data_pointer = 0x2222;
        let before = cpu.x87;
        let step = keep_strongest(&mut cpu, &mut mem);
        assert_eq!(cpu.esp, SP - 8);
        assert_eq!(mem.u32(SP - 8).unwrap(), f(1.5));
        assert_eq!(mem.u32(SP - 4).unwrap(), 0x1234_5678);
        assert_eq!(mem.u8(ENTRY + 0x11).unwrap(), 0);
        let mut ctx = ExecCtx::new(Runtime::new(mem, Dispatch::default()), 1);
        let flow = finish(&mut cpu, &mut ctx, step).unwrap();
        if pending {
            assert_eq!(cpu.x87, before);
            assert_eq!(cpu.eip, 0x229467);
            assert_eq!(flow, TransferAbi::fault(flow.event_id));
            assert!(matches!(
                ctx.event(flow.event_id),
                Some(Event::GuestException {
                    pc: 0x229467,
                    saved_eip: 0x229467,
                    exception: runtime::events::GuestException::FpError { status: 0x8081 },
                    ..
                })
            ));
        } else {
            assert_eq!(cpu.x87.instruction_pointer, 0x229467);
            assert_eq!(cpu.x87.data_pointer, SP - 8);
            assert_eq!(cpu.x87.opcode, 0x104);
            assert_eq!(cpu.eip, 0x22946a);
            assert_eq!(flow, TransferAbi::stop(flow.event_id));
            assert!(matches!(
                ctx.event(flow.event_id),
                Some(Event::GeneratedStop {
                    pc: 0x22946a,
                    saved_eip: 0x22946a,
                    reason: runtime::events::StopReason::Unmodelled,
                    ..
                })
            ));
        }
    }
}
