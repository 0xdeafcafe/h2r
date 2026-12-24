use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

/// Globals and `.rdata`, copied from the image.
const DATA: u32 = 0x44_0000;
const DATA_LEN: usize = 0x12_0000;
/// The page with `0x216a50`'s jump table.
const TABLE: u32 = 0x21_6000;
/// Records, names and requests.
const ARENA: u32 = 0x61_0000;
const ARENA_LEN: usize = 0x2000;
const SP: u32 = 0x62_f000;
/// The stack window compared, from `SP - 0x600`.
const STACK_LEN: usize = 0x700;
/// The cache of enumerated files.
const HEAP: u32 = 0x64_0000;
const HEAP_LEN: usize = 0x5_0000;
/// The allocator's vtable slots.
const ALLOCATE: u32 = 0x00f0_0000;
const FREE: u32 = 0x00f0_0010;

const fn a(offset: u32) -> u32 {
    ARENA + offset
}

#[test]
fn the_sites_are_ordered_and_resume_inside_their_bodies() {
    assert_eq!(SITES.len(), 42);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3956);
    assert!(targets().any(|pc| pc == 0x2a_cde0));
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in SITES {
        for &pc in s.pcs {
            assert!(s.entry < pc && pc < s.entry + s.len as u32, "{pc:#x}");
        }
    }
}

#[test]
fn failed_remove_does_not_commit_decrement_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(ARENA, 0x1000, Permissions::RX).unwrap();
    let mut cpu = CpuAbi {
        esi: ARENA,
        eflags: 2,
        ..Default::default()
    };
    let before = cpu;
    let fault = shrink(&mut cpu, &mut mem).unwrap_err();
    assert_eq!(
        (fault.addr, fault.access),
        (ARENA, runtime::guest::Access::Write)
    );
    assert_eq!(cpu, before);
}

#[test]
fn a_remove_keeps_the_carry_of_its_shift() {
    let mut cpu = CpuAbi {
        eflags: CF,
        eflags_defined: CF,
        ..CpuAbi::default()
    };
    assert_eq!(dec(&mut cpu, 1), 0);
    assert_eq!(cpu.eflags & (CF | ZF), CF | ZF);
}

#[derive(Clone)]
struct Case {
    regs: CpuAbi,
    args: Vec<u32>,
    words: Vec<(u32, u32)>,
    /// What each stubbed call returns in EAX; the last one repeats.
    answers: Vec<u32>,
    /// The done and error bytes a queued operation leaves in its status.
    status: (u8, u8),
    /// The bytes a read or write reports moving.
    moved: u32,
}

fn case() -> Case {
    Case {
        regs: CpuAbi {
            eax: 1,
            ecx: a(0x100),
            edx: a(0x200),
            ebx: 0x1111_1111,
            esi: a(0x800),
            edi: a(0x400),
            ebp: 0x8888_8888,
            ..CpuAbi::default()
        },
        args: vec![a(0x200), 2, 3, 4, 5],
        words: vec![],
        answers: vec![1],
        status: (1, 0),
        moved: 0x100,
    }
}

/// The words every case starts from.
fn world() -> Vec<(u32, u32)> {
    let mut words = vec![
        (CACHE, HEAP),
        (HEAP, 2),
        (HEAP + LISTS, 3),
        (HEAP + 0x4_befc, 0x1ff5),
        (ALLOCATOR, ALLOCATE),
        (ALLOCATOR + 4, FREE),
        (0x45_dbcc, 1.0f32.to_bits()),
        (0x55_c15c, 0x7b),
        (0x55_c160, 2),
        (0x55_c164, 5),
        (0x55_c1a8, 7),
        (DEVICE, 2),
        (LANGUAGE, 1),
    ];
    for i in 0..0x50 {
        words.push((a(0x200) + 4 * i, 0x0030_0041 + i));
        words.push((HEAP + LISTS + 4 + 4 * i, 0x200 + i));
    }
    words
}

fn cases(entry: u32) -> Vec<Case> {
    let with = |edit: &dyn Fn(&mut Case)| {
        let mut c = case();
        edit(&mut c);
        c
    };
    let regs = |values: &[u32], set: fn(&mut CpuAbi, u32)| -> Vec<Case> {
        values
            .iter()
            .map(|&v| with(&|c| set(&mut c.regs, v)))
            .collect()
    };
    let words = |lists: &[&[(u32, u32)]]| -> Vec<Case> {
        lists
            .iter()
            .map(|list| with(&|c| c.words = list.to_vec()))
            .collect()
    };
    let answers = |lists: &[&[u32]]| -> Vec<Case> {
        lists
            .iter()
            .map(|list| with(&|c| c.answers = list.to_vec()))
            .collect()
    };
    match entry {
        0x21_5690 => words(&[&[(0x47_ff38, u32::MAX)], &[(0x47_ff38, 4)]]),
        0x21_5720 | 0x21_5b40 => vec![case()],
        0x21_5730 => words(&[&[(IDLE, 0)], &[(IDLE, 0x0101)], &[(IDLE, 0x0100)]]),
        0x21_5790 => words(&[
            &[(IDLE, 0)],
            &[(IDLE, 0x0100), (CACHE, 0)],
            &[(IDLE, 0x0100), (PENDING, 2)],
            &[(IDLE, 0x0100), (PENDING, 3)],
        ]),
        0x21_57c0 => {
            let mut all = regs(&[u32::MAX, 3], |r, v| r.eax = v);
            all.extend(words(&[&[(CACHE, 0)]]));
            all
        }
        0x21_57e0 => [1, 2].map(|event| with(&|c| c.args = vec![event])).into(),
        0x21_5810 => words(&[&[(CACHE, 0)], &[(0x55_c160, 0)], &[]]),
        0x21_5880 => [0x7b, 0x1ff, u32::MAX]
            .map(|next| {
                with(&|c| {
                    c.regs.ecx = a(0x100);
                    c.words = vec![(a(0x100), ALLOCATOR), (0x55_c15c, next)];
                    c.answers = vec![HEAP];
                })
            })
            .into(),
        0x21_6060 => {
            let mut all = vec![];
            for (esi, first, got) in [(0, 0, 1), (a(0x200), 0, 1), (a(0x200), 0x41, 0)] {
                all.push(with(&|c| {
                    c.regs.esi = esi;
                    c.words = vec![(a(0x200), first)];
                    c.answers = vec![got];
                }));
            }
            for compared in [0, 1] {
                all.push(with(&|c| {
                    c.regs.esi = a(0x200);
                    c.answers = vec![1, compared];
                }));
            }
            all
        }
        0x21_60b0 => {
            let mut all = vec![];
            for (edi, idle, got) in [(1 << 21, 1, 1), (5, 1, 1), (5, 0, 1), (5, 1, 0)] {
                all.push(with(&|c| {
                    c.regs.edi = edi;
                    c.words = vec![(IDLE, idle)];
                    c.answers = vec![got];
                }));
            }
            all
        }
        0x21_6120 => {
            let mut all = vec![with(&|c| c.regs.esi = 0)];
            all.extend(words(&[&[(a(0x800), 0)], &[(CACHE, 0)]]));
            for list in [&[0][..], &[1, 0], &[1, 1, 7, 0], &[1, 1, 7, 5]] {
                all.push(with(&|c| {
                    c.words = vec![(a(0x800), 0x41)];
                    c.answers = list.to_vec();
                }));
            }
            all
        }
        0x21_61d0 | 0x21_6240 => {
            let mut all = vec![];
            for (ok, done, error) in [(0, 0, 0), (1, 1, 0), (1, 1, 1), (1, 0, 0), (1, 0, 1)] {
                all.push(with(&|c| {
                    c.answers = vec![ok, 0];
                    c.status = (done, error);
                }));
            }
            all
        }
        0x21_63d0 => [(1, 2), (2, 1), (2, 2), (1 << 21, 1), (1, 1 << 21)]
            .map(|(left, right)| with(&|c| c.args = vec![left, right]))
            .into(),
        // EAX is an output buffer even when HAS_UNIT fails. Seed it with
        // the nonempty name from world() so the empty-path write is visible.
        0x21_6400 => [0, 1]
            .map(|present| {
                with(&|c| {
                    c.regs.eax = a(0x200);
                    c.args = vec![8];
                    c.answers = vec![present];
                })
            })
            .into(),
        0x21_6c40 | 0x21_7480 => regs(&[0, 1, 9, 10, u32::MAX], |r, v| r.eax = v),
        0x21_6440 => answers(&[&[0, 1], &[0, 0, 0], &[0, 0, 1]]),
        0x21_68b0 => {
            let mut all = vec![];
            for (unlocked, locked, owner) in [(1, 0, 0), (0, 0x100, 9), (0, 0x100, 1), (0, 4, 9)] {
                for (cache, flushed) in [(HEAP, 0), (0, 0), (0, 1)] {
                    for index in [0, 5, 0x100, 0x300] {
                        all.push(with(&|c| {
                            c.regs.eax = a(0x200);
                            c.args = vec![index];
                            c.words = vec![
                                (UNLOCKED, unlocked),
                                (LOCK_INDEX, if locked == 4 { 4 } else { index }),
                                (LOCK_OWNER, owner),
                                (CACHE, cache),
                                (FLUSHED - 3, flushed << 24),
                            ];
                        }));
                    }
                }
            }
            all
        }
        0x21_6990 => [(HEAP, 3), (HEAP, 0), (HEAP, 0x1000), (0, 0)]
            .map(|(cache, count)| {
                with(&|c| {
                    c.regs.ecx = 0;
                    c.args = vec![a(0x200), a(0x600)];
                    c.words = vec![(CACHE, cache), (HEAP + LISTS, count)];
                })
            })
            .into(),
        0x21_69e0 => {
            let mut all = regs(&[0, 0x100, 0x200, 0x500], |r, v| r.ecx = v);
            all.extend(words(&[&[(CACHE, 0)]]));
            all
        }
        // The nine retail slots include two null jumps, tested separately.
        0x21_6a50 => [1, 2, 3, 4, 7, 8, 9]
            .into_iter()
            .map(|kind| {
                with(&|c| {
                    c.regs.eax = a(0x100);
                    c.words = vec![(a(0x144), kind)];
                })
            })
            .collect(),
        0x21_6c70 => [0, 1]
            .map(|debug| {
                with(&|c| {
                    c.args = vec![0x1_5cb8];
                    c.words = vec![(DEBUG_UNIT, debug)];
                    c.answers = if debug == 0 {
                        vec![0x4000]
                    } else {
                        vec![0, 0x4000]
                    };
                })
            })
            .into(),
        0x21_6ce0 => {
            let mut all = vec![];
            for debug in [0, 1] {
                // The free bytes are the answer a case moves.
                for (ok, free) in [(0, 0), (1, 0x4000), (1, 0x3fff), (1, 0x10_0000)] {
                    all.push(with(&|c| {
                        c.regs.eax = 1;
                        c.words = vec![(DEBUG_UNIT, debug)];
                        c.answers = if debug == 0 { vec![ok] } else { vec![0, ok] };
                        c.moved = free;
                    }));
                }
            }
            all
        }
        0x21_6d70 => vec![case()],
        0x21_6da0 => {
            let mut all = vec![];
            for (file, device, found) in [(u32::MAX, 2, 0), (3, u32::MAX, 0), (3, 2, 0), (3, 2, 1)]
            {
                all.push(with(&|c| {
                    c.args = vec![a(0x200), file];
                    c.words = vec![(DEVICE, device)];
                    c.answers = vec![0, found];
                }));
            }
            all
        }
        0x21_7080 => [(0, 2), (HEAP, 0x65), (HEAP, 2)]
            .map(|(cache, count)| with(&|c| c.words = vec![(CACHE, cache), (HEAP, count)]))
            .into(),
        0x21_7300 => [
            (1 << 21, 0, HEAP),
            (0x300, 0x100, 0),
            (0x300, 0x110, HEAP),
            (0x300, 0x100, HEAP),
            (0x100, 0x300, HEAP),
        ]
        .map(|(index, deleted, cache)| {
            with(&|c| {
                (c.regs.eax, c.regs.ecx) = (index, deleted);
                c.words = vec![(CACHE, cache)];
            })
        })
        .into(),
        // The second argument receives the address of the lock byte.
        0x21_7370 => [1, 0]
            .map(|unlocked| {
                with(&|c| {
                    c.args = vec![0x100, a(0x600)];
                    c.words = vec![(UNLOCKED, unlocked)];
                })
            })
            .into(),
        0x21_73d0 => {
            let mut all = vec![];
            for cache in [0, HEAP] {
                for list in [
                    &[0][..],
                    // Cached, then differing, locked, built and queued.
                    &[1, 1, 0, 0, 1],
                    &[1, 1, 0, 0, 0],
                    &[1, 0, 1, 1],
                    &[1, 0, 0],
                ] {
                    all.push(with(&|c| {
                        c.args = vec![7, 8, 9];
                        c.words = vec![(CACHE, cache)];
                        c.answers = list.to_vec();
                    }));
                }
            }
            all
        }
        0x21_74b0 | 0x21_7520 => answers(&[&[0], &[1, 0, 1]]),
        0x21_7590 => answers(&[
            &[0, u32::MAX],
            &[1, 0, u32::MAX],
            &[1, 0, 9, 1, 0, 1],
            &[0, 9, 0, 1],
        ]),
        0x2a_ccd0 => with_request(),
        0x2a_cd60 => [u32::MAX, 3]
            .map(|queued| with(&|c| c.answers = vec![0, queued]))
            .into(),
        0x2a_cee0 => [u32::MAX, 3]
            .map(|queued| {
                with(&|c| {
                    c.args = vec![a(0x800)];
                    c.answers = vec![queued];
                })
            })
            .into(),
        0x2a_cf40 => vec![with(&|c| c.regs.eax = a(0x800))],
        0x2a_d380 | 0x2a_d400 => {
            let mut all = vec![];
            for (size, seek, ok, moved) in [
                (0x100, 0, 1, 0x100),
                (0x3_0010, 0x10, 1, 0x2_0000),
                (0x100, 0x10, 0, 0x100),
                (0x100, 0x10, 1, 0x80),
                (0x100, 0x99, 1, 0x100),
            ] {
                all.push(with(&|c| {
                    let start = if seek == 0 { 0 } else { 0x10 };
                    c.words = vec![
                        (a(0x884), 5),
                        (a(0x888), 6),
                        (a(0x88c), a(0x900)),
                        (a(0x890), size),
                        (a(0x894), start),
                        (a(0x898), start),
                    ];
                    c.answers = vec![seek, ok];
                    c.moved = moved;
                }));
            }
            all
        }
        0x2a_d5b0 => [(u32::MAX, 0), (5, 0), (u32::MAX, 9), (5, 9)]
            .map(|(first, second)| with(&|c| c.words = vec![(a(0x884), first), (a(0x888), second)]))
            .into(),
        0x2a_d760 => [0, 1]
            .map(|built| {
                with(&|c| {
                    c.regs.eax = a(0x800);
                    c.words = vec![(a(0x87c), built)];
                })
            })
            .into(),
        _ => panic!("no case for {entry:#x}"),
    }
}

/// A queued read's request, named or not.
fn with_request() -> Vec<Case> {
    let mut c = case();
    c.args = vec![0, a(0x300)];
    c.words = vec![
        (a(0x300), 0x10),
        (a(0x304), 0x20),
        (a(0x308), 0x30),
        (a(0x30c), a(0x600)),
    ];
    vec![c]
}

#[test]
fn empty_variant_slots_dispatch_the_null_target() {
    let mut mem = Guest::new();
    mem.map_zeroed(TABLE, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(ARENA, 0x1000, Permissions::RW).unwrap();
    for kind in [5, 6] {
        let mut cpu = CpuAbi {
            eax: ARENA,
            esp: SP,
            ..CpuAbi::default()
        };
        mem.set_u32(ARENA + 0x44, kind).unwrap();
        let transfer = variant_file_type(0x21_6a50, &mut cpu, &mut mem).unwrap();
        assert_eq!(transfer, TransferAbi::jump(0));
        assert_eq!((cpu.ecx, cpu.esp), (kind - 1, SP));
    }
}

/// The stack bytes a stubbed callee pops.
fn pops(target: u32) -> u32 {
    match target {
        APPEND | 0x21_6440 | 0x13_68f0 | 0x21_62b0 | 0x21_6400 | 0x21_6c70 | 0x2d_5f65
        | 0x2a_cee0 | 0x21_64c0 | 0x33_1276 | 0x2d_1f3a | ALLOCATE | FREE => 4,
        0x21_6da0 | 0x21_7370 | 0x33_1125 | 0x33_122f | 0x1a_17d0 => 8,
        0x21_73d0 => 0xc,
        0x2a_cf80 | 0x02_0670 | 0x2d_5838 | 0x2a_df70 | 0x2d_2488 => 0x10,
        0x2a_da70 | 0x2a_dec0 | 0x2d_2241 | 0x2d_232e => 0x14,
        0x33_0df2 => 0x18,
        _ => 0,
    }
}

/// The bytes a callee leaves behind.
fn outputs(entry: u32, target: u32, cpu: &CpuAbi, ram: &[u8], case: &Case) -> Vec<(u32, Vec<u8>)> {
    let arg = |n: u32| {
        let at = (cpu.esp + 4 + 4 * n) as usize;
        u32::from_le_bytes(ram[at..at + 4].try_into().unwrap())
    };
    let (done, error) = case.status;
    let status = |at: u32| vec![(at, vec![done, 0, error, 0, 0x34, 0x12, 0, 0])];
    match target {
        CACHED_ENTRY => vec![(cpu.eax, vec![b'a', 0, b'b', 0])],
        FORMAT => vec![(cpu.esi, b"u:\\\0".to_vec())],
        HAS_UNIT => vec![(cpu.edx, vec![b'e'])],
        SOUND_IDLE => match entry {
            0x21_5730 | 0x21_60b0 => vec![(IDLE, vec![1])],
            0x21_7370 => vec![(UNLOCKED, vec![1])],
            // The caller's status at `[esp+4]`.
            _ => vec![(cpu.esp + 8, vec![1])],
        },
        0x21_62b0 => status(arg(0)),
        0x21_73d0 => status(arg(2)),
        0x2d_5838 => vec![(arg(1), [case.moved.to_le_bytes(), [0; 4]].concat())],
        0x2d_2241 | 0x2d_232e => vec![(arg(3), case.moved.to_le_bytes().to_vec())],
        _ => vec![],
    }
}

fn effect(target: u32, c: &mut CpuAbi, answer: u32) {
    c.eax = answer;
    c.ecx = 0x4444;
    // The type lookup preserves EDX, which its caller reads back.
    if target != 0x21_6a50 {
        c.edx = 0xdead;
    }
    c.eflags = 0xad7;
}

struct Boundary {
    target: u32,
    cpu: CpuAbi,
    memory: Vec<u8>,
    answer: u32,
    writes: Vec<(u32, Vec<u8>)>,
}

const REGIONS: [(u32, usize); 4] = [
    (DATA, DATA_LEN),
    (ARENA, ARENA_LEN),
    (SP - 0x600, STACK_LEN),
    (HEAP, HEAP_LEN),
];

fn snapshot(ram: &[u8]) -> Vec<u8> {
    REGIONS
        .iter()
        .flat_map(|&(base, len)| ram[base as usize..][..len].iter().copied())
        .collect()
}

fn guest_snapshot(m: &Guest) -> Vec<u8> {
    let mut all = vec![];
    for (base, len) in REGIONS {
        let mut part = vec![0; len];
        m.read_bytes(base, &mut part, 1).unwrap();
        all.extend(part);
    }
    all
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_save_slot_routine_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    for slot in [4, 5] {
        assert_eq!(
            image.xbe.bytes_at(0x21_6a88 + slot * 4, 4).unwrap(),
            &[0; 4]
        );
    }
    let mut ram = image.fixture_ram(ARENA..0x70_0000);
    let data = ram.bytes[DATA as usize..][..DATA_LEN].to_vec();
    for s in SITES {
        // One site a runtime, so its callees that are entries can be stubbed.
        let mut mem = Guest::new();
        mem.map_zeroed(TABLE, 0x1000, Permissions::RW).unwrap();
        mem.write_bytes(TABLE, &ram.bytes[TABLE as usize..][..0x1000], 1)
            .unwrap();
        mem.protect(TABLE, Permissions::RX).unwrap();
        let pages: BTreeSet<_> = [s.entry, ALLOCATE, FREE]
            .into_iter()
            .chain(s.pcs.iter().copied())
            .chain(s.targets.iter().copied())
            .map(|pc| pc & !0xfff)
            .collect();
        for page in pages {
            if page != TABLE {
                mem.map_zeroed(page, 0x1000, Permissions::RX).unwrap();
            }
        }
        mem.map_zeroed(DATA, DATA_LEN as u32, Permissions::RW)
            .unwrap();
        mem.map_zeroed(ARENA, 0x2_0000, Permissions::RW).unwrap();
        mem.map_zeroed(HEAP, HEAP_LEN as u32, Permissions::RW)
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
        let stubs: Vec<u32> = s.targets.iter().copied().chain([ALLOCATE, FREE]).collect();
        for &target in &stubs {
            let expected = expected.clone();
            rt.edit_dispatch(|d| {
                d.register_override(target, "test callee", move |c, ctx, _| {
                    let b = expected.lock().unwrap().pop_front().expect("extra call");
                    assert_eq!(b.target, target);
                    assert_eq!(c, &b.cpu, "{target:#x}");
                    let mut m = ctx.memory();
                    assert!(guest_snapshot(&m) == b.memory, "{target:#x} memory");
                    for (address, value) in b.writes {
                        m.write_bytes(address, &value, 1)?;
                    }
                    effect(target, c, b.answer);
                    m.ret(c, pops(target))
                });
            });
        }
        for (number, case) in cases(s.entry).into_iter().enumerate() {
            let label = format!("{:#x} case {number}", s.entry);
            // The same start in both memories.
            ram.bytes[DATA as usize..][..DATA_LEN].copy_from_slice(&data);
            ram.bytes[ARENA as usize..][..0x2_0000].fill(0);
            ram.bytes[HEAP as usize..][..HEAP_LEN].fill(0);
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
                for (base, len) in [(DATA, DATA_LEN), (ARENA, 0x2_0000), (HEAP, HEAP_LEN)] {
                    m.write_bytes(base, &ram.bytes[base as usize..][..len], 1)
                        .unwrap();
                }
            }
            let mut cpu = case.regs.clone();
            cpu.eip = s.entry;
            cpu.esp = SP;
            cpu.eflags = if number % 2 == 0 { 0xad7 } else { 2 };
            for x in &mut cpu.xmm {
                *x = [0x55; 16];
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut segments = 0;
            let mut calls = 0;
            loop {
                segments += 1;
                assert!(segments <= 64, "{label}: no return");
                let step = lifted::code::segment_with_tails(
                    &mut code,
                    &mut oracle,
                    &mut ram,
                    20_000,
                    &|target| stubs.contains(&target),
                )
                .unwrap_or_else(|e| panic!("{label}: {e:?}"));
                if step == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                let called = lifted::cpu::from_interp(&oracle);
                let target = called.eip;
                assert!(stubs.contains(&target), "{label}: unexpected {step:?}");
                let resume =
                    u32::from_le_bytes(ram.bytes[called.esp as usize..][..4].try_into().unwrap());
                if resume == HARNESS_EXIT {
                    assert_eq!(step, TransferAbi::jump(target), "{label}");
                } else {
                    assert_eq!(step, TransferAbi::call(target, resume), "{label}");
                    assert!(s.pcs.contains(&resume), "{label}: missing {resume:#x}");
                }
                let memory = snapshot(&ram.bytes);
                let writes = outputs(s.entry, target, &called, &ram.bytes, &case);
                for (address, value) in &writes {
                    assert!(ram.load(*address, value));
                }
                let answer = case.answers[calls.min(case.answers.len() - 1)];
                calls += 1;
                let mut back = called.clone();
                effect(target, &mut back, answer);
                back.eip = resume;
                back.esp += 4 + pops(target);
                oracle = lifted::cpu::to_interp(&back);
                expected.lock().unwrap().push_back(Boundary {
                    target,
                    cpu: called,
                    memory,
                    answer,
                    writes,
                });
                // A tail call returns straight to the harness.
                if resume == HARNESS_EXIT {
                    break;
                }
            }
            let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?} {:?}",
                ctx.event(result.event_id)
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
