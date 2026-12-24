use super::*;
use crate::callback_abi::assert_memory;
use runtime::{Event, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

const START: u32 = 0x610000;
const END: u32 = 0x620000;
const SP: u32 = 0x61f000;
const TABLE: u32 = 0x611000;
const A: u32 = 0x612000;
const HEADERS: u32 = 0x613000;
const UNIT: u32 = 0x614000;
const SYSTEM: u32 = 0x615000;
const OUT: u32 = 0x616000;
const H: u32 = 0x81230001;
const U: u32 = 0x92340002;
const DELETED: u32 = 0xb3450003;
const BEHAVIOR: u32 = 0x12000;
const ONE: u32 = 1.0f32.to_bits();

#[test]
fn sites_and_resumes_are_unique() {
    let mut pcs = BTreeSet::new();
    assert!(SITES.windows(2).all(|s| s[0].entry < s[1].entry));
    for site in SITES {
        assert!(pcs.insert(site.entry));
        for &pc in site.resumes {
            assert!(pcs.insert(pc));
            assert!(pc > site.entry && pc < site.entry + site.len as u32);
        }
    }
}

fn fixture(entry: u32, n: u32) -> (CpuAbi, Vec<(u32, u32)>) {
    let mut c = CpuAbi {
        eip: entry,
        esp: SP,
        eax: H,
        ebx: H,
        ecx: H,
        edx: OUT,
        esi: H,
        edi: H,
        ebp: 0x5555_5555,
        eflags: 0xad7,
        xmm: [[0xaa; 16]; 8],
        mxcsr: 0x1f80,
        ..Default::default()
    };
    let flag = n & 1;
    let active = u32::from(n != 0);
    let status = if n == 0 { 3 } else { 1 };
    let index = if n == 4 { 2 } else { flag };
    let mut words = vec![
        (ACTORS, TABLE),
        (TABLE + 0x44, A - 0x888),
        (OBJECTS, TABLE + 0x100),
        (TABLE + 0x144, HEADERS),
        (HEADERS + 32, UNIT),
        (HEADERS + 44, UNIT + 0x500),
        (AI, SYSTEM),
        (TIME, SYSTEM + 0x400),
        (SYSTEM + 0x400, if n == 7 { 0x60000000 } else { 30 << 16 }),
        (SYSTEM + 0x404, (1.0f32 / 30.0).to_bits()),
        (SYSTEM + 0x408, 0x76543210),
        (SYSTEM + 0x36a, if flag == 0 { 0x8000 } else { 0x7fff }),
        (SYSTEM + 6, 3),
        (SYSTEM + 0xa, u32::from(n == 6)),
        (SYSTEM + 12, 5),
        (SYSTEM + 16, u32::from(n == 7)),
        (0x502420, TABLE + 0x200),
        (TABLE + 0x244, SYSTEM + 0x500),
        (SYSTEM + 0x51c, u32::from(n == 3)),
        (0x5044c8, TABLE + 0x300),
        (TABLE + 0x344, SYSTEM + 0x600),
        (SYSTEM + 0x64c, U),
        (0x4687a4, SYSTEM + 0x700),
        (SYSTEM + 0x700, 101),
        (SYSTEM + 0x704, 102),
        (SYSTEM + 0x708, 103),
        (0x4e3b44, SYSTEM + 0x800),
        (SYSTEM + 0x808, SYSTEM + 0x900),
        (
            SYSTEM + 0x9d0,
            if n == 3 {
                0x7fc00000
            } else if flag != 0 {
                ONE
            } else {
                0
            },
        ),
        (0x470fa0, 0xdef0ffff),
        (CURRENT, 0x98765432),
        (UNIT, 0),
        (UNIT + 0x14, NONE),
        (UNIT + 0x2c, if n == 5 { 0xffff } else { 33 }),
        (UNIT + 0x30, 11),
        (UNIT + 0x34, 12),
        (UNIT + 0x38, 13),
        (UNIT + 0xaa, n),
        (
            UNIT + 0x12c,
            if n == 0 {
                H
            } else if n == 1 {
                NONE
            } else {
                DELETED
            },
        ),
        (UNIT + 0x134, 1),
        (UNIT + 0x213, if n == 3 { 0xff } else { 1 }),
        (UNIT + 0x21c, DELETED),
        (UNIT + 0x34c, u32::from(n == 5)),
        (OUT, ONE),
        (OUT + 4, if n >= 4 { 2 } else { 0 }),
        (OUT + 8, 3),
        (A + 6, active | (flag << 8)),
        (A + 0xa, u32::from(n == 2)),
        (A + 0x18, U),
        (A + 0x1c, if n == 0 || n == 7 { NONE } else { 1 }),
        (A + 0x30, if n == 0 { NONE } else { 2 }),
        (A + 0x40, active | ((n * 8) << 16)),
        (A + 0x46, n * 5),
        (A + 0x7c, if n == 7 { NONE } else { 0 }),
        (A + 0x190, [NONE, 0, 1, 2, 3, 4, 0, 1][n as usize]),
        (A + 0x229, u32::from(n == 2 || n == 3)),
        (A + 0x238, ONE),
        (A + 0x23c, 2.0f32.to_bits()),
        (A + 0x240, (-1.0f32).to_bits()),
        (
            A + 0x26c,
            if n == 0 || n == 2 || n == 3 || n == 6 || n == 7 {
                NONE
            } else {
                U
            },
        ),
        (A + 0x2e8, if n == 0 { NONE } else { U }),
        (A + 0x2ee, if n == 4 { 0xffff } else { n }),
        (A + 0x2f2, n | (0xffff << 16)),
        (A + 0x300, DELETED),
        (
            A + 0x304,
            n | ([0, 1, 2, 0xffff, 0x7ffe, 0x7fff, 0x8000, 10][n as usize] << 16),
        ),
        (A + 0x4ac, if n < 4 { 4 } else { 6 }),
        (A + 0x4ba, if n == 1 { 0 } else { 0x8000 }),
        (A + 0x504, status),
        (A + 0x506, u32::from(n == 6)),
        (A + 0x50c, active),
        (A + 0x538, flag | (2 << 8) | (index << 16)),
        (A + 0x548 + index * 28, 3.0f32.to_bits()),
        (A + 0x54c + index * 28, 0x3f800001),
        (A + 0x550 + index * 28, ONE),
        (A + 0x554 + index * 28, if flag != 0 { 0xffff } else { 1 }),
        (A + 0x605, active),
        (A + 0x608, ONE),
        (A + 0x60c, ONE),
        (A + 0x610, ONE),
        (A + 0x614, if n == 1 { 0 } else { 2.0f32.to_bits() }),
        (A + 0x618, ONE),
        (
            A + 0x61c,
            if n == 3 {
                0xffff
            } else if n == 5 {
                0
            } else {
                n
            },
        ),
        (A + 0x5d8, u32::from(n == 4)),
        (
            A + 0x810,
            0x90000000 | if flag == 0 { 0x8000800 } else { 0 },
        ),
        (SP, HARNESS_EXIT),
        (SP + 4, flag),
        (SP + 8, 0x2222),
        (SP + 12, 0x3333),
        (SP + 16, 0x4444),
    ];
    for i in 0..5 {
        if i < 4 {
            words.push((A + 0x90 + i * 64, i));
        }
        let def = SYSTEM + 0x1000 + i * 0x80;
        words.push((0x46eeb8 + i * 4, def));
        for offset in [0x24, 0x28, 0x2c, 0x34] {
            words.push((def + offset, if i == 1 || n == 6 { 0 } else { BEHAVIOR }));
        }
    }
    for i in 0..9 {
        words.push((A + 0x290 + i * 4, 0x12345670 + i));
    }
    match entry {
        0x1e0d50 => {
            words.push((SP + 4, U));
            if n == 1 {
                words.push((A + 24, NONE));
            }
        }
        0x1e11b0 => {
            c.ecx = 0xaaaaaaaa | flag;
            words.push((A + 9, if n == 0 || n == 7 { flag } else { 1 - flag }));
        }
        0x1e1250 => {
            words.push((SP + 4, H));
            if n == 0 {
                words.push((A + 24, NONE));
            }
        }
        0x1e12b0 => {
            words.push((SP + 4, OUT));
            if n == 3 || n == 5 {
                words.extend([
                    (UNIT + 0x134, 0),
                    (UNIT + 0x13a, 0x400),
                    (UNIT + 0x40c, DELETED),
                    (UNIT + 0x514, NONE),
                    (UNIT + 0x52c, 33),
                    (UNIT + 0x634, 1),
                ]);
            }
            if n == 1 {
                words.push((UNIT + 0x14, DELETED));
                words.extend([(UNIT + 0x514, NONE), (UNIT + 0x52c, 33)]);
            }
        }
        0x1e1740 | 0x1e17d0 | 0x1e2150 => {
            c.eax = DELETED;
            words.push((SP + 4, DELETED));
            if flag != 0 {
                for at in [
                    0x3cc, 0x26c, 0x274, 0x5ac, 0x348, 0x300, 0x2e8, 0x7e4, 0x3f8, 0x338, 0x32c,
                    0x344, 0x368, 0x724, 0x7e0, 0x3b4, 0x4b8, 0x68c, 0x6a4, 0x6b4,
                ] {
                    words.push((A + at, DELETED));
                }
                for at in [0x722, 0x688, 0x6a0, 0x6b0] {
                    words.push((A + at, 1));
                }
                words.push((A + 0x4ac, 7));
            }
        }
        0x1e22d0 => {
            words.extend([(SP + 4, H), (A + 0x404, 0x8000)]);
            c.ebx = flag;
        }
        0x1e2930 => c.ecx = U,
        0x1e2990 => {
            if n < 2 {
                words.push((A + 24, NONE));
            }
        }
        0x1e2a00 => {
            c.eax = n >> 1;
            words.push((SP + 4, n & 2));
        }
        0x1e3400 => words.push((SP + 4, if n == 6 { NONE } else { 4 })),
        0x1e34e0 => {
            if n == 3 {
                words.push((A + 0x1c, 0));
            }
        }
        0x1e3b00 => {
            c.esi = U;
            c.edi = OUT;
        }
        0x1e4220 => c.ecx = flag,
        0x1f2fe0 if n == 2 => words.push((A + 0x26c, U)),
        0x1f3100 => {
            if n == 4 {
                words.push((A + 0x538, 1 << 8));
            }
        }
        0x1f3190 => {
            if n == 2 {
                words.push((A + 0x504, 3));
            }
        }
        0x1f57f0 => {
            c.ecx = [
                0x9000011, 0x9000012, 0x9000012, 0xa000010, 0x1000, 0xd00002b, 0xe00002a, NONE,
            ][n as usize];
            if flag == 0 {
                c.edx = 0;
            }
        }
        0x1e1fd0 | 0x1f50e0 | 0x1f5ef0 if n == 0 => words.push((A + 24, NONE)),
        _ => {}
    }
    (c, words)
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        0x1e1250 | 0x25aa10 | 0x1e2a90 | 0xb8540 | 0x28e200 | 0x203360 | 0x1e22d0 | 0x203ed0
        | 0x26dde0 | 0x266640 | 0x267c50 | 0x258660 | 0x1a7cc0 | 0x28f700 | 0x25a380 | 0x1fc7e0
        | 0x1f8780 | 0x1f3230 | 0x110ab0 | 0xe7020 => 4,
        0x1e1a00 | 0xcbf60 | 0x2628f0 | 0xb83b0 | 0xb8460 | 0x1f8a70 | 0x10f340 => 8,
        BEHAVIOR | 0x203d70 => 12,
        0x10f9b0 => 16,
        0x25d020 | 0xcb500 => 24,
        0xfa1a0 => 44,
        _ => 0,
    }
}

fn answer(c: &mut CpuAbi, n: u32) -> Vec<(u32, u32)> {
    let mut writes = vec![];
    c.eax = match c.eip {
        0x1e13f0 => u32::from(n != 0 && n != 1 || n == 1 && c.esi == A && c.ebp == OUT),
        0xbaf80 => U,
        0x1caa40 | 0x210850 => {
            let out = if c.eip == 0x210850 { c.eax } else { c.esi };
            writes.extend([(out, ONE), (out + 4, 0xc0000000), (out + 8, 0x40400000)]);
            0x1234
        }
        0x1f8050 => {
            writes.push((c.edi - 3, (n & 1) << 24));
            0x55
        }
        0x10f9b0 => {
            writes.push((SP - 4, 0x3fc00000));
            n & 1
        }
        0x1f8660 | 0x1f3230 | 0x26c120 | 0x110ab0 | 0xe6900 => n & 1,
        BEHAVIOR => {
            if n == 2 {
                writes.push((A + 0x190, 0));
            }
            0x1234
        }
        _ => 0xd0000000 | n,
    };
    c.ecx = 0x12345678;
    c.edx = 0xc0ffee00 | n;
    c.eflags = 0x247;
    c.eflags_defined = 0x8d5;
    c.xmm[0] = u128::from(ONE).to_le_bytes();
    writes
}

struct Call {
    before: CpuAbi,
    current: u32,
    data: Vec<u8>,
    after: CpuAbi,
    writes: Vec<(u32, u32)>,
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn actor_state_matches_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut reached = BTreeSet::new();
    let data = START as usize..END as usize;
    let mut saw_tail = false;
    for site in SITES {
        let entry = site.entry;
        for n in 0..8 {
            let label = format!("{entry:#x} case {n}");
            let (mut cpu, words) = fixture(entry, n);
            let mut ram = image.fixture_ram(START..END);
            for (addr, v) in words {
                assert!(ram.load(addr, &v.to_le_bytes()));
            }
            let mut mem = Guest::new();
            mem.map_zeroed(0x10000, 0x440000, Permissions::RX).unwrap();
            for region in [0x450000..0x520000, START..END] {
                mem.map_zeroed(region.start, region.end - region.start, Permissions::RW)
                    .unwrap();
                mem.write_bytes(
                    region.start,
                    &ram.bytes[region.start as usize..region.end as usize],
                    1,
                )
                .unwrap();
            }
            let mut calls = VecDeque::new();
            let mut oracle = lifted::cpu::to_interp(&cpu);
            loop {
                let step = lifted::code::segment_with_tails(
                    &mut code,
                    &mut oracle,
                    &mut ram,
                    100000,
                    &|t| t == 0x1f2fe0,
                )
                .unwrap_or_else(|e| panic!("{label}: {e}"));
                if step == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                let target = step.target_pc;
                let before = lifted::cpu::from_interp(&oracle);
                let resume = ram.read_u32(before.esp).unwrap();
                if step == TransferAbi::jump(target) {
                    assert_eq!((entry, target, resume), (0x1f3190, 0x1f2fe0, HARNESS_EXIT));
                    saw_tail = true;
                } else {
                    assert_eq!(step, TransferAbi::call(target, resume), "{label}");
                    assert!(site.resumes.contains(&resume), "{label} {step:?}");
                    reached.insert(resume);
                }
                assert!(
                    site.targets.contains(&target) || target == BEHAVIOR,
                    "{label} {step:?}"
                );
                assert!(calls.len() < 64, "{label}");
                let mut after = before;
                let writes = answer(&mut after, n);
                calls.push_back(Call {
                    before,
                    after,
                    writes: writes.clone(),
                    current: ram.read_u32(CURRENT).unwrap(),
                    data: ram.bytes[data.clone()].to_vec(),
                });
                for (a, v) in writes {
                    assert!(ram.load(a, &v.to_le_bytes()));
                }
                after.eip = resume;
                after.esp += 4 + pop_bytes(target);
                oracle = lifted::cpu::to_interp(&after);
                if resume == HARNESS_EXIT {
                    break;
                }
            }
            let mut dispatch = Dispatch::default();
            let root = Root {
                entry,
                feature: FEATURE.into(),
                point: NAME.into(),
            };
            install(&mut dispatch, image.xbe, &[root]).unwrap();
            let calls = Arc::new(Mutex::new(calls));
            for target in site.targets.iter().copied().chain([BEHAVIOR]) {
                let calls = calls.clone();
                let label = label.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let call = calls.lock().unwrap().pop_front().expect("unexpected call");
                    assert_eq!(*c, call.before, "{label} at {target:#x}");
                    let mut m = ctx.memory();
                    assert_memory(&m, START, &call.data, &label);
                    assert_eq!(m.u32(CURRENT)?, call.current, "{label}");
                    for (a, v) in call.writes {
                        m.set_u32(a, v)?;
                    }
                    *c = call.after;
                    m.ret(c, pop_bytes(target))
                });
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let result = Runner { max_transfers: 128 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            assert!(calls.lock().unwrap().is_empty(), "{label}");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{label}");
            assert_memory(&rt.memory(), START, &ram.bytes[data.clone()], &label);
            assert_memory(
                &rt.memory(),
                0x450000,
                &ram.bytes[0x450000..0x520000],
                &label,
            );
        }
    }
    assert!(saw_tail);
    assert_eq!(
        reached,
        SITES
            .iter()
            .flat_map(|s| s.resumes.iter().copied())
            .collect()
    );
}

#[test]
fn cyclic_parent_chain_faults() {
    let mut m = Guest::new();
    for (a, len) in [(START, END - START), (0x4e0000, 0x1000), (0x504000, 0x1000)] {
        m.map_zeroed(a, len, Permissions::RW).unwrap();
    }
    for (addr, v) in [
        (0x5044c8, TABLE),
        (TABLE + 0x44, SYSTEM),
        (SYSTEM + 24, U),
        (OBJECTS, TABLE + 0x100),
        (TABLE + 0x144, HEADERS),
        (HEADERS + 32, UNIT),
        (UNIT + 0x14, U),
        (UNIT + 0x134, 1),
        (A + 7, 1),
        (A + 0x1c, 0),
    ] {
        m.set_u32(addr, v).unwrap();
    }
    let mut c = CpuAbi {
        esi: A,
        eax: 1,
        esp: SP,
        ..Default::default()
    };
    let err = links::test_activation_cluster_bit_vector(0x1e12d7, &mut c, &mut m).unwrap_err();
    assert_eq!(err, invalid(U));
}

#[test]
fn path_subtraction_fault_preserves_earlier_components() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    // Resume after transforming a relative path point, with an unmasked
    // invalid operation in its second component.
    m.set_u32(SP + 20, ONE).unwrap();
    m.set_u32(SP + 24, 0x7f800001).unwrap();
    m.set_u32(A + 0x5f0, 0xdeadbeef).unwrap();
    let rt = Runtime::new(m, Dispatch::default());
    let mut ctx = ExecCtx::new(rt, 1);
    let mut c = CpuAbi {
        esp: SP,
        edi: A,
        mxcsr: 0x1f00,
        ..Default::default()
    };
    let site = SITES.iter().find(|s| s.entry == 0x1f2fe0).unwrap();
    let step = invoke(site, 0x1f30b3, &mut c, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(step.event_id),
        Some(Event::GuestException {
            pc: 0x1f30cd,
            saved_eip: 0x1f30cd,
            ..
        })
    ));
    assert_eq!((c.eip, c.esp, c.mxcsr & 1), (0x1f30cd, SP, 1));
    let m = ctx.memory();
    assert_eq!(m.u32(A + 0x5ec).unwrap(), ONE);
    assert_eq!(m.u32(A + 0x5f0).unwrap(), 0xdeadbeef);
}
