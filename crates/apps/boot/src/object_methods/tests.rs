use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const SP: u32 = 0x61f000;
/// The scratch data and stack, and the image's globals the methods use.
const DATA: (u32, u32) = (0x610000, 0x620000);
const GLOBALS: (u32, u32) = (0x460000, 0x520000);
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x46_0000);

const TABLE: u32 = 0x611000;
const ENTRIES: u32 = 0x612000;
const DEFINITION: u32 = 0x613100;
const ATTACHMENTS: u32 = 0x613200;
const VARIANTS: u32 = 0x613900;
const NAMES: u32 = 0x613a00;
const TIME: u32 = 0x614000;
const OBJECT: u32 = 0x615000;
const CHILD: u32 = 0x615400;
const LIST: u32 = 0x616000;
const POOL: u32 = 0x617000;
const ARGS: u32 = 0x618000;
/// Stand-ins for the callbacks reached through pointers.
const CALLBACKS: [u32; 4] = [0x12000, 0x12010, 0x12020, 0x12030];
const SALT: u32 = 0x1111;

/// Object 1 hangs under object 0, both of definition 0.
const WORLD: &[(u32, u32)] = &[
    (OBJECTS, TABLE),
    (TABLE + 0x24, 12),
    (TABLE + 0x30, 0),
    (TABLE + 0x38, 2),
    (TABLE + 0x44, ENTRIES),
    (TABLE + 0x48, 0x611100),
    (0x611100, 3),
    (ENTRIES, SALT),
    (ENTRIES + 4, 0xffff),
    (ENTRIES + 8, OBJECT),
    (ENTRIES + 12, SALT),
    (ENTRIES + 16, 0xffff),
    (ENTRIES + 20, CHILD),
    (TAGS, 0x613000),
    (0x613008, DEFINITION),
    (0x613018, 0x613800),
    (DEFINITION + 0x38, 1),
    (DEFINITION + 0x98, ATTACHMENTS),
    (0x613800 + 0x54, VARIANTS),
    (VARIANTS + 0x20, NAMES),
    (OBJECT, 0),
    (OBJECT + 0xc, u32::MAX),
    (OBJECT + 0x10, u32::MAX),
    (OBJECT + 0xb0, 0xff00),
    (CHILD, 0),
    (CHILD + 0xc, u32::MAX),
    (CHILD + 0x10, u32::MAX),
    (0x4687a4, 0x1234),
    (GAME_TIME, TIME),
    (TIME + 8, 100),
    (0x4e6948, 0x614100),
    (0x4674ac, 0),
    (0x4674ac + 0x38, 0),
    (0x4674ac + 0x70, 0),
    (0x4e0330, 0),
    (0x4e0310, 0),
    (0x4e0314, 0),
    (0x4e0318, 0),
    (0x4de2d4, 0),
    (0x4de2d8, 0),
    (0x4de2dc, 0),
    (0x4de2e0, 0),
    (0x4de2e4, 0),
    (0x4de2e8, 0),
    (0x4de2ec, POOL),
    (0x4de2f0, 0),
];

struct Case {
    entry: u32,
    /// eax, ecx, edx, ebx, esi, edi.
    registers: [u32; 6],
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What the callees return in eax.
    answer: u32,
    /// The objects the iterator yields before it ends.
    found: u32,
}

fn case(entry: u32, registers: [u32; 6], args: &[u32], words: &[(u32, u32)]) -> Case {
    Case {
        entry,
        registers,
        words: words.to_vec(),
        args: args.to_vec(),
        answer: 0,
        found: 0,
    }
}

impl Case {
    fn answering(mut self, answer: u32) -> Self {
        self.answer = answer;
        self
    }

    fn finding(mut self, found: u32) -> Self {
        self.found = found;
        self
    }
}

fn eax(value: u32) -> [u32; 6] {
    [value, 0x22, 0x33, 0x44, 0x55, 0x66]
}

fn ecx(value: u32) -> [u32; 6] {
    [0x11, value, 0x33, 0x44, 0x55, 0x66]
}

fn disposal(out: &mut Vec<Case>) {
    for set in [false, true] {
        for valid in [0, 1] {
            for heap in [0, 0x617300] {
                let mut words = vec![
                    (0x4de2f0, valid),
                    (TABLE + 0x30, heap),
                    (POOL + 0x24, 0x617100),
                    (0x617100, 0x617200),
                    (0x617204, CALLBACKS[2]),
                    (0x617300, 0x617400),
                    (0x617404, CALLBACKS[3]),
                ];
                if set {
                    words.extend([
                        (0x4674ac, CALLBACKS[0]),
                        (0x4674ac + 0x70, CALLBACKS[0]),
                        (0x4e0330, 0x617500),
                        (0x617500 + 0x14, CALLBACKS[1]),
                        (0x617500 + 0xc4, 0x617600),
                        (0x617600 + 0x14, 0),
                        (0x617600 + 0xc4, 0),
                    ]);
                    words
                        .extend([0x4e0310, 0x4e0318, 0x4de2e0, 0x4de2d4, 0x4de2e8].map(|g| (g, 7)));
                }
                out.push(case(0x0b68c0, eax(1), &[], &words));
            }
        }
    }
}

fn activation_cases(out: &mut Vec<Case>) {
    // The type byte 7 asks the callee; a cluster looks in the mask.
    for first in [0, 1] {
        for kind in [0, 7] {
            for cluster in [0xffff, 33] {
                for answer in [0, 1] {
                    let entry = SALT | kind << 24;
                    let words = [
                        (ENTRIES, entry),
                        (ENTRIES + 4, cluster),
                        (OBJECT + 4, first << 1),
                        (ARGS + 4, 2),
                    ];
                    out.push(case(0x0b6d60, eax(SALT << 16), &[ARGS], &words).answering(answer));
                }
            }
        }
    }
    for flags in [0x40, 0x41, 0] {
        for object in [0, 1, 1 << 17] {
            for (mode, entity) in [(0, u32::MAX), (4, u32::MAX), (4, 3)] {
                for cluster in [0xffff, 1] {
                    let words = [
                        (ENTRIES, SALT | flags << 16),
                        (ENTRIES + 4, cluster),
                        (ENTRIES + 12, SALT | flags << 16),
                        (OBJECT + 4, object),
                        (OBJECT + 0xd4, entity),
                        (OBJECT + 0xb4, 0xb4b4),
                        (CHILD + 4, object),
                        (CHILD + 0xd4, entity),
                        (0x614100 + 0xc, mode),
                        (ARGS, 2),
                    ];
                    out.push(case(0x0b6df0, eax(9), &[1, ARGS, 3], &words));
                }
            }
        }
    }
    out.push(case(0x0b6df0, eax(9), &[1, ARGS, 3], &[(0x611100, 0)]));
    out.push(case(0x0b6df0, eax(9), &[1, ARGS, 3], &[(TABLE + 0x38, 0)]));
}

fn setters(out: &mut Vec<Case>) {
    let handle = SALT << 16;
    for held in [0, 0x40] {
        out.push(case(0x0b73b0, eax(handle), &[], &[(OBJECT + 0xc0, held)]));
    }
    for set in [0, 1] {
        for definition in [0, 0x1_0000] {
            let words = [(DEFINITION, definition), (OBJECT + 4, 0x1_0005)];
            out.push(case(0x0b9d70, eax(handle), &[set], &words));
        }
    }
    for mask in [0, 0x80] {
        out.push(case(0x0bae80, [ARGS, mask, 0, 0, 0, 0], &[0x1ff], &[]));
    }
    out.push(case(0x0bb780, eax(handle), &[0x77], &[]));
    out.push(case(0x0bb7b0, eax(handle), &[], &[]));
    for found in [0, 1, 3] {
        for entity in [u32::MAX, 4] {
            let words = [(OBJECT + 0xd4, u32::MAX), (CHILD + 0xd4, entity)];
            out.push(case(0x0bb7f0, eax(0), &[], &words).finding(found));
            out.push(case(0x0bb8f0, eax(0), &[], &words).finding(found));
        }
    }
}

fn prediction(out: &mut Vec<Case>) {
    let handle = SALT << 16;
    for definition in [0, u32::MAX] {
        for now in [0, 1] {
            out.push(case(0x0bbe00, ecx(definition), &[now], &[]));
        }
        out.push(case(0x0bbe60, ecx(definition), &[], &[]));
        out.push(case(0x0bbe90, ecx(definition), &[], &[]));
    }
    for child in [u32::MAX, handle | 1] {
        for answer in [0, 1] {
            let words = [(OBJECT + 0x10, child)];
            out.push(case(0x0bbec0, eax(0), &[handle, 1], &words).answering(answer));
        }
    }
    out.push(case(0x0bbec0, eax(0), &[u32::MAX, 1], &[]));
}

fn children(out: &mut Vec<Case>) {
    let handle = SALT << 16;
    for variant in [0xff, 0, 1] {
        for count in [0, 1, 3] {
            for created in [u32::MAX, handle | 1] {
                let block = VARIANTS + 0x38 * variant;
                let words = [
                    (OBJECT + 0xb0, variant << 8),
                    (OBJECT + 0xc0, 0x0005_0000),
                    (block + 0x1c, count),
                    (block + 0x20, NAMES),
                    (NAMES + 0xc, 8),
                    (NAMES + 0x1c, u32::MAX),
                    (NAMES + 0x2c, 9),
                ];
                if variant == 0xff && count != 0 {
                    continue;
                }
                out.push(case(0x0be760, eax(0), &[handle], &words).answering(created));
            }
        }
    }
    for child in [u32::MAX, handle | 1] {
        for next in [u32::MAX, handle | 1] {
            for definition in [u32::MAX, 0, 5] {
                let words = [(OBJECT + 0xc, child), (OBJECT + 0x10, next)];
                out.push(case(0x0bf8f0, eax(0), &[handle, definition, LIST], &words));
                let words = [(OBJECT + 0x10, child)];
                for list in [u32::MAX, 3] {
                    out.push(case(0x0bf950, eax(handle), &[definition], &words).answering(list));
                }
            }
        }
    }
    out.push(case(0x0bf950, eax(u32::MAX), &[0], &[]));
}

fn attachments(out: &mut Vec<Case>) {
    let groups = [
        *b"ligh", *b"lsnd", *b"effe", *b"cont", *b"lens", *b"MGS2", *b"tdtl", *b"none",
    ];
    for answer in [u32::MAX, 0x42] {
        for count in [0, 1, 9] {
            let mut words = vec![(DEFINITION + 0x94, count), (OBJECT + 0x11c, 0x200 << 16)];
            for i in 0..9 {
                let at = ATTACHMENTS + 0x18 * i;
                let group = groups.get(i as usize).map_or(0, |&g| u32::from_be_bytes(g));
                words.extend([
                    (at, group),
                    (at + 4, if i == 8 { u32::MAX } else { i }),
                    (at + 0xc, 0xabcd_0000 + i),
                    (at + 0x10, 0x100 + i),
                    (at + 0x14, 0x200 + i),
                ]);
            }
            out.push(case(0x0beca0, eax(0), &[SALT << 16], &words).answering(answer));
        }
    }
    for size in [0, 9, 30] {
        let words = [(OBJECT + 0x118, size), (ARGS, 0x0302_0100)];
        let registers = [1, 2, 3, SALT << 16, 5, 6];
        out.push(case(0x0bf890, registers, &[ARGS], &words));
    }
}

fn garbage(out: &mut Vec<Case>) {
    for count in [0, 1] {
        for expiry in [99, 101] {
            for mode in [0, 1, 2] {
                for flags in [0, 1] {
                    for answer in [0, 1] {
                        let words = [
                            (LIST, count),
                            (LIST + 4, SALT << 16),
                            (ENTRIES, SALT | flags << 16),
                            (OBJECT + 0x20, expiry),
                        ];
                        let args = [mode, LIST, 0, ARGS, 0, 0];
                        out.push(case(0x0bf2c0, eax(0), &args, &words).answering(answer));
                    }
                }
            }
        }
    }
    out.push(case(0x0bf360, eax(1), &[0; 6], &[]));
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    disposal(&mut out);
    activation_cases(&mut out);
    setters(&mut out);
    prediction(&mut out);
    children(&mut out);
    attachments(&mut out);
    garbage(&mut out);
    out
}

/// The bytes a callee's `ret` pops.
fn popped(target: u32) -> u32 {
    match target {
        0x108d30 | 0x0b8540 | 0x0b77d0 | 0x0b9b90 | 0x1c35f0 | 0x108f60 => 4,
        ITERATOR_NEXT | 0x16e5e0 | 0x1dedb0 | 0x17bab0 | 0x0b7b40 => 4,
        0x0bb950 | 0x0b83b0 | 0x0b8460 | 0x188f90 => 8,
        0x0b7930 | 0x0b8ee0 => 12,
        0x0ba6f0 | 0x1766b0 => 16,
        0x0c0230 => 20,
        // The two freeing callbacks take the block.
        0x12020 | 0x12030 => 4,
        _ => 0,
    }
}

/// A callee's effects: it clobbers the scratch registers and answers. The
/// iterator alternates the two objects, and `0x108d30` fills its out byte.
fn callee(
    target: u32,
    call: usize,
    (answer, found): (u32, u32),
    cpu: &mut CpuAbi,
    iterator: u32,
    mut write: impl FnMut(u32, u32),
) {
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    cpu.eax = answer;
    if target == ITERATOR_NEXT {
        if call < found as usize {
            write(iterator + 8, SALT << 16 | (call as u32 % 2));
            cpu.eax = [OBJECT, CHILD][call % 2];
        } else {
            cpu.eax = 0;
        }
    }
    if target == 0x108d30 {
        write(cpu.ebx, answer);
    }
}

/// The callees that are not methods of this module.
fn external() -> Vec<u32> {
    let mut out: Vec<_> = targets()
        .filter(|&t| !entries().any(|e| e == t))
        .chain(CALLBACKS)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn mapped() -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
        .unwrap();
    for (start, end) in [GLOBALS, DATA] {
        mem.map_zeroed(start, end - start, Permissions::RW).unwrap();
    }
    mem
}

fn roots() -> Vec<Root> {
    entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
        })
        .collect()
}

#[test]
fn entries_are_in_address_order() {
    assert_eq!(SITES.len(), 21);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_object_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut pristine = image.ram.clone();
    if pristine.bytes.len() < DATA.1 as usize {
        pristine.bytes.resize(DATA.1 as usize, 0);
    }
    let roots = roots();
    for (index, case) in cases().into_iter().enumerate() {
        let label = format!("case {index}, {:#x}", case.entry);
        let mut ram = pristine.clone();
        let mut mem = mapped();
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
        let answers = (case.answer, case.found);
        // One count for the iterator, shared with the oracle's order.
        let iterations = Arc::new(AtomicUsize::new(0));
        for target in external() {
            let iterations = iterations.clone();
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut m = ctx.memory();
                let call = if target == ITERATOR_NEXT {
                    iterations.fetch_add(1, Ordering::Relaxed)
                } else {
                    0
                };
                let iterator = m.u32(c.esp.wrapping_add(4))?;
                callee(target, call, answers, c, iterator, |a, v| {
                    m.set_u32(a, v).unwrap()
                });
                m.ret(c, popped(target))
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
            ..CpuAbi::default()
        };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let external = external();
        let mut iterated = 0;
        for calls in 0.. {
            assert!(calls < 1000, "{label}: the original does not return");
            // Stops at a callee however it is reached: the reset ends in a
            // jump to one.
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                c.eip == HARNESS_EXIT || external.contains(&c.eip)
            })
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            let mut c = lifted::cpu::from_interp(&oracle);
            let target = c.eip;
            if target == HARNESS_EXIT {
                break;
            }
            let read = |ram: &[u8], a: u32| {
                u32::from_le_bytes(ram[a as usize..a as usize + 4].try_into().unwrap())
            };
            let resume = read(&ram.bytes, c.esp);
            let iterator = read(&ram.bytes, c.esp + 4);
            callee(target, iterated, answers, &mut c, iterator, |a, v| {
                assert!(ram.load(a, &v.to_le_bytes()));
            });
            if target == ITERATOR_NEXT {
                iterated += 1;
            }
            c.eip = resume;
            c.esp += 4 + popped(target);
            oracle = lifted::cpu::to_interp(&c);
        }
        let result = Runner { max_transfers: 200 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{label}: {result:?}"
        );
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        let m = rt.memory();
        for a in (DATA.0..DATA.1)
            .step_by(4)
            .chain(WORLD.iter().map(|w| w.0).filter(|&a| a < GLOBALS.1))
        {
            let at = a as usize;
            let original = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
            assert_eq!(m.u32(a).unwrap(), original, "{label} at {a:#x}");
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_cyclic_sibling_list_faults() {
    let image = crate::callback_abi::image();
    let mut mem = mapped();
    for &(at, value) in WORLD {
        mem.set_u32(at, value).unwrap();
    }
    // Object 0 is its own sibling and matches nothing.
    let handle = SALT << 16;
    mem.set_u32(OBJECT + 0x10, handle).unwrap();
    for (i, value) in [HARNESS_EXIT, handle, 5, LIST].into_iter().enumerate() {
        mem.set_u32(SP + 4 * i as u32, value).unwrap();
    }
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots()).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let mut cpu = CpuAbi {
        eip: 0x0bf8f0,
        esp: SP,
        ..CpuAbi::default()
    };
    let result = Runner { max_transfers: 20 }.run(&mut cpu, &mut ctx, 0x0bf8f0);
    assert!(
        matches!(
            ctx.event(result.event_id),
            Some(Event::MemoryFault { fault, .. })
                if fault.reason == FaultReason::InvalidOperation
        ),
        "{result:?}"
    );
}
