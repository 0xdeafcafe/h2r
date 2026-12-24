use super::*;
use lifted::code::Original;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const SP: u32 = 0x61f000;
/// The scratch data and stack, and the image's globals the queries read.
const DATA: std::ops::Range<u32> = 0x610000..0x620000;
const GLOBALS: std::ops::Range<u32> = 0x460000..0x520000;
/// The entries, resumes and callees: the runner only enters executable pages.
const CODE: std::ops::Range<u32> = 0x0a0000..0x1e0000;

const OBJECT: u32 = 0x615000;
const DEFINITION: u32 = 0x616200;
const COMPONENT: u32 = 0x613000;
const BODIES: u32 = 0x617000;
const BODY: u32 = 0x618000;
const ENTITY: u32 = 0x618100;
const MOTION: u32 = 0x619000;
const ARGS: u32 = 0x61a000;
const NOW: u32 = 100;

/// One object with its tags, one component with two rigid bodies.
const WORLD: &[(u32, u32)] = &[
    (OBJECTS, 0x611000),
    (0x611044, 0x612000),
    (0x612008, OBJECT),
    (COMPONENTS, 0x611100),
    (0x611144, COMPONENT),
    (COMPONENT + 8, 0),
    (COMPONENT + 0x70, BODIES),
    (COMPONENT + 0x74, 2),
    (BODIES + 0x40, BODY),
    (BODIES + 0x4c, 9),
    (BODIES + 0x60 + 0x40, 0x618200),
    (BODIES + 0x60 + 0x4c, 3),
    (BODY + 0x3c, MOTION),
    (BODY + 0x44, ENTITY),
    (MOTION + 0x40, 0x3f80_0000),
    (MOTION + 0x44, 0x4000_0000),
    (MOTION + 0x48, 0x4040_0000),
    (MOTION + 0x50, 0x4080_0000),
    (MOTION + 0x54, 0x40a0_0000),
    (MOTION + 0x58, 0x40c0_0000),
    (ZERO_VECTOR, 0x611400),
    (TAGS, 0x614000),
    (OBJECT, 1),
    (0x614018, 0x616000),
    (0x616038, 2),
    (0x614028, 0x616100),
    (0x616124, 3),
    (0x614038, DEFINITION),
    (DEFINITION + 0x2c, 0x616800),
    (DEFINITION + 0x38, 2),
    (DEFINITION + 0x3c, 0x616900),
    (DEFINITION + 0x44, 0x616b00),
    (DEFINITION + 0xc8, 2),
    (DEFINITION + 0xcc, 0x616c00),
    // Two nodes, for bodies 1 and 0; the second record chains to node 1.
    (0x616900, 1),
    (0x616990, 0),
    (0x616c04, 0xffff_0000),
    (0x616c10, 0x0001_0000),
    (GAME_TIME, 0x611200),
    (0x611208, NOW),
    (CREATED_COUNT, 0x611300),
    (0x611300, 7),
];

struct Case {
    entry: u32,
    registers: [u32; 6],
    /// Words over [`WORLD`], then the stack arguments.
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What the callee returns in `eax`.
    answer: u32,
}

fn case(entry: u32, [eax, ecx, edx]: [u32; 3]) -> Case {
    Case {
        entry,
        registers: [eax, ecx, edx, 0x5555, 0x7777, 0x8888],
        words: Vec::new(),
        args: Vec::new(),
        answer: 0,
    }
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for flags in [0, 1, 0x8000] {
        let mut c = case(0x1c3980, [0xabcd_0000, 0, 0]);
        c.words = vec![(OBJECT + 0xc0, flags)];
        out.push(c);
    }
    for entry in [0x1c4fc0, 0x1c5040] {
        for stamp in [NOW, NOW - 1] {
            let mut c = case(entry, [0, 0, 0]);
            c.words = vec![(ENTITY + 0xa8, stamp), (ENTITY + 0xac, 0x1234_0040)];
            out.push(c);
        }
        out.push(case(entry, [u32::MAX, 0, 0]));
        let mut empty = case(entry, [0, 0, 0]);
        empty.words = vec![(COMPONENT + 0x74, 0)];
        out.push(empty);
    }
    for tick in [u32::MAX, NOW - 10, NOW - 3, NOW - 2, NOW, NOW + 5] {
        let mut c = case(0x1c58a0, [0xaabb_ccdd, 0, 0]);
        c.words = vec![(DAMAGE_DISABLED_TICK, tick)];
        out.push(c);
    }
    let mut early = case(0x1ce2e0, [0, ARGS, 0]);
    early.words = vec![(ARGS + 4, 0x1234_56fe)];
    early.args = vec![ARGS + 0x100];
    out.push(early);
    for fixed in [0, 0x81] {
        let mut c = case(0x1cefb0, [0, 0, 0x2222]);
        c.words = vec![
            (BODY + 0x40, fixed),
            (0x611400, 11),
            (0x611404, 12),
            (0x611408, 13),
        ];
        c.args = vec![COMPONENT];
        out.push(c);
    }
    for node in [0, 1, 2, u32::MAX] {
        for empty in [false, true] {
            let mut c = case(0x1cfe70, [0, node, 0]);
            if empty {
                c.words = vec![(COMPONENT + 0x74, 0)];
            }
            c.args = vec![COMPONENT];
            out.push(c);
        }
    }
    // Shape, size, object type, parent and the phantom record's bits.
    for size in [0u32, 1, 3, 0xff] {
        for kind in [0, 1, 2, 11] {
            for record in [0, 8, 0x10, 0x20, 0x40, 0x0800_0000] {
                for parent in [u32::MAX, 0] {
                    let mut c = case(0x1d1d00, [1, 0, 0]);
                    c.words = vec![
                        (0x612000, kind << 24),
                        (OBJECT + 0x13c, parent),
                        (OBJECT + 0x108, 0x0004_0000),
                        (COMPONENT + 0x1c, size),
                        (DEFINITION + 0x44, 0x616b00),
                        // Record 1 of the shape list is at +0x68.
                        (0x616b14, 1),
                        (0x616868, record),
                        (0x61686c, 0x0201),
                    ];
                    out.push(c);
                }
            }
        }
    }
    out.push(case(0x1d1d00, [1, 0, u32::MAX]));
    for (count, table) in [(2, BODY), (0, 0)] {
        let mut c = case(0x1d3880, [COMPONENT, 0, 0]);
        c.registers[3] = ARGS + 8;
        c.registers[5] = ARGS + 12;
        c.words = vec![
            (COMPONENT + 0x74, count),
            (COMPONENT + 0x78, 0x8000_0003),
            (COMPONENT + 0x84, 0x8000_0005),
            (COMPONENT + 0x8c, 7),
            (COMPONENT + 0x94, table),
            (BODY + 8, 0x8000_0009),
        ];
        c.args = vec![ARGS, ARGS + 4];
        out.push(c);
    }
    // Property arrays: key then value, `WANTED` compared against the second.
    let filter = |count: u32, key: u32, value: u32| {
        let mut c = case(0x1c3f30, [ARGS, 0, 0]);
        c.words = vec![
            (ARGS + 0x30, ARGS + 0x40),
            (ARGS + 0x34, count),
            (ARGS + 0x40, 5),
            (ARGS + 0x48, key),
            (ARGS + 0x4c, value),
        ];
        c
    };
    for (count, key, value, wanted) in [
        (0, 0, 0, 9),
        (2, 5, 0, 9),
        (2, 0x2001, u32::MAX, 9),
        (2, 0x2001, 0, 0),
    ] {
        let mut c = filter(count, key, value);
        c.args = vec![0, 0, wanted];
        out.push(c);
    }
    for answer in [0, 0xff80] {
        for (anyway, any_object, mode) in [(0, 0, 0), (1, 0, 2), (1, 1, 1), (1, 1, 2)] {
            for (kind, flags, parent, excluded) in [
                (0, 0, u32::MAX, 0),
                (0, 1, u32::MAX, 0),
                (1, 1, 0, 0),
                (3, 1, 0, 0),
                (11, 1, 0, 0),
                (11, 1, 0, 0x4000),
            ] {
                let mut c = filter(2, 0x2001, 0);
                c.answer = answer;
                c.registers[3] = mode;
                c.words.extend([
                    (0x612000, (kind << 24) | (flags << 16)),
                    (OBJECT + 4, excluded),
                    (OBJECT + 0x13c, parent),
                ]);
                c.args = vec![any_object, anyway, 9];
                out.push(c);
            }
        }
    }
    out
}

/// The callee's effects: the vector it writes, the registers it clobbers.
fn callee(target: u32, answer: u32, cpu: &mut CpuAbi, mut write: impl FnMut(u32, u32)) {
    if target == BODY_POSITION {
        for (i, word) in [21, 22, 23].into_iter().enumerate() {
            write(cpu.edi + 4 * i as u32, word);
        }
    }
    cpu.eax = answer;
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
}

#[test]
fn entries_are_in_address_order() {
    assert_eq!(SITES.len(), 10);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    assert_eq!(
        targets().collect::<Vec<_>>(),
        [OBJECT_IS_CULLED, BODY_POSITION]
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_havok_query_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code: Original = image.original();
    let mut ram = image.ram.clone();
    if ram.bytes.len() < DATA.end as usize {
        ram.bytes.resize(DATA.end as usize, 0);
    }
    let pristine = ram.clone();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    for case in cases() {
        let mut ram = pristine.clone();
        let mut mem = Guest::new();
        mem.map_zeroed(CODE.start, CODE.end - CODE.start, Permissions::RX)
            .unwrap();
        mem.map_zeroed(GLOBALS.start, GLOBALS.end - GLOBALS.start, Permissions::RW)
            .unwrap();
        mem.map_zeroed(DATA.start, DATA.end - DATA.start, Permissions::RW)
            .unwrap();
        for g in [
            OBJECTS,
            COMPONENTS,
            TAGS,
            GAME_TIME,
            CREATED_COUNT,
            DAMAGE_DISABLED_TICK,
            ZERO_VECTOR,
        ] {
            assert!(ram.load(g, &[0; 4]));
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
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let answer = case.answer;
        for target in targets() {
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut m = ctx.memory();
                callee(target, answer, c, |a, v| m.set_u32(a, v).unwrap());
                m.ret(c, 0)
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
        let label = format!(
            "{:#x} {:x?} {:x?} {:x?}",
            case.entry, case.registers, case.words, case.args
        );
        loop {
            let step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 400)
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            if step == TransferAbi::ret(HARNESS_EXIT) {
                break;
            }
            let mut c = lifted::cpu::from_interp(&oracle);
            let target = c.eip;
            callee(target, answer, &mut c, |a, v| {
                assert!(ram.load(a, &v.to_le_bytes()));
            });
            // The callee's `ret`.
            c.eip = u32::from_le_bytes(
                ram.bytes[c.esp as usize..c.esp as usize + 4]
                    .try_into()
                    .unwrap(),
            );
            c.esp += 4;
            oracle = lifted::cpu::to_interp(&c);
        }
        let result = Runner { max_transfers: 10 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{label}: {result:?}"
        );
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        let m = rt.memory();
        for a in DATA.step_by(4) {
            let original =
                u32::from_le_bytes(ram.bytes[a as usize..a as usize + 4].try_into().unwrap());
            assert_eq!(m.u32(a).unwrap(), original, "{label} at {a:#x}");
        }
    }
}
