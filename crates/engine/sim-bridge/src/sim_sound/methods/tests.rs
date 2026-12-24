use super::*;
use lifted::image::Image;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

const PAGE: u32 = 0x1000;
const SP: u32 = 0x61_0800;
const STOP: u32 = 0xff00_aa00;
const END: u32 = 0x62_0000;

const TAGS: u32 = 0x60_0000;
/// Tag `i`'s data is at `DATA + 0x200 * i`.
const DATA: u32 = 0x60_0200;
const GLOB: u32 = 0x60_2000;
const SG: u32 = 0x60_3000;
const GEST: u32 = 0x60_4000;
const LOOPS: u32 = 0x60_6800;
const ROWS: u32 = 0x60_6900;
const DIALOGUE: u32 = 0x60_7000;
const OBJECTS: u32 = 0x60_7400;
const BSP: u32 = 0x60_7800;
const UI: u32 = 0x60_7900;
const TIME: u32 = 0x60_7c00;
/// Scratch for arguments and records.
const BUF: u32 = 0x60_8000;

/// The image's constants, the zeroed globals, then the invented world.
fn pages() -> Vec<u32> {
    let mut pages = vec![
        0x44_a000, 0x45_d000, 0x4e_0000, 0x4e_3000, 0x4e_6000, 0x4e_9000, 0x4e_d000, 0x50_2000, 0x51_0000, 0x51_e000,
        0x54_e000, 0x55_e000, 0x61_0000,
    ];
    pages.extend((TAGS..BUF + PAGE).step_by(PAGE as usize));
    pages
}

#[derive(Clone, Default)]
struct Case {
    df: bool,
    eax: u32,
    ebx: u32,
    ecx: u32,
    edx: u32,
    /// Zero keeps the harness's value.
    esi: u32,
    edi: u32,
    xmm0: u32,
    xmm3: u32,
    args: Vec<u32>,
    pokes: Vec<(u32, u32)>,
    /// What each retained call returns, in order.
    returns: Vec<u32>,
}

/// The bytes each callee pops above its return address.
fn cleanup(target: u32) -> u32 {
    match target {
        0x18_d1c0 | 0x18_d2e0 | 0x0b_adc0 | 0x22_1810 | 0x21_f6d0 => 4,
        0x18_8f90 => 8,
        0x22_1980 => 0xc,
        0x18_c720 => 0x10,
        0x16_bc00 | 0x16_b840 | 0x18_d360 | 0x21_97f0 | 0x12_de70 | 0x24_9d60 | 0x20_b3c0 => 0,
        other => panic!("no convention for {other:#x}"),
    }
}

/// What a callee sees.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    target: u32,
    registers: [u32; 8],
    eflags: u32,
    xmm0: [u8; 16],
    stack: [u32; 5],
}

/// Stand in for `target` on either side: note what it was given, pop as it
/// does, and hand back `value`.
fn stub(cpu: &mut CpuAbi, target: u32, value: u32, read: impl Fn(u32) -> u32) -> Seen {
    let seen = Seen {
        target,
        registers: [cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi],
        eflags: cpu.eflags,
        xmm0: cpu.xmm[0],
        stack: std::array::from_fn(|i| read(cpu.esp + 4 * i as u32)),
    };
    cpu.eip = read(cpu.esp);
    cpu.esp += 4 + cleanup(target);
    cpu.eax = value;
    // The two callees that return a float.
    if matches!(target, 0x24_9d60 | 0x20_b3c0) {
        cpu.xmm[0] = u128::from(value).to_le_bytes();
    }
    cpu.eflags = (cpu.eflags & !0x8d5) | 0x44;
    cpu.eflags_defined |= 0x8d5;
    seen
}

fn world() -> Vec<(u32, u32)> {
    let mut w = vec![
        (0x4e_3b44, TAGS),
        (0x4e_034c, GLOB),
        (0x4e_6380, SG),
        (0x51_ebd4, GEST),
        (0x4e_d28c, LOOPS),
        (0x4e_d288, DIALOGUE),
        (0x4e_0300, OBJECTS),
        (0x4e_0348, BSP),
        (0x4e_9ae8, UI),
        (0x51_0c54, TIME),
        (GLOB + 0xc0, 1),
        (GLOB + 0xc4, GLOB + 0x100),
        (GLOB + 0x114, 2),
        (GEST + 4, GEST + 0x600),
        (GEST + 0x54, GEST + 0x800),
        (LOOPS + 0x24, 0x18),
        (LOOPS + 0x38, 3),
        (LOOPS + 0x44, ROWS),
        (LOOPS + 0x48, LOOPS + 0x80),
        (LOOPS + 0x80, 0b101),
        (OBJECTS + 0x44, OBJECTS + 0x100),
        (TIME + 2, 30),
        (TIME + 4, 0x3d08_8889),
        (TIME + 8, 1000),
        (UI + 0xc14, 1),
    ];
    w.extend((0..8).map(|i| (TAGS + 16 * i + 8, DATA + 0x200 * i)));
    // Tag 3, a sound of class 1.
    w.extend([
        (DATA + 3 * 0x200, 0x0001_0040),
        (DATA + 3 * 0x200 + 4, 0x0001_0001),
        (DATA + 3 * 0x200 + 8, 0x0000_0001),
    ]);
    w.extend((0..3).map(|i| (DATA + 2 * 0x200 + 0x48 + 4 * i, 0x3f00_0000 + i)));
    w
}

/// Looping data rows: salts, states and owners.
fn loops(kinds: [u32; 3]) -> Vec<(u32, u32)> {
    (0..)
        .zip(kinds)
        .flat_map(|(i, kind)| {
            let row = ROWS + 0x18 * i;
            [
                (row, 0x1111 + i | kind << 24),
                (row + 4, 0x23),
                (row + 0xc, 0xe174_0003),
            ]
        })
        .collect()
}

fn cases(entry: u32) -> Vec<Case> {
    let new = Case::default;
    let handle = 0x1111_0000_u32;
    let one = 1.0f32.to_bits();
    let two = 2.0f32.to_bits();
    let nan = f32::NAN.to_bits();
    match entry {
        0x12_5df0 => [2, u32::MAX]
            .map(|tag| Case {
                pokes: vec![(GLOB + 0x114, tag)],
                ..new()
            })
            .into(),
        0x18_8850 => [0, LOOPS]
            .map(|at| Case {
                pokes: vec![(0x4e_d28c, at)],
                ..new()
            })
            .into(),
        0x18_89d0 | 0x18_d3d0 => {
            let mut cases = Vec::new();
            for first in [u32::MAX, 0, 2] {
                for kinds in [[0, 4, 1], [1, 1, 1], [4, 0, 0]] {
                    for reply in [0, 1, handle, u32::MAX] {
                        let returns = if entry == 0x18_d3d0 {
                            vec![first, reply & 1, 0, reply & 1, 0, reply & 1]
                        } else {
                            vec![first, handle, reply, handle + 0x1111_0002, reply, reply]
                        };
                        cases.push(Case {
                            args: vec![0],
                            pokes: loops(kinds),
                            returns,
                            ..new()
                        });
                    }
                }
            }
            cases
        }
        0x18_8d60 => [0, 1]
            .map(|on| Case {
                pokes: vec![(0x55_e4d4, on)],
                returns: vec![0x10, 0, 0x20, 0, 0x30, 0],
                ..new()
            })
            .into(),
        0x18_9010 => {
            let mut cases = Vec::new();
            for tag in [u32::MAX, 3, 4] {
                for object in [u32::MAX, 1] {
                    for kind in [0, 2, 34] {
                        cases.push(Case {
                            ecx: object,
                            edx: tag,
                            pokes: vec![(OBJECTS + 0x100 + 12, kind << 24)],
                            ..new()
                        });
                    }
                }
            }
            cases
        }
        0x18_92a0 => {
            let mut cases = Vec::new();
            for (node, object, kind, flag, owner) in [
                (1, u32::MAX, 2, 1, 5),
                (0xffff, 1, 2, 1, 5),
                (1, 1, 0, 1, 5),
                (1, 1, 2, 0, 5),
                (1, 1, 2, 1, u32::MAX),
                (1, 1, 2, 1, 5),
            ] {
                cases.push(Case {
                    eax: BUF + 0x20,
                    ecx: BUF,
                    edx: node,
                    esi: BUF + 0x40,
                    args: vec![3, object],
                    pokes: vec![
                        (BUF, one),
                        (BUF + 4, two),
                        (BUF + 0x20, nan),
                        (OBJECTS + 0x100 + 12, kind << 24),
                        (OBJECTS + 0x100 + 12 + 8, BUF + 0x200),
                        (BUF + 0x200 + 0x12c, flag),
                        (BUF + 0x200 + 0x154, owner),
                    ],
                    ..new()
                });
            }
            cases
        }
        0x18_a5a0 => [(u32::MAX, 0), (3, u32::MAX), (3, 1)]
            .map(|(tag, datum)| Case {
                eax: tag,
                xmm0: two,
                returns: vec![datum],
                ..new()
            })
            .into(),
        0x18_a600 => {
            let mut cases = Vec::new();
            for (tag, datum) in [(u32::MAX, 0), (3, u32::MAX), (3, 1)] {
                for seconds in [0, two, 0x3fc0_0001, nan] {
                    cases.push(Case {
                        eax: tag,
                        xmm0: one,
                        pokes: vec![(DATA + 3 * 0x200 + 4, seconds)],
                        returns: vec![datum],
                        ..new()
                    });
                }
            }
            cases
        }
        0x18_bf90 => {
            let mut cases = Vec::new();
            for object in [0, BUF] {
                for (now, duration) in [(1000, one), (1000, 100.0f32.to_bits()), (1000, nan)] {
                    let mut pokes = vec![(TIME + 8, now)];
                    for i in [0, 3, 15] {
                        let at = DIALOGUE + 0x128 + 0x10 * i;
                        pokes.extend([(at, i), (at + 4, 900), (at + 8, 0xe174_0001), (at + 0xc, 0x0001_0203)]);
                    }
                    cases.push(Case {
                        pokes,
                        returns: [object, duration, 0].repeat(3),
                        ..new()
                    });
                }
            }
            cases
        }
        0x18_c630 => {
            let mut cases = Vec::new();
            for (object, class_flags, effect) in [(0, 2, 0), (BUF, 0, 0), (BUF, 2, 0xffff), (BUF, 2, 1)] {
                cases.push(Case {
                    args: vec![0xe174_0001, 3, 0, 0],
                    pokes: vec![(BUF + 0x108, class_flags), (DATA + 3 * 0x200 + 0xc, effect << 16)],
                    returns: vec![object, BUF + 0x100, 0],
                    ..new()
                });
            }
            cases
        }
        0x18_c810 => {
            let mut cases = Vec::new();
            for definition in [0, 1, 2, 3] {
                for row in [0, 1, 6, 7] {
                    cases.push(Case {
                        args: vec![0, 3, BUF, BUF + 0x40],
                        pokes: vec![
                            (BUF, definition << 8),
                            (BUF + 0x1c, one),
                            (BUF + 0x20, two),
                            (BUF + 0x40, 0x10),
                            (DATA + 3 * 0x200 + 4, 0x0001_0000),
                            (GEST + 0x600 + 0x38 + 0x28, row),
                            (GEST + 0x600 + 0x38 + 0x30, one),
                            (GEST + 0x600 + 0x38 + 0x34, two),
                        ],
                        ..new()
                    });
                }
            }
            cases
        }
        0x18_c980 => [(u32::MAX, 1), (1, u32::MAX), (1, 2), (7, 7)]
            .map(|(a, b)| Case {
                args: vec![0, BUF, 0, BUF + 0x40],
                pokes: vec![(BUF + 0x24, a), (BUF + 0x64, b)],
                ..new()
            })
            .into(),
        0x18_cb10 => {
            let mut cases = Vec::new();
            for clusters in [0, 3, 40] {
                for df in [false, true] {
                    let mut pokes = vec![
                        (BSP + 0x9c, clusters),
                        (0x54_e89c, 0x5a5a_5a5a),
                        (0x54_e8a4, 0x7777_7777),
                    ];
                    // Listeners 0 and 2 hear from clusters 1 and 2.
                    pokes.extend([(SG + 0x8c, 0x0001_0001), (SG + 0x8c + 0x90, 0x0001_0002)]);
                    pokes.push((SG + 0x8c + 0xd8, 0x0001_ffff));
                    cases.push(Case {
                        df,
                        pokes,
                        returns: [0, one, two, nan].repeat(20),
                        ..new()
                    });
                }
            }
            cases
        }
        0x18_d290 => {
            let mut cases = Vec::new();
            for next in [u32::MAX, handle + 1] {
                for current in [u32::MAX, handle] {
                    for owner in [0xe174_0003, 9] {
                        cases.push(Case {
                            eax: next,
                            edi: owner,
                            pokes: loops([0; 3]),
                            returns: vec![current],
                            ..new()
                        });
                    }
                }
            }
            cases
        }
        0x18_d2e0 => {
            let mut cases = Vec::new();
            for tag in [u32::MAX, 0xe174_0003, 9] {
                for mode in [0, 1, 2, 3] {
                    for (first, second) in [(u32::MAX, 0), (handle, u32::MAX), (handle, handle + 1)] {
                        cases.push(Case {
                            ebx: tag,
                            args: vec![mode],
                            pokes: loops([0; 3]),
                            returns: vec![first, second],
                            ..new()
                        });
                    }
                }
            }
            cases
        }
        // The last two round inexactly and raise DE.
        0x18_d670 => [0, one, 100.0f32.to_bits(), nan, 0.1f32.to_bits(), 1]
            .map(|radius| Case {
                esi: BUF,
                xmm3: radius,
                pokes: vec![
                    (BUF, one),
                    (BUF + 4, one),
                    (BUF + 8, one),
                    (SG + 0x8c + 0x48, 0x0001_0000),
                    (SG + 0x8c + 0x48 + 0x2c, two),
                    (SG + 0x8c + 0x48 + 0x30, one),
                    (SG + 0x8c + 0x48 + 0x34, two),
                ],
                ..new()
            })
            .into(),
        other => panic!("no cases for {other:#x}"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_sound_method_matches_retail_cpu_memory_and_calls() {
    let image = Image::require();
    let mut code = image.original();
    let pages = pages();
    let mut compared = BTreeSet::new();
    for port in PORTS {
        let entry = port.entry;
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );
        // Each case from clear and from set status flags.
        let both = cases(entry)
            .into_iter()
            .enumerate()
            .flat_map(|(i, case)| [(i, case.clone(), 0x2), (i, case, 0x8d7)]);
        for (index, case, status) in both {
            let tag = format!("{entry:#x} case {index} flags {status:#x}");
            let mut ram = image.ram.clone();
            assert_eq!(ram.base, 0);
            ram.bytes.resize(END as usize, 0);
            let mut mem = Guest::new();
            for &page in &pages {
                mem.map_zeroed(page, PAGE, Permissions::RW).unwrap();
                // The constants keep the image's bytes; all else starts zero.
                if page >= 0x4e_0000 {
                    assert!(ram.load(page, &[0; PAGE as usize]));
                }
                for at in (page..page + PAGE).step_by(4) {
                    let i = at as usize;
                    mem.set_u32(at, u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap()))
                        .unwrap();
                }
            }
            let mut pokes = world();
            pokes.extend(case.pokes.iter().copied());
            pokes.push((SP, STOP));
            pokes.extend(case.args.iter().enumerate().map(|(i, &v)| (SP + 4 + 4 * i as u32, v)));
            for (at, value) in pokes {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            let mut xmm = [[0x55; 16]; 8];
            xmm[0][..4].copy_from_slice(&case.xmm0.to_le_bytes());
            xmm[3][..4].copy_from_slice(&case.xmm3.to_le_bytes());
            let pick = |given: u32, kept: u32| if given != 0 { given } else { kept };
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: 0x2000,
                eax: case.eax,
                ebx: pick(case.ebx, 0x1111_2222),
                ecx: case.ecx,
                edx: case.edx,
                esi: pick(case.esi, 0x3333_4444),
                edi: pick(case.edi, 0x5555_6666),
                xmm,
                eflags: status | if case.df { 0x400 } else { 0 },
                ..CpuAbi::default()
            };
            let value = |call: usize| case.returns.get(call).copied().unwrap_or(0);

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let expected = loop {
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == STOP || port.calls.contains(&c.eip)
                })
                .unwrap();
                let mut state = lifted::cpu::from_interp(&oracle);
                if state.eip == STOP {
                    break state;
                }
                let target = state.eip;
                let seen = stub(&mut state, target, value(expected_calls.len()), |at| {
                    let i = at as usize;
                    u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap())
                });
                expected_calls.push(seen);
                assert!(expected_calls.len() < 128, "{tag}: runaway");
                oracle = lifted::cpu::to_interp(&state);
            };

            let mut calls = Vec::new();
            let mut transfer = (port.body)(&mut cpu, &mut mem).unwrap();
            while transfer != TransferAbi::ret(STOP) {
                let (target, resume) = port
                    .calls
                    .iter()
                    .flat_map(|&t| port.resumes.iter().map(move |&r| (t, r)))
                    .find(|&(t, r)| transfer == TransferAbi::call(t, r))
                    .unwrap_or_else(|| panic!("{tag}: unexpected transfer {transfer:?}"));
                let seen = stub(&mut cpu, target, value(calls.len()), |at| mem.u32(at).unwrap());
                assert_eq!(cpu.eip, resume, "{tag}");
                calls.push(seen);
                assert!(calls.len() < 128, "{tag}: runaway");
                transfer = (port.resume)(&mut cpu, &mut mem, resume).unwrap();
            }

            assert_eq!(calls, expected_calls, "{tag}");
            assert_eq!(
                [cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi],
                [
                    expected.eax,
                    expected.ecx,
                    expected.edx,
                    expected.ebx,
                    expected.esp,
                    expected.ebp,
                    expected.esi,
                    expected.edi
                ],
                "{tag}"
            );
            assert_eq!(cpu.xmm, expected.xmm, "{tag}");
            assert_eq!(cpu.x87, expected.x87, "{tag}");
            assert_eq!(cpu.mxcsr, expected.mxcsr, "{tag}");
            assert_eq!(cpu.eflags_defined, expected.eflags_defined, "{tag}");
            assert_eq!(cpu.eflags, expected.eflags, "{tag}");
            for &page in &pages {
                for at in (page..page + PAGE).step_by(4) {
                    let i = at as usize;
                    let retail = u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap());
                    assert_eq!(mem.u32(at).unwrap(), retail, "{tag} at {at:#x}");
                }
            }
            compared.insert(entry);
        }
    }
    assert_eq!(compared, entries().collect());
}
