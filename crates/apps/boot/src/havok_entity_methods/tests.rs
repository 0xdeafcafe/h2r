use super::*;
use runtime::{Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex};

/// Data the cases build, above the image.
const SCRATCH: Range<u32> = 0x60_0000..0x61_0000;
const SP: u32 = 0x60_f000;
/// Where virtual calls go: slot `n` of the one table is `VIRTUAL + n`.
const VIRTUAL: u32 = 0x70_0000;
const TABLE: u32 = SCRATCH.start + 0x200;
const MANAGER: u32 = SCRATCH.start + 0x100;
/// All direct callees fit below the read-only tables and mutable globals.
const CODE: Range<u32> = 0x1_0000..0x38_0000;
const CONSTANTS: Range<u32> = CODE.end..0x46_1000;
const GLOBALS: Range<u32> = CONSTANTS.end..0x58_6000;
const DATA: Range<usize> = 0x46_1180..0x58_6000;

/// Case data at an offset above the shared globals, 16-byte aligned for
/// offsets that are.
fn a(offset: u32) -> u32 {
    SCRATCH.start + 0x1000 + offset
}

#[test]
fn protected_reference_count_leaves_flags_unchanged() {
    let mut m = Guest::new();
    m.map_zeroed(SCRATCH.start, 0x1000, Permissions::READ)
        .unwrap();
    for up in [false, true] {
        let mut cpu = CpuAbi {
            eflags: 0x8d7,
            eflags_defined: 0x41,
            ..CpuAbi::default()
        };
        assert_eq!(
            step_word(&mut cpu, &mut m, SCRATCH.start, up)
                .unwrap_err()
                .addr,
            SCRATCH.start
        );
        assert_eq!((cpu.eflags, cpu.eflags_defined), (0x8d7, 0x41));
    }
}

#[test]
fn the_sites_are_ordered_apart_and_keep_their_callees() {
    assert_eq!(SITES.len(), 19);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    let entries: BTreeSet<_> = entries().collect();
    assert!(targets().all(|t| !entries.contains(&t)));
    let resumes: Vec<_> = SITES.iter().flat_map(|s| s.resumes).collect();
    assert_eq!(resumes.len(), resumes.iter().collect::<BTreeSet<_>>().len());
    for s in SITES {
        assert!(
            s.resumes
                .iter()
                .all(|&r| r > s.entry && r < s.entry + s.len as u32)
        );
    }
    let covered: BTreeSet<_> = cases().iter().map(|c| c.entry).collect();
    assert_eq!(covered, entries);
}

/// What one stubbed callee returns, the argument bytes it pops, and the box
/// it writes through its third argument.
#[derive(Clone, Copy)]
struct Stub {
    eax: u32,
    pop: u32,
    aabb: Option<[f32; 8]>,
}

impl Stub {
    fn registers(self, cpu: &mut CpuAbi) {
        cpu.eax = self.eax;
        cpu.ecx = 0xcccc_cccc;
        cpu.edx = 0xdddd_dddd;
        cpu.eflags = 0x246;
    }

    fn bytes(self) -> Vec<u8> {
        self.aabb
            .iter()
            .flatten()
            .flat_map(|v| v.to_bits().to_le_bytes())
            .collect()
    }
}

fn pops(eax: u32, pop: u32) -> Stub {
    Stub {
        eax,
        pop,
        aabb: None,
    }
}

fn answer(eax: u32) -> Stub {
    pops(eax, 0)
}

#[derive(Clone)]
struct Case {
    entry: u32,
    cpu: CpuAbi,
    memory: Vec<(u32, Vec<u8>)>,
    stubs: Vec<Stub>,
}

impl Case {
    fn new(entry: u32) -> Self {
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            eax: 0x1111_1111,
            ecx: a(0),
            edx: 0x3333_3333,
            ebx: 0x4444_4444,
            ebp: 0x5555_5555,
            esi: 0x6666_6666,
            edi: 0x7777_7777,
            eflags: 0x8d7,
            mxcsr: 0x1f80,
            fs_base: SCRATCH.start,
            ..CpuAbi::default()
        };
        let mut interp = lifted::cpu::to_interp(&cpu);
        interp.x87 = ir::interp::X87::default();
        cpu.x87 = lifted::cpu::from_interp(&interp).x87;
        let case = Self {
            entry,
            cpu,
            memory: Vec::new(),
            stubs: Vec::new(),
        };
        let table: Vec<u32> = (0..64).map(|i| VIRTUAL + 4 * i).collect();
        // The return address, the SEH head, the manager and the one table.
        case.words(SP, &[HARNESS_EXIT])
            .words(SCRATCH.start, &[0x1234_5678])
            .words(MEMORY, &[MANAGER])
            .words(MANAGER, &[TABLE, 0, a(0x2000), 0x1000])
            .words(TABLE, &table)
    }

    fn regs(mut self, f: impl FnOnce(&mut CpuAbi)) -> Self {
        f(&mut self.cpu);
        self
    }

    fn bytes(mut self, at: u32, bytes: &[u8]) -> Self {
        self.memory.push((at, bytes.to_vec()));
        self
    }

    fn words(self, at: u32, words: &[u32]) -> Self {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.bytes(at, &bytes)
    }

    fn floats(self, at: u32, values: &[f32]) -> Self {
        let words: Vec<u32> = values.iter().map(|v| v.to_bits()).collect();
        self.words(at, &words)
    }

    fn args(self, args: &[u32]) -> Self {
        self.words(SP + 4, args)
    }

    fn stubs(mut self, stubs: impl IntoIterator<Item = Stub>) -> Self {
        self.stubs.extend(stubs);
        self
    }
}

fn array_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    all.push(c(0x30bc90).words(a(8), &[0]));
    for (active, island) in [(0u8, 5), (1, u32::MAX), (1, 5)] {
        let mut case = c(0x30bc90)
            .words(a(8), &[a(0x100)])
            .words(a(0x44), &[a(0x200)])
            .words(a(0x224), &[island])
            .bytes(a(0x229), &[active]);
        if active == 1 && island != u32::MAX {
            case = case.stubs([pops(3, 4)]);
        }
        all.push(case);
    }
    for (count, key) in [(0, 7), (3, 7), (3, 8)] {
        for island in [0, a(0x500)] {
            let case = c(0x30bcc0)
                .args(&[key])
                .words(a(8), &[island])
                .words(a(0x88), &[a(0x100), count])
                .words(a(0xfc), &[0; 2])
                .words(a(0x100), &[3, 7, 9]);
            all.push(if island == 0 {
                case
            } else {
                case.stubs([pops(1, 4)])
            });
        }
        for (entry, array) in [(0x30bd10, 0x70), (0x30bd50, 0x60)] {
            all.push(
                c(entry)
                    .args(&[key])
                    .words(a(array), &[a(0x100), count])
                    .words(a(0x100), &[3, 7, 9]),
            );
        }
    }
    for (entry, array) in [(0x30bdc0, 0x88), (0x30be00, 0x70), (0x30be40, 0x60)] {
        for (count, capacity) in [(1, 8), (1, 0x8000_0001), (0, 0), (0x7fff_ffff, 8)] {
            let mut case = c(entry)
                .args(&[a(0x900)])
                .words(a(array), &[a(0x100), count, capacity]);
            if count == (capacity & 0x7fff_ffff) {
                case = case.stubs([answer(0)]);
            }
            all.push(case);
        }
    }
}

fn construction_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    for entry in [0x30bd90, 0x30be80, 0x30beb0] {
        all.push(
            c(entry)
                .args(&[a(0x200)])
                .words(a(0x48), &[0x1234_5678; 6])
                .words(a(0x218), &[0xabcd_0005])
                .stubs([pops(1, 4)]),
        );
    }
    all.push(
        c(0x3114d0)
            .regs(|r| r.ecx = a(0x400))
            .args(&[a(0x100), a(0x200)])
            .floats(a(0x100), &[1.0, 2.0, 3.0, 4.0])
            .floats(a(0x200), &[0.0, 0.0, 0.0, 1.0])
            .stubs([pops(1, 4)]),
    );
    for entry in [0x311890, 0x311920] {
        all.push(c(entry).args(&[a(0x100), a(0x200)]).stubs([pops(1, 8)]));
    }
    for (capacity, free) in [(4, 0x1000), (4, 0), (0, 0x1000), (0x400, 0x1000)] {
        let mut case = c(0x311d10)
            .args(&[capacity])
            .words(MANAGER, &[TABLE, 0, a(0x2000), free]);
        if (capacity * 4 + 0xf) & !0xf > free {
            case = case.stubs([pops(a(0x3000), 4)]);
        }
        all.push(case);
    }
}

fn factory_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let diagonals = [
        [1.0f32, 1.0, 1.0],
        [1.0, 2.0, 3.0],
        [3.0, 3.0, 3.001],
        [0.0, 0.0, 0.0],
        [f32::NAN, 1.0, 1.0],
    ];
    for kind in [1, 2, 3, 4, 5, 6, 7, 0] {
        let shapes = if kind == 1 {
            &diagonals[..]
        } else {
            &diagonals[..1]
        };
        for diagonal in shapes {
            let object = a(0x800);
            let mut stubs = vec![pops(object, 8), pops(object, 8)];
            if kind != 6 {
                stubs.extend([pops(0, 4); 3]);
            }
            all.push(
                c(0x311940)
                    .regs(|r| {
                        r.ecx = a(0x100);
                        r.edi = a(0x200);
                    })
                    .args(&[kind, 0x3f80_0000, a(0x300), a(0x400)])
                    .words(object, &[TABLE])
                    .floats(a(0x300), &[diagonal[0]])
                    .floats(a(0x314), &[diagonal[1]])
                    .floats(a(0x328), &[diagonal[2]])
                    .stubs(stubs),
            );
        }
    }
}

fn deactivator_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let base = |kind: u32, current: u32, references: u32| {
        c(0x311690)
            .args(&[kind])
            .words(a(0x54), &[current])
            .words(a(0x100), &[TABLE, references << 16])
            .words(a(0x200), &[TABLE, references << 16])
            .words(a(0x300), &[TABLE, 2 << 16])
    };
    // An unknown kind, with and without a current one.
    all.push(base(3, 0, 1));
    all.push(base(3, a(0x100), 1).stubs([answer(3)]));
    all.push(base(3, a(0x100), 1).stubs([answer(1)]));
    for (current, references, released) in [
        (0, 1, 1),
        (a(0x100), 5, 1),
        (a(0x100), 1, 1),
        (a(0x100), 1, 0),
    ] {
        let mut stubs = Vec::new();
        if current != 0 {
            stubs.push(answer(9));
            if references == 1 {
                stubs.push(answer(released));
                if released == 0 {
                    stubs.push(pops(0, 4));
                }
            }
        }
        all.push(base(1, current, references).stubs(stubs));
    }
    for (references, released) in [(5, 1), (1, 1), (1, 0)] {
        let mut stubs = vec![pops(a(0x300), 8), pops(a(0x200), 4), pops(0, 4)];
        if references == 1 {
            stubs.push(answer(released));
            if released == 0 {
                stubs.push(pops(0, 4));
            }
        }
        all.push(base(2, 0, references).stubs(stubs));
    }
}

fn delta_cases(all: &mut Vec<Case>) {
    for (corners, centre) in [
        ([-1.0f32, -2.0, -3.0, 0.0, 1.0, 2.0, 3.0, 0.0], [0.0f32; 4]),
        (
            [0.0, 0.0, 0.0, 0.0, 4.0, 4.0, 4.0, 0.0],
            [5.0, 1.0, 1.0, 1.0],
        ),
        ([f32::NAN; 8], [1.0; 4]),
        ([-1e30, 0.0, 0.0, 0.0, 1e30, 0.0, 0.0, 0.0], [0.0; 4]),
    ] {
        all.push(
            Case::new(0x3117b0)
                .words(a(0xc), &[a(0x100)])
                .words(a(0x3c), &[a(0x200)])
                .words(a(0x100), &[TABLE])
                .floats(a(0x220), &centre)
                .stubs([Stub {
                    aabb: Some(corners),
                    ..pops(0, 12)
                }]),
        );
    }
}

/// The stubs the motion type change consumes, in order.
fn motion_stubs(new: u32, old: u32, world: bool, island: u32, reported: u32) -> Vec<Stub> {
    let mut stubs = vec![answer(old)];
    if new == old {
        return stubs;
    }
    let simulated = |kind: u32| kind != 6 && kind != 7;
    let (now, was) = (simulated(new), simulated(old));
    if now && !was {
        stubs.push(answer(island));
        if island == 0 {
            return stubs;
        }
    }
    stubs.push(pops(0, 4));
    if world {
        if old == 7 {
            stubs.push(pops(0, 8));
        }
        if new == 7 {
            stubs.push(pops(0, 4));
        }
    }
    let delete = pops(0, 4);
    if !now {
        stubs.extend([pops(a(0x300), 8), pops(a(0x300), 8)]);
        if was {
            stubs.push(pops(0, 4));
        } else {
            stubs.push(answer(island));
            if island != 0 {
                stubs.extend([answer(island), pops(0, 4), answer(island), pops(0, 4)]);
            }
            stubs.push(delete);
        }
    } else if !was {
        stubs.extend([answer(a(0x200)), answer(reported)]);
        if reported != new && new != 1 {
            stubs.extend([pops(0, 4), answer(0), answer(a(0x300)), delete]);
        }
        stubs.extend([pops(0, 4), pops(0, 4), delete]);
    } else if new != 1 {
        stubs.extend([pops(0, 4), answer(0), answer(a(0x300)), pops(0, 4), delete]);
    }
    if world {
        if old == 7 {
            stubs.push(pops(0, 8));
        }
        if new == 7 {
            stubs.push(pops(0, 4));
        }
    }
    stubs.push(answer(0));
    stubs
}

fn motion_type_cases(all: &mut Vec<Case>) {
    for new in [1, 2, 6, 7] {
        for old in [1, 2, 6, 7] {
            for world in [false, true] {
                for (island, reported) in [(0, new), (a(0x200), new), (a(0x200), 4)] {
                    let mut case = Case::new(0x311e40)
                        .args(&[new])
                        .words(a(8), &[if world { a(0x500) } else { 0 }])
                        .words(a(0x3c), &[a(0x100)]);
                    for motion in [a(0x100), a(0x200), a(0x300)] {
                        case = case
                            .words(motion, &[TABLE])
                            .words(motion + 0x14, &[0x3f00_0000, 0x3e80_0000]);
                    }
                    // Values for the factory's mass, which the stubbed
                    // inverse leaves on the x87 stack.
                    for _ in 0..4 {
                        case = case.regs(|r| {
                            x87(r, &mut Guest::new(), 0, &[0xd9, 0xe8]).unwrap();
                        });
                    }
                    all.push(case.stubs(motion_stubs(new, old, world, island, reported)));
                }
            }
        }
    }
}

fn cinfo_cases(all: &mut Vec<Case>) {
    for kind in [1, 6, 7] {
        for active in [0u8, 1] {
            for island in [0, a(0x500)] {
                for (current, reported) in [(0, 2), (a(0x600), 2), (a(0x600), 3)] {
                    let mut stubs = vec![pops(0, 4), answer(kind)];
                    if kind != 7 {
                        for _ in 0..2 {
                            stubs.push(pops(a(0x800), 4));
                            if active == 0 && island != 0 {
                                stubs.push(answer(0));
                            }
                            stubs.push(pops(0, 4));
                        }
                        stubs.push(answer(kind));
                        if kind != 6 {
                            stubs.extend([pops(0, 4); 3]);
                        }
                        if current != 0 {
                            stubs.push(answer(reported));
                        }
                        if current == 0 || reported != 2 {
                            stubs.push(pops(0, 4));
                        }
                    }
                    all.push(
                        Case::new(0x312150)
                            .args(&[a(0x700)])
                            .words(a(0x3c), &[a(0x100)])
                            .words(a(0x44), &[island])
                            .words(a(0x54), &[current])
                            .words(a(0x100), &[TABLE])
                            .words(a(0x600), &[TABLE])
                            .words(a(0x7a0), &[1, 2, 3, 4, 5])
                            .bytes(a(0x7b4), &[kind as u8, 2])
                            .bytes(a(0x800), &[active])
                            .stubs(stubs),
                    );
                }
            }
        }
    }
}

fn cases() -> Vec<Case> {
    let mut all = Vec::new();
    array_cases(&mut all);
    construction_cases(&mut all);
    factory_cases(&mut all);
    deactivator_cases(&mut all);
    delta_cases(&mut all);
    motion_type_cases(&mut all);
    cinfo_cases(&mut all);
    all
}

struct Call {
    target: u32,
    cpu: CpuAbi,
    scratch: Vec<u8>,
    stub: Stub,
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_havok_entity_method_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut reached = BTreeSet::new();
    for (number, case) in cases().into_iter().enumerate() {
        let site = site_at(case.entry).unwrap();
        let what = format!("case {number} at {:#x}", case.entry);
        let body = site.entry..site.entry + site.len as u32;
        let mut ram = image.fixture_ram(SCRATCH);
        for (at, bytes) in &case.memory {
            assert!(ram.load(*at, bytes), "{what}: {at:#x}");
        }
        let mut mem = Guest::new();
        mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
        for range in [CODE, CONSTANTS, GLOBALS, SCRATCH] {
            mem.map_zeroed(range.start, range.end - range.start, Permissions::RW)
                .unwrap();
            let bytes = &ram.bytes[range.start as usize..range.end as usize];
            mem.write_bytes(range.start, bytes, 1).unwrap();
        }
        mem.protect(CODE.start, Permissions::RX).unwrap();
        mem.protect(CONSTANTS.start, Permissions::READ).unwrap();

        // The original, with each callee answered by its stub.
        let mut stubs: VecDeque<_> = case.stubs.iter().copied().collect();
        let mut calls = VecDeque::new();
        let mut oracle = lifted::cpu::to_interp(&case.cpu);
        loop {
            // The factory jumps within its body, but 0x30bd03 tail-jumps
            // to a stub. A call/return-only segment would run that callee.
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 200_000, |c| {
                !body.contains(&c.eip)
            })
            .unwrap_or_else(|e| panic!("{what}: {e}"));
            let target = oracle.eip;
            if target == HARNESS_EXIT {
                break;
            }
            let mut cpu = lifted::cpu::from_interp(&oracle);
            let resume = ram.read_u32(cpu.esp).unwrap();
            let tail = target == CONSTRAINT_REMOVED;
            if tail {
                assert_eq!(resume, HARNESS_EXIT, "{what}");
            } else {
                assert!(site.resumes.contains(&resume), "{what}: {resume:#x}");
                reached.insert(resume);
            }
            let stub = stubs
                .pop_front()
                .unwrap_or_else(|| panic!("{what}: no stub for {target:#x}"));
            calls.push_back(Call {
                target,
                cpu: cpu.clone(),
                scratch: ram.bytes[SCRATCH.start as usize..SCRATCH.end as usize].to_vec(),
                stub,
            });
            if stub.aabb.is_some() {
                let at = (cpu.esp + 12) as usize;
                let out = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
                assert!(ram.load(out, &stub.bytes()), "{what}");
            }
            stub.registers(&mut cpu);
            cpu.esp += 4 + stub.pop;
            cpu.eip = resume;
            oracle = lifted::cpu::to_interp(&cpu);
            if tail {
                break;
            }
        }
        assert!(stubs.is_empty(), "{what}: unused stubs");

        let roots = [Root {
            entry: case.entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let targets: BTreeSet<_> = calls.iter().map(|c| c.target).collect();
        let calls = Arc::new(Mutex::new(calls));
        let rt = Runtime::new(mem, dispatch);
        rt.edit_dispatch(|d| {
            for target in targets {
                let calls = calls.clone();
                let what = what.clone();
                d.register_override(target, "test callee", move |c, ctx, _| {
                    let call = calls.lock().unwrap().pop_front().unwrap();
                    assert_eq!(call.target, target, "{what}");
                    let mut expected = call.cpu.clone();
                    expected.eip = c.eip;
                    assert_eq!(c, &expected, "{what} at {target:#x}");
                    let mut m = ctx.memory();
                    crate::callback_abi::assert_memory(&m, SCRATCH.start, &call.scratch, &what);
                    if call.stub.aabb.is_some() {
                        let out = m.u32(c.esp + 12)?;
                        m.write_bytes(out, &call.stub.bytes(), 1)?;
                    }
                    call.stub.registers(c);
                    m.ret(c, call.stub.pop)
                });
            }
        });
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = case.cpu.clone();
        let result = Runner { max_transfers: 128 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{what}: {result:?}"
        );
        assert!(calls.lock().unwrap().is_empty(), "{what}");
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{what}");
        for range in [SCRATCH.start as usize..SCRATCH.end as usize, DATA] {
            crate::callback_abi::assert_memory(
                &rt.memory(),
                range.start as u32,
                &ram.bytes[range],
                &what,
            );
        }
    }
    let all: BTreeSet<_> = SITES
        .iter()
        .flat_map(|s| s.resumes.iter().copied())
        .collect();
    assert_eq!(reached, all);
}
