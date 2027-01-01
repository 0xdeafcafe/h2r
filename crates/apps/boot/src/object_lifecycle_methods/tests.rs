use super::*;
use crate::callback_abi::assert_memory;
use runtime::{Event, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const START: u32 = 0x610000;
const END: u32 = 0x620000;
const SP: u32 = 0x61f000;
const TABLE: u32 = 0x611000;
const HEADERS: u32 = 0x611100;
const OBJ: u32 = 0x612000;
const PARENT: u32 = 0x613000;
const DEF: u32 = 0x614000;
const MODEL: u32 = 0x614800;
const SYSTEM: u32 = 0x615000;
const OUT: u32 = 0x617000;
const SCENARIO: u32 = 0x618000;
const PLACEMENT: u32 = 0x619000;
const H: u32 = 0x81230001;
const ROOT: u32 = 0xa2340002;
const ONE: u32 = 1.0f32.to_bits();
const TWO: u32 = 2.0f32.to_bits();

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
        ecx: OUT,
        edx: H,
        esi: H,
        edi: H,
        ebp: 0x55555555,
        eflags: 0xad7,
        xmm: [[0xaa; 16]; 8],
        mxcsr: 0x1f80,
        ..Default::default()
    };
    let flag = n & 1;
    let mut words = vec![
        (SP, HARNESS_EXIT),
        (SP + 4, OUT),
        (SP + 8, OUT + 0x100),
        (SP + 12, 1),
        (SP + 16, flag),
        (SP + 20, 0),
        (OBJECTS, TABLE),
        (TABLE + 0x24, 12),
        (TABLE + 0x38, 3),
        (TABLE + 0x44, HEADERS),
        (HEADERS + 12, 0x02058123),
        (HEADERS + 20, OBJ),
        (HEADERS + 24, 0x0000a234),
        (HEADERS + 28, 5),
        (HEADERS + 32, PARENT),
        (OBJ, 1),
        (OBJ + 4, 0x100),
        (OBJ + 12, NONE),
        (OBJ + 16, NONE),
        (OBJ + 20, NONE),
        (OBJ + 0x1c, NONE),
        (OBJ + 0x20, 87),
        (OBJ + 0x2c, if n == 2 { NONE } else { 10 }),
        (OBJ + 0x30, TWO),
        (OBJ + 0x34, ONE),
        (OBJ + 0x38, 0),
        (OBJ + 0x3c, ONE),
        (OBJ + 0x64, TWO),
        (OBJ + 0x68, 0x40012345),
        (OBJ + 0x6c, 0x41000000),
        (OBJ + 0x70, ONE),
        (OBJ + 0x74, 0x3f123456),
        (OBJ + 0x78, 0xbfe00000),
        (OBJ + 0x7c, 0xbfe00000),
        (OBJ + 0x80, TWO),
        (OBJ + 0x84, 0x40200000),
        (OBJ + 0xa0, TWO),
        (OBJ + 0xaa, 2),
        (OBJ + 0xb4, NONE),
        (OBJ + 0xc0, 0x40),
        (OBJ + 0x110, 0x03000060),
        (OBJ + 0x116, 0x0400),
        (OBJ + 0x13c, if n == 1 { 5 } else { NONE }),
        (OBJ + 0x240, 0xff),
        (PARENT + 4, 0x400),
        (PARENT + 12, NONE),
        (PARENT + 16, NONE),
        (PARENT + 20, NONE),
        (PARENT + 0x116, 0x300),
        (PARENT + 0x13c, if n == 2 || n == 4 { 7 } else { NONE }),
        (PARENT + 0x15c, if flag == 0 { ONE } else { 0xbf800000 }),
        (PARENT + 0x240, 255),
        (TAGS, TABLE + 0x400),
        (TABLE + 0x418, DEF),
        (TABLE + 0x428, MODEL),
        (DEF + 2, flag << 9),
        (DEF + 0x38, 2),
        (DEF + 0x98, DEF + 0x100),
        (DEF + 0x128, if n < 2 { 0 } else { 123 }),
        (MODEL + 4, 3),
        (MODEL + 0x28, 0x42800000),
        (MODEL + 0x7c, MODEL + 0x100),
        (MODEL + 0x104, NONE),
        (MODEL + 0x160, 0),
        (MODEL + 0x1bc, 1),
        (SCENE, SYSTEM),
        (SYSTEM, 1),
        (SYSTEM + 4, 0x8000),
        (SYSTEM + 8, H),
        (SYSTEM + 24, 0x7fffffff),
        (0x4e6948, SYSTEM),
        (SYSTEM + 0x1138, 32),
        (SYSTEM + 0x11b8, 32),
        (0x510c54, TABLE + 0x200),
        (TABLE + 0x208, 72),
        (0x4e8c24, TABLE + 0x300),
        (TABLE + 0x324, 0x21c),
        (TABLE + 0x344, OUT + 0x400),
        (OUT + 0x400, 0x8123),
        (OUT + 0x42c, if n == 6 { NONE } else { ROOT }),
        (0x4de2d0, OUT + 0x800),
        (OUT + 0x804, if n < 2 { H } else { NONE }),
        (0x4e0350, SCENARIO),
        (SCENARIO + 0x4c, SCENARIO + 0x100),
        (
            SCENARIO + 0x144,
            if n == 5 { 0xffff0000 } else { 0x00020000 },
        ),
        (0x468630, SCENARIO + 0x200),
        (SCENARIO + 0x20a, 0x02000180),
        (SCENARIO + 0x20e, 0x28),
        (SCENARIO + 0x184, PLACEMENT - 0x50),
        (
            PLACEMENT,
            if n == 4 {
                0xffff
            } else if n == 5 {
                0xffff0001
            } else {
                0x10001
            },
        ),
        (OUT, ONE),
        (OUT + 4, 0xc0012345),
        (OUT + 8, TWO),
        (0x45dbc0, ONE),
        (0x45dbd8, 0),
        (0x45dbdc, ONE),
        (0x45dce8, ONE),
        (0x45e01c, 0x3f490fdb),
        (0x45e370, 0x46c00000),
    ];
    match entry {
        0xb93b0 => {
            words.extend([
                (SP + 4, ROOT),
                (SP + 8, H),
                (OBJ + 4, if n == 0 { 0x80 } else { 0x100 }),
            ]);
            if n == 2 {
                words.push((PARENT + 20, H));
            }
            if n == 3 {
                words.push((OBJ + 12, ROOT));
            }
            if n == 4 {
                words.push((OBJ + 0x12c, 1));
            }
            if n == 5 {
                words.push((OBJ + 0xb4, 2));
            }
        }
        0xb9a50 => {
            if n != 0 {
                words.extend([(OBJ + 20, ROOT), (OBJ + 0xaa, n - 1)]);
            }
        }
        0xbb670 => words.extend([(SP + 4, 1), (SP + 8, flag)]),
        0xbb950 => {
            words.extend([
                (SP + 4, flag),
                (SP + 8, if n == 1 { 41 } else { 2 }),
                (
                    OBJ + 4,
                    [0, 0, 0x4000, 0x4000, 0x4000, 0x8000, 0x4000, 0][n as usize],
                ),
            ]);
            if n == 4 {
                words.extend([(SYSTEM + 8, ROOT), (PARENT + 0x1c, H)]);
            }
            if n >= 6 {
                words.push((HEADERS + 12, 0x02008123));
            }
        }
        0xbba80 => {
            if n == 0 {
                words.push((HEADERS + 12, 0x8123));
            }
            if n == 1 {
                words.extend([
                    (OBJ + 20, ROOT),
                    (HEADERS + 24, 0x0001a234),
                    (PARENT + 4, 0x100),
                ]);
            }
            if n == 3 {
                words.push((OBJ + 0x3c, 0x41000000));
            }
            if n == 7 {
                words.push((DEF + 0x38, NONE));
            }
        }
        0xbe6d0 => c.ecx = 1,
        0xbeb30 => {
            words.push((SP + 4, H));
            if n == 2 || n == 3 {
                words.push((OBJ + 16, ROOT));
            }
            if n == 4 || n == 5 {
                words.push((OBJ + 20, ROOT));
            }
            if n == 6 {
                words.push((OBJ + 0x12c, 8));
            }
        }
        0xbee60 => {
            words.extend([
                (OBJ + 4, 0x137),
                (OBJ + 0x11c, if n == 0 { 0 } else { 0x02000038 }),
            ]);
            for (i, k) in [0, 1, 2, 3, 7, 255, 1].into_iter().enumerate() {
                words.extend([
                    (OBJ + 0x200 + 8 * i as u32, k),
                    (
                        OBJ + 0x204 + 8 * i as u32,
                        if i == 6 { NONE } else { i as u32 + 100 },
                    ),
                ]);
            }
        }
        0xbf0f0 => c.eax = PLACEMENT,
        0xbfa40 => {
            words.push((SP + 4, if flag == 0 { 0 } else { OUT }));
            if n == 1 {
                words.push((OBJ + 20, ROOT));
            }
            if n == 2 {
                words.push((OBJ + 0x112, 0xffff));
            }
            if n == 3 {
                words.push((DEF + 0x38, NONE));
            }
            if n == 4 {
                words.push((MODEL + 4, NONE));
            }
            if n == 5 {
                words.push((OUT, 2));
            }
        }
        _ => {}
    }
    (c, words)
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        0x142a60 | 0xb87b0 | 0xb9b90 | 0xbd020 | 0xbadc0 | 0xbd090 | 0xb7b40 | 0x108b10
        | 0xa7870 | 0xb8bd0 => 4,
        0xb8600 | 0x1c36f0 | 0xc3260 | 0x17bbd0 => 8,
        0xb75a0 | 0xb8d30 | 0xbab40 | 0xd5060 => 12,
        0xbef30 | 0xbf0f0 | 0xbdc40 => 20,
        0x1697c0 => 24,
        0xb7430 => 36,
        _ => 0,
    }
}

// Exercise the external callee contracts with identical writes at each
// boundary. The recursive child walk runs the method on both sides.
fn answer(c: &mut CpuAbi, n: u32) -> Vec<(u32, u32)> {
    let mut writes = vec![];
    c.eax = match c.eip {
        0x141590 => {
            let out = c.eax;
            for (i, bits) in [
                if n == 0 {
                    ONE
                } else if n == 7 {
                    0x7fc00000
                } else {
                    TWO
                },
                ONE,
                0x3f780000,
                0xbf800000,
                TWO,
                0x40200000,
                ONE,
                0xbf000000,
                0x3f955555,
                0x3f923456,
                ONE,
                TWO,
                ONE,
            ]
            .into_iter()
            .enumerate()
            {
                writes.push((out + 4 * i as u32, bits));
            }
            out
        }
        0x142a60 => c.ecx,
        0xbaf80 => ROOT,
        0xb9d20 => n & 1,
        0xb8a80 => {
            if n == 1 {
                0xffff
            } else if n == 2 {
                4
            } else {
                5
            }
        }
        0xb8b20 => 5,
        0x16bc00 => {
            if c.edx == 0 {
                0
            } else {
                NONE
            }
        }
        0xb8d30 => {
            writes.extend([(c.ebx + 0x60, 0), (c.ebx + 0x64, 0), (c.ebx + 0x68, 0)]);
            1
        }
        0x30bf0 => {
            writes.extend([(c.eax, ONE), (c.eax + 4, 0), (c.eax + 8, 0)]);
            1
        }
        0x1697c0 => {
            writes.push((SP - 0x70 + 0x34, if n == 3 { NONE } else { 2 }));
            n & 1
        }
        0xbab40 => {
            writes.push((c.ecx, 0x3f100001));
            1
        }
        0xbadc0 => {
            if c.eax == H {
                OBJ
            } else {
                PARENT
            }
        }
        0xd5060 => u32::from(n != 6),
        0xa7640 => u32::from(n != 3),
        0xb7b40 => {
            if n == 7 {
                NONE
            } else {
                H
            }
        }
        0xbf0f0 => ROOT,
        _ => 0xdeadbeef,
    };
    c.xmm[0] = u128::from(if n == 4 { TWO } else { ONE }).to_le_bytes();
    c.eflags = 0x247;
    c.eflags_defined = 0x8d5;
    writes
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn object_lifecycle_matches_original_at_every_call_and_return() {
    let _retail = sim_objects::object_names::at(sim_objects::limits::ObjectLimits::RETAIL.names);
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut reached = BTreeSet::new();
    let mut saw_tail = false;
    for site in SITES {
        let entry = site.entry;
        for n in 0..8 {
            let (mut c, words) = fixture(entry, n);
            let mut ram = image.fixture_ram(START..END);
            for (addr, v) in words {
                assert!(ram.load(addr, &v.to_le_bytes()));
            }
            let mut mem = Guest::new();
            mem.map_zeroed(0x10000, 0x440000, Permissions::RX).unwrap();
            let ranges = [0x450000..0x520000, START..END];
            for r in &ranges {
                mem.map_zeroed(r.start, r.end - r.start, Permissions::RW)
                    .unwrap();
                mem.write_bytes(r.start, &ram.bytes[r.start as usize..r.end as usize], 1)
                    .unwrap();
            }
            let mut dispatch = Dispatch::default();
            let root = Root {
                entry,
                feature: FEATURE.into(),
                point: NAME.into(),
            };
            install(&mut dispatch, image.xbe, &[root]).unwrap();
            assert!(dispatch.is_context_only(entry));
            for &resume in site.resumes {
                assert!(dispatch.resume_claimed(resume));
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut oracle = lifted::cpu::to_interp(&c);
            for _ in 0..128 {
                let pc = c.eip;
                let label = format!("{entry:#x} case {n} at {pc:#x}");
                assert!(pc == entry || site.resumes.contains(&pc), "{label}");
                let expected = lifted::code::segment_with_tails(
                    &mut code,
                    &mut oracle,
                    &mut ram,
                    100000,
                    &|t| t == 0xcc590,
                )
                .unwrap_or_else(|e| panic!("{label}: {e}"));
                let step =
                    invoke(site, pc, &mut c, &mut ctx).unwrap_or_else(|e| panic!("{label}: {e:?}"));
                assert_eq!(step, expected, "{label}");
                let target = step.target_pc;
                c.eip = target;
                assert_eq!(c, lifted::cpu::from_interp(&oracle), "{label}");
                for r in &ranges {
                    assert_memory(
                        &rt.memory(),
                        r.start,
                        &ram.bytes[r.start as usize..r.end as usize],
                        &label,
                    );
                }
                if step == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                if step == TransferAbi::ret(0xbeb9a) {
                    continue;
                }
                assert!(site.targets.contains(&target), "{label} {step:?}");
                if step == TransferAbi::jump(target) {
                    assert_eq!((entry, target), (0xb9a50, 0xcc590));
                    saw_tail = true;
                    break;
                }
                let resume = ram.read_u32(c.esp).unwrap();
                assert_eq!(step, TransferAbi::call(target, resume), "{label}");
                assert!(site.resumes.contains(&resume), "{label} {step:?}");
                reached.insert(resume);
                if target == entry {
                    continue;
                }
                for (a, v) in answer(&mut c, n) {
                    assert!(ram.load(a, &v.to_le_bytes()));
                    rt.memory().set_u32(a, v).unwrap();
                }
                c.eip = resume;
                c.esp += 4 + pop_bytes(target);
                oracle = lifted::cpu::to_interp(&c);
            }
            assert!(
                matches!(c.eip, HARNESS_EXIT | 0xcc590),
                "{entry:#x} case {n}"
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
fn parent_cycle_does_not_strand_the_visibility_callback() {
    let mut m = Guest::new();
    m.map_zeroed(0x4e0000, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.set_u32(OBJECTS, TABLE).unwrap();
    m.set_u32(TABLE + 0x44, HEADERS).unwrap();
    m.set_u32(HEADERS + 20, OBJ).unwrap();
    m.set_u32(OBJ + 20, H).unwrap();
    let mut c = CpuAbi {
        eax: H,
        esp: SP,
        ..Default::default()
    };
    assert_eq!(
        visibility::object_visible_to_any_player(0xbba80, &mut c, &mut m),
        Err(invalid(H))
    );
}

#[test]
fn unmasked_scale_fault_preserves_the_partially_restored_frame() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.set_u32(SP, 0xfeedfeed).unwrap();
    m.set_u32(SP + 8, ONE).unwrap();
    m.set_u32(DEF + 2, 0x200).unwrap();
    m.set_u32(OBJ + 0xa0, 0x7f800001).unwrap();
    let rt = Runtime::new(m, Dispatch::default());
    let mut ctx = ExecCtx::new(rt, 1);
    let mut c = CpuAbi {
        esp: SP,
        esi: DEF,
        edi: OBJ,
        mxcsr: 0x1f00,
        ..Default::default()
    };
    let site = SITES.iter().find(|s| s.entry == 0xbe6d0).unwrap();
    let step = invoke(site, 0xbe72b, &mut c, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(step.event_id),
        Some(Event::GuestException {
            pc: 0xbe748,
            saved_eip: 0xbe748,
            ..
        })
    ));
    assert_eq!((c.edi, c.esp, c.mxcsr & 1), (0xfeedfeed, SP + 4, 1));
}

#[test]
fn pending_x87_exception_precedes_an_invalid_center_read() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.map_zeroed(0x45d000, 0x1000, Permissions::RW).unwrap();
    m.set_u32(SP + 0x1c, ONE).unwrap();
    m.set_u32(SP + 0x18, TWO).unwrap();
    let rt = Runtime::new(m, Dispatch::default());
    let mut ctx = ExecCtx::new(rt, 1);
    let mut c = CpuAbi {
        esp: SP,
        edi: 0xdead0000,
        mxcsr: 0x1f80,
        ..Default::default()
    };
    c.x87.status |= ir::x87::SW_ES;
    let site = SITES.iter().find(|s| s.entry == 0xbba80).unwrap();
    let step = invoke(site, 0xbbcd3, &mut c, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(step.event_id),
        Some(Event::GuestException {
            pc: 0xbbd13,
            saved_eip: 0xbbd13,
            ..
        })
    ));
}

#[test]
fn garbage_link_fault_preserves_stack_saves_and_list_head() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.map_zeroed(0x4d0000, 0x20000, Permissions::RW).unwrap();
    // A block truncated after the flags word faults before changing either
    // the head or the flags. The register saves and flag tests are visible.
    let truncated = END - 8;
    for (a, v) in [
        (OBJECTS, TABLE),
        (TABLE + 0x44, HEADERS),
        (HEADERS + 20, truncated),
        (truncated + 4, 0),
        (SP + 4, 1),
        (SCENE, SYSTEM),
        (SYSTEM + 8, ROOT),
    ] {
        m.set_u32(a, v).unwrap();
    }
    let mut c = CpuAbi {
        eax: H,
        esi: 7,
        edi: 8,
        esp: SP,
        ..Default::default()
    };
    let fault = links::object_set_garbage(0xbb950, &mut c, &mut m).unwrap_err();
    assert_eq!(
        (fault.addr, fault.access),
        (truncated + 0x1c, Access::Write)
    );
    assert_eq!((c.esp, c.eax, c.edx), (SP - 8, SYSTEM, ROOT));
    assert_eq!(m.u32(SP - 4).unwrap(), 7);
    assert_eq!(m.u32(SP - 8).unwrap(), 8);
    assert_eq!(m.u32(SYSTEM + 8).unwrap(), ROOT);
    assert_eq!(m.u32(truncated + 4).unwrap(), 0);
}
