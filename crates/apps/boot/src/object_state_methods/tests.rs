use super::*;
use crate::callback_abi::assert_memory;
use runtime::{Event, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

const START: u32 = 0x610000;
const END: u32 = 0x620000;
const SP: u32 = 0x61f000;
const TABLE: u32 = 0x611000;
const ENTRIES: u32 = 0x611100;
const OBJ: u32 = 0x612000;
const PARENT: u32 = 0x613000;
const DEF: u32 = 0x614000;
const COMPONENT: u32 = 0x615000;
const SYSTEM: u32 = 0x616000;
const OUT: u32 = 0x617000;
const LIST: u32 = 0x618000;
const H: u32 = 0xc1230001;
const ROOT: u32 = 0x56780002;
const SALT: u32 = H >> 16;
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

#[test]
fn unmasked_scale_comparison_preserves_frame_and_fault_pc() {
    let mut m = Guest::new();
    m.map_zeroed(0x45d000, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(SP - 0x1000, 0x1000, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        eax: H,
        esi: 7,
        esp: SP,
        mxcsr: 0x1f00,
        ..Default::default()
    };
    c.xmm[3] = u128::from(f32::NAN.to_bits()).to_le_bytes();
    let t = motion::set_scale(0xb7680, &mut c, &mut m).unwrap();
    assert_eq!(t, TransferAbi::fault(0));
    assert_eq!((c.eip, c.esp, c.esi), (0xb768c, SP - 4, H));
    assert_eq!(m.u32(c.esp).unwrap(), 7);
    assert_eq!(c.mxcsr & 1, 1);
}

fn fixture(entry: u32, n: u32) -> (CpuAbi, Vec<(u32, u32)>) {
    let mut c = CpuAbi {
        eip: entry,
        esp: SP,
        eax: H,
        ebx: OUT,
        ecx: OUT,
        edx: H,
        esi: H,
        edi: H,
        ebp: 0x5555_5555,
        eflags: 0xad7,
        xmm: [[0xaa; 16]; 8],
        mxcsr: 0x1f80,
        ..Default::default()
    };
    let kind = [0, 1, 6, 6, 6, 7, 31, 34][n as usize];
    let flag = n & 1;
    let mut args = vec![flag];
    let mut words = vec![
        (OBJECTS, TABLE),
        (TABLE + 0x24, 12),
        (TABLE + 0x38, 3),
        (TABLE + 0x44, ENTRIES),
        (ENTRIES + 12, SALT | kind << 24),
        (ENTRIES + 16, 3),
        (ENTRIES + 20, OBJ),
        (ENTRIES + 32, PARENT),
        (PARENT + 0x14, NONE),
        (PARENT + 0xb4, 0),
        (PARENT + 0x116, 0x250),
        (PARENT + 0x28, 42),
        (PARENT + 0x2c, 43),
        (OBJ, 0x10100000),
        (OBJ + 4, 0x80004100 | ((n & 2) << 8)),
        (OBJ + 0x14, NONE),
        (OBJ + 0x18, 2),
        (OBJ + 0x28, 1),
        (OBJ + 0x2c, 2),
        (OBJ + 0x30, 3),
        (OBJ + 0x34, 4),
        (OBJ + 0x38, 5),
        (OBJ + 0x40, 11),
        (OBJ + 0x44, 12),
        (OBJ + 0x48, 13),
        (OBJ + 0x4c, 14),
        (OBJ + 0xa0, 3.0f32.to_bits()),
        (OBJ + 0xaa, 0xfe),
        (OBJ + 0xb0, 0xfd00),
        (OBJ + 0xb4, if n == 0 { NONE } else { 0 }),
        (OBJ + 0xc0, 0xf20a_ffff),
        (OBJ + 0xc4, 111),
        (OBJ + 0xc8, 222),
        (OBJ + 0x10e, 0x200),
        (OBJ + 0x112, if n == 1 { 0xffff } else { 0 }),
        (OBJ + 0x118, 0x03000000 | n * 10),
        (OBJ + 0x124, 0x04000030),
        (OBJ + 0x210, ONE),
        (OBJ + 0x214, 0x80000000),
        (OBJ + 0x218, 0x3f800001),
        (OBJ + 0x21c, 0x3f000000),
        (OBJ + 0x300, 0x01020304),
        (OBJ + 0x304, 0x55667788),
        (OBJ + 0x418, 0xdeadbeef),
        (OBJ + 0x41c, 0xfa112233),
        (OBJ + 0x420, 0xabcdef98),
        (TAGS, DEF + 0x500),
        (DEF + 0x508, DEF),
        (DEF + 0x38, if n == 1 { NONE } else { 0x3344 }),
        (DEF + 0x94, 2),
        (DEF + 0x98, DEF + 0x100),
        (DEF + 0x108, 99),
        (DEF + 0x120, 100),
        (PHYSICS, COMPONENT + 0x100),
        (COMPONENT + 0x144, COMPONENT),
        (COMPONENT + 0x18, [0, 0xff, 2, 1, 0, 1, 0, 0][n as usize]),
        (COMPONENT + 0x74, 2),
        (COMPONENT + 0x70, COMPONENT + 0x200),
        (COMPONENT + 0x240, COMPONENT + 0x300),
        (COMPONENT + 0x2a0, COMPONENT + 0x300),
        (COMPONENT + 0x33c, COMPONENT + 0x400),
        (COMPONENT + 0x470, ONE),
        (COMPONENT + 0x474, 0x40000000),
        (COMPONENT + 0x478, 0xc0400000),
        (GLOBALS, SYSTEM),
        (SYSTEM + 4, if flag == 0 { 0x7fff } else { 0xffff }),
        (NAMES, LIST),
        (LIST, H),
        (LIST + 4, ROOT),
        (LIST + 8, H),
        (LIST + 639 * 4, ROOT),
        (0x4e0350, SYSTEM + 0x100),
        (SYSTEM + 0x148, 3),
        (0x510c54, SYSTEM + 0x200),
        (SYSTEM + 0x208, 99),
        (0x4687b0, SYSTEM + 0x300),
        (SYSTEM + 0x308, ONE),
        (SP, HARNESS_EXIT),
    ];
    match entry {
        0xb6760 => {
            c.eax = OUT;
            words.extend([
                (OUT, if n == 0 { NONE } else { 1 }),
                (OUT + 4, if n == 1 { NONE } else { 2 }),
            ]);
        }
        0xb67a0 => c.ecx = COMPONENT,
        0xb7290 => match n {
            0 => words.push((ENTRIES + 12, SALT | 0x10000)),
            1 => words.push((ENTRIES + 16, NONE)),
            2 => words.push((OBJ + 0x14, ROOT)),
            3 => words.push((OBJ + 4, 0)),
            4 | 5 => words.push((ENTRIES + 12, SALT)),
            _ => {}
        },
        0xb7680 => {
            if n == 0 {
                c.eax = NONE;
            }
            let scale = [
                ONE, ONE, 0, 0x7fc00000, 0x40000000, 0x40800000, ONE, 0x80000000,
            ][n as usize];
            c.xmm[3][..4].copy_from_slice(&scale.to_le_bytes());
        }
        0xb77d0 => {
            c.eax = if n & 2 != 0 { OUT + 16 } else { 0 };
            args = vec![if flag != 0 { OUT } else { 0 }];
            words.extend([
                (OUT, if n == 5 { 0x7fc00000 } else { 0 }),
                (OUT + 4, if n == 7 { ONE } else { 0 }),
                (OUT + 24, if n >= 4 { 0xc0000000 } else { 0 }),
            ]);
        }
        0xb7880 => args = vec![11, 22, 33, 44, 55],
        0xb87b0 => args = vec![H],
        0xb8840 | 0xbc190 | 0xbf5d0 => {}
        0xb88e0 => c.edi = OUT,
        0xb89b0 => {
            args = vec![OUT + 4];
            words.extend([
                (OUT, if n == 0 { NONE } else { H }),
                (0x4de2e4, SYSTEM + 0x400),
                (SYSTEM + 0x424, 32),
                (SYSTEM + 0x444, SYSTEM + 0x500),
                (SYSTEM + 0x524, ROOT),
                (SYSTEM + 0x528, if flag == 0 { NONE } else { ROOT }),
            ]);
        }
        0xb8c40 => {
            c.ecx = H;
            c.eax = n.wrapping_sub(1);
        }
        0xb9c60 => words.push((OBJ + 4, 0x80000000 | ((n >> 1) & 1))),
        0xb9ef0 | 0xba300 | 0xba160 => {
            if flag != 0 {
                words.push((OBJ + 0x14, ROOT));
            }
            if entry == 0xba300 {
                c.eax = OUT;
                c.ecx = H;
            }
            if entry == 0xba160 {
                args = vec![OUT];
            }
        }
        0xba410 | 0xba6f0 => {
            if n == 3 {
                words.push((OBJ + 0x1a, NONE));
            }
            if n == 4 {
                words.push((OBJ + 0x12c, 2));
            }
            args = vec![H, flag, n & 2, 0x33];
        }
        0xba690 => {
            c.esi = OUT;
            c.edi = if flag != 0 { OUT + 4 } else { 0 };
            c.ebx = if n & 2 != 0 { OUT + 8 } else { 0 };
            args = vec![if n & 4 != 0 { OUT + 12 } else { 0 }];
            if n == 0 {
                words.push((OBJ + 0x118, 0x0300ffef));
            }
        }
        0xbad50 => {
            c.esi = OUT;
            c.edi = n.wrapping_sub(1);
        }
        0xbae20 => {
            match n {
                0 => c.eax = NONE,
                1 => c.eax = H + 3,
                2 => words.push((ENTRIES + 12, 0)),
                3 => c.eax = 1,
                _ => {}
            }
            args = vec![if n == 4 { 0 } else { NONE }];
        }
        0xbaff0 => {
            c.edi = OUT + 16;
            args = vec![OUT + 32];
        }
        0xbb760 => c.eax = [NONE, 0, 1, 639, 640, 65536, 0x8000, 0x12340002][n as usize],
        0xbb880 | 0xbfcc0 => args = vec![ROOT],
        0xbc100 => {
            if n == 0 {
                c.eax = NONE;
            }
        }
        0xbf090 => match n {
            0 => words.push((OBJ + 0xac, NONE)),
            1 => words.push((SYSTEM + 0x148, 0)),
            _ => {}
        },
        0xbfc30 => {
            c.ecx = if n == 3 { NONE } else { H };
            c.eax = 1 + flag;
        }
        _ => unreachable!(),
    }
    words.extend(
        args.into_iter()
            .enumerate()
            .map(|(i, a)| (SP + 4 + 4 * i as u32, a)),
    );
    (c, words)
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        0xba350 | 0xbd020 | 0xb7740 | 0xb9b90 | 0x142a60 | 0x1c54b0 | 0xbaeb0 | 0x108ef0 => 4,
        0x1c4b00 | 0x1cae40 | 0x183910 => 8,
        0xbef30 => 20,
        0x1c4c50 => 32,
        0x16d660 => 40,
        _ => 0,
    }
}

// Scratch registers are deliberately different on return. Writes through
// output arguments exercise the resumed frame and both iterator walks.
fn answer(c: &mut CpuAbi, n: u32, iteration: u32, first: u32) -> Vec<(u32, u32)> {
    let mut writes = vec![];
    c.eax = match c.eip {
        0xbaeb0 if iteration < n % 4 => {
            writes.push((first + 8, H + iteration));
            OBJ + iteration * 16
        }
        0xbaeb0 => 0,
        0x1c4c50 => {
            if n & 1 != 0 {
                writes.push((SP + 20, H));
                for i in 0..6 {
                    writes.push((SP - 24 + i * 4, 0x12345670 + i));
                }
            }
            n & 1
        }
        0xb9d20 => n >> 2,
        0x183910 => n & 1,
        0x16d1d0 => 1,
        0x16d220 if n & 2 != 0 => NONE,
        0x16d220 => 0x77,
        _ => 0xabc00000 | n,
    };
    c.ecx = 0xabc10000 | n;
    c.edx = 0xabc20000 | n;
    c.eflags = 0x246;
    c.eflags_defined = 0x8d5;
    writes
}

struct Call {
    before: CpuAbi,
    data: Vec<u8>,
    after: CpuAbi,
    writes: Vec<(u32, u32)>,
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn object_state_matches_original_at_every_call_and_return() {
    let _retail = sim_objects::object_names::at(sim_objects::limits::ObjectLimits::RETAIL.names);
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut reached = BTreeSet::new();
    let data = START as usize..END as usize;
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
            let mut iteration = 0;
            loop {
                let step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100000)
                    .unwrap_or_else(|e| panic!("{label}: {e}"));
                if step == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                let (target, resume) = (step.target_pc, step.resume_pc);
                assert_eq!(step, TransferAbi::call(target, resume), "{label}");
                assert!(
                    site.targets.contains(&target) && site.resumes.contains(&resume),
                    "{label} {step:?}"
                );
                assert!(calls.len() < 64, "{label}");
                reached.insert(resume);
                let before = lifted::cpu::from_interp(&oracle);
                let mut after = before;
                let first = ram.read_u32(before.esp + 4).unwrap();
                let writes = answer(&mut after, n, iteration, first);
                if target == 0xbaeb0 {
                    iteration += 1;
                }
                calls.push_back(Call {
                    before,
                    after,
                    writes: writes.clone(),
                    data: ram.bytes[data.clone()].to_vec(),
                });
                for (a, v) in writes {
                    assert!(ram.load(a, &v.to_le_bytes()));
                }
                after.eip = resume;
                after.esp += 4 + pop_bytes(target);
                oracle = lifted::cpu::to_interp(&after);
            }
            let mut dispatch = Dispatch::default();
            let root = Root {
                entry,
                feature: FEATURE.into(),
                point: NAME.into(),
            };
            install(&mut dispatch, image.xbe, &[root]).unwrap();
            let calls = Arc::new(Mutex::new(calls));
            for &target in site.targets {
                let calls = calls.clone();
                let label = label.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let call = calls.lock().unwrap().pop_front().expect("unexpected call");
                    assert_eq!(*c, call.before, "{label} at {target:#x}");
                    let mut m = ctx.memory();
                    assert_memory(&m, START, &call.data, &label);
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
    assert_eq!(
        reached,
        SITES
            .iter()
            .flat_map(|s| s.resumes.iter().copied())
            .collect()
    );
}

#[test]
fn parent_cycle_returns_a_guest_fault() {
    let mut m = Guest::new();
    m.map_zeroed(0x4e0000, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    for (a, v) in [
        (OBJECTS, TABLE),
        (TABLE + 0x44, ENTRIES),
        (ENTRIES + 20, OBJ),
        (OBJ + 0x14, H),
    ] {
        m.set_u32(a, v).unwrap();
    }
    let mut c = CpuAbi {
        eax: OUT,
        ecx: H,
        esp: SP,
        ..Default::default()
    };
    let fault = queries::location(0xba300, &mut c, &mut m).unwrap_err();
    assert_eq!(fault.reason, FaultReason::InvalidOperation);
    assert_eq!(fault.addr, H);
}

#[test]
fn scale_resume_traps_after_the_first_store() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    let root = OBJ + 0x200;
    m.write(OBJ + 0x10e, 0x200u16.to_le_bytes()).unwrap();
    m.set_u32(root + 0x1c, ONE).unwrap();
    m.set_u32(root + 0x10, 0x7f800001).unwrap();
    let mut c = CpuAbi {
        edi: OBJ,
        esp: SP,
        mxcsr: 0x1f00,
        ..Default::default()
    };
    c.xmm[2] = u128::from(2.0f32.to_bits()).to_le_bytes();
    c.xmm[3] = u128::from(ONE).to_le_bytes();
    let transfer = motion::set_scale(0xb76dd, &mut c, &mut m).unwrap();
    assert_eq!(transfer, TransferAbi::fault(0));
    assert_eq!((c.eip, c.esp), (0xb7701, SP));
    assert_eq!(m.u32(root + 0x1c).unwrap(), 2.0f32.to_bits());
    assert_eq!(m.u32(root + 0x10).unwrap(), 0x7f800001);
}

/// The last name of Halo 3's `120_halo` has its object found and given back.
/// Both stop at the table's end, in a scenario with more names than that too.
#[test]
fn a_name_up_to_the_table_end_is_found_and_given_back() {
    const TABLE_OF_NAMES: u32 = 0x630000;
    const SCENARIO: u32 = 0x634000;
    const LAST: u32 = 1351;
    const PAST: u32 = 0x800;
    let _ours = sim_objects::object_names::at(PAST);
    let mut m = Guest::new();
    m.map_zeroed(0x4de000, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(0x4e0000, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.map_zeroed(TABLE_OF_NAMES, 0x5000, Permissions::RW).unwrap();
    for (a, v) in [
        (NAMES, TABLE_OF_NAMES),
        (TABLE_OF_NAMES + 4 * LAST, H),
        (TABLE_OF_NAMES + 4 * PAST, H),
        (0x4e0350, SCENARIO),
        (SCENARIO + 0x48, PAST + 0x100),
        (OBJECTS, TABLE),
        (TABLE + 0x44, ENTRIES),
        (ENTRIES + 20, OBJ),
        (OBJ + 0xac, LAST),
    ] {
        m.set_u32(a, v).unwrap();
    }
    for (name, object) in [(LAST, H), (PAST, NONE), (0xffff, NONE)] {
        let mut c = CpuAbi { eax: name, esp: SP, ..Default::default() };
        queries::index_from_name(0xbb760, &mut c, &mut m).unwrap();
        assert_eq!(c.eax, object, "{name}");
    }
    let mut c = CpuAbi { edi: H, esp: SP, ..Default::default() };
    queries::delete_name(0xbf090, &mut c, &mut m).unwrap();
    assert_eq!(c.esp, SP + 4);
    assert_eq!(m.u32(OBJ + 0xac).unwrap(), 0xffff, "the object has no name");
    assert_eq!(m.u32(TABLE_OF_NAMES + 4 * LAST).unwrap(), NONE);
    assert_eq!(m.u32(TABLE_OF_NAMES + 4 * PAST).unwrap(), H, "past the table");
}
