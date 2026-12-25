use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::*;
use crate::callback_abi::{check_snapshot, snapshot};
use lifted::code::Original;
use runtime::{Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const SP: u32 = 0x61f000;
const DATA: std::ops::Range<u32> = 0x610000..0x620000;
/// The image's globals the bodies touch.
const GLOBALS: std::ops::Range<u32> = 0x460000..0x520000;
const CODE: std::ops::Range<u32> = 0x140000..0x340000;
const VIRTUALS: u32 = 0x700000;

const OBJECT: u32 = 0x611000;
const SECOND: u32 = 0x612000;
const VTABLE: u32 = 0x613000;
const LIST: u32 = 0x614000;
const POOL: u32 = 0x615000;

/// Every callee and the argument bytes it pops.
const CALLEES: &[(u32, u32)] = &[
    (0x146b30, 0),
    (0x146b80, 0),
    (0x146de0, 0),
    (0x163ba0, 4),
    (0x1c4040, 12),
    (0x1c51c0, 0),
    (0x1cec30, 0),
    (0x1edbc0, 0),
    (0x2263c0, 0),
    (0x226440, 0),
    (0x278f00, 0),
    (0x279740, 0),
    (0x2d1d3e, 0),
    (0x2df760, 8),
    (0x30bc90, 0),
    (0x30bd50, 4),
    (0x30f2d0, 4),
    (0x30f800, 8),
    (0x321980, 0),
    (0x3312fa, 12),
    // Virtuals: a destructor, a free and an allocation.
    (VIRTUALS, 4),
    (VIRTUALS + 4, 4),
    (VIRTUALS + 8, 8),
];

struct Case {
    entry: u32,
    /// `eax`, `ecx`, `edx`, `ebx`, `esi`, `edi`.
    registers: [u32; 6],
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What each call returns in turn; the last repeats.
    answers: Vec<u32>,
    flags: u32,
}

fn case(entry: u32) -> Case {
    Case {
        entry,
        registers: [0x1111, OBJECT, SECOND, 0x3333, 0x4444, SECOND],
        words: Vec::new(),
        args: vec![OBJECT, 1],
        answers: vec![OBJECT],
        flags: 0xad7 & !0x400,
    }
}

impl Case {
    fn words(mut self, words: &[(u32, u32)]) -> Self {
        self.words.extend_from_slice(words);
        self
    }
    fn answers(mut self, answers: &[u32]) -> Self {
        self.answers = answers.to_vec();
        self
    }
}

fn cases() -> Vec<Case> {
    let mut cases = vec![
        case(0x1c25a0).words(&[(0x4e6080, POOL), (0x4e6084, 0x20)]),
        case(0x1c29d0).words(&[(0x47f048, OBJECT), (0x47f050, 7)]),
        case(0x1c3b20).words(&[
            (0x480118, OBJECT),
            (OBJECT, VTABLE),
            (VTABLE + 0x10, VIRTUALS + 8),
            (0x4e0348, LIST),
            (SECOND + 4, 0x7fff_0000),
        ]),
        case(0x1c3b20).words(&[
            (0x480118, OBJECT),
            (OBJECT, VTABLE),
            (VTABLE + 0x10, VIRTUALS + 8),
            (0x4e0348, LIST),
            (SECOND + 4, 0x000f_0000),
        ]),
        case(0x1c4560),
    ];
    // The release: each answer, with and without a component table destructor.
    for (answer, table) in [(0, VTABLE), (1, 0)] {
        for flags in [0x202, 0x602] {
            let mut c = case(0x1c2600)
                .words(&[
                    (0x479888, POOL + 0x100),
                    (POOL + 0xfc, 0x40),
                    (0x51e9b8, LIST + 0x100),
                    (LIST + 0x130, if table == 0 { 0 } else { OBJECT }),
                    (OBJECT, VTABLE),
                    (VTABLE + 4, VIRTUALS + 4),
                ])
                .answers(&[answer]);
            c.flags = flags;
            cases.push(c);
        }
    }
    // No shape, shared, and last references the allocator keeps or not.
    for shape in [0, OBJECT] {
        for (first, second) in [(1u32, 1u32), (2, 2)] {
            for kept in [0, 1] {
                cases.push(
                    case(0x1c2890)
                        .words(&[
                            (0x4f55b0, shape),
                            (0x47f048, SECOND),
                            (OBJECT, VTABLE),
                            (OBJECT + 4, first << 16),
                            (SECOND, VTABLE),
                            (SECOND + 4, second << 16),
                            (VTABLE, VIRTUALS),
                        ])
                        .answers(&[kept]),
                );
            }
        }
    }
    // A quiet world; a full one with the key absent, present and no list.
    for (count, properties, key, activate, kind) in [
        (3, 0, 0, 0, 0),
        (0x352, 0, 0, 1, 0),
        (0x400, 2, 9, 1, 1),
        (0x400, 2, 0x2001, 1, 1),
    ] {
        let mut c = case(0x1c39c0).words(&[
            (0x47f050, count),
            (OBJECT + 0x30, LIST),
            (OBJECT + 0x34, properties),
            (OBJECT + 0x44, SECOND),
            (SECOND + 0x40, kind),
            (LIST + 8, key),
            (LIST + 12, 0x1234),
        ]);
        c.args = vec![OBJECT, activate];
        cases.push(c);
    }
    // Room already; then failures past the retries, and successes.
    for (count, answers) in [(0x34e, vec![0]), (0x354, vec![0]), (0x350, vec![1])] {
        cases.push(case(0x1c51c0).words(&[(0x47f050, count)]).answers(&answers));
    }
    // No parent, a tagged parent and an untagged chain.
    for (parent, tag) in [
        (0, 0),
        (OBJECT, 0xcabc_abb0),
        (OBJECT, 0xcabc_cab0),
        (OBJECT, 5),
    ] {
        cases.push(case(0x1c55b0).words(&[
            (SECOND + 4, 0x77),
            (SECOND + 0x0c, parent),
            (OBJECT, LIST),
            (LIST + 8, tag),
        ]));
    }
    // Cross the native dispatch boundary and find the marker on link 257.
    let mut deep = case(0x1c55b0).words(&[(SECOND + 12, POOL), (LIST + 8, 0xcabc_abb0)]);
    for i in 0..256 {
        let link = POOL + i * 16;
        deep.words
            .extend([(link, VTABLE), (link + 4, i), (link + 12, link + 16)]);
    }
    deep.words.push((POOL + 256 * 16, LIST));
    cases.push(deep);
    cases.push(case(0x1c58f0));
    cases
}

/// What a callee sees: registers, defined flags, four stack words and `xmm0`.
type Seen = (u32, [u32; 8], u32, u32, [u32; 4], [u8; 16]);

fn seen(target: u32, c: &CpuAbi, word: impl Fn(u32) -> u32) -> Seen {
    (
        target,
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        c.eflags & c.eflags_defined,
        c.eflags_defined,
        std::array::from_fn(|i| word(c.esp + 4 * i as u32)),
        c.xmm[0],
    )
}

fn clobber(cpu: &mut CpuAbi, answer: u32) {
    cpu.eax = answer;
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = (cpu.eflags & 0x400) | 0x246;
}

fn answer(answers: &[u32], call: usize) -> u32 {
    answers.get(call).or(answers.last()).copied().unwrap()
}

#[test]
fn a_parent_cycle_yields_and_resumes_without_saving_edi_twice() {
    let mut m = Guest::new();
    m.map_zeroed(DATA.start, DATA.end - DATA.start, Permissions::RW)
        .unwrap();
    let mut c = start(&case(0x1c55b0));
    let saved = c.edi;
    m.set_u32(c.esp, HARNESS_EXIT).unwrap();
    m.set_u32(SECOND + 12, OBJECT).unwrap();
    m.set_u32(OBJECT, LIST).unwrap();
    m.set_u32(OBJECT + 12, OBJECT).unwrap();
    m.set_u32(OBJECT + 4, 17).unwrap();
    for pc in [0x1c55b0, PARENT_LOOP] {
        let out = shape_key(pc, &mut c, &mut m).ok().unwrap();
        assert_eq!(out, TransferAbi::resume(PARENT_LOOP));
        assert_eq!((c.esp, c.ecx, c.edx), (SP - 4, OBJECT, OBJECT));
        assert_eq!(m.u32(c.esp).unwrap(), saved);
    }
    m.set_u32(LIST + 8, 0xcabc_abb0).unwrap();
    let out = shape_key(PARENT_LOOP, &mut c, &mut m).ok().unwrap();
    assert_eq!(out, TransferAbi::ret(HARNESS_EXIT));
    assert_eq!((c.esp, c.edi, c.eax), (SP + 4, saved, 17));
}

#[test]
fn sites_are_in_address_order_and_their_callees_are_kept() {
    assert_eq!(SITES.len(), 10);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    assert!(TARGETS.windows(2).all(|p| p[0] < p[1]));
    for t in TARGETS {
        assert!(CALLEES.iter().any(|c| c.0 == *t), "{t:#x}");
    }
}

fn native(
    case: &Case,
    image: &lifted::image::Image,
    mem: Guest,
    calls: &Arc<Mutex<Vec<Seen>>>,
) -> (CpuAbi, runtime::Event, Arc<Runtime>) {
    let mut dispatch = Dispatch::default();
    let root = Root {
        entry: case.entry,
        feature: FEATURE.into(),
        point: NAME.into(),
    };
    install(&mut dispatch, image.xbe, &[root]).unwrap();
    for &(target, pop) in CALLEES.iter().filter(|c| c.0 != case.entry) {
        let (calls, answers) = (calls.clone(), case.answers.clone());
        dispatch.register_override(target, "test callee", move |c, ctx, _| {
            let mut m = ctx.memory();
            let mut calls = calls.lock().unwrap();
            let value = answer(&answers, calls.len());
            calls.push(seen(target, c, |a| m.u32(a).unwrap()));
            // An eviction, so the loop ends.
            if target == 0x1c4040 {
                let count = m.u32(BODY_COUNT).unwrap();
                m.set_u32(BODY_COUNT, count - 1).unwrap();
            }
            clobber(c, value);
            m.ret(c, pop)
        });
    }
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let mut cpu = start(case);
    let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, case.entry);
    let event = ctx.event(result.event_id).expect("an event").clone();
    (cpu, event, rt)
}

fn start(case: &Case) -> CpuAbi {
    let [eax, ecx, edx, ebx, esi, edi] = case.registers;
    CpuAbi {
        eip: case.entry,
        esp: SP,
        eax,
        ecx,
        edx,
        ebx,
        ebp: 0x6666,
        esi,
        edi,
        eflags: case.flags,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    }
}

/// The case's memory, as the guest's pages and as the oracle's flat image.
fn memory(case: &Case, image: &lifted::image::Image) -> (Guest, ir::interp::FlatMemory) {
    let mut ram = image.fixture_ram(DATA);
    let mut mem = Guest::new();
    for range in [GLOBALS, DATA] {
        let len = range.end - range.start;
        mem.map_zeroed(range.start, len, Permissions::RW).unwrap();
        assert!(ram.load(range.start, &vec![0; len as usize]));
    }
    mem.map_zeroed(CODE.start, CODE.end - CODE.start, Permissions::RX)
        .unwrap();
    mem.map_zeroed(VIRTUALS, 0x1000, Permissions::RX).unwrap();
    let args = case
        .args
        .iter()
        .enumerate()
        .map(|(i, &v)| (SP + 4 + 4 * i as u32, v));
    for (a, value) in case
        .words
        .iter()
        .copied()
        .chain([(SP, HARNESS_EXIT)])
        .chain(args)
    {
        mem.set_u32(a, value).unwrap();
        assert!(ram.load(a, &value.to_le_bytes()));
    }
    (mem, ram)
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_physics_environment_site_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code: Original = image.original();
    let mut reached = BTreeSet::new();
    for case in cases() {
        let label = format!(
            "{:#x} {:x?} {:x?} {:x?} flags {:x}",
            case.entry, case.words, case.args, case.answers, case.flags
        );
        let (mem, mut ram) = memory(&case, image);
        reached.insert(case.entry);

        let mut oracle = lifted::cpu::to_interp(&start(&case));
        let mut expected_calls = Vec::new();
        for segment in 0.. {
            assert!(segment < 200, "{label}: the oracle did not return");
            // Module disposal tail-jumps into the damage teardown routine.
            let step = lifted::code::segment_with_tails(
                &mut code,
                &mut oracle,
                &mut ram,
                4000,
                &|target| {
                    target == 0x226440 || (target == PARENT_LOOP && !reached.contains(&target))
                },
            )
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            if step == TransferAbi::jump(PARENT_LOOP) {
                reached.insert(PARENT_LOOP);
                continue;
            }
            if step == TransferAbi::ret(HARNESS_EXIT) {
                break;
            }
            let mut c = lifted::cpu::from_interp(&oracle);
            let target = c.eip;
            let &(_, pop) = CALLEES
                .iter()
                .find(|x| x.0 == target && x.0 != case.entry)
                .unwrap_or_else(|| panic!("{label}: unexpected transfer {step:?}"));
            let word =
                |ram: &[u8], a: u32| u32::from_le_bytes(ram[a as usize..][..4].try_into().unwrap());
            let value = answer(&case.answers, expected_calls.len());
            expected_calls.push(seen(target, &c, |a| word(&ram.bytes, a)));
            if target == 0x1c4040 {
                let count = word(&ram.bytes, BODY_COUNT) - 1;
                assert!(ram.load(BODY_COUNT, &count.to_le_bytes()));
            }
            let back = word(&ram.bytes, c.esp);
            clobber(&mut c, value);
            c.eip = back;
            c.esp = c.esp.wrapping_add(4 + pop);
            oracle = lifted::cpu::to_interp(&c);
            // A tail call returns straight to the caller.
            if back == HARNESS_EXIT {
                break;
            }
            reached.insert(back);
        }

        let calls = Arc::default();
        let (cpu, event, rt) = native(&case, image, mem, &calls);
        assert!(matches!(event, Event::HarnessExit), "{label}: {event:?}");
        assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
        let expected = lifted::cpu::from_interp(&oracle);
        assert_eq!(cpu, expected, "{label}");
        let regions = [GLOBALS, DATA].map(|r| (r.start, (r.end - r.start) as usize));
        check_snapshot(
            &regions,
            &rt.memory(),
            &snapshot(&regions, &ram.bytes),
            &label,
        );
    }
    for site in SITES {
        for pc in std::iter::once(&site.entry).chain(site.resumes) {
            assert!(reached.contains(pc), "{pc:#x} not reached");
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_misaligned_vector_faults_at_the_store() {
    let image = crate::callback_abi::image();
    let mut case = case(0x1c58f0);
    case.registers[1] = OBJECT + 4;
    let (mem, _) = memory(&case, image);
    let (cpu, event, _) = native(&case, image, mem, &Arc::default());
    assert!(
        matches!(
            event,
            Event::GuestException {
                pc: 0x1c58fd,
                exception: GuestException::GeneralProtection,
                ..
            }
        ),
        "{event:?}"
    );
    assert_eq!(
        (cpu.eip, cpu.eax, cpu.ebp, cpu.esp),
        (0x1c58fd, OBJECT + 4, SP - 4, (SP - 4) & !0xf)
    );
}
