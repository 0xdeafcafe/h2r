use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

/// Globals and `.rdata`, copied from the image.
const DATA: u32 = 0x40_0000;
const DATA_LEN: usize = 0xf_0000;
/// Pages with a switch's tables.
const TABLES: [u32; 3] = [0x1_7000, 0x3_4000, 0x3_5000];
const ARENA: u32 = 0x61_0000;
const ARENA_LEN: usize = 0x2_0000;
const SP: u32 = 0x62_f000;
/// The context every submission routine works on.
const CTX: u32 = a(0x1000);

const fn a(offset: u32) -> u32 {
    ARENA + offset
}

const fn f(value: f32) -> u32 {
    value.to_bits()
}

#[test]
fn the_sites_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(SITES.len(), 13);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3744);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in SITES {
        for &pc in s.pcs {
            assert!(s.entry < pc && pc < s.entry + s.len as u32, "{pc:#x}");
        }
        assert!(crate::render_submission_methods::entries().all(|e| e != s.entry));
    }
}

#[derive(Clone)]
struct Case {
    regs: CpuAbi,
    args: Vec<u32>,
    words: Vec<(u32, u32)>,
    /// What each stubbed call returns in EAX; the last one repeats.
    answers: Vec<u32>,
    /// The single a stubbed call returns in XMM0 or writes out.
    value: u32,
}

fn case() -> Case {
    Case {
        regs: CpuAbi {
            eax: 1,
            ecx: a(0x200),
            edx: a(0x300),
            ebx: CTX,
            esi: CTX,
            edi: CTX,
            ebp: 0x8888_8888,
            ..CpuAbi::default()
        },
        args: vec![a(0x3000), 2, 3, 4],
        words: vec![],
        answers: vec![0],
        value: f(0.5),
    }
}

/// `count` entries from `start` of a pass's packed range.
const fn span(start: u32, count: u32) -> u32 {
    start | count << 9
}

/// The tables the three volatile submissions walk.
fn pass_tables() -> Vec<(u32, u32)> {
    let mut words = vec![
        (CTX + 0xc, a(0x3100)),
        (a(0x3140), a(0x3500)),
        (a(0x3148), a(0x3400)),
        (a(0x3150), a(0x3300)),
        (a(0x3158), a(0x3200)),
        (a(0x3000), span(0, 3)),
        // Spans of two, none and one parameter.
        (a(0x3300), span(0, 2) | span(2, 0) << 16),
        (a(0x3304), span(2, 1)),
        // Parameter index and destination register per entry.
        (a(0x3400), 0x0001_0000),
        (a(0x3404), 0x0002_0001),
        (a(0x3408), 0x0003_0002),
    ];
    for record in 0..3u32 {
        let base = a(0x3500) + record * 20;
        words.extend([
            (base, record),
            (base + 4, 0x100 + record),
            (base + 8, 0x200 + record),
            (base + 0xc, 1),
            (base + 0x10, a(0x3800) + record * 0x10),
        ]);
    }
    // Ranges: two interpolated, one kept raw.
    for (record, flags) in [(0, 0), (1, 0xf000), (2, 0)] {
        let base = a(0x3800) + record * 0x10;
        words.extend([(base, flags), (base + 4, f(2.0)), (base + 8, f(10.0))]);
    }
    words
}

const VALUES: [f32; 4] = [-1.0, 0.5, 2.0, f32::NAN];

fn cases(entry: u32) -> Vec<Case> {
    let with = |edit: &dyn Fn(&mut Case)| {
        let mut c = case();
        edit(&mut c);
        c
    };
    match entry {
        0x01_7000 => [0, 22]
            .map(|count| {
                with(&|c| {
                    c.regs.eax = CTX;
                    c.words = vec![
                        (CTX + 0xc, a(0x3100)),
                        (a(0x3118), a(0x3600)),
                        (CTX + 0x10, a(0x3200)),
                        (a(0x3224), a(0x3400)),
                        (a(0x3000), span(0, count)),
                    ];
                    // Every switch arm, in both banks, and one past the last.
                    for i in 0..count {
                        let word = i % 16 | (i & 1) << 4 | i << 5 | (i % 4) << 24;
                        c.words.push((a(0x3400) + 4 * i, word));
                    }
                    c.words
                        .extend((0..16).map(|i| (a(0x3600) + 4 * i, 0x4000 + i)));
                })
            })
            .into(),
        0x01_7550 => {
            let mut all = vec![with(&|c| c.words = vec![(a(0x3000), 0)])];
            for value in VALUES {
                all.push(with(&|c| {
                    c.value = f(value);
                    c.words = pass_tables();
                    // Pass entries: an outer row and a span index.
                    c.words.extend([
                        (a(0x3200), 0x0000_0000),
                        (a(0x3204), 0x0100_0001),
                        (a(0x3208), 0x0200_0002),
                    ]);
                }));
            }
            all
        }
        0x01_76a0 => {
            let mut all = vec![with(&|c| c.words = vec![(a(0x3000), 0)])];
            for value in VALUES {
                for (count, selected) in [(0, 0), (1, 0xffff), (1, 1), (1, 2)] {
                    all.push(with(&|c| {
                        c.value = f(value);
                        c.answers = vec![0x1122_3344];
                        c.words = pass_tables();
                        c.words.extend([
                            (a(0x3000), span(0, 4)),
                            (CTX + 0x20, a(0x3900)),
                            (a(0x3924), a(0x3a00)),
                            (CTX + 0x24, a(0x3b00)),
                            // The pass's `+0xf6` span.
                            (a(0x3bf4), span(0, count) << 16),
                            (
                                CTX + 0x300 + 4 * selected.min(2),
                                5 * u32::from(selected == 2),
                            ),
                            (CTX + 0x1520, 0x0000_0201),
                        ]);
                        // Both masks and both banks: `bx` bits 6-9 and 10.
                        for (i, entry) in [0x0200, 0x0600, 0x0041, 0x0441].iter().enumerate() {
                            let i = i as u32;
                            let word = entry | (0x19 + i) << 16 | (i % 3) << 24;
                            c.words.push((a(0x3200) + 4 * i, word));
                        }
                        for i in 0..8 {
                            c.words.push((a(0x3a00) + 4 * i, selected));
                        }
                    }));
                }
            }
            all
        }
        0x01_7960 => {
            let mut all = vec![with(&|c| c.args = vec![CTX, a(0x3010)])];
            for value in VALUES {
                for (pointer, count) in [(0, 0), (a(0x3c00), 0), (a(0x3c00), 2)] {
                    all.push(with(&|c| {
                        c.value = f(value);
                        c.args = vec![CTX, a(0x3000)];
                        c.words = pass_tables();
                        c.words.push((a(0x3000), span(0, 4)));
                        // Scalar, scalar raw, vector and bitmap constants.
                        for (i, kind) in [0, 2, 4, 9].iter().enumerate() {
                            let i = i as u32;
                            let word = i | (i & 1) << 4 | kind << 5 | (i % 3) << 24;
                            c.words.push((a(0x3200) + 4 * i, word));
                        }
                        c.words.extend([
                            // Span heads index one parameter each.
                            (a(0x3300), span(0, 1) | span(1, 1) << 16),
                            (a(0x3528 + 0xc), count),
                            (a(0x3528 + 0x10), pointer),
                        ]);
                    }));
                }
            }
            all
        }
        0x01_8d70 => {
            let mut all = vec![];
            for mask in [0, 8, 0b1001, 1 << 31] {
                for room in [0, 0x1000] {
                    all.push(with(&|c| {
                        c.answers = vec![a(0x3400)];
                        c.words = vec![
                            (CTX + 0x1730, mask),
                            (0x40_7488, a(0x3000)),
                            (0x40_8648, 0x100),
                            (a(0x3000), a(0x3100)),
                            (a(0x3004), a(0x3100) + room),
                        ];
                        for i in 0..0x80 {
                            c.words.push((CTX + 0x1530 + 4 * i, 0x500 + i));
                        }
                    }));
                }
            }
            all
        }
        0x01_ae70 => [
            [0, 0, 0, 0, 0],
            [1, 0, 0, 0, 0],
            [0, 0x8000_0001, 0, 0, 0],
            [0, 0, 6, 0, 0],
            [0, 0, 0, 0x10, 0],
            [0, 0, 0, 0, 0x8000_0002],
            [3, 1, 5, 9, 0x11],
        ]
        .map(|masks| {
            with(&|c| {
                c.answers = vec![7];
                c.words = vec![(CTX + 0x14, a(0x3000)), (a(0x3000), 0x4444_2222)];
                for (i, mask) in masks.into_iter().enumerate() {
                    let i = i as u32;
                    c.words.push((CTX + 0x30 + 4 * i, mask));
                    c.words.push((CTX + 0x44 + 4 * i, u32::MAX));
                }
            })
        })
        .into(),
        0x01_ba00 => {
            let mut all = vec![];
            for (passes, final_flag, register) in
                [(0, 0, 0xffff), (2, 0, 0xffff), (2, 1, 0xffff), (2, 1, 2)]
            {
                all.push(with(&|c| {
                    c.words = vec![
                        (CTX + 0x20, a(0x3000)),
                        (a(0x3024), a(0x3100)),
                        (a(0x302c), a(0x3200)),
                        (a(0x3034), a(0x3400)),
                        (CTX + 0x24, a(0x3600)),
                        (a(0x36de), 0x1111),
                        (a(0x36e2), 0x2222),
                        (a(0x36e6), 0x3333),
                        (a(0x36f4), span(0, passes) << 16),
                        (CTX + 0x308, 1),
                        (a(0x3100), register),
                        (a(0x3104), register | 1 << 16),
                    ];
                    // Records of six bytes: a flag, then a span of inputs.
                    for i in 0..3u32 {
                        let base = a(0x3200) + 6 * i;
                        c.words.push((base + 2, final_flag | span(i, 2) << 16));
                    }
                    c.words
                        .extend((0..0x40).map(|i| (a(0x3400) + 4 * i, 0x7000 + i)));
                }));
            }
            all
        }
        0x01_c620 => {
            let mut all = vec![];
            for slot in [0, 2] {
                for (buffer, offset, stride) in [(5, 6, 7), (1, 6, 7), (5, 1, 7), (5, 6, 1)] {
                    for declaration in [8, 9] {
                        all.push(with(&|c| {
                            c.regs.eax = 5;
                            c.regs.ecx = CTX;
                            c.regs.edi = 6;
                            c.args = vec![7, declaration];
                            c.words = vec![
                                (CTX + 0x2d0, slot),
                                (CTX + 0x214 + 12 * slot, buffer),
                                (CTX + 0x218 + 12 * slot, stride),
                                (CTX + 4 * (3 * slot + 0x84), offset),
                                (CTX + 0xcc + 4 * slot, 8),
                            ];
                        }));
                    }
                }
            }
            all
        }
        0x01_c6b0 => vec![with(&|c| c.regs.edx = CTX)],
        0x02_24f0 => [
            0,
            0xb,
            0xc,
            0x15,
            0x16,
            0x1b,
            0x1c,
            0x1d,
            0x1e,
            0x1f,
            u32::MAX,
        ]
        .map(|state| {
            with(&|c| {
                c.regs.eax = 2;
                c.regs.ecx = 0x55;
                c.regs.edx = state;
            })
        })
        .into(),
        0x03_3670 => {
            let mut all = vec![with(&|c| c.answers = vec![0])];
            // The object's kind, its parent and the parent's kind.
            for (kind, parent, parent_kind) in [(0, 0, 0), (1, u32::MAX, 0), (1, 1, 0), (1, 1, 1)] {
                for amount in [-1.0, 0.5, 2.0, f32::NAN] {
                    all.push(with(&|c| {
                        c.regs.eax = 0;
                        c.answers = vec![a(0x3000)];
                        c.words = vec![
                            (0x4e_0300, a(0x3800)),
                            (a(0x3844), a(0x3900)),
                            (a(0x3908), a(0x3000)),
                            (a(0x3914), a(0x3400)),
                            (a(0x30a8), kind << 16),
                            (a(0x3014), parent),
                            (a(0x34a8), parent_kind << 16),
                            (a(0x3414), u32::MAX),
                            (a(0x32b0), f(amount)),
                            (a(0x36b0), f(amount)),
                        ];
                    }));
                }
            }
            all
        }
        0x03_4060 => {
            let mut all = vec![];
            for kind in 0..8 {
                for (flags, cap, arg) in [(0, 2, 0x2000), (0, 2, 0), (0, 0, 0x2000), (2, 2, 0x2000)]
                {
                    all.push(with(&|c| {
                        c.regs.eax = kind;
                        c.args = vec![arg];
                        c.words = vec![
                            (0x48_58c4, a(0x3000)),
                            (a(0x3000), flags),
                            (a(0x3080), 0x8001),
                            (a(0x3088), 0x7ffe_0000),
                            (0x4b_a014, cap),
                            (0x48_5a2c, 11),
                            (0x48_5a64, 12),
                            (0x48_5a68, 13),
                        ];
                    }));
                }
            }
            all
        }
        0x03_5510 => (0..19).map(|layer| with(&|c| c.regs.eax = layer)).collect(),
        _ => panic!("no case for {entry:#x}"),
    }
}

/// The stack bytes a stubbed callee pops.
fn pops(target: u32) -> u32 {
    match target {
        0x01_b580 => 0xc,
        0x01_b230 | 0x3f_5e30 => 8,
        0x3f_aae0 | 0x03_4060 | 0x3f_5d20 | 0x0b_adc0 | 0x13_bc00 | 0x01_b790 => 4,
        _ => 0,
    }
}

/// The words a callee leaves behind.
fn outputs(target: u32, cpu: &CpuAbi, ram: &[u8], value: u32) -> Vec<(u32, u32)> {
    match target {
        // Four singles at the third argument.
        0x01_b580 => {
            let at = cpu.esp as usize + 0xc;
            let out = u32::from_le_bytes(ram[at..at + 4].try_into().unwrap());
            (0..4).map(|i| (out + 4 * i, value)).collect()
        }
        0x13_1bb0 => (0..3).map(|i| (cpu.eax + 4 * i, value + i)).collect(),
        _ => vec![],
    }
}

fn effect(c: &mut CpuAbi, answer: u32, value: u32) {
    c.eax = answer;
    c.ecx = 0x4444;
    c.edx = 0xdead;
    c.eflags = 0xad7;
    c.xmm[0] = u128::from(value).to_le_bytes();
}

struct Boundary {
    target: u32,
    cpu: CpuAbi,
    memory: Vec<u8>,
    answer: u32,
    value: u32,
    writes: Vec<(u32, u32)>,
}

const REGIONS: [(u32, usize); 2] = [(DATA, DATA_LEN), (ARENA, ARENA_LEN)];

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_pipeline_routine_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(ARENA..0x70_0000);
    let data = ram.bytes[DATA as usize..][..DATA_LEN].to_vec();
    for s in SITES {
        // One site a runtime, so its callees that are sites can be stubbed.
        let mut mem = Guest::new();
        // The runner checks execute permission at every call and resume.
        let mut pages = BTreeSet::from(TABLES);
        pages.extend(s.targets.iter().chain(s.pcs).map(|pc| pc & !0xfff));
        pages.insert(s.entry & !0xfff);
        for page in pages {
            mem.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
            mem.write_bytes(page, &ram.bytes[page as usize..][..0x1000], 1)
                .unwrap();
            mem.protect(page, Permissions::RX).unwrap();
        }
        mem.map_zeroed(DATA, DATA_LEN as u32, Permissions::RW)
            .unwrap();
        mem.map_zeroed(ARENA, ARENA_LEN as u32, Permissions::RW)
            .unwrap();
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
                    effect(c, b.answer, b.value);
                    m.ret(c, pops(target))
                });
            });
        }
        let mut reached = BTreeSet::new();
        for (number, case) in cases(s.entry).into_iter().enumerate() {
            let label = format!("{:#x} case {number}", s.entry);
            // The same start in both memories.
            ram.bytes[DATA as usize..][..DATA_LEN].copy_from_slice(&data);
            ram.bytes[ARENA as usize..][..ARENA_LEN].fill(0);
            let mut words = case.words.clone();
            words.push((SP, HARNESS_EXIT));
            for (i, arg) in case.args.iter().enumerate() {
                words.push((SP + 4 + 4 * i as u32, *arg));
            }
            for (address, value) in words {
                assert!(ram.load(address, &value.to_le_bytes()));
            }
            {
                let mut m = rt.memory();
                for (base, len) in REGIONS {
                    m.write_bytes(base, &ram.bytes[base as usize..][..len], 1)
                        .unwrap();
                }
            }
            let mut cpu = case.regs.clone();
            cpu.eip = s.entry;
            cpu.esp = SP;
            // Every other case starts with DF and the status flags set.
            cpu.eflags = if number % 2 == 0 { 0xcd7 } else { 2 };
            for x in &mut cpu.xmm {
                *x = [0x55; 16];
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut segments = 0;
            let mut calls = 0;
            loop {
                segments += 1;
                assert!(segments <= 256, "{label}: no return");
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
                reached.insert(resume);
                let memory = crate::callback_abi::snapshot(&REGIONS, &ram.bytes);
                let writes = outputs(target, &called, &ram.bytes, case.value);
                for &(address, value) in &writes {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                let answer = case.answers[calls.min(case.answers.len() - 1)];
                calls += 1;
                let mut back = called.clone();
                effect(&mut back, answer, case.value);
                back.eip = resume;
                back.esp += 4 + pops(target);
                oracle = lifted::cpu::to_interp(&back);
                expected.lock().unwrap().push_back(Boundary {
                    target,
                    cpu: called,
                    memory,
                    answer,
                    value: case.value,
                    writes,
                });
            }
            let result = Runner { max_transfers: 256 }.run(&mut cpu, &mut ctx, s.entry);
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
        // Every call site is taken by some case.
        let wanted: BTreeSet<u32> = s.pcs.iter().copied().collect();
        assert_eq!(reached, wanted, "{:#x} call sites", s.entry);
    }
}
