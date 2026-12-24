use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const ACTOR: u32 = HEAP + 0x1000;
const OBJECT: u32 = HEAP + 0x2200;
const REFERENCE: u32 = HEAP + 0x2800;
const PROP: u32 = HEAP + 0x3000;
const PROPERTIES: u32 = HEAP + 0x3400;
const POINT: u32 = HEAP + 0x3800;
const OUTPUT: u32 = HEAP + 0x4000;
const SP: u32 = HEAP + 0x4800;
const STOP: u32 = 0xff00_aa00;
const HANDLE: u32 = 0xaffe_0000;
const REGIONS: [(u32, u32); 7] = [
    (0x45_d000, 0x2000),
    (0x47_0000, 0x1000),
    (0x4e_0000, 0x1000),
    (0x4e_6000, 0x1000),
    (0x4f_5000, 0x1000),
    (0x50_2000, 0x1000),
    (HEAP, 0x5000),
];

fn memory() -> Guest {
    let mut m = Guest::new();
    m.map_zeroed(0xb_0000, 0x1d_0000, Permissions::RX).unwrap();
    for (base, len) in REGIONS {
        m.map_zeroed(base, len, Permissions::RW).unwrap();
    }
    m
}

fn world(m: &mut Guest, entry: u32, v: u32) -> CpuAbi {
    for (base, len) in REGIONS {
        m.write_bytes(base, &vec![0; len as usize], 1).unwrap()
    }
    let mut c = CpuAbi {
        esp: SP + 4 * (v & 1),
        eip: entry,
        eax: HANDLE,
        ecx: HANDLE,
        edx: 0xbbbb_0000 | v % 3,
        ebp: 0x1111_2222,
        esi: OUTPUT,
        edi: 0x5555_6666,
        ebx: HANDLE,
        eflags: if v & 1 == 0 { 2 } else { 0x8d7 },
        xmm: [[0x5a; 16]; 8],
        ..CpuAbi::default()
    };
    let s = c.esp;
    let choose = |values: &[u32]| values[v as usize % values.len()];
    let mut write = |address: u32, value: u32| m.set_u32(address, value).unwrap();
    for (i, (global, records)) in [(ACTORS, ACTOR), (REFS, REFERENCE), (OBJECTS, HEAP + 0x800)]
        .into_iter()
        .enumerate()
    {
        let pool = HEAP + 0x100 * i as u32;
        write(global, pool);
        write(pool + 0x44, records);
    }
    write(HEAP + 0x808, OBJECT);
    write(OBJECT, 0x1122_3344);
    write(OBJECT + 0x3dc, if v % 13 == 0 { 1 } else { 2 });
    write(REFERENCE + 0x20, 0x9911_0001);
    write(PROPERTIES + 4, 0x4000_0000);
    write(
        PROPERTIES + 0x14,
        choose(&[0x4040_0000, 0, 0x7fc0_0000, 0xbf80_0000]),
    );
    write(PROP + 0x3c, choose(&[NONE, 0xaffe_0001]));
    write(PROP + 0x44, 0x9911_0002);
    write(PROP + 0x54, 3);
    write(0x45_dbc0, 1f32.to_bits());
    write(0x45_dbf0, 0.5f32.to_bits());
    write(MOVE_TOLERANCE, 1f32.to_bits());
    write(0x45_e1ac, 0x3fe0_0000);
    write(EMPTY_POSITION, NONE);
    write(0x4e_6948, HEAP + 0x500);
    write(HEAP + 0x508, choose(&[1, 2, 0]));
    write(0x4f_55ec, HEAP + 0x600);
    write(s, STOP);
    write(s + 4, HANDLE);
    write(s + 8, 0x1234_0000);
    write(s + 12, 1f32.to_bits());
    write(s + 16, 0x1234_5678);
    write(s + 20, 0x2468_ac00 | v % 2);
    for n in 0..8 {
        write(s - 0x20 + 4 * n, 0xdead_b000 + n);
        write(POINT + 4 * n, 0x1111_1100 + n);
        write(POINT + 0x70 + 4 * n, 0x2222_2200 + n);
        write(ACTOR + 0x238 + 4 * n, 0x3333_3300 + n);
        write(ACTOR + 0x27c + 4 * n, 0x4444_4400 + n);
        write(PROP + 0x48 + 4 * n, 0x5555_5500 + n);
    }
    for n in 0..50 {
        write(OUTPUT + 4 * n, NONE)
    }
    for n in 0..17 {
        write(ACTOR + 0x4ac + 4 * n, NONE)
    }
    write(ACTOR + 0x18, 0x8811_0000);
    write(ACTOR + 0x54, 0x5566_7788);
    write(ACTOR + 0x229, u32::from(v % 5 != 0));
    write(ACTOR + 0x4ac, if v % 3 != 0 { 2 } else { 1 });
    write(ACTOR + 0x40, u32::from(v % 7 != 0));
    write(ACTOR + 0x506, u32::from(v % 13 == 0));
    write(ACTOR + 0x5b4, choose(&[0, 1, 0xffff]));
    write(ACTOR + 0x656, NONE);
    match entry {
        0x1f_4280 => {
            write(ACTOR + 0x270, if v % 4 != 0 { 4 } else { 1 });
            write(ACTOR + 0x5d0, u32::from(v % 11 != 0));
        }
        0x1f_4460 | 0x1f_45c0 => {
            write(s + 4, POINT);
            write(s + 8, choose(&[NONE, 1, NONE]));
            if entry == 0x1f_45c0 {
                write(ACTOR + 0x4ac, if v % 3 != 0 { 3 } else { 0 })
            }
        }
        0x1f_46f0 => {
            write(s + 8, 5);
            write(s + 12, 0x8123_4000);
            write(s + 16, choose(&[0, POINT]));
            write(ACTOR + 0x4ac, choose(&[5, 4, 5]));
            write(ACTOR + 0x4b8, if v % 5 != 0 { 0x8123_4000 } else { 0 });
        }
        0x1f_4810 => {
            write(ACTOR + 0x4ac, if v % 7 != 0 { 7 } else { 0 });
            write(ACTOR + 0x4b8, if v % 13 != 0 { 0x1234_0000 } else { 0 });
            write(
                ACTOR + 0x4d0,
                choose(&[1f32.to_bits(), 1f32.to_bits(), 0x7fc0_0000, 0]),
            );
            write(ACTOR + 0x51c, if v % 3 == 0 { 2 } else { 0x5503 });
            write(ACTOR + 0x520, if v % 11 == 0 { 0 } else { 0x9911_0002 });
        }
        0x1f_5f30 => {
            write(
                ACTOR + 0x450,
                choose(&[NONE, NONE, 0x0400_0089, 0x07ff_0000]),
            );
            write(ACTOR + 0x44c, u32::from(v % 11 == 0));
            write(ACTOR + 0x44b - 3, u32::from(v % 7 == 0) << 24);
            write(ACTOR + 0x225, u32::from(v % 5 == 0));
            write(ACTOR + 0x7fc, choose(&[0, 0x0700_002c]));
            write(ACTOR + 0x84, v % 7);
            write(ACTOR + 0x24, choose(&[0, 2, 3, 16, 0xffff, 1, 2]));
            write(ACTOR + 0x5d0, u32::from(v % 19 == 0));
        }
        0x1f_8780 => {
            write(s + 4, u32::from(v % 7 != 0));
            write(ACTOR + 0x4ac, choose(&[4, 5, 6, 2]));
            write(ACTOR + 0x227, u32::from(v % 11 == 0));
            write(ACTOR + 0x4e8, v % 2);
            write(POINT + 12, if v % 5 != 0 { 0x0040_1122 } else { 0 });
        }
        PATH_REFRESH => {
            let k = v / 10;
            write(s + 8, if k % 2 == 0 { 0 } else { OUTPUT });
            write(0x45_dbd4, 0.5f32.to_bits());
            write(ACTOR + 0x267, u32::from(k == 22));
            write(ACTOR + 0x480, u32::from(k == 23));
            write(ACTOR + 0x504, if k == 20 { 2 } else { 0 });
            write(ACTOR + 0x4ac, v % 10);
            write(ACTOR + 0x229, u32::from(k % 3 == 1));
            write(ACTOR + 0x4b8, HANDLE);
            write(ACTOR + 0x4c8, if k == 2 { NONE } else { 10 });
            write(ACTOR + 0x4e4, if k % 3 == 0 { NONE } else { 42 });
            write(ACTOR + 0x4d0, if k == 8 { 0 } else { 1f32.to_bits() });
            write(ACTOR + 0x26c, if k % 2 == 0 { NONE } else { 3 });
            write(ACTOR + 0x358, u32::from(k % 3 == 0));
            write(ACTOR + 0x5b2, 1);
            write(
                PROPERTIES,
                if k == 5 {
                    0x30
                } else if k == 9 {
                    0
                } else {
                    0x10
                },
            );
            write(PROPERTIES + 0x30, if k == 5 { 5 } else { 0 });
            write(POINT + 0x14, 0x9911_0001);
        }
        0x1f_90f0 => {
            c.ebx = OUTPUT;
            write(ACTOR + 0x266, v % 3);
            write(ACTOR + 0x26c, 0xaabb_0000);
            write(ACTOR + 0x86, v % 6);
            write(ACTOR + 0x328, v % 7);
            write(ACTOR + 0x3e4, 0x56);
        }
        0x1f_9490 => write(s + 4, 0x8123_4000),
        _ => unreachable!(),
    }
    c
}

/// Every callee is compared at entry. Return the same scratch registers
/// and floating-point values to the two implementations.
fn answer(c: &mut CpuAbi, m: &Guest, v: u32, turn: u32) {
    let target = c.eip;
    let resume = m.u32(c.esp).unwrap();
    let pop = CALLEES.iter().find(|&&(t, _)| t == target).unwrap().1;
    c.eip = resume;
    c.esp += 4 + pop;
    c.eax = match target {
        0x0e_70b0 => PROPERTIES + 0x30,
        0x1c_aae0 => OUTPUT,
        0x1f_9580 => u32::from(v / 10 == 0),
        0x27_15a0 => u32::from(v / 10 != 6),
        0x27_0930 => u32::from(v / 10 != 0),
        FIRING_POSITION if matches!(resume, 0x1f_8c20 | 0x1f_8c68 | 0x1f_8cee) && v / 10 == 8 => 0,
        0x25_d690 => PROP,
        0x1e_4a50 => PROPERTIES,
        0x1e_5450 | 0x1e_4990 => {
            if v % 9 == 0 {
                0
            } else {
                PROPERTIES
            }
        }
        FIRING_POSITION if resume == 0x1f_94b7 && v % 7 == 0 => 0,
        FIRING_POSITION => POINT,
        0x26_2590 => u32::from(v % 5 != 0),
        0x26_2a90 | 0x26_2af0 => u32::from(v % 3 != 0),
        _ => 0xdead_0000 | ((v + turn) % 3),
    };
    c.edx = v ^ 0xaa55_9988;
    c.ecx = turn ^ 0xf135_0005;
    c.eflags = if v & 1 == 0 { 0x8d7 } else { 2 };
    c.eflags_defined = u32::MAX;
    if matches!(target, POINT_DISTANCE | 0x1e_3920) {
        load_ss(
            c,
            0,
            [0, 0x3f80_0000, 0x4000_0000, 0x7fc0_0000][v as usize % 4],
        );
    }
    if matches!(target, 0x21_0ac0 | 0x21_0970) {
        // A single valid extended-precision distance, 1 or 2.
        c.x87.tag = 0xfffc;
        c.x87.st[0] = [
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0x80,
            if v % 2 == 0 { 0xff } else { 0 },
            if v % 2 == 0 { 0x3f } else { 0x40 },
        ];
    }
}

#[test]
fn registered_steering_methods() {
    assert_eq!(entries().count(), 10);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 4845);
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert!(CALLEES.windows(2).all(|p| p[0].0 < p[1].0));
    for method in METHODS {
        assert!(
            method
                .resumes
                .iter()
                .all(|&pc| pc > method.entry && pc < method.entry + method.len as u32)
        );
    }
}

#[test]
fn exceptions_precede_the_following_stack_access() {
    let mut m = memory();
    let mut c = CpuAbi {
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    load_ss(&mut c, 0, 0x7fc0_0000);
    assert_eq!(
        requests::move_to_point(0x1f_44cf, &mut c, &mut m),
        Err(simd_fault(0x1f_44cf))
    );
    c.x87.status = ir::x87::SW_ES;
    assert_eq!(
        prop::move_to_prop(0x1f_490e, &mut c, &mut m),
        Err(pending_x87(0x1f_490e))
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_segment_matches_retail_registers_flags_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + 0x5000);
    let mut m = memory();
    let mut bytes = vec![0; 0x8000];
    for method in METHODS {
        let entry = method.entry;
        let mut seen = std::collections::BTreeSet::new();
        assert_eq!(
            fnv64(image.xbe.bytes_at(entry, method.len).unwrap()),
            method.hash
        );
        for v in 0..if entry == PATH_REFRESH { 240 } else { 140 } {
            let mut c = world(&mut m, entry, v);
            for (base, len) in REGIONS {
                let data = &mut bytes[..len as usize];
                m.read_bytes(base, data, 1).unwrap();
                assert!(ram.load(base, data));
            }
            for turn in 0..=24 {
                let pc = c.eip;
                let label = format!("{entry:#x} variant {v} from {pc:#x}");
                let mut oracle = lifted::cpu::to_interp(&c);
                seen.insert(pc);
                let transfer =
                    (method.run)(pc, &mut c, &mut m).unwrap_or_else(|e| panic!("{label}: {e:?}"));
                let retail = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000)
                    .unwrap_or_else(|e| panic!("{label}: {e}"));
                assert_eq!(transfer, retail, "{label}");
                c.eip = transfer.target_pc;
                assert_eq!(c, lifted::cpu::from_interp(&oracle), "{label}");
                for (base, len) in REGIONS {
                    crate::callback_abi::assert_memory(
                        &m,
                        base,
                        &ram.bytes[base as usize..(base + len) as usize],
                        &label,
                    );
                }
                if transfer == TransferAbi::ret(STOP) {
                    break;
                }
                assert!(turn < 24, "{label}");
                assert!(method.resumes.contains(&m.u32(c.esp).unwrap()), "{label}");
                answer(&mut c, &m, v, turn);
            }
        }
        {
            for resume in method.resumes {
                assert!(seen.contains(resume), "{entry:#x}: missing {resume:#x}")
            }
        }
    }
}
