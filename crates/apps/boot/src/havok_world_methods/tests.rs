use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::*;
use lifted::code::Original;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const SP: u32 = 0x61f000;
/// CF, PF, AF, ZF, SF, IF and OF set, DF clear.
const EFLAGS: u32 = 0xad7;
/// The status flags and DF, all compared.
const DEFINED: u32 = 0x8d5 | DF;
/// The scratch data and stack, and the image's globals the bodies read.
const DATA: std::ops::Range<u32> = 0x610000..0x620000;
const GLOBALS: std::ops::Range<u32> = 0x460000..0x520000;
/// The entries, resumes and callees: the runner only enters executable pages.
const CODE: std::ops::Range<u32> = 0x0d0000..0x320000;

const WORLD_OBJECT: u32 = 0x612000;
const HEADER: u32 = 0x613000;
const OBJECT: u32 = 0x614000;
const OTHER: u32 = 0x614800;
const ELEMENTS: u32 = 0x615000;
const SOURCE: u32 = 0x616000;
const CREATED: u32 = 0x616800;
const ISLAND: u32 = 0x617000;
const ENTITIES: u32 = 0x618000;
const PAIR: u32 = 0x619000;
const OUTPUT: u32 = 0x61a000;
const VTABLE: u32 = 0x61c000;

/// Stand-ins for the virtual methods.
const DESTROY: u32 = 0x700000;
const ALLOCATE: u32 = 0x700010;
const FREE: u32 = 0x700014;
const METHOD_0C: u32 = 0x70000c;
const METHOD_28: u32 = 0x700028;

/// Every callee and the argument bytes it pops. The sorts recurse for real.
const CALLEES: &[(u32, u32)] = &[
    (0xdc370, 0),
    (0x279740, 0),
    (0x2d9160, 0),
    (0x2d91d0, 0),
    (0x2d9710, 8),
    (0x2e0020, 8),
    (0x30c420, 4),
    (0x30c4b0, 0),
    (0x30c650, 8),
    (0x30c8e0, 4),
    (0x30d1b0, 0),
    (0x30d2b0, 4),
    (0x30d320, 0),
    (0x30dc30, 4),
    (0x30dce0, 8),
    (0x30df80, 4),
    (0x30e140, 4),
    (0x30e2c0, 4),
    (0x30e3b0, 4),
    (0x30e4b0, 4),
    (0x30f2d0, 4),
    (0x30f6b0, 0),
    (0x30f710, 0),
    (0x30f8d0, 8),
    (0x310900, 8),
    (DESTROY, 4),
    (ALLOCATE, 8),
    (FREE, 12),
    (METHOD_0C, 8),
    (METHOD_28, 4),
];

const WORLD: &[(u32, u32)] = &[
    (MEMORY, 0x611000),
    (0x611000, 0x611100),
    (0x611110, ALLOCATE),
    (0x611114, FREE),
    (VTABLE, DESTROY),
    (VTABLE + 0xc, METHOD_0C),
    (VTABLE + 0x28, METHOD_28),
    (OBJECT, VTABLE),
];

struct Case {
    entry: u32,
    /// `eax`, `ecx`, `edx`, `ebx`, `esi`, `edi`.
    registers: [u32; 6],
    /// Words over [`WORLD`].
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What each call returns in turn; the last repeats.
    answers: Vec<u32>,
    eflags: u32,
}

fn case(entry: u32, words: &[(u32, u32)], args: &[u32], answers: &[u32]) -> Case {
    Case {
        entry,
        registers: [1, WORLD_OBJECT, 3, 4, 5, 6],
        words: words.to_vec(),
        args: args.to_vec(),
        answers: answers.to_vec(),
        eflags: EFLAGS,
    }
}

impl Case {
    fn reverse(mut self) -> Self {
        self.eflags |= DF;
        self
    }

    fn ecx(mut self, ecx: u32) -> Self {
        self.registers[1] = ecx;
        self
    }

    fn ebx(mut self, ebx: u32) -> Self {
        self.registers[3] = ebx;
        self
    }

    fn esi(mut self, esi: u32) -> Self {
        self.registers[4] = esi;
        self
    }

    fn edi(mut self, edi: u32) -> Self {
        self.registers[5] = edi;
        self
    }
}

/// `values` as words from `base`.
fn words(base: u32, values: &[u32]) -> Vec<(u32, u32)> {
    values
        .iter()
        .enumerate()
        .map(|(i, &v)| (base + 4 * i as u32, v))
        .collect()
}

fn sweep_cases(out: &mut Vec<Case>) {
    let ascending: Vec<u32> = (0..40).map(|i| 0x0007_0000 | (i * 2)).collect();
    for length in [4, 40] {
        for key in [0, 5, 6, 39] {
            out.push(case(
                0x2dfec0,
                &words(ELEMENTS, &ascending),
                &[ELEMENTS, ELEMENTS + 4 * length, key],
                &[],
            ));
        }
    }
    for (i, j) in [(1, 3), (0, 7), (5, 7), (6, 8)] {
        let mut setup = words(ELEMENTS, &(100..110).collect::<Vec<_>>());
        setup.extend([(HEADER, ELEMENTS), (HEADER + 4, 8)]);
        out.push(case(0x2dffa0, &setup, &[i, j], &[]).ecx(HEADER));
        out.push(case(0x2dffa0, &setup, &[i, j], &[]).ecx(HEADER).reverse());
    }
    let arrays: [[u16; 8]; 3] = [
        [5, 3, 9, 1, 7, 3, 8, 2],
        [1, 2, 3, 4, 5, 6, 7, 8],
        [9, 8, 7, 7, 7, 3, 2, 1],
    ];
    for keys in arrays {
        let wide: Vec<u32> = keys
            .iter()
            .enumerate()
            .map(|(i, &k)| (i as u32) << 16 | u32::from(k))
            .collect();
        let narrow: Vec<u32> = keys
            .chunks(2)
            .map(|p| u32::from(p[1]) << 16 | u32::from(p[0]))
            .collect();
        for entry in [0x2dff20, 0x2e0250, 0x2e02d0] {
            out.push(case(
                entry,
                &words(ELEMENTS, &wide),
                &[ELEMENTS, 0, 7, 0],
                &[],
            ));
        }
        out.push(case(
            0x2e01c0,
            &words(ELEMENTS, &narrow),
            &[ELEMENTS, 0, 7, 0],
            &[],
        ));
    }
    for (min, max) in [(5, 25), (15, 35), (1, 2), (10, 10)] {
        for capacity in [0x100, 3] {
            let mut setup = words(ELEMENTS, &[0, 0x0001_000a, 0x0002_0014, 0x0003_001e]);
            setup.extend([(HEADER, ELEMENTS), (HEADER + 4, 4), (HEADER + 8, capacity)]);
            out.push(
                case(
                    0x2e0f80,
                    &setup,
                    &[0, 0x42, min, max, OUTPUT, OUTPUT + 4],
                    &[0],
                )
                .ecx(HEADER),
            );
        }
    }
    for (count, capacity) in [(0, 4), (2, 4), (2, 1)] {
        out.push(case(
            0x2e1020,
            &[
                (WORLD_OBJECT + 0x40, SOURCE),
                (WORLD_OBJECT + 0x44, count),
                (OUTPUT, ELEMENTS),
                (OUTPUT + 8, capacity),
            ],
            &[OUTPUT],
            &[0],
        ));
    }
    out.push(case(
        0x2e1090,
        &[(WORLD_OBJECT + 0x40, SOURCE), (OBJECT + 0x100, 3)],
        &[OBJECT + 0x100, OUTPUT],
        &[0],
    ));
    out.push(case(0x2e1830, &[], &[], &[]));
}

fn array_cases(out: &mut Vec<Case>) {
    for delete in [0, 1] {
        out.push(case(0x30c0e0, &[], &[delete], &[0]));
    }
    for (references, kept) in [(2, 0), (1, 0), (1, 1)] {
        out.push(case(
            0x30c1a0,
            &[
                (WORLD_OBJECT + 0x250, OBJECT),
                (OBJECT + 4, references << 16),
            ],
            &[OTHER],
            &[kept],
        ));
        out.push(case(
            0x310900,
            &[
                (WORLD_OBJECT + 0xd0, OBJECT),
                (WORLD_OBJECT + 0xcc, SOURCE),
                (OBJECT + 4, references << 16),
            ],
            &[OTHER, 1],
            &[kept, 0],
        ));
    }
    for flag in [0, 1] {
        out.push(case(
            0x310900,
            &[
                (WORLD_OBJECT + 0xd0, OBJECT),
                (WORLD_OBJECT + 0xcc, SOURCE),
                (OBJECT + 4, 2 << 16),
            ],
            &[0, flag],
            &[CREATED, CREATED, 0],
        ));
    }
    for (entry, array) in [(0x30c3e0, 0x78), (0x30c420, 0xb4), (0x30c470, 0x6c)] {
        for (count, wanted) in [(0, 2), (3, 1), (3, 3), (3, 9)] {
            let mut setup = words(ELEMENTS, &[1, 2, 3]);
            setup.extend([
                (WORLD_OBJECT + array, ELEMENTS),
                (WORLD_OBJECT + array + 4, count),
            ]);
            out.push(case(entry, &setup, &[wanted], &[]));
        }
    }
    for (entry, array) in [
        (0x30cab0, 0x78),
        (0x30caf0, 0xb4),
        (0x30cb30, 0x6c),
        (0x30cc20, 0x108),
    ] {
        for capacity in [4, 0x8000_0001] {
            out.push(case(
                entry,
                &[
                    (WORLD_OBJECT + array, ELEMENTS),
                    (WORLD_OBJECT + array + 4, 1),
                    (WORLD_OBJECT + array + 8, capacity),
                    (OBJECT + 4, 0x000f_0000),
                ],
                &[OBJECT],
                &[0],
            ));
        }
    }
    for entry in [0x30c4b0, 0x30c720, 0x30d1b0, 0x30d280] {
        out.push(case(entry, &[], &[1, 2, 3], &[0]));
    }
    for (state, listening, listener) in [
        (0, 0, 0),
        (1, 0, 0),
        (1, 1, 0),
        (1, 0, OBJECT),
        (1, 1, OBJECT),
    ] {
        out.push(case(
            0x30c500,
            &[
                (WORLD_OBJECT + 0x23c, state << 16),
                (WORLD_OBJECT + 0x240, listening),
                (WORLD_OBJECT + 0x254, listener),
            ],
            &[],
            &[0],
        ));
    }
    for (count, references, kept) in [(0, 1, 0), (3, 4, 0), (3, 2, 0), (3, 2, 1)] {
        let mut setup = words(ELEMENTS, &[OBJECT, OTHER, OBJECT]);
        setup.extend([
            (WORLD_OBJECT + 0x108, ELEMENTS),
            (WORLD_OBJECT + 0x10c, count),
            (OBJECT + 4, references << 16),
        ]);
        out.push(case(0x30c560, &setup, &[OBJECT], &[kept]));
    }
    // The last reference drops: the object is asked whether to stay (`kept`)
    // and destroyed if not. The walk then ends or goes on to more entries,
    // and in the last list only the second removal reaches zero.
    for (elements, count, references) in [
        ([OBJECT, OTHER, OTHER], 1, 1),
        ([OBJECT, OTHER, OTHER], 3, 1),
        ([OBJECT, OBJECT, OTHER], 3, 2),
    ] {
        for kept in [0, 1] {
            let mut setup = words(ELEMENTS, &elements);
            setup.extend([
                (WORLD_OBJECT + 0x108, ELEMENTS),
                (WORLD_OBJECT + 0x10c, count),
                (OBJECT + 4, references << 16),
            ]);
            out.push(case(0x30c560, &setup, &[OBJECT], &[kept]));
        }
    }
    for position in [0, 1, 3] {
        for (count, capacity) in [(0, 16), (2, 16), (2, 3)] {
            let mut setup = words(ELEMENTS, &[1, 2, 3]);
            setup.extend(words(SOURCE, &[41, 42]));
            setup.extend([
                (HEADER, ELEMENTS),
                (HEADER + 4, 3),
                (HEADER + 8, capacity),
                (OUTPUT, SOURCE),
                (OUTPUT + 4, count),
            ]);
            out.push(case(0x30c650, &setup, &[position, OUTPUT], &[0]).ecx(HEADER));
        }
    }
    for (locked, attach, count) in [(1, 0, 0), (0, 0, 0), (0, 1, 1), (0, 1, 8)] {
        out.push(case(
            0x30cb70,
            &[
                (WORLD_OBJECT + 0x23c, locked << 16),
                (WORLD_OBJECT + 0xb4, ELEMENTS),
                (WORLD_OBJECT + 0xb8, count),
                (WORLD_OBJECT + 0xbc, 8),
            ],
            &[attach],
            &[CREATED, CREATED, 0],
        ));
    }
}

fn island_cases(out: &mut Vec<Case>) {
    for (fixed, first, second, flag) in [(0, 0, 0, 1), (ENTITIES, 2, 1, 0), (0, 0, 2, 1)] {
        let island = [
            (ISLAND + 8, SOURCE),
            (ISLAND + 0xc, first),
            (ISLAND + 0x14, SOURCE + 0x40),
            (ISLAND + 0x18, second),
            (ISLAND + 0x2c, fixed),
            (SOURCE, ENTITIES + 0x100),
            (SOURCE + 4, ENTITIES + 0x200),
            (SOURCE + 0x40, ENTITIES + 0x300),
            (SOURCE + 0x44, ENTITIES + 0x400),
            (HEADER, ELEMENTS),
            (HEADER + 4, 1),
            (ELEMENTS, OBJECT),
            (OBJECT + 0xc, flag),
        ];
        out.push(case(0x30ced0, &island, &[], &[0]).edi(ISLAND).esi(HEADER));
        out.push(case(0x30d0c0, &island, &[], &[0]).esi(ISLAND).ebx(HEADER));
    }
    // The pair's other body is `OTHER`, on an island whose holder is `ISLAND`.
    for (fixed, first_is_own, listed, capacity) in [
        (0, true, false, 4),
        (0, false, true, 4),
        (0, false, false, 1),
        (1, true, false, 4),
    ] {
        let own = OBJECT + 0x10;
        let theirs = OTHER + 0x10;
        let (a, b) = if first_is_own {
            (own, theirs)
        } else {
            (theirs, own)
        };
        let setup = [
            (WORLD_OBJECT + 4, OBJECT),
            (PAIR, a),
            (PAIR + 4, b),
            (OTHER + 0x20, ENTITIES),
            (ENTITIES + 0x40, fixed),
            (ENTITIES + 0x44, ISLAND),
            (ISLAND + 0x80, SOURCE),
            (ISLAND + 0x84, 1),
            (ISLAND + 0x88, capacity),
            (WORLD_OBJECT + 8, ELEMENTS),
            (WORLD_OBJECT + 0xc, 1),
            (WORLD_OBJECT + 0x10, capacity),
            (ELEMENTS, if listed { ISLAND } else { OTHER }),
        ];
        out.push(case(0x30dad0, &setup, &[PAIR], &[0]));
        out.push(case(0x30dba0, &setup, &[PAIR], &[0]));
    }
    for capacity in [4, 1] {
        out.push(case(
            0x30dc30,
            &[
                (WORLD_OBJECT + 0x8c, ELEMENTS),
                (WORLD_OBJECT + 0x90, 1),
                (WORLD_OBJECT + 0x94, capacity),
                (PAIR, 11),
                (PAIR + 4, 12),
            ],
            &[PAIR],
            &[0],
        ));
    }
    out.push(case(
        0x30f340,
        &[(WORLD_OBJECT + 0x12c, 0x81)],
        &[OBJECT],
        &[0],
    ));
    for (first, second, phantoms) in [(0, 0, 0), (2, 1, 2), (0, 1, 0), (1, 0, 1)] {
        out.push(case(
            0x30f710,
            &[
                (WORLD_OBJECT + 8, SOURCE),
                (WORLD_OBJECT + 0xc, first),
                (WORLD_OBJECT + 0x14, SOURCE + 0x40),
                (WORLD_OBJECT + 0x18, second),
                (WORLD_OBJECT + 0x120, ELEMENTS),
                (WORLD_OBJECT + 0x124, phantoms),
                (SOURCE, ISLAND),
                (SOURCE + 4, ISLAND + 0x100),
                (SOURCE + 0x40, ISLAND),
                (ISLAND + 0x3c, SOURCE + 0x80),
                (ISLAND + 0x40, 2),
                (SOURCE + 0x80, ENTITIES),
                (SOURCE + 0x84, ENTITIES + 0x100),
                (ENTITIES + 0x44, OTHER),
                (ENTITIES + 0x144, OTHER + 0x100),
            ],
            &[],
            &[0],
        ));
    }
    for (locked, active, capacity) in [(1, 0, 4), (1, 0, 1), (0, 0, 4), (0, 1, 4)] {
        out.push(case(
            0x30f8d0,
            &[
                (WORLD_OBJECT + 0x12c, locked),
                (WORLD_OBJECT + 0x24, active),
                (WORLD_OBJECT + 0xf0, ELEMENTS),
                (WORLD_OBJECT + 0xf4, 1),
                (WORLD_OBJECT + 0xf8, capacity),
            ],
            &[OUTPUT, OBJECT],
            &[0],
        ));
    }
    for (count, capacity) in [(0, 4), (3, 4), (3, 0)] {
        out.push(case(
            0x30fb40,
            &[
                (WORLD_OBJECT + 0x2c, ISLAND),
                (ISLAND, VTABLE),
                (ISLAND + 0x58, SOURCE),
                (ISLAND + 0x5c, count),
                (SOURCE, ENTITIES),
                (SOURCE + 4, ENTITIES + 0x100),
                (SOURCE + 8, ENTITIES + 0x200),
                (ENTITIES, VTABLE),
                (ENTITIES + 0xc, OBJECT),
                (ENTITIES + 0x100, VTABLE),
                (ENTITIES + 0x200, VTABLE),
                (ENTITIES + 0x210, OBJECT),
                (OUTPUT, ELEMENTS),
                (OUTPUT + 8, capacity),
            ],
            &[OBJECT, OUTPUT],
            &[0],
        ));
    }
    for class in 0..6 {
        let mut answers = vec![0; class];
        answers.extend([1, 0]);
        out.push(case(0x3109b0, &[], &[OBJECT], &answers));
    }
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    sweep_cases(&mut out);
    array_cases(&mut out);
    island_cases(&mut out);
    out
}

/// What a callee sees: registers and defined flags.
type Seen = (u32, [u32; 8], u32, u32);

fn seen(target: u32, c: &CpuAbi) -> Seen {
    (
        target,
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        c.eflags & c.eflags_defined,
        c.eflags_defined,
    )
}

/// The stand-in callee: the answer in `eax`, the volatile registers spoilt.
/// Returns the byte to store for the class test, which answers through its
/// first argument.
fn callee(target: u32, answer: u32, first: u32, cpu: &mut CpuAbi) -> Option<(u32, u8)> {
    cpu.eax = answer;
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    if target == IS_CLASS {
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
fn sites_are_in_address_order_and_every_one_has_a_case() {
    assert_eq!(SITES.len(), 38);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    let cases = cases();
    for s in SITES {
        assert!(cases.iter().any(|c| c.entry == s.entry), "{:#x}", s.entry);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_havok_world_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code: Original = image.original();
    let mut pristine = image.ram.clone();
    if pristine.bytes.len() < DATA.end as usize {
        pristine.bytes.resize(DATA.end as usize, 0);
    }
    pristine.bytes[DATA.start as usize..DATA.end as usize].fill(0);
    // The oracle's memory, restored over everything a case can write.
    let mut ram = pristine.clone();
    let written = GLOBALS.start as usize..DATA.end as usize;
    // Where the original went on from: each entry's target and resume.
    let mut reached = BTreeSet::new();
    for case in cases() {
        let label = format!(
            "{:#x} {:x?} {:x?} {:x?} {:x?} {:#x}",
            case.entry, case.registers, case.words, case.args, case.answers, case.eflags
        );
        ram.bytes[written.clone()].copy_from_slice(&pristine.bytes[written.clone()]);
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
            assert!(ram.load(a, &value.to_le_bytes()));
        }
        let mut mem = Guest::new();
        mem.map_zeroed(CODE.start, CODE.end - CODE.start, Permissions::RX)
            .unwrap();
        mem.map_zeroed(DESTROY, 0x1000, Permissions::RX).unwrap();
        // The globals start as the image has them, on both sides.
        for range in [GLOBALS, DATA] {
            mem.map_zeroed(range.start, range.end - range.start, Permissions::RW)
                .unwrap();
            mem.write_bytes(
                range.start,
                &ram.bytes[range.start as usize..range.end as usize],
                1,
            )
            .unwrap();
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
            eflags: case.eflags,
            eflags_defined: DEFINED,
            ..CpuAbi::default()
        };

        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_calls = Vec::new();
        loop {
            let step = lifted::code::segment_with_tails(&mut code, &mut oracle, &mut ram, 4000, &|target| {
                target != case.entry && CALLEES.iter().any(|c| c.0 == target)
            })
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            if step == TransferAbi::ret(HARNESS_EXIT) {
                break;
            }
            let mut c = lifted::cpu::from_interp(&oracle);
            let target = c.eip;
            reached.insert(target);
            // A transfer inside the body, or a recursive call.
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
            reached.insert(back);
            c.eip = back;
            c.esp = c.esp.wrapping_add(4 + pop);
            oracle = lifted::cpu::to_interp(&c);
            // A tail callee returns straight to the harness.
            if back == HARNESS_EXIT {
                break;
            }
        }

        let result = Runner { max_transfers: 400 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{label}: {result:?}"
        );
        assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        for range in [GLOBALS, DATA] {
            let mut after = vec![0; (range.end - range.start) as usize];
            rt.memory().read_bytes(range.start, &mut after, 1).unwrap();
            let original = &ram.bytes[range.start as usize..range.end as usize];
            if let Some(i) = (0..after.len()).find(|&i| after[i] != original[i]) {
                panic!("{label}: memory differs at {:#x}", range.start + i as u32);
            }
        }
    }
    let missed: Vec<_> = SITES
        .iter()
        .flat_map(|s| s.resumes)
        .filter(|pc| !reached.contains(pc))
        .map(|pc| format!("{pc:#x}"))
        .collect();
    assert!(missed.is_empty(), "resumes not run: {missed:?}");
}

/// A `rep movsd` of `remove_endpoints` that runs off the mapped data.
struct Faulting {
    data: u32,
    indices: [u32; 2],
    eflags: u32,
    /// The words copied before the fault.
    copied: u32,
    /// `ecx`, `esi`, `edi` at the fault.
    left: [u32; 3],
}

/// Both copies in both directions.
fn faults() -> [Faulting; 4] {
    let (top, bottom) = (DATA.end - 16, DATA.start + 4);
    let forwards = |indices, copied, left| Faulting {
        data: top,
        indices,
        eflags: EFLAGS,
        copied,
        left,
    };
    let backwards = |indices, copied, left| Faulting {
        data: bottom,
        indices,
        eflags: EFLAGS | DF,
        copied,
        left,
    };
    [
        forwards([0, 8], 3, [4, DATA.end, DATA.end - 4]),
        forwards([0, 0], 2, [4, DATA.end, DATA.end - 8]),
        backwards([0, 8], 2, [5, DATA.start, DATA.start - 4]),
        backwards([0, 0], 2, [4, DATA.start + 4, DATA.start - 4]),
    ]
}

/// The data range before the call, as words.
fn faulting_words(f: &Faulting) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = (DATA.start..DATA.end)
        .step_by(4)
        .map(|a| (a, a ^ 0x5a5a_5a5a))
        .collect();
    let [i, j] = f.indices;
    for (a, value) in [
        (HEADER, f.data),
        (HEADER + 4, 8),
        (SP, HARNESS_EXIT),
        (SP + 4, i),
        (SP + 8, j),
    ] {
        out[((a - DATA.start) / 4) as usize].1 = value;
    }
    out
}

fn faulting_guest(words: &[(u32, u32)]) -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(DATA.start, DATA.end - DATA.start, Permissions::RW)
        .unwrap();
    for &(a, value) in words {
        mem.set_u32(a, value).unwrap();
    }
    mem
}

fn faulting_cpu(f: &Faulting) -> CpuAbi {
    CpuAbi {
        eip: 0x2dffa0,
        esp: SP,
        eax: 1,
        ecx: HEADER,
        edx: 3,
        ebx: 4,
        ebp: 0x6666,
        esi: 5,
        edi: 6,
        eflags: f.eflags,
        eflags_defined: DEFINED,
        ..CpuAbi::default()
    }
}

#[test]
fn a_faulting_copy_keeps_the_completed_words_in_either_direction() {
    for (n, f) in faults().iter().enumerate() {
        let before = faulting_words(f);
        let mut mem = faulting_guest(&before);
        let mut cpu = faulting_cpu(f);
        assert!(
            remove_endpoints(0x2dffa0, &mut cpu, &mut mem).is_err(),
            "{n}"
        );
        assert_eq!([cpu.ecx, cpu.esi, cpu.edi], f.left, "{n}");
        assert_eq!(cpu.eflags & DF, f.eflags & DF, "{n}");
        let step = if f.eflags & DF != 0 {
            4u32.wrapping_neg()
        } else {
            4
        };
        // The destination started `copied` steps before where it stopped.
        let first = f.left[2].wrapping_sub(step.wrapping_mul(f.copied));
        let gap = if f.indices == [0, 0] { 8 } else { 4 };
        for k in 0..f.copied {
            let to = first.wrapping_add(step.wrapping_mul(k));
            let from = to.wrapping_add(gap);
            // Backwards the source has soon been written itself, and keeps that
            // word; forwards it was read before the copy reached it.
            let expected = if f.eflags & DF != 0 && k * 4 >= gap {
                mem.u32(from).unwrap()
            } else {
                before[((from - DATA.start) / 4) as usize].1
            };
            assert_eq!(mem.u32(to).unwrap(), expected, "{n} word {k}");
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_faulting_copy_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code: Original = image.original();
    for (n, f) in faults().iter().enumerate() {
        let words = faulting_words(f);
        // Only the data range is mapped, as in the guest.
        let mut ram = image.ram.clone();
        ram.base = DATA.start;
        ram.bytes = vec![0; (DATA.end - DATA.start) as usize];
        for &(a, value) in &words {
            assert!(ram.load(a, &value.to_le_bytes()));
        }
        let mut mem = faulting_guest(&words);
        let mut cpu = faulting_cpu(f);

        let mut oracle = lifted::cpu::to_interp(&cpu);
        assert!(
            lifted::code::segment(&mut code, &mut oracle, &mut ram, 4000).is_err(),
            "{n}"
        );
        assert!(
            remove_endpoints(0x2dffa0, &mut cpu, &mut mem).is_err(),
            "{n}"
        );

        let expected = lifted::cpu::from_interp(&oracle);
        // The oracle stops at the faulting instruction; the body has no `eip`.
        cpu.eip = expected.eip;
        assert_eq!(cpu, expected, "{n}");
        for (i, word) in ram.bytes.chunks_exact(4).enumerate() {
            let a = DATA.start + 4 * i as u32;
            let word = u32::from_le_bytes(word.try_into().unwrap());
            assert_eq!(mem.u32(a).unwrap(), word, "{n} at {a:#x}");
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn install_refuses_a_claimed_resume() {
    let image = crate::callback_abi::image();
    let site = SITES.iter().find(|s| !s.resumes.is_empty()).unwrap();
    let mut dispatch = Dispatch::default();
    dispatch.register_override(DESTROY, "other owner", |c, ctx, _| ctx.memory().ret(c, 0));
    dispatch.implement_resumes(DESTROY, site.resumes, |c, ctx, _| ctx.memory().ret(c, 0));
    let root = Root {
        entry: site.entry,
        feature: FEATURE.into(),
        point: NAME.into(),
    };
    assert!(install(&mut dispatch, image.xbe, &[root]).is_err());
    assert_eq!(dispatch.override_name(site.entry), None);
}
