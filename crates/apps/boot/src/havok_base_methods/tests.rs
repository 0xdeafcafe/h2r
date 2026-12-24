use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex};

/// Data the cases build, above the image.
const SCRATCH: Range<u32> = 0x60_0000..0x61_0000;
const SP: u32 = 0x60_f000;
/// Where virtual calls go.
const VIRTUAL: u32 = 0x70_0000;
const ALLOCATE: u32 = VIRTUAL;
const FREE: u32 = VIRTUAL + 0x10;
const METHOD: u32 = VIRTUAL + 0x20;
const CODE: Range<u32> = 0x1_0000..0x38_0000;
const CONSTANTS: Range<u32> = CODE.end..0x46_1000;
const GLOBALS: Range<u32> = CONSTANTS.end..0x58_6000;
const DATA: Range<usize> = 0x46_1180..0x58_6000;

/// Case data at an offset above the shared globals.
fn a(offset: u32) -> u32 {
    SCRATCH.start + 0x1000 + offset
}

#[test]
fn the_sites_are_ordered_apart_and_keep_their_callees() {
    assert_eq!(SITES.len(), 45);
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

/// What one stubbed callee returns, and the argument bytes it pops.
#[derive(Clone, Copy)]
struct Stub {
    eax: u32,
    pop: u32,
}

impl Stub {
    fn registers(self, cpu: &mut CpuAbi) {
        cpu.eax = self.eax;
        cpu.ecx = 0xcccc_cccc;
        cpu.edx = 0xdddd_dddd;
        cpu.eflags = 0x246;
    }
}

fn answer(eax: u32) -> Stub {
    Stub { eax, pop: 0 }
}

fn pops(eax: u32, pop: u32) -> Stub {
    Stub { eax, pop }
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
        let cpu = CpuAbi {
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
            ..CpuAbi::default()
        };
        let case = Self {
            entry,
            cpu,
            memory: Vec::new(),
            stubs: Vec::new(),
        };
        // The return address and the memory manager.
        case.words(SP, &[HARNESS_EXIT])
            .words(MEMORY, &[SCRATCH.start + 0x100])
            .words(SCRATCH.start + 0x100, &[SCRATCH.start + 0x200])
            .words(SCRATCH.start + 0x200, &[METHOD])
            .words(SCRATCH.start + 0x210, &[ALLOCATE, FREE])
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

    fn args(self, args: &[u32]) -> Self {
        self.words(SP + 4, args)
    }

    fn stubs(mut self, stubs: impl IntoIterator<Item = Stub>) -> Self {
        self.stubs.extend(stubs);
        self
    }
}

fn singleton_cases(all: &mut Vec<Case>) {
    for (i, entry) in [0x2d73f0, 0x2d7460, 0x2d74d0].into_iter().enumerate() {
        let global = SINGLETONS + 4 * i as u32;
        let case = |old: u32, count: u32| {
            Case::new(entry)
                .args(&[a(0x800)])
                .words(global, &[old])
                // The table, then the class size and the reference count.
                .words(a(0), &[a(0x100), count << 16 | 0x20])
                .words(a(0x100), &[METHOD])
        };
        all.push(case(0, 1));
        all.push(case(a(0), 5));
        all.push(case(a(0), 1).stubs([answer(0), pops(7, 4)]));
        all.push(case(a(0), 1).stubs([answer(1)]));
    }
}

fn stream_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    for entry in [0x2d76f0, 0x2d7f40] {
        all.push(c(entry).args(&[0]).stubs([pops(a(0x400), 8)]));
    }
    for (entry, file) in [(0x2d7880, 0), (0x2d7880, 9), (0x2d7aa0, 9)] {
        all.push(c(entry).args(&[a(0x200)]).stubs([answer(file)]));
    }
    for mark in [5, u32::MAX] {
        all.push(
            c(0x2d78c0)
                .args(&[0])
                .words(a(0), &[a(0x100)])
                .words(a(0x124), &[METHOD])
                .stubs([answer(mark)]),
        );
    }
    all.push(
        c(0x2d78e0)
            .words(a(0), &[a(0x100), 0, 17])
            .words(a(0x120), &[METHOD])
            .stubs([pops(1, 8)]),
    );
    for count in [0, 4, u32::MAX] {
        all.push(
            c(0x2d78f0)
                .args(&[a(0x200), 4])
                .words(a(0xc), &[9])
                .stubs([answer(count)]),
        );
    }
    for entry in [0x2d7920, 0x2d7b50] {
        for value in [0, 1] {
            all.push(
                c(entry)
                    .args(&[a(0x200)])
                    .words(a(8), &[value])
                    .bytes(a(0x10), &[value as u8]),
            );
        }
    }
    for entry in [0x2d7930, 0x2d7b70] {
        for result in [0, u32::MAX] {
            all.push(
                c(entry)
                    .args(&[100, 2])
                    .words(a(8), &[9, 9])
                    .stubs([answer(result)]),
            );
        }
    }
    for entry in [0x2d7950, 0x2d7b90] {
        all.push(c(entry).words(a(8), &[9, 9]).stubs([answer(42)]));
    }
    let write = |file: u32| c(0x2d7ad0).args(&[a(0x200), 4]).words(a(8), &[file]);
    all.push(write(0));
    all.push(write(9).stubs([answer(4)]));
    all.push(write(9).stubs([answer(0), answer(0)]));
    let close = |file: u32, owned: u8| c(0x2d7b10).words(a(8), &[file]).bytes(a(0xc), &[owned]);
    all.push(close(0, 1));
    all.push(close(9, 0));
    all.push(close(9, 1).stubs([answer(0)]));
    all.push(c(0x2d7b40).words(a(8), &[0]));
    all.push(c(0x2d7b40).words(a(8), &[9]).stubs([answer(0)]));
}

fn system_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    all.push(c(0x2d7f00).bytes(INITIALIZED, &[0]));
    all.push(c(0x2d7f00).bytes(INITIALIZED, &[1]).stubs([answer(1); 5]));
    all.push(c(0x2d7f70).args(&[a(0x200)]).stubs([answer(0); 2]));
    all.push(
        c(0x2d7f70)
            .args(&[a(0x200)])
            .stubs([answer(a(0x204)), answer(0)]),
    );
    all.push(
        c(0x2d7fb0)
            .args(&[a(0x200)])
            .words(ERROR, &[a(0)])
            .words(a(0), &[a(0x100)])
            .words(a(0x108), &[METHOD])
            .stubs([pops(a(0x300), 4), answer(a(0x400)), answer(0)]),
    );
    all.push(c(0x378af0).words(0x48_0174, &[a(0x200)]));

    // The disabled-message map: pairs at `+0x14`, their count at `+0x18`.
    let map = |case: Case, count: u32| {
        case.words(a(0x14), &[a(0x100), count])
            .words(a(0x100), &[3, 1, 7, 1, 9, 1])
    };
    for (count, key) in [(0, 7), (3, 7), (3, 8)] {
        all.push(map(c(0x2d7fe0).args(&[a(0x200), key]), count));
        all.push(map(
            c(0x2d81f0)
                .args(&[a(0x200), 2, 5, key])
                .words(a(0), &[a(0x300)])
                .words(a(0x334), &[METHOD])
                .stubs([pops(a(0x400), 4), pops(0, 4)]),
            count,
        ));
    }
    all.push(
        c(0x2d81f0)
            .args(&[a(0x200), 2, 5, 7])
            .words(a(0), &[a(0x300)])
            .words(a(0x334), &[METHOD])
            .stubs([pops(a(0x400), 4), pops(a(0x500), 4)]),
    );
    for entry in [0x2d8030, 0x2d82e0, 0x2d8330] {
        for disabled in [0, 1] {
            let mut stubs = vec![pops(a(0x200), 16)];
            if disabled == 0 {
                stubs.push(pops(0, 28));
            }
            all.push(
                c(entry)
                    .args(&[1, 2, 3, 4, 5])
                    .bytes(a(0x200), &[disabled])
                    .stubs(stubs),
            );
        }
    }
    for count in [0, 3] {
        for key in [7, 9, 8] {
            for enable in [0, 1] {
                let found = count != 0 && key != 8;
                let stubs = match (enable, found) {
                    (1, true) => vec![pops(0, 4)],
                    (0, false) => vec![pops(a(0x200), 4)],
                    _ => Vec::new(),
                };
                all.push(map(c(0x2d8380).args(&[key, enable]).stubs(stubs), count));
            }
        }
    }
}

fn array_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let pairs = |case: Case, count: u32, capacity: u32| {
        case.words(a(0), &[a(0x100), count, capacity])
            .words(a(0x100), &[3, 30, 7, 70, 9, 90])
    };
    for (count, key) in [(0, 7), (3, 3), (3, 7), (3, 9), (3, 8)] {
        all.push(pairs(c(0x2d8410).args(&[a(0x200)]), count, 8).words(a(0x200), &[key]));
    }
    // Found, appended in place, then grown to twice and to the new size.
    for (count, capacity, key) in [(3, 8, 7), (3, 8, 8), (0, 8, 8), (3, 3, 8), (0, 0, 8)] {
        let mut case =
            pairs(c(0x2d8460).args(&[a(0x200)]), count, capacity).words(a(0x200), &[key]);
        if key == 8 && capacity < count + 1 {
            case = case.stubs([answer(0)]);
        }
        all.push(case);
    }

    // String entries: the string, its hash and the value.
    let strings = |case: Case, count: u32, capacity: u32| {
        case.words(a(0), &[a(0x100), count, capacity])
            .words(
                a(0x100),
                &[a(0x300), 1, 10, a(0x310), 2, 20, a(0x320), 2, 30],
            )
            .words(a(0x200), &[a(0x400), 2])
    };
    let lookups: [(u32, &[u32]); 4] = [(0, &[]), (3, &[0]), (3, &[1, 0]), (3, &[1, u32::MAX])];
    for (count, answers) in lookups {
        let compares = || answers.iter().map(|&v| answer(v));
        all.push(strings(c(0x2d8280).args(&[a(0x200)]), count, 8).stubs(compares()));
        all.push(strings(c(0x2d85a0).args(&[a(0x200)]), count, 8).stubs(compares()));
        all.push(strings(c(0x2d8700).args(&[a(0x200)]), count, 8).stubs(compares()));
    }
    for (count, capacity) in [(3, 3), (0, 0)] {
        let mut stubs: Vec<_> = (0..count.min(2)).map(|_| answer(1)).collect();
        stubs.push(answer(0x1234));
        // The last stub answers the growth.
        all.push(strings(c(0x2d85a0).args(&[a(0x200)]), count, capacity).stubs(stubs));
    }

    for capacity in [8, 0x8000_0008] {
        let array = |entry: u32, count: u32| c(entry).words(a(0), &[a(0x100), count, capacity]);
        let mut stubs = vec![pops(a(0x800), 8), answer(0)];
        if capacity & 0x8000_0000 == 0 {
            stubs.push(pops(0, 12));
        }
        all.push(
            array(0x2d9160, 3)
                .args(&[a(0), 16, 12])
                .stubs(stubs.clone()),
        );
        for count in [0, 3, 0x4000_0000] {
            all.push(
                array(0x2d91d0, count)
                    .args(&[a(0), 12])
                    .stubs(stubs.clone()),
            );
        }
    }
}

fn string_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    all.push(
        c(0x2d8ca0)
            .args(&[a(0), 16, a(0x100), 5])
            .stubs([answer(1)]),
    );
    all.push(c(0x2d8cc0).args(&[a(0), a(0x100), 5]).stubs([answer(1)]));
    let pairs: [(&[u8], &[u8]); 8] = [
        (b"\0", b"\0"),
        (b"AbC\0", b"aBc\0"),
        (b"ab\0", b"abc\0"),
        (b"abc\0", b"ab\0"),
        (b"[\0", b"a\0"),
        (b"a\0", b"[\0"),
        (b"\xc0\0", b"Z\0"),
        (b"@Z\0", b"@y\0"),
    ];
    for (left, right) in pairs {
        all.push(
            c(0x2d8ce0)
                .args(&[a(0), a(0x100)])
                .bytes(a(0), left)
                .bytes(a(0x100), right),
        );
    }
    all.push(c(0x2d8d60).args(&[a(0), a(0x100), 0]));
    all.push(c(0x2d8d60).args(&[a(0), a(0x100), 4]).stubs([answer(a(0))]));
    for text in [&b"\0"[..], b"havok\0"] {
        all.push(c(0x2d8d80).args(&[a(0)]).bytes(a(0), text));
        all.push(
            c(0x2d8e10)
                .args(&[a(0)])
                .bytes(a(0), text)
                .stubs([pops(a(0x100), 8)]),
        );
    }
    let source: Vec<u8> = (1..=32).collect();
    for count in [0, 3, 11, 16] {
        for df in [0, DF] {
            let at = if df == 0 { 0 } else { 0x40 };
            all.push(
                c(0x2d8db0)
                    .regs(|r| r.eflags |= df)
                    .args(&[a(0x100 + at), a(at), count])
                    .bytes(a(0), &source)
                    .bytes(a(0x40), &source),
            );
            all.push(
                c(0x2d8de0)
                    .regs(|r| r.eflags |= df)
                    .args(&[a(0x100 + at), 0x1ab, count]),
            );
        }
    }
    all.push(c(0x2d8e50).words(a(4), &[20]).stubs([pops(0, 12)]));
}

fn cases() -> Vec<Case> {
    let mut all = Vec::new();
    singleton_cases(&mut all);
    stream_cases(&mut all);
    system_cases(&mut all);
    array_cases(&mut all);
    string_cases(&mut all);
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
fn each_havok_base_method_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut reached = BTreeSet::new();
    for (number, case) in cases().into_iter().enumerate() {
        let site = site_at(case.entry).unwrap();
        let what = format!("case {number} at {:#x}", case.entry);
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
            // `strncpy` ends in a jump, which a call/return segment would
            // follow into the callee.
            let step = lifted::code::segment_with_tails(
                &mut code,
                &mut oracle,
                &mut ram,
                200_000,
                &|target| target == STRNCPY,
            )
            .unwrap_or_else(|e| panic!("{what}: {e}"));
            if step == TransferAbi::ret(HARNESS_EXIT) {
                break;
            }
            let (target, resume) = (step.target_pc, step.resume_pc);
            let tail = step == TransferAbi::jump(STRNCPY);
            if !tail {
                assert_eq!(step, TransferAbi::call(target, resume), "{what}");
                assert!(site.resumes.contains(&resume), "{what}: {resume:#x}");
                reached.insert(resume);
            }
            let stub = stubs
                .pop_front()
                .unwrap_or_else(|| panic!("{what}: no stub for {target:#x}"));
            let mut cpu = lifted::cpu::from_interp(&oracle);
            let mut scratch = vec![0; (SCRATCH.end - SCRATCH.start) as usize];
            scratch.copy_from_slice(&ram.bytes[SCRATCH.start as usize..SCRATCH.end as usize]);
            calls.push_back(Call {
                target,
                cpu: cpu.clone(),
                scratch,
                stub,
            });
            stub.registers(&mut cpu);
            cpu.esp += 4 + stub.pop;
            if tail {
                // The callee returns for the body.
                oracle = lifted::cpu::to_interp(&cpu);
                break;
            }
            cpu.eip = resume;
            oracle = lifted::cpu::to_interp(&cpu);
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
                    let m = ctx.memory();
                    crate::callback_abi::assert_memory(&m, SCRATCH.start, &call.scratch, &what);
                    call.stub.registers(c);
                    m.ret(c, call.stub.pop)
                });
            }
        });
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = case.cpu.clone();
        let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, case.entry);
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
