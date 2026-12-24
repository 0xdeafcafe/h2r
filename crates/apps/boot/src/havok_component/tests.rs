use std::sync::{Arc, Mutex};

use super::*;
use lifted::code::Original;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const SP: u32 = 0x61f000;
/// The scratch data and stack, the image's globals the bodies read and the
/// page holding the shape group tables.
const DATA: std::ops::Range<u32> = 0x610000..0x620000;
const GLOBALS: std::ops::Range<u32> = 0x460000..0x520000;
const TABLES: u32 = 0x1d6000;
/// The entries, resumes and callees: the runner only enters executable pages.
/// The tables' page is also written, and the last range holds the virtuals.
const CODE: &[(u32, u32, Permissions)] = &[
    (0x160000, TABLES - 0x160000, Permissions::RX),
    (TABLES, 0x1000, Permissions::RWX),
    (TABLES + 0x1000, 0x320000 - TABLES - 0x1000, Permissions::RX),
    (DESTROY, 0x1000, Permissions::RX),
];

const OBJECT: u32 = 0x615000;
const DEFINITION: u32 = 0x616000;
const COMPONENT: u32 = 0x613000;
const BODIES: u32 = 0x617000;
const BODY: u32 = 0x618000;
const MOTION: u32 = 0x619000;
const ARGS: u32 = 0x61a000;
const REGIONS: u32 = 0x61b000;
const VTABLE: u32 = 0x61c000;
const SHAPE: u32 = 0x61d000;
const NODES: u32 = 0x61e000;

/// Stand-ins for the virtual methods, by vtable offset.
const DESTROY: u32 = 0x700000;
const METHOD_14: u32 = 0x700014;
const METHOD_18: u32 = 0x700018;
const METHOD_4C: u32 = 0x70004c;
const METHOD_50: u32 = 0x700050;
const METHOD_60: u32 = 0x700060;

/// Every callee and the argument bytes it pops.
const CALLEES: &[(u32, u32)] = &[
    (0x16b840, 0),
    (0x16ba40, 0),
    (0x182aa0, 4),
    (0x1c3770, 8),
    (0x1cefb0, 4),
    (0x1cf2b0, 4),
    (0x1cf330, 4),
    (0x1cf3b0, 4),
    (0x1cf950, 0),
    (0x1cf9f0, 0),
    (0x1d0c20, 4),
    (0x1d0dd0, 4),
    (0x1d0e50, 4),
    (0x1d1910, 0),
    (0x1d5940, 16),
    (0x1d6d00, 28),
    (0x1d7400, 12),
    (0x1d77d0, 8),
    (0x1d86d0, 16),
    (0x2274f0, 4),
    (0x279740, 0),
    (0x2d9160, 0),
    (0x2d91d0, 0),
    (0x30bc40, 4),
    (0x30bc60, 0),
    (0x3123a0, 8),
    (0x312530, 8),
    (0x314580, 8),
    (0x314710, 4),
    (DESTROY, 4),
    (METHOD_14, 0),
    (METHOD_18, 0),
    (METHOD_4C, 4),
    (METHOD_50, 4),
    (METHOD_60, 8),
];

/// One object with its tag and one component with two rigid bodies.
const WORLD: &[(u32, u32)] = &[
    (OBJECTS, 0x611000),
    (0x611044, 0x612000),
    (0x612008, OBJECT),
    (COMPONENTS, 0x611100),
    (0x611144, COMPONENT),
    (COMPONENT + 0x70, BODIES),
    (COMPONENT + 0x74, 2),
    (COMPONENT + 0x78, 8),
    (BODIES + 0x40, BODY),
    (BODIES + 0x60 + 0x40, BODY),
    (BODY + 0x3c, MOTION),
    (BODY + 0x44, 0x618800),
    (MOTION, VTABLE),
    (SHAPE, VTABLE),
    (VTABLE, DESTROY),
    (VTABLE + 0x14, METHOD_14),
    (VTABLE + 0x18, METHOD_18),
    (VTABLE + 0x4c, METHOD_4C),
    (VTABLE + 0x50, METHOD_50),
    (VTABLE + 0x60, METHOD_60),
    (TAGS, 0x614000),
    (OBJECT, 1),
    (0x614018, DEFINITION),
    (ACTIVE_COUNT, 0x611300),
    (0x611300, 7),
    (ZERO_VECTOR, 0x611400),
    (0x611400, 11),
    (0x611404, 12),
    (0x611408, 13),
    (ZERO_TRANSLATION, 0x611500),
    (0x611500, 21),
    (0x611504, 22),
    (0x611508, 23),
    (0x47f06c, 0),
    (0x51ec00, 0x611600),
    (0x611644, REGIONS),
    (0x51ebfc, 0x611700),
    (0x611744, REGIONS + 0x800),
];

#[derive(Default)]
struct Case {
    entry: u32,
    /// `eax`, `ecx`, `edx`, `ebx`, `esi`, `edi`.
    registers: [u32; 6],
    /// Words over [`WORLD`].
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What each call returns in turn; the last repeats.
    answers: Vec<u32>,
}

fn case(
    entry: u32,
    registers: [u32; 6],
    words: &[(u32, u32)],
    args: &[u32],
    answers: &[u32],
) -> Case {
    Case {
        entry,
        registers,
        words: words.to_vec(),
        args: args.to_vec(),
        answers: answers.to_vec(),
    }
}

fn regs(eax: u32, ecx: u32, edx: u32, ebx: u32, esi: u32, edi: u32) -> [u32; 6] {
    [eax, ecx, edx, ebx, esi, edi]
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    // Property arrays: the wanted key second, missing or in an empty list.
    for (getter, setter, key) in [
        (0x1cf280, 0x1cf2b0, 0x2001),
        (0x1cf300, 0x1cf330, 0x2002),
        (0x1cf380, 0x1cf3b0, 0x2003),
    ] {
        for (count, found) in [(0, key), (2, key), (2, 9), (u32::MAX, key)] {
            let words = [
                (ARGS + 0x30, ARGS + 0x40),
                (ARGS + 0x34, count),
                (ARGS + 0x40, 5),
                (ARGS + 0x48, found),
                (ARGS + 0x4c, 77),
            ];
            let args: &[u32] = if getter == 0x1cf380 { &[ARGS] } else { &[] };
            out.push(case(getter, regs(1, ARGS, 2, 3, 4, 5), &words, args, &[]));
            out.push(case(setter, regs(1, 2, 3, 4, ARGS, 5), &words, &[88], &[0]));
        }
    }
    for kind in [0, 1, 9] {
        for (flying, seat, state) in [(0, 0, 0), (1, 0, 0), (1, u32::MAX, 0), (1, u32::MAX, 2)] {
            out.push(case(
                0x1cf8b0,
                regs(0, 1, 2, 3, ARGS + 0x100, ARGS + 0x200),
                &[
                    (0x612000, kind << 24),
                    (DEFINITION + 0x1ec, flying << 19),
                    (OBJECT + 0x248, seat),
                    (OBJECT + 0x134, state),
                    (ARGS + 0x23c, 0x3f80_0000),
                    (ARGS + 0x240, 42),
                ],
                &[],
                &[],
            ));
        }
    }
    for marked in [0, 1] {
        out.push(case(
            0x1cf0b0,
            regs(0, 1, 0x611100, 3, 4, 5),
            &[(OBJECT + 0xc0, marked)],
            &[],
            &[0],
        ));
        out.push(case(
            0x1cf220,
            regs(1, 2, 3, 0, 4, 5),
            &[(OBJECT + 0xc0, marked)],
            &[],
            &[0],
        ));
    }
    for bits in [0, 1, 2, 5] {
        out.push(case(
            0x1cec80,
            regs(1, 2, 3, 4, 5, 6),
            &[(0x611138, 3), (0x611148, ARGS), (ARGS, bits), (0x611124, 2)],
            &[],
            &[0],
        ));
    }
    for (count, capacity) in [(1, 4), (1, 0x8000_0001), (0, 0)] {
        out.push(case(
            0x1d0150,
            regs(0x1111_1111, 0x2222_2222, COMPONENT, 3, 4, 5),
            &[
                (COMPONENT + 0x7c, NODES),
                (COMPONENT + 0x80, count),
                (COMPONENT + 0x84, capacity),
            ],
            &[0xaaaa_1234, 0xbbbb_5678, 0x9abc],
            &[0],
        ));
    }
    for answer in [0, 6, 7] {
        for (count, capacity) in [(1, 4), (1, 1), (0, 4)] {
            out.push(case(
                0x1d0080,
                regs(BODY, 1, 2, 3, 4, 5),
                &[
                    (COMPONENT + 0x70, if count == 0 { 0 } else { BODIES }),
                    (COMPONENT + 0x74, count),
                    (COMPONENT + 0x78, capacity),
                    (OBJECT + 0xb4, 55),
                ],
                &[COMPONENT, 61, 62, 63],
                &[answer],
            ));
        }
        out.push(case(
            0x1d0c00,
            regs(1, COMPONENT, 2, 3, 4, 5),
            &[],
            &[],
            &[answer],
        ));
    }
    out.push(case(
        0x1d1230,
        regs(1, COMPONENT, 2, 3, 4, 5),
        &[(BODY + 0xc, 0x1234)],
        &[],
        &[0],
    ));
    for (count, key) in [(0, 0), (2, 0x2002), (2, 9)] {
        out.push(case(
            0x1d1820,
            regs(ARGS, 1, 2, 3, ARGS + 0x400, 5),
            &[
                (ARGS + 0x30, ARGS + 0x40),
                (ARGS + 0x34, count),
                (ARGS + 0x40, 5),
                (ARGS + 0x48, key),
                (ARGS + 0x4c, 77),
            ],
            &[91],
            &[0],
        ));
    }
    for answer in [0, 1] {
        out.push(case(
            0x1d18c0,
            regs(1, ARGS + 0x500, 2, 3, 4, 5),
            &[],
            &[ARGS + 0x600, ARGS + 0x604],
            &[answer],
        ));
    }
    for (bodies, mask, node) in [(2, 2, 1), (2, 0, 1), (2, 2, 0xff), (2, 2, 0x40), (0, 0, 0)] {
        out.push(case(
            0x1d1b60,
            regs(1, 2, 3, 4, 5, COMPONENT),
            &[
                (COMPONENT + 0x74, bodies),
                (BODIES + 0x48, ARGS + 0x80),
                (BODIES + 0x4c, 1),
                (BODIES + 0x60 + 0x48, ARGS + 0x80),
                (BODIES + 0x60 + 0x4c, 1),
                (ARGS, mask),
                (ARGS + 0x80, node),
            ],
            &[ARGS],
            &[0],
        ));
    }
    for flags in [
        0, 0x4000, 0x8_4000, 0x18_4000, 0x10_2000, 0x2000, 0x6000, 0x10_0000,
    ] {
        out.push(case(
            0x1d2460,
            regs(1, ARGS, 2, 3, 4, 5),
            &[(ARGS + 4, flags), (ARGS + 8, 99)],
            &[],
            &[0],
        ));
    }
    for (parent, answer, value, key) in [
        (0, 0x18, 0, 0),
        (0, 0, 0, 0),
        (0, 0, 5, 0),
        (0, 0, NODES, 0xff),
        (0, 0, NODES, 1),
        (ARGS + 0x80, 0, 5, 0),
    ] {
        out.push(case(
            0x1d4880,
            regs(1, COMPONENT, 2, 3, 4, 5),
            &[
                (ARGS + 0xc, parent),
                (ARGS, SHAPE),
                (ARGS + 0x18, 1),
                (ARGS + 0x20, 1),
                (ARGS + 0x98, 1),
                (ARGS + 0xa0, 1),
                (SHAPE + 8, value),
                (NODES + 0x1c, key << 16),
            ],
            &[7, ARGS],
            &[answer],
        ));
    }
    for (region, answers) in [(0, vec![0, 1]), (0, vec![0]), (u32::MAX, vec![0])] {
        out.push(case(
            0x1d5460,
            regs(ARGS, 9, 2, 3, 4, 5),
            &[
                (ARGS + 0x20, region),
                (REGIONS, 2 << 16),
                (REGIONS + 4, 0),
                (REGIONS + 8, 1),
            ],
            &[33],
            &answers,
        ));
    }
    for count in [0, 1, 2, 0xff] {
        out.push(case(
            0x1d56a0,
            regs(1, 2, 3, 4, COMPONENT, 5),
            &[(OBJECT + 0x12c, 0x80)],
            &[],
            &[count],
        ));
    }
    for (kind, shape) in [
        (0, 0),
        (0, 6),
        (1, 0),
        (7, 6),
        (7, 0),
        (11, 0),
        (0, 7),
        (1, 7),
    ] {
        for size in [0, 1, 3, 5, 9] {
            out.push(case(
                0x1d69d0,
                regs(ARGS, 1, 2, 3, 4, shape),
                &[
                    (ARGS + 8, 0),
                    (0x612000, kind << 24),
                    (ARGS + 0x148, ARGS + 0x180),
                    (ARGS + 0x1bc, NODES),
                    (NODES + 0xa8, 8),
                    (OBJECT + 0x108, 4 << 16),
                ],
                &[ARGS + 0x100, size],
                &[],
            ));
        }
    }
    for (count, first, second) in [
        (0, 0, 0),
        (1, 0xffff, 0),
        (1, 3, 0),
        (2, 3, 1),
        (2, 1, 0xffff),
    ] {
        out.push(case(
            0x1d6ad0,
            regs(1, COMPONENT, 2, 3, 4, ARGS),
            &[
                (ARGS + 0x48, ARGS + 0x80),
                (ARGS + 0xbc, NODES),
                (COMPONENT + 4, 0x200),
                (COMPONENT + 0x74, count),
                (BODIES + 0x48, ARGS + 0x200),
                (BODIES + 0x4c, 1),
                (BODIES + 0x60 + 0x48, ARGS + 0x204),
                (BODIES + 0x60 + 0x4c, 1),
                (ARGS + 0x200, 0),
                (ARGS + 0x204, 1),
                (NODES, first),
                (NODES + 0x90, second),
            ],
            &[],
            &[0],
        ));
    }
    for kind in [0, 3] {
        out.push(case(
            0x1d6ca0,
            regs(1, 2, 3, 4, COMPONENT, 5),
            &[(OBJECT + 0x17c, kind)],
            &[],
            &[0],
        ));
    }
    for (enabled, answers, references) in [
        (0, vec![0], 2),
        (1, vec![7], 2),
        (1, vec![0, 6], 2),
        (1, vec![0, 0, 44, 0], 2),
        (1, vec![0, 0, 44, 1], 1),
        (1, vec![0, 0, 44, 0], 1),
    ] {
        out.push(case(
            0x1d7300,
            regs(1, 2, 3, 4, 5, ARGS),
            &[
                (0x47f06c, enabled << 24),
                (ARGS + 0x3c, SHAPE),
                (ARGS + 0xc, SHAPE + 0x100),
                (SHAPE + 0x100, VTABLE),
                (SHAPE + 0x104, references << 16),
            ],
            &[ARGS + 0x100, 66],
            &answers,
        ));
    }
    for (count, default) in [(0, 0), (3, 1), (6, 0)] {
        out.push(case(
            0x1d86d0,
            regs(1, 2, 3, 4, 5, ARGS + 0x800),
            &[(ARGS + 0x80, 0x4433_2211), (ARGS + 0x84, 0x8877_6655)],
            &[0x99, ARGS + 0x80, count, default],
            &[0],
        ));
    }
    for (new, old, references, kept) in [
        (0, 0, 0, 0),
        (SHAPE + 0x200, 0, 0, 0),
        (SHAPE + 0x200, SHAPE, 2, 0),
        (SHAPE + 0x200, SHAPE, 1, 1),
        (0, SHAPE, 1, 0),
    ] {
        out.push(case(
            0x1d8df0,
            regs(1, ARGS, 2, 3, 4, 5),
            &[(ARGS + 0x54, old), (SHAPE + 4, references << 16)],
            &[new],
            &[kept],
        ));
    }
    for (active, world, fixed, island) in [(1, 1, 0, 0), (0, 0, 1, 1), (0, 1, 1, 0), (0, 1, 0, 0)] {
        let words = [
            (BODY + 0x44, world),
            (BODY + 0x40, fixed),
            (BODY + 8, island),
        ];
        let answers = [active, 0];
        out.push(case(
            0x1d8e40,
            regs(1, BODY, 2, 3, 4, 5),
            &words,
            &[81],
            &answers,
        ));
        out.push(case(
            0x1d8e80,
            regs(1, 2, 3, 4, BODY, 5),
            &words,
            &[81],
            &answers,
        ));
        out.push(case(
            0x1d8ec0,
            regs(1, 2, 3, 4, BODY, 5),
            &words,
            &[81, 82],
            &answers,
        ));
    }
    out
}

/// What a callee sees: registers, defined flags and `xmm0`.
type Seen = (u32, [u32; 8], u32, u32, [u8; 16]);

fn seen(target: u32, c: &CpuAbi) -> Seen {
    (
        target,
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        c.eflags & c.eflags_defined,
        c.eflags_defined,
        c.xmm[0],
    )
}

/// The stand-in callee: the answer in `eax`, the volatile registers spoilt.
/// Returns the byte to store for the two callees that answer through their
/// first argument.
fn callee(target: u32, answer: u32, first: u32, cpu: &mut CpuAbi) -> Option<(u32, u8)> {
    cpu.eax = answer;
    cpu.ecx = 0xdddd;
    // `0x1cf0b0` reads through `edx` after this one.
    if target != 0x16b840 {
        cpu.edx = 0xeeee;
    }
    cpu.eflags = 0x246;
    if target == 0x30bc40 || target == 0x314580 {
        cpu.eax = first;
        return Some((first, answer as u8));
    }
    None
}

fn answer(answers: &[u32], call: usize) -> u32 {
    answers
        .get(call)
        .or(answers.last())
        .copied()
        .unwrap_or_default()
}

#[test]
fn sites_are_in_address_order_and_their_callees_are_kept() {
    assert_eq!(SITES.len(), 30);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    assert!(TARGETS.windows(2).all(|p| p[0] < p[1]));
    for t in TARGETS {
        assert!(CALLEES.iter().any(|c| c.0 == *t), "{t:#x}");
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_havok_component_site_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code: Original = image.original();
    let mut pristine = image.ram.clone();
    if pristine.bytes.len() < DATA.end as usize {
        pristine.bytes.resize(DATA.end as usize, 0);
    }
    let tables = image.xbe.bytes_at(SHAPE_GROUP_TARGETS, 32).unwrap();
    for case in cases() {
        let label = format!(
            "{:#x} {:x?} {:x?} {:x?} {:x?}",
            case.entry, case.registers, case.words, case.args, case.answers
        );
        let mut ram = pristine.clone();
        let mut mem = Guest::new();
        for (start, len) in [
            (GLOBALS.start, GLOBALS.end - GLOBALS.start),
            (DATA.start, DATA.end - DATA.start),
        ] {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        for &(start, len, permissions) in CODE {
            mem.map_zeroed(start, len, permissions).unwrap();
        }
        for (i, &b) in tables.iter().enumerate() {
            mem.write(SHAPE_GROUP_TARGETS + i as u32, [b]).unwrap();
        }
        assert!(ram.load(DATA.start, &vec![0; (DATA.end - DATA.start) as usize]));
        let args = case
            .args
            .iter()
            .enumerate()
            .map(|(i, &v)| (SP + 4 + 4 * i as u32, v));
        for (a, value) in WORLD
            .iter()
            .copied()
            .chain(case.words.iter().copied())
            .chain([(SP, HARNESS_EXIT)])
            .chain(args)
        {
            mem.set_u32(a, value).unwrap();
            assert!(ram.load(a, &value.to_le_bytes()));
        }

        let mut dispatch = Dispatch::default();
        let root = Root {
            entry: case.entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<Seen>::new()));
        for &(target, pop) in CALLEES.iter().filter(|c| c.0 != case.entry) {
            let (calls, answers) = (calls.clone(), case.answers.clone());
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut m = ctx.memory();
                let mut calls = calls.lock().unwrap();
                let value = answer(&answers, calls.len());
                calls.push(seen(target, c));
                let first = m.u32(c.esp.wrapping_add(4)).unwrap();
                if let Some((a, b)) = callee(target, value, first, c) {
                    m.write(a, [b]).unwrap();
                }
                m.ret(c, pop)
            });
        }

        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let [eax, ecx, edx, ebx, esi, edi] = case.registers;
        let mut cpu = CpuAbi {
            eip: case.entry,
            esp: SP,
            eax,
            ecx,
            edx,
            ebx,
            ebp: 0x6666,
            esi,
            edi,
            eflags: 0xad7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };

        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_calls = Vec::new();
        loop {
            let step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 4000)
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            if step == TransferAbi::ret(HARNESS_EXIT) {
                break;
            }
            let mut c = lifted::cpu::from_interp(&oracle);
            let target = c.eip;
            // A transfer inside the body, such as the jump table's.
            let Some(&(_, pop)) = CALLEES.iter().find(|x| x.0 == target && x.0 != case.entry)
            else {
                continue;
            };
            let value = answer(&case.answers, expected_calls.len());
            expected_calls.push(seen(target, &c));
            let word = |a: u32| {
                u32::from_le_bytes(ram.bytes[a as usize..a as usize + 4].try_into().unwrap())
            };
            let (first, back) = (word(c.esp.wrapping_add(4)), word(c.esp));
            if let Some((a, b)) = callee(target, value, first, &mut c) {
                assert!(ram.load(a, &[b]));
            }
            // The callee's `ret`.
            c.eip = back;
            c.esp = c.esp.wrapping_add(4 + pop);
            oracle = lifted::cpu::to_interp(&c);
        }

        let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{label}: {result:?}"
        );
        assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        let m = rt.memory();
        for range in [DATA, ACTIVE_COUNT..ACTIVE_COUNT + 4] {
            for a in range.step_by(4) {
                let original =
                    u32::from_le_bytes(ram.bytes[a as usize..a as usize + 4].try_into().unwrap());
                assert_eq!(m.u32(a).unwrap(), original, "{label} at {a:#x}");
            }
        }
    }
}
