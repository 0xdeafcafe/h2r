use super::*;
use runtime::{
    Event, ExecCtx, Runner, Runtime,
    guest::{FaultReason, Permissions},
    runner::HARNESS_EXIT,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const SP: u32 = 0x61f000;
/// The scratch data and stack, and the image's globals the queries read.
const DATA: (u32, u32) = (0x610000, 0x620000);
const GLOBALS: (u32, u32) = (0x460000, 0x520000);
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x46_0000);

const OBJECT: u32 = 0x615000;
const PARENT: u32 = 0x615400;
const ARRAY: u32 = 0x616000;
const PLACEMENTS: u32 = 0x617000;
const PROBES: u32 = 0x618000;
const ARGS: u32 = 0x619000;

/// Two objects (0 parented to 1), their tag, a cluster reference array,
/// three scenario placements and three structure lightprobes.
const WORLD: &[(u32, u32)] = &[
    (OBJECTS, 0x611000),
    (0x611044, 0x612000),
    (0x612008, OBJECT),
    (0x612014, PARENT),
    (OBJECT, 0),
    (OBJECT + 0x14, 0xabcd_0001),
    (PARENT, 0),
    (PARENT + 0x14, u32::MAX),
    (TAGS, 0x613000),
    (0x613008, 0x613100),
    // The cluster descriptors live inline. Their third word is the array.
    (COLLIDEABLE_CLUSTERS + 8, 0x614200),
    (NONCOLLIDEABLE_CLUSTERS + 8, 0x614200),
    (0x614224, 12),
    (0x614244, ARRAY),
    (ARRAY, 0x0007_0000),
    (ARRAY + 4, 0x1111),
    (ARRAY + 8, 1),
    (ARRAY + 16, 0x2222),
    (ARRAY + 20, u32::MAX),
    (NAME_LIST, 0x614300),
    (0x614300, u32::MAX),
    (0x614304, 5),
    (STRUCTURE, 0x614400),
    (0x614400 + 0x22c, 3),
    (0x614400 + 0x230, PROBES),
    (SCENARIO, 0x614800),
    // Object type 0 and 1 keep placements at +0x40, type 2 has none.
    (OBJECT_TYPES, 0x614a00),
    (OBJECT_TYPES + 4, 0x614a00),
    (OBJECT_TYPES + 8, 0x614a40),
    (0x614a08, 0x0040_0000),
    (0x614a0c, 0x0040_0000),
    (0x614a48, 0xffff_0000),
    (0x614840, 3),
    (0x614844, PLACEMENTS),
];

struct Case {
    entry: u32,
    /// eax, ecx, edx, ebx, esi, edi.
    registers: [u32; 6],
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// The handles the iterator yields before it ends.
    found: u32,
}

fn case(entry: u32, registers: [u32; 6]) -> Case {
    Case {
        entry,
        registers,
        words: Vec::new(),
        args: Vec::new(),
        found: 0,
    }
}

/// A placement or lightprobe identity: id, BSP, kind, source.
fn identity(id: u32, bsp: u16, kind: u8, source: u8) -> [u32; 2] {
    [
        id,
        u32::from(bsp) | u32::from(kind) << 16 | u32::from(source) << 24,
    ]
}

/// The same identity as an object stores it at `+0xa4`.
fn on_object(object: u32, [id, rest]: [u32; 2]) -> [(u32, u32); 2] {
    [(object + 0xa4, id), (object + 0xa8, rest)]
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    // Placements: id at +0x28, BSP +0x2c, kind +0x2e, source +0x2f; stride 0x40.
    for wanted in [
        identity(10, 1, 0, 0),
        identity(11, 2, 1, 1),
        identity(11, 9, 1, 1),
        identity(10, 2, 0, 0),
        identity(99, 1, 0, 0),
        identity(10, 1, 2, 0),
        identity(10, 1, 0, 2),
    ] {
        for index in [0, ARGS + 0x40] {
            let mut c = case(0x0b7a40, [0x1234_5678, 0, 0, 0x55, 0x66, 0x77]);
            for (i, record) in [identity(10, 1, 0, 0), identity(11, 2, 1, 1)]
                .into_iter()
                .enumerate()
            {
                let at = PLACEMENTS + 0x40 * i as u32 + 0x28;
                c.words.extend([(at, record[0]), (at + 4, record[1])]);
            }
            c.words.extend([(ARGS, wanted[0]), (ARGS + 4, wanted[1])]);
            c.args = vec![ARGS, index];
            out.push(c);
        }
    }
    for handle in [0xabcd_0000, 1, u32::MAX - 0xffff] {
        for flags in [0, 0x200] {
            for first in [u32::MAX, 0, 1] {
                let mut c = case(0x0b8a80, [handle, 0, 0, ARGS, 0x66, 0]);
                c.words = vec![(PARENT + 4, flags), (PARENT + 0x60, first)];
                out.push(c);
            }
        }
    }
    for next in [u32::MAX, 0, 1] {
        let mut c = case(0x0b8b20, [0, 0, 0, ARGS, 0x66, 0x77]);
        c.words = vec![(ARGS, COLLIDEABLE_CLUSTERS), (ARGS + 4, next)];
        out.push(c);
    }
    for index in [0, 1, 2, u32::MAX] {
        for size in [0, 48, 71] {
            let mut c = case(0x0bacc0, [0, 0, 0, 0x55, index, ARGS]);
            c.words = vec![
                (OBJECT + 0x124, 0x200 << 16 | size),
                (ARGS, 1),
                (ARGS + 4, 2),
                (ARGS + 8, 3),
            ];
            c.args = vec![0xabcd_0000];
            out.push(c);
        }
    }
    for handle in [0, u32::MAX] {
        for set in [0, 1, 0x80] {
            let mut c = case(0x0bbf40, [handle, 0x1234, 0, 0, 0, 0]);
            c.words = vec![(OBJECT + 4, 0x0008_0001)];
            c.args = vec![set];
            out.push(c);
        }
    }
    for name in [0, 1] {
        out.push(case(0x0bf050, [0, 0xaaaa_0000 | name, 1, 0, 0x66, 0x77]));
    }
    for source in [0, 1, 0xff] {
        for found in [0, 1, 3] {
            for bsp in [1, 2] {
                let mut c = case(0x0bf760, [0, 0x1111, 0x2222, 0x3333, 0x66, ARGS]);
                let wanted = identity(10, 1, 3, source);
                c.words = vec![(ARGS, wanted[0]), (ARGS + 4, wanted[1])];
                c.words
                    .extend(on_object(OBJECT, identity(10, bsp, 3, source)));
                c.words
                    .extend(on_object(PARENT, identity(11, 1, 3, source)));
                c.found = found;
                out.push(c);
            }
        }
    }
    for ticks in [0, 1, 0x7ffe, 0x7fff, 0x8000, 0xffff] {
        let mut c = case(0x0bf830, [0xabcd_0000, 0, 0, 0, 0, 0]);
        c.args = vec![ticks];
        out.push(c);
    }
    for tag_flags in [0, 1 << 24] {
        for count in [0, 3] {
            for wanted in [
                identity(10, 1, 3, 0),
                identity(11, 7, 3, 1),
                identity(10, 2, 3, 0),
                identity(12, 1, 3, 0),
            ] {
                let mut c = case(0x0bfd20, [0, 0x1111, 0x2222, 0x3333, 0x66, 0x77]);
                c.words = vec![(0x613100, tag_flags), (0x61462c, count)];
                c.words.extend(on_object(OBJECT, wanted));
                for (i, record) in [identity(10, 1, 3, 0), identity(11, 2, 3, 1)]
                    .into_iter()
                    .enumerate()
                {
                    let at = PROBES + 0x5c * i as u32;
                    c.words.extend([(at, record[0]), (at + 4, record[1])]);
                }
                out.push(c);
            }
        }
    }
    for set in [0, 1] {
        for bit in [0, 3, 15, 16] {
            let mut c = case(0x0bfe40, [ARGS, bit, 0, 0, 0, 0]);
            c.words = vec![(ARGS, 0x1234_8001)];
            c.args = vec![set];
            out.push(c);
        }
    }
    out
}

/// A callee's effects and the bytes its `ret` pops. The iterator yields
/// `found` objects, alternating, writing each handle into itself.
fn callee(
    target: u32,
    call: usize,
    found: u32,
    cpu: &mut CpuAbi,
    iterator: u32,
    mut write: impl FnMut(u32, u32),
) -> u32 {
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    if target == ITERATOR_NEXT {
        if call < found as usize {
            write(iterator + 8, 0x7000_0000 + call as u32);
            cpu.eax = [OBJECT, PARENT][call % 2];
        } else {
            cpu.eax = 0;
        }
        4
    } else {
        cpu.eax = 0xcccc;
        8
    }
}

#[test]
fn entries_are_in_address_order() {
    assert_eq!(SITES.len(), 10);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    assert_eq!(
        targets().collect::<Vec<_>>(),
        [COLOUR_CHANGED, ITERATOR_NEXT]
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_object_query_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut pristine = image.ram.clone();
    if pristine.bytes.len() < DATA.1 as usize {
        pristine.bytes.resize(DATA.1 as usize, 0);
    }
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
        mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
            .unwrap();
        for (start, end) in [GLOBALS, DATA] {
            mem.map_zeroed(start, end - start, Permissions::RW).unwrap();
        }
        assert!(ram.load(DATA.0, &vec![0; (DATA.1 - DATA.0) as usize]));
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
        let found = case.found;
        for target in targets() {
            let calls = Arc::new(AtomicUsize::new(0));
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut m = ctx.memory();
                let call = calls.fetch_add(1, Ordering::Relaxed);
                let iterator = m.u32(c.esp.wrapping_add(4))?;
                let pop = callee(target, call, found, c, iterator, |a, v| {
                    m.set_u32(a, v).unwrap()
                });
                m.ret(c, pop)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let [eax, ecx, edx, ebx, esi, edi] = case.registers;
        let mut xmm = [[0x55; 16]; 8];
        xmm[0][..4].copy_from_slice(&0.75f32.to_le_bytes());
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
            xmm,
            ..CpuAbi::default()
        };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let label = format!(
            "{:#x} {:x?} {:x?} {:x?} {found}",
            case.entry, case.registers, case.words, case.args
        );
        let mut calls = 0;
        loop {
            let step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 1000)
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            if step == TransferAbi::ret(HARNESS_EXIT) {
                break;
            }
            let mut c = lifted::cpu::from_interp(&oracle);
            let read = |ram: &[u8], a: u32| {
                u32::from_le_bytes(ram[a as usize..a as usize + 4].try_into().unwrap())
            };
            let resume = read(&ram.bytes, c.esp);
            let iterator = read(&ram.bytes, c.esp + 4);
            let target = c.eip;
            let pop = callee(target, calls, found, &mut c, iterator, |a, v| {
                assert!(ram.load(a, &v.to_le_bytes()));
            });
            calls += 1;
            c.eip = resume;
            c.esp += 4 + pop;
            oracle = lifted::cpu::to_interp(&c);
        }
        let result = Runner { max_transfers: 20 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{label}: {result:?} {:?}",
            ctx.event(result.event_id)
        );
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        let m = rt.memory();
        for a in (DATA.0..DATA.1).step_by(4) {
            let at = a as usize;
            let original = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
            assert_eq!(m.u32(a).unwrap(), original, "{label} at {a:#x}");
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_cyclic_parent_chain_faults() {
    let image = crate::callback_abi::image();
    let roots = [Root {
        entry: 0x0b8a80,
        point: NAME.into(),
        feature: FEATURE.into(),
    }];
    let mut mem = Guest::new();
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
        .unwrap();
    for (start, end) in [DATA, GLOBALS] {
        mem.map_zeroed(start, end - start, Permissions::RW).unwrap();
    }
    for &(at, value) in WORLD {
        mem.set_u32(at, value).unwrap();
    }
    // Object 0's parent is object 1, whose parent is object 0.
    mem.set_u32(PARENT + 0x14, 0).unwrap();
    mem.set_u32(SP, HARNESS_EXIT).unwrap();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let mut cpu = CpuAbi {
        eip: 0x0b8a80,
        eax: 0,
        ebx: ARGS,
        esp: SP,
        ..Default::default()
    };
    let result = Runner { max_transfers: 20 }.run(&mut cpu, &mut ctx, 0x0b8a80);
    assert!(
        matches!(
            ctx.event(result.event_id),
            Some(Event::MemoryFault { fault, .. })
                if fault.reason == FaultReason::InvalidOperation
        ),
        "{result:?}"
    );
}

/// The last name of Halo 3's `120_halo` is claimed; the first one past the
/// table writes nothing there, and its object stays unnamed.
#[test]
fn a_name_is_claimed_up_to_the_table_end() {
    const NAMES: u32 = 0x63_0000;
    const HANDLE: u32 = 0xabcd_0000;
    const PAST: u32 = 0x800;
    let _ours = object_names::at(PAST);
    for (name, claimed) in [(1351, true), (PAST, false)] {
        let mut m = Guest::new();
        for (at, len) in [(0x4d_e000, 0x1000), (0x4e_0000, 0x1000), (DATA.0, DATA.1 - DATA.0), (NAMES, 0x3000)] {
            m.map_zeroed(at, len, Permissions::RW).unwrap();
        }
        for (at, v) in [
            (OBJECTS, 0x611000),
            (0x611044, 0x612000),
            (0x612008, OBJECT),
            (OBJECT + 0xac, 0xffff),
            (NAME_LIST, NAMES),
            (NAMES + 4 * name, u32::MAX),
        ] {
            m.set_u32(at, v).unwrap();
        }
        let mut cpu = CpuAbi { ecx: name, edx: HANDLE, esp: SP, ..Default::default() };
        name_list_add(&mut cpu, &mut m).unwrap();
        assert_eq!(cpu.esp, SP + 4, "{name}");
        assert_eq!(m.u32(NAMES + 4 * name).unwrap(), if claimed { HANDLE } else { u32::MAX }, "{name}");
        assert_eq!(m.u32(OBJECT + 0xac).unwrap(), if claimed { name } else { 0xffff }, "{name}");
    }
}
