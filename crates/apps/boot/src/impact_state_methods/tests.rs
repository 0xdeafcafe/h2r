use super::*;
use runtime::{abi, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const BASE: u32 = 0x61_0000;
const END: u32 = 0x62_0000;
const SP: u32 = BASE + 0xf000;

const TAG_DATA: u32 = BASE + 0x1000;
const DEF: u32 = BASE + 0x2000;
const OBJECT: u32 = BASE + 0x3000;
const BODY: u32 = BASE + 0x4000;
const IMPACT: u32 = BASE + 0x5000;
const LIST: u32 = BASE + 0x6000;
const EFFECT: u32 = BASE + 0x7000;
const LOCATION: u32 = BASE + 0x8000;
const CURSOR: u32 = BASE + 0x9000;
const POINT: u32 = BASE + 0x9100;
const NORMAL: u32 = BASE + 0x9200;
const RECORD: u32 = BASE + 0x9300;
const CONTACTS: u32 = BASE + 0xa000;
const PAIRS: u32 = BASE + 0xa400;
const NODES: u32 = BASE + 0xb000;
const SHAPE: u32 = BASE + 0xb800;
const HEADERS: u32 = BASE + 0xc000;
const SOUNDS: u32 = BASE + 0xd000;
const A: u32 = 0x8abc_0001;
const B: u32 = 0x1234_0002;

#[test]
fn sites_and_resumes_are_disjoint() {
    assert_eq!(SITES.len(), 17);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3707);
    assert!(
        SITES
            .windows(2)
            .all(|s| s[0].entry + s[0].len as u32 <= s[1].entry)
    );
    let mut resumes = BTreeSet::new();
    for site in SITES {
        for &pc in site.resumes {
            assert!((site.entry + 1..site.entry + site.len as u32).contains(&pc));
            assert!(resumes.insert(pc));
        }
    }
    assert_eq!(resumes.len(), 46);
    assert!(targets().all(|target| entries().all(|entry| entry != target)));
}

#[test]
fn material_offset_fault_preserves_the_unfinished_component() {
    let mut m = Guest::new();
    m.map_zeroed(BASE, END - BASE, Permissions::RW).unwrap();
    m.map_zeroed(0x47_f000, 0x1000, Permissions::RW).unwrap();
    m.set_u32(0x47_f05c, 0.5f32.to_bits()).unwrap();
    m.set_u32(NORMAL, 2f32.to_bits()).unwrap();
    m.set_u32(NORMAL + 4, 0x7f80_0001).unwrap();
    m.set_u32(POINT, 3f32.to_bits()).unwrap();
    m.set_u32(POINT + 4, 5f32.to_bits()).unwrap();
    m.set_u32(SP + 20, POINT).unwrap();
    let mut c = CpuAbi {
        eax: NORMAL,
        esp: SP,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    let err = emit_impact(0x22_85d0, &mut c, &mut m).unwrap_err();
    assert_eq!(err, simd_fault(0x22_8622));
    assert_eq!(c.mxcsr, 0x1f01);
    assert_eq!(low(&c, 1), 0x7f80_0001);
    assert_eq!(c.esp, SP - 28);
    assert_eq!(m.u32(c.esp + 16).unwrap(), 4f32.to_bits());
    assert_eq!(m.u32(c.esp + 20).unwrap(), 5f32.to_bits());
}

#[test]
fn location_cursor_fault_precedes_the_filter_call() {
    let mut m = Guest::new();
    m.map_zeroed(SP - 0x1000, 0x2000, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        esi: POINT,
        ..CpuAbi::default()
    };
    m.set_u32(SP + 8, CURSOR).unwrap();
    let err = next_location(0x17_ae50, &mut c, &mut m).unwrap_err();
    assert_eq!(err.addr, CURSOR);
    assert_eq!((c.esi, c.esp), (CURSOR, SP - 4));
    assert_eq!(m.u32(c.esp).unwrap(), POINT);
}

fn prepare(entry: u32, k: u32, mut put: impl FnMut(u32, u32)) -> CpuAbi {
    let mut c = CpuAbi {
        eip: entry,
        esp: SP,
        eax: A,
        ebx: NORMAL,
        ecx: 0x1234_5678,
        edx: B,
        esi: POINT,
        edi: NORMAL,
        ebp: 0x1234_7890,
        eflags: if k & 1 != 0 { 0xad7 } else { 2 },
        eflags_defined: 0x8d5,
        xmm: [[0x55; 16]; 8],
        mxcsr: 0x1f80 | ((k & 3) << 13),
        ..CpuAbi::default()
    };
    let mut args = [
        A,
        1,
        0x1234_ffff,
        0,
        POINT,
        0xabcd_0001,
        0xbcde_0002,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
    ];
    put(TAGS, TAG_DATA);
    for (i, (global, base)) in [
        (OBJECTS, HEADERS),
        (EFFECTS, EFFECT - 400),
        (0x4e_a938, LOCATION - 60),
        (BODIES, BODY - 160),
        (IMPACTS, IMPACT - 160),
        (IMPACT_LISTS, LIST - 64),
        (0x4e_d28c, SOUNDS),
        (0x51_0c74, BASE + 0xe000),
    ]
    .into_iter()
    .enumerate()
    {
        let table = BASE + 0x100 * i as u32;
        put(global, table);
        put(table + 0x44, base);
        put(table + 0x38, 3);
        put(table + 0x24, 400);
    }
    for (i, handle) in [A, B].into_iter().enumerate() {
        let n = i as u32;
        let object = OBJECT + 0x400 * n;
        let def = DEF + 0x100 * n;
        let body = BODY + 160 * n;
        put(TAG_DATA + 24 + 16 * n, def);
        put(HEADERS + 12 + 12 * n, ([0, 2, 12][k as usize % 3]) << 24);
        put(HEADERS + 20 + 12 * n, object);
        put(object, handle);
        put(object + 0x28, 0x1234_9000);
        put(object + 0x2c, 0x5678_0001);
        put(body + 8, handle);
        put(
            body + 0x18,
            match k % 8 {
                1 if n == 0 => 0xff,
                2 if n == 1 => 4,
                _ => n,
            },
        );
        put(body + 0x70, NODES);
        put(body + 0x74, 2);
        put(NODES + 96 * n + 0x40, SHAPE + 0x100 * n);
        put(SHAPE + 0x100 * n + 0x40, u32::from(k % 8 == 3 + n));
        put(def + 0x1a, if (k + n) % 2 == 0 { 3 } else { 0x85 });
        put(
            def + 0x58,
            if k % 3 == n || k % 3 == 2 {
                NONE
            } else {
                handle
            },
        );
    }
    for (i, v) in [1.5f32, -2.25, 4.0].into_iter().enumerate() {
        put(POINT + 4 * i as u32, v.to_bits());
        put(
            NORMAL + 4 * i as u32,
            if k % 5 == 1 { 1 } else { (-v).to_bits() },
        );
    }
    put(EFFECT, 0x00ff_8abc);
    put(EFFECT + 4, A);
    put(EFFECT + 8, if k % 7 == 1 { B } else { NONE });
    put(EFFECT + 0x80, if k % 7 == 2 { NONE } else { A });
    put(DEF + 0x20, if k % 7 == 3 { NONE } else { B });
    put(DEF + 0x24, if k % 7 == 4 { NONE } else { 1 });
    put(LOCATION, 0x0001_0001);
    put(LOCATION + 4, B);
    put(LOCATION + 60, 0x8001_0002);
    put(LOCATION + 64, NONE);
    put(IMPACT + 8, 0x8400_0001);
    put(IMPACT + 12, 0xff00_ff00);
    put(IMPACT + 0x24, A);
    put(IMPACT + 0x28, if k % 4 == 1 { NONE } else { B });
    put(SOUND_SLOTS + 4, A);
    match entry {
        0x17_65e0 => {
            if k % 4 == 1 {
                args[0] = NONE;
            }
            if k % 4 == 2 {
                c.esi = 0;
            }
            args[1] = k & 1;
        }
        0x17_66b0 => {}
        0x17_6870 | 0x17_6970 => {
            c.edx = if k & 1 == 0 { 0 } else { RECORD };
            args[8] = (k >> 1) & 1;
        }
        0x17_6ad0 | 0x17_6b60 => {
            if k & 1 == 0 {
                c.esi = 0;
            }
            if k & 2 == 0 {
                c.edi = 0;
            }
        }
        0x17_7310 | 0x17_9850 => {}
        0x17_ae50 => {
            put(CURSOR, if k % 5 == 1 { NONE } else { A });
            args[1] = CURSOR;
            args[2] = k % 4;
        }
        0x17_af80 => {
            c.edi = A;
            c.esi = B;
        }
        0x17_b160 | 0x17_b1d0 => {
            c.edi = match k % 8 {
                1 => NONE,
                2 => 0x8000_0003,
                3 => 0x1234_0001,
                _ => A,
            };
            if k % 8 == 4 {
                put(EFFECT, 0);
            }
            if k % 8 == 5 {
                args[0] = B;
            }
            put(
                OBJECT + 0x11c,
                0x0200_0000 | if k % 8 == 6 { 0 } else { 16 },
            );
            put(OBJECT + 0x200, 0);
            put(OBJECT + 0x208, if k % 8 == 7 { 1 } else { 2 });
            put(OBJECT + 0x20c, c.edi);
        }
        0x22_64a0 => {
            args[0] = RECORD;
            args[1] = k;
            put(RECORD + 4, A);
            put(RECORD + 16, if k & 1 == 0 { B } else { NONE });
            put(RECORD + 0x34, if k & 2 == 0 { NONE } else { 1 });
        }
        0x22_66a0 => {
            put(IMPACT, if k & 1 == 0 { 0x0100_0001 } else { 0xff00_0001 });
            put(
                IMPACT + 8,
                match k % 6 {
                    1 => 0,
                    2 => 2,
                    _ => 1,
                },
            );
            put(IMPACT + 12, if k % 6 == 3 { 0 } else { 0xff00 });
            put(IMPACT + 16, if k % 6 == 4 { 0 } else { 1 });
            for i in 0..4 {
                put(
                    IMPACT + 0x30 + 4 * i,
                    if k & (1 << i) == 0 { A + i } else { NONE },
                );
            }
            put(BODY + 0x20, A);
            put(BODY + 0x88, CONTACTS);
            put(BODY + 0x8c, if k % 6 == 5 { 0 } else { 2 });
            put(CONTACTS + 8, B);
            put(CONTACTS + 0x50, A);
            put(BODY + 0x7c, PAIRS);
            put(BODY + 0x80, if k % 5 == 1 { 0 } else { 2 });
            put(PAIRS + 4, B);
            put(PAIRS + 16, A);
            put(LIST, ((k % 3 + 1) << 16) | 0x8abc);
            put(LIST + 4, if k % 4 == 1 { B } else { A });
            put(LIST + 8, A);
            put(LIST + 12, B);
        }
        0x22_73d0 => {
            if k & 1 == 0 {
                c.ecx = NONE;
            }
            if k % 10 == 1 {
                c.eax = NONE;
            }
            if k == 7 {
                // A high slot byte must not leak into the first node index.
                c.edx = B + 256;
                let other = BODY + 257 * 160;
                put(other + 0x18, 1);
                put(other + 0x70, NODES);
                put(other + 0x74, 2);
            }
            if k % 10 == 2 {
                c.edx = NONE;
            }
        }
        0x22_84c0 => {
            c.ecx = IMPACT;
            args[0] = POINT;
            args[7] = k % 3;
        }
        0x22_85d0 => {
            c.eax = NORMAL;
            // A missing body needs a valid cluster from the point query.
            if k % 6 == 5 {
                args[0] = NONE;
            }
            args[1] = if k & 2 == 0 { NONE } else { 1 };
            args[3] = k & 1;
            args[7] = k % 3;
        }
        _ => unreachable!(),
    }
    put(SP, HARNESS_EXIT);
    for (i, v) in args.into_iter().enumerate() {
        put(SP + 4 + 4 * i as u32, v);
    }
    c
}

fn reply(target: u32, k: u32, c: &mut CpuAbi, output: u32, mut put: impl FnMut(u32, u32)) {
    c.eax = match target {
        0x16_b840 => A,
        0x11_bed0 => {
            put(c.esi, 0x1245_6789);
            put(c.esi + 4, if k % 3 == 0 { NONE } else { 0x8000_0001 });
            1
        }
        0x11_c120 => {
            put(output, 0x1234_abcd);
            k & 1
        }
        0x17_94e0 => u32::from(k % 4 == 1),
        0x17_9730 => u32::from(k % 4 == 2),
        0x17_9810 => u32::from(k % 4 == 3),
        0x1d_0c00 => u32::from(k % 8 == 5 || (k % 8 == 6 && c.eax == 1)),
        _ => 0x8877_0000 | (k & 1),
    };
    c.ecx = 0x1234_abcd;
    if !matches!(target, 0x16_b840 | 0x17_6a50) {
        c.edx = 0x7654_3210;
    }
    c.eflags = 0xad7;
    c.eflags_defined = u32::MAX;
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn all_impact_state_methods_match_retail_at_each_transfer() {
    let image = crate::callback_abi::image();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
        })
        .collect();
    install(&mut Dispatch::default(), image.xbe, &roots).unwrap();
    let mut code = image.original();
    let mut ram = image.fixture_ram(BASE..END);
    let mut m = Guest::new();
    m.map_zeroed(0, END, Permissions::RW).unwrap();
    m.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut resumes = BTreeSet::new();
    let mut callees = BTreeSet::new();
    let mut scratch = vec![0u8; (END - BASE) as usize];
    for start in SITES {
        for k in 0..24u32 {
            scratch.fill(k as u8);
            assert!(ram.load(BASE, &scratch));
            m.write_bytes(BASE, &scratch, 1).unwrap();
            let mut c = prepare(start.entry, k, |addr, value| {
                assert!(ram.load(addr, &value.to_le_bytes()));
                m.set_u32(addr, value).unwrap();
            });
            for step in 0..64 {
                assert!(step < 63, "loop at {:#x} case {k}", start.entry);
                let pc = c.eip;
                let label = format!("{:#x} case {k} at {pc:#x}", start.entry);
                let site = SITES
                    .iter()
                    .find(|s| s.entry == pc || s.resumes.contains(&pc))
                    .unwrap();
                let mut oracle = lifted::cpu::to_interp(&c);
                let expected = lifted::code::segment_with_tails(
                    &mut code,
                    &mut oracle,
                    &mut ram,
                    5000,
                    &|target| targets().any(|t| t == target),
                )
                .unwrap_or_else(|e| panic!("{label}: {e}"));
                let flow =
                    (site.run)(pc, &mut c, &mut m).unwrap_or_else(|e| panic!("{label}: {e:?}"));
                assert_eq!(flow, expected, "{label}");
                c.eip = flow.target_pc;
                assert_eq!(c, lifted::cpu::from_interp(&oracle), "{label}");
                crate::callback_abi::assert_memory(&m, BASE, &ram.bytes[BASE as usize..], &label);
                crate::callback_abi::assert_memory(
                    &m,
                    SOUND_SLOTS,
                    &ram.bytes[SOUND_SLOTS as usize..][..16],
                    &label,
                );
                if flow.kind == abi::CALL {
                    assert_eq!(m.u32(c.esp).unwrap(), flow.resume_pc, "{label}");
                    assert!(site.resumes.contains(&flow.resume_pc), "{label}");
                    resumes.insert(flow.resume_pc);
                }
                if let Some(&(_, pop)) = CALLEES
                    .iter()
                    .find(|&&(target, _)| target == flow.target_pc)
                {
                    callees.insert(flow.target_pc);
                    let output = m.u32(c.esp + 4).unwrap();
                    reply(flow.target_pc, k, &mut c, output, |addr, value| {
                        assert!(ram.load(addr, &value.to_le_bytes()));
                        m.set_u32(addr, value).unwrap();
                    });
                    c.eip = m.u32(c.esp).unwrap();
                    c.esp += 4 + pop;
                }
                if c.eip == HARNESS_EXIT {
                    break;
                }
            }
        }
    }
    assert_eq!(callees, targets().collect());
    assert_eq!(
        resumes,
        SITES
            .iter()
            .flat_map(|s| s.resumes.iter().copied())
            .collect()
    );
}
