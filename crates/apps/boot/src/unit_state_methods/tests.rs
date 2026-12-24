use super::*;
use runtime::{abi, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const BASE: u32 = 0x61_0000;
const END: u32 = 0x62_0000;
const SP: u32 = BASE + 0xf000;
const TABLE: u32 = BASE + 0x100;
const HEADERS: u32 = BASE + 0x200;
const TAG_DATA: u32 = BASE + 0x400;
const DEF: u32 = BASE + 0x800;
const SEATS: u32 = BASE + 0xc00;
const UNIT: u32 = BASE + 0x1000;
const GUN: u32 = BASE + 0x2000;
const PARENT: u32 = BASE + 0x3000;
const CHILD: u32 = BASE + 0x4000;
const SCENARIO: u32 = BASE + 0x5000;
const CAMERA: u32 = BASE + 0x6000;
const PLAYERS: u32 = BASE + 0x7000;
const VIEW: u32 = BASE + 0x8000;
const LOADOUT: u32 = BASE + 0x9000;
const AXIS: u32 = BASE + 0xa000;
const OTHER: u32 = BASE + 0xa100;
const OUTPUT: u32 = BASE + 0xb000;
const COUNT: u32 = BASE + 0xc000;
const UNIT_ID: u32 = 0x1234_0001;
const WEAPON: u32 = 0x4567_0002;

#[test]
fn sites_and_resumes_are_disjoint() {
    assert_eq!(SITES.len(), 18);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3817 + 8);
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
    assert_eq!(resumes.len(), 28);
    assert!(targets().all(|target| entries().all(|entry| entry != target)));
}

#[test]
fn camouflage_fault_leaves_the_first_completed_write_visible() {
    let mut m = Guest::new();
    m.map_zeroed(BASE, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(SP - 0x1000, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(OBJECTS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    m.map_zeroed(0x45_d000, 0x1000, Permissions::RW).unwrap();
    m.set_u32(OBJECTS, TABLE).unwrap();
    m.set_u32(TABLE + 0x44, HEADERS).unwrap();
    let body = UNIT - 0x200;
    m.set_u32(HEADERS + 20, body).unwrap();
    m.set_u32(body + 0x134, NONE).unwrap();
    let mut c = CpuAbi {
        eax: UNIT_ID,
        esp: SP,
        esi: 42,
        ..CpuAbi::default()
    };
    let fault = disable_camouflage(0x0d_0e00, &mut c, &mut m).unwrap_err();
    assert_eq!(fault.addr, body + 0x2b8);
    assert_eq!(m.u32(body + 0x134).unwrap(), NONE & !0x18);
    assert_eq!(c.esp, SP - 4);
    assert_eq!(m.u32(c.esp).unwrap(), 42);
}

#[test]
fn pending_exception_preserves_the_previous_axis_instruction() {
    let mut m = Guest::new();
    let mut c = CpuAbi::default();
    c.x87.status = 0x8081;
    c.x87.control = 0x37e;
    c.x87.instruction_pointer = 0x1234;
    let before = c;
    let fault = x87(&mut c, &mut m, 0x0c_7648, &[0xd9, 4, 0x24], 0).unwrap_err();
    assert_eq!((fault.addr, fault.len), (0x0c_7648, 0));
    assert_eq!(c, before);
}

fn choose(k: u32, values: &[u32]) -> u32 {
    values[k as usize % values.len()]
}

fn prepare(entry: u32, k: u32, mut put: impl FnMut(u32, u32)) -> CpuAbi {
    let mut c = CpuAbi {
        eip: entry,
        esp: SP,
        eax: UNIT_ID,
        ebx: UNIT_ID,
        ecx: UNIT_ID,
        edx: WEAPON,
        ebp: 0x1234_7890,
        esi: 0x9876_5432,
        edi: 0x7365_3424,
        eflags: if k & 1 != 0 { 0xad7 } else { 2 },
        eflags_defined: 0x8d5,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    c.x87.control = if k & 1 == 0 { 0x27f } else { 0x37f };
    let mut args = [UNIT_ID, 0x0700_0101, NONE, 0];
    put(OBJECTS, TABLE);
    put(TABLE + 0x44, HEADERS);
    put(TAGS, TAG_DATA);
    put(TAG_DATA + 24, DEF);
    put(DEF + 0x1c8, 2);
    put(DEF + 0x1cc, SEATS);
    put(DEF + 0x2c0, k % 3);
    put(DEF + 0x278, 0x123);
    put(DEF + 0x12c, (k % 2) << 29 | (k % 2) << 16 | (k % 3) << 3);
    put(SEATS, (k % 2) << 5);
    put(SEATS + 4, 0x7000123);
    put(SEATS + 0xb0, 0x20);
    put(SEATS + 0xb4, 0x7000124);
    for (i, body) in [UNIT, GUN, PARENT, CHILD].into_iter().enumerate() {
        let h = HEADERS + (i as u32 + 1) * 12;
        put(h, 0);
        put(h + 8, body);
        put(body, 0x3456_0001);
        put(body + 0xc, NONE);
        put(body + 0x10, NONE);
        put(body + 0xaa, 0);
        put(body + 0x10a, 0);
    }
    put(UNIT + 0x10, 4);
    put(CHILD + 4, 1 << 26);
    put(UNIT + 0x14, choose(k, &[NONE, 3, 3, 3]));
    put(UNIT + 0xaa, choose(k, &[0, 1, 0, 2]));
    put(UNIT + 0xd4, choose(k, &[7, NONE, 5]));
    put(UNIT + 0x10a, if k % 7 == 3 { 4 } else { 0 });
    put(UNIT + 0x12a, 0x400);
    put(UNIT + 0x12c, choose(k, &[NONE, 1, NONE]));
    put(UNIT + 0x130, NONE);
    put(UNIT + 0x134, 0x38 | k);
    put(UNIT + 0x13c, choose(k, &[0, NONE, 0, 0]));
    put(UNIT + 0x1fc, choose(k, &[0, 1, 0, NONE]));
    put(
        UNIT + 0x212,
        choose(k, &[0x0100, 0xffff, 0x0100, 0xff00, 0x01ff]),
    );
    put(UNIT + 0x216, choose(k, &[0x0100, 0xffff, 0x0100]));
    for i in 0..4 {
        put(UNIT + 0x218 + i * 4, choose(i, &[WEAPON, 3, NONE, WEAPON]));
        put(UNIT + 0x228 + i * 4, 100 - i);
    }
    put(UNIT + 0x240, choose(k, &[1, 0xff, 2, 0]));
    put(UNIT + 0x24c, choose(k, &[3, NONE]));
    put(UNIT + 0x2b0, 0.5f32.to_bits());
    put(UNIT + 0x2b8, 1.0f32.to_bits());
    put(UNIT + 0x2bc, u32::from(k % 5 == 1));
    put(UNIT + 0x348, (k & 2) << 3);
    put(GLOBALS, SCENARIO);
    put(SCENARIO + 0x134, CAMERA);
    put(CAMERA + 0xb8, choose(k, &[1, 2, 3, 5]));
    put(CAMERA + 0xbc, 1.0f32.to_bits());
    put(CAMERA + 0xc0, 5.0f32.to_bits());
    put(CAMERA + 0xd0, 234);
    put(0x4e_8c24, PLAYERS);
    put(PLAYERS + 0x44, PLAYERS + 0x100);
    put(PLAYERS + 0x128, 0);
    put(0x4e_d284, VIEW);
    put(LOADOUT + 4, if k % 4 == 0 { NONE } else { 1 });
    put(LOADOUT + 8, 0x0030_0004);
    put(COUNT, 0);
    for (i, axis) in [AXIS, OTHER].into_iter().enumerate() {
        put(axis, u32::from(k % 11 == 10));
        put(axis + 8, 0.5f32.to_bits());
        put(axis + 12, 1f32.to_bits());
        put(
            axis + 16,
            if (k + i as u32) % 2 == 0 { 2f32 } else { 1f32 }.to_bits(),
        );
        put(axis + 20, 0.75f32.to_bits());
        put(axis + 24, (-1f32).to_bits());
        put(axis + 28, 1.25f32.to_bits());
    }
    match entry {
        0x0c_75d0 => {
            c.eax = AXIS;
            c.ecx = OTHER;
            args[0] = 1f32.to_bits()
        }
        0x0c_7750 => {
            c.ecx = AXIS;
            c.edx = OUTPUT + 4;
            args[0] = OUTPUT;
            let dt = choose(
                k,
                &[
                    0,
                    0.5f32.to_bits(),
                    2.4f32.to_bits(),
                    3.4f32.to_bits(),
                    6f32.to_bits(),
                    0x7fc0_0000,
                ],
            );
            c.xmm[3] = u128::from(dt).to_le_bytes();
        }
        0x0c_8200 => c.edx = choose(k, &[0, NONE, 1, 3]),
        0x0c_86e0 => args[0] = (k / 3) & 1,
        0x0c_8880 => c.ebx = choose(k, &[1, 2, NONE, 0]),
        0x0c_8a40 => args = [UNIT_ID, OUTPUT, COUNT, choose(k, &[0, 1, 2, 4, 6])],
        0x0c_9d00 => args = [UNIT_ID, choose(k, &[WEAPON, 3, WEAPON, NONE]), k % 10, 0],
        0x0c_bf60 => args[1] = k & 1,
        0x0c_cd60 => c.ebx = LOADOUT,
        0x0c_d4e0 => args = [k & 1, (k >> 1) & 1, 0, 0],
        0x0c_deb0 => {
            args = [
                UNIT_ID,
                NONE,
                choose(k, &[0, 1, 2, 3, NONE]),
                choose(k, &[NONE, 0, 1]),
            ]
        }
        0x0c_ea70 => {
            c.ecx = choose(k, &[WEAPON, NONE, NONE]);
            c.edx = k % 4;
            c.eax = if k % 2 == 0 { 4 } else { 1 }
        }
        0x0d_0e60 => {
            args = [
                0.6f32.to_bits(),
                choose(k, &[0, 1, 0x7fc0_0000, 2f32.to_bits()]),
                0,
                0,
            ]
        }
        _ => {}
    }
    put(SP, HARNESS_EXIT);
    for (i, v) in args.into_iter().enumerate() {
        put(SP + 4 + 4 * i as u32, v)
    }
    c
}

fn reply(target: u32, k: u32, c: &mut CpuAbi) {
    c.eax = match target {
        0x0b_adc0 => {
            if k % 7 == 1 {
                0
            } else {
                UNIT
            }
        }
        CAN_ZOOM => u32::from(k % 3 == 0),
        SUBMIT => u32::from(k % 4 != 3),
        0x0b_7b40 => {
            if k % 7 == 3 {
                NONE
            } else {
                WEAPON
            }
        }
        _ => choose(k, &[1, 0, 0xdead_0001, 0x100]),
    };
    c.ecx = 0x3333_4444;
    c.edx = 0x5555_6666;
    c.eflags = 0xad7;
    c.eflags_defined = u32::MAX;
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn all_unit_state_methods_match_retail_at_each_transfer() {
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
        for k in 0..40u32 {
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
                    reply(flow.target_pc, k, &mut c);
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

#[test]
fn unmasked_axis_compare_leaves_the_result_pointers_untouched() {
    let mut m = Guest::new();
    m.map_zeroed(AXIS, 0x1000, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        ecx: AXIS,
        edx: OUTPUT,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    c.xmm[3] = 0x7f80_0001u128.to_le_bytes();
    c.xmm[4] = [0x12; 16];
    c.xmm[5] = [0x34; 16];
    let fault = advance_axis(0x0c_7750, &mut c, &mut m).unwrap_err();
    assert_eq!(fault, simd_fault(0x0c_7763));
    assert_eq!(c.mxcsr, 0x1f01);
    assert_eq!((c.ecx, c.edx), (AXIS, OUTPUT));
    assert_eq!((c.xmm[0], c.xmm[1]), (c.xmm[5], c.xmm[4]));
    assert_eq!(c.eflags & 0x8d5, 0x44);
}
