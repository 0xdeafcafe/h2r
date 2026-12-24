use super::*;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

const PAGE: u32 = 0x1000;
const SP: u32 = 0x61_0800;
const STOP: u32 = 0xff00_aa00;
const TABLES: u32 = 0x60_0000;
const DATA: u32 = 0x60_0800;
const ROWS: u32 = 0x60_4000;
const OPTIONS: u32 = 0x60_2000;
const SCENE: u32 = 0x60_2400;
const MATG: u32 = 0x60_2800;
const UI: u32 = 0x60_3000;
/// The action, appearance or profile under test.
const BUFFER: u32 = 0x60_7000;
const OUT: u32 = 0x62_0000;

#[derive(Clone, Default)]
struct Case {
    df: bool,
    eax: u32,
    ebx: u32,
    ecx: u32,
    edx: u32,
    args: Vec<u32>,
    pokes: Vec<(u32, u32)>,
}

/// Constant and global pages keep the image's constants; the rest is built.
fn pages() -> Vec<u32> {
    let mut pages = vec![
        0x45_d000, 0x4c_f000, 0x4e_0000, 0x4e_6000, 0x4e_8000, 0x4e_9000, 0x55_e000, 0x61_0000,
    ];
    // A reverse run walks below TABLES and OUT.
    pages.extend([TABLES - PAGE, OUT - PAGE]);
    pages.extend((TABLES..TABLES + 0x8000).step_by(PAGE as usize));
    pages.extend((OUT..OUT + 0x1_2000).step_by(PAGE as usize));
    pages
}

fn world() -> Vec<(u32, u32)> {
    let mut w = vec![
        (0x4c_f7cc, 0x4433_2211),
        (0x4c_f7d0, 0x0000_8655),
        (PLAYERS_GLOBALS, TABLES),
        (PLAYER_DATA, DATA),
        (GAME_OPTIONS, OPTIONS),
        (SCENARIO, SCENE),
        (GLOBALS, MATG),
        (0x4e_9ae8, UI),
        (0x55_e4d4, 1),
        (DATA + 0x24, PLAYER_SIZE),
        (DATA + 0x38, 16),
        (DATA + 0x44, ROWS),
        (DATA + 0x48, TABLES + 0x900),
        // Players 0, 3 and 15 are live.
        (TABLES + 0x900, 0x8009),
        // Local users 1 and 2 are mapped.
        (TABLES + 0xc, NONE),
        (TABLES + 0x10, 0xe174_0000),
        (TABLES + 0x14, 0xe175_0001),
        (TABLES + 0x18, NONE),
        (SCENE + 0x100, 3),
        (SCENE + 0x104, SCENE + 0x200),
        (SCENE + 0x200 + 0x2c, 0xffff),
        (SCENE + 0x234 + 0x2c, 2),
        (MATG + 0x138, 4),
        (MATG + 0x13c, MATG + 0x200),
    ];
    for row in 0..4 {
        let at = MATG + 0x200 + 0xbc * row;
        w.extend([(at + 0xb4, 0x1000 + row), (at + 0xb8, 0x2000 + row)]);
    }
    // Recognisable bytes for the persistent options' sources.
    w.extend(
        (0x2c..0x98)
            .step_by(4)
            .map(|at| (TABLES + at, at.wrapping_mul(0x0102_0305))),
    );
    for player in [0, 3, 15] {
        let at = ROWS + PLAYER_SIZE * player;
        w.extend(
            (0..0xd4)
                .step_by(4)
                .map(|o| (at + o, (at + o).wrapping_mul(0x9e37_79b9))),
        );
    }
    w
}

/// A valid action: unit throttle and aim, no weapons, one interaction.
fn action(changes: &[(u32, u32)]) -> Case {
    let one = 1.0f32.to_bits();
    let mut pokes = vec![
        (BUFFER + 0x14, one),
        (BUFFER + 0x1c, 0),
        (BUFFER + 0x20, 0x0001_ffff),
        (BUFFER + 0x24, 0xffff),
        (BUFFER + 0x28, 0),
        (BUFFER + 0x34, 7),
    ];
    pokes.extend(changes.iter().map(|&(at, v)| (BUFFER + at, v)));
    Case {
        ecx: BUFFER,
        pokes,
        ..Case::default()
    }
}

fn cases(entry: u32) -> Vec<Case> {
    let none = Case::default;
    match entry {
        0x14_b410 => [0, 7, 0x8000_0000, NONE]
            .iter()
            .map(|&salt| Case {
                ecx: BUFFER,
                args: vec![salt],
                ..none()
            })
            .collect(),
        0x14_b560 => vec![
            none(),
            Case {
                pokes: vec![(PLAYER_DATA, 0), (PLAYERS_GLOBALS, 0)],
                ..none()
            },
        ],
        0x14_bc80 => {
            let mut cases = Vec::new();
            for fill in [0, 0x0101_0101, 0x7f7f_7f7f, 0x8080_8080, NONE, 0x0000_0009] {
                for (kind, enabled, mask) in [(1, 1, 0), (2, 1, 0xffff), (1, 0, 0), (2, 1, 0)] {
                    let mut pokes: Vec<_> = (0x40..0x90).step_by(4).map(|o| (BUFFER + o, fill)).collect();
                    pokes.extend([
                        (OPTIONS + 8, kind),
                        (OPTIONS + 0x184, enabled),
                        (UI + 0x8, mask << 16),
                        (UI + 0xc14, 1),
                    ]);
                    cases.push(Case {
                        eax: BUFFER,
                        ecx: 0x1234_5678,
                        pokes,
                        ..none()
                    });
                }
            }
            for identity in [0, 15, 16] {
                cases.push(Case {
                    eax: BUFFER,
                    pokes: vec![
                        (BUFFER + 0x84, identity),
                        (BUFFER + 0x88, 0x0100_fffe),
                        (BUFFER + 0x8c, 0x7000_0000),
                    ],
                    ..none()
                });
            }
            cases
        }
        0x14_cca0 | 0x14_ccf0 => {
            let functions = [
                0x0d00_05ff,
                0x1700_05fa,
                0x1700_05fb,
                0x1800_05fc,
                0x1d00_05fd,
                0x1d00_05fe,
                0x9999,
                NONE,
            ];
            let mut cases = Vec::new();
            for function in functions {
                for bits in [0u32, 0xff80_4000] {
                    cases.push(if entry == 0x14_ccf0 {
                        Case {
                            eax: function,
                            ecx: BUFFER,
                            edx: BUFFER + 0x40,
                            pokes: vec![(BUFFER + 4, bits)],
                            ..none()
                        }
                    } else {
                        Case {
                            ecx: 0xe174_0003,
                            args: vec![function, BUFFER + 0x40],
                            pokes: vec![(ROWS + 3 * PLAYER_SIZE + 0x88, bits)],
                            ..none()
                        }
                    });
                }
            }
            if entry == 0x14_cca0 {
                cases.push(Case {
                    ecx: NONE,
                    args: vec![0, BUFFER],
                    ..none()
                });
            }
            cases
        }
        0x14_d040 => vec![Case {
            edx: BUFFER,
            pokes: vec![(BUFFER + 0x58, 0x5a5a_5a5a)],
            ..none()
        }],
        0x14_d0a0 => {
            let nan = f32::NAN.to_bits();
            let two = 2.0f32.to_bits();
            let minus = (-0.5f32).to_bits();
            let half = 0.5f32.to_bits();
            let mut cases = vec![Case { ecx: 0, ..none() }, action(&[])];
            for at in [4, 8, 0xc, 0x10, 0x14, 0x18, 0x50, 0x54] {
                for v in [
                    nan,
                    f32::INFINITY.to_bits(),
                    two,
                    minus,
                    half,
                    (-2.0f32).to_bits(),
                    // Subnormals, which raise DE.
                    1,
                    0x8000_0001,
                ] {
                    cases.push(action(&[(at, v)]));
                }
            }
            for word in [
                0x0000_ffff,
                0x0001_0101,
                0x0001_0200,
                0x0001_ff04,
                0x0001_80ff,
                0x0002_ffff,
            ] {
                cases.push(action(&[(0x20, word)]));
            }
            for word in [0, 3, 4, 0x8000] {
                cases.push(action(&[(0x24, word)]));
            }
            cases.push(action(&[(0x1c, 0x0000_0200)]));
            cases.push(action(&[(0x34, NONE), (0x50, half)]));
            cases.push(action(&[(0x34, NONE), (0x4c, 1)]));
            cases.push(action(&[(0x4c, 1), (0x54, two)]));
            for kind in [1, 8, 9, 0xffff] {
                cases.push(action(&[(0x28, kind), (0x2c, 5)]));
                cases.push(action(&[(0x28, kind), (0x2c, NONE)]));
            }
            cases
        }
        0x14_dde0 => vec![
            none(),
            Case {
                pokes: vec![(TABLES + 0x10, NONE), (TABLES + 0x14, NONE)],
                ..none()
            },
        ],
        0x14_de10 => [NONE, 0, 1, 2, 3, 4]
            .iter()
            .map(|&user| Case { ecx: user, ..none() })
            .collect(),
        0x14_de50 => [NONE, 0, 3, 15]
            .iter()
            .map(|&index| Case { ecx: index, ..none() })
            .collect(),
        0x14_f040 => {
            let mut cases = Vec::new();
            for character in [0u32, 1, 2, 3, 9, 0xff] {
                for (kind, out) in [(1, BUFFER), (2, BUFFER), (2, 0)] {
                    cases.push(Case {
                        eax: 0xe174_0003,
                        ebx: out,
                        args: vec![if out == 0 { 0 } else { out + 4 }],
                        pokes: vec![(ROWS + 3 * PLAYER_SIZE + 0x88, character), (OPTIONS + 8, kind)],
                        ..none()
                    });
                }
            }
            cases
        }
        0x15_2450 => [0x8009_u32, 0, 0xffff, 2]
            .iter()
            .map(|&live| Case {
                eax: OUT,
                ecx: 0x7777_7777,
                pokes: vec![(TABLES + 0x900, live)],
                ..none()
            })
            .collect(),
        0x15_3750 => [
            (0x0100_ff11, 0x001f_3f03),
            (0x0100_0012, 0),
            (0x80, 0),
            (0, 0x0000_0004),
            (0, 0x0000_4000),
            (0, 0x0020_0000),
            (0, 0x1000_0000),
        ]
        .iter()
        .map(|&(a, b)| Case {
            edx: BUFFER,
            pokes: vec![(BUFFER, a), (BUFFER + 4, b)],
            ..none()
        })
        .collect(),
        0x15_37f0 => vec![Case {
            edx: BUFFER,
            pokes: vec![(BUFFER + 0x90, 0x5a5a_5a5a)],
            ..none()
        }],
        0x15_3850 => [0, 3, 4, 0x7f, 0x80, 0xfe, 0xff]
            .iter()
            .map(|&byte| Case {
                eax: BUFFER,
                pokes: vec![(BUFFER, byte)],
                ..none()
            })
            .collect(),
        other => panic!("no cases for {other:#x}"),
    }
}

/// The string users again with DF set, over bytes below each start.
fn all_cases(entry: u32) -> Vec<Case> {
    let mut all = cases(entry);
    if [0x14_d040, 0x15_2450, 0x15_37f0].contains(&entry) {
        let reversed: Vec<_> = all
            .iter()
            .cloned()
            .map(|mut case| {
                case.df = true;
                case.pokes.extend([
                    (BUFFER - 0x40, 0x1357_9bdf),
                    (TABLES - 0x2c, 0x2468_ace0),
                    (ROWS - 0x40, 0x0bad_cafe),
                    (OUT - 0x800, 0x5a5a_5a5a),
                ]);
                case
            })
            .collect();
        all.extend(reversed);
    }
    all
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_player_query_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let pages = pages();
    let mut compared = BTreeSet::new();
    for &(entry, len, hash, body) in PORTS {
        assert_eq!(fnv1a(image.xbe.bytes_at(entry, len).unwrap()), hash, "{entry:#x}");
        for (index, case) in all_cases(entry).into_iter().enumerate() {
            let tag = format!("{entry:#x} case {index}");
            let mut ram = image.fixture_ram(TABLES..OUT + 0x1_2000);
            let mut mem = Guest::new();
            for &page in &pages {
                mem.map_zeroed(page, PAGE, Permissions::RW).unwrap();
                if page >= 0x4c_0000 {
                    assert!(ram.load(page, &[0; PAGE as usize]));
                }
                let bytes = &ram.bytes[page as usize..(page + PAGE) as usize];
                mem.write_bytes(page, bytes, 1).unwrap();
            }
            let mut pokes = world();
            pokes.extend(case.pokes.iter().copied());
            pokes.push((SP, STOP));
            pokes.extend(case.args.iter().enumerate().map(|(i, &v)| (SP + 4 + 4 * i as u32, v)));
            for (at, value) in pokes {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: 0x2000,
                eax: case.eax,
                ebx: case.ebx,
                ecx: case.ecx,
                edx: case.edx,
                esi: 0x3333_4444,
                edi: 0x5555_6666,
                xmm: [[0x55; 16]; 8],
                eflags: if case.df { 0x402 } else { 0x2 },
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| c.eip == STOP).unwrap();
            let expected = lifted::cpu::from_interp(&oracle);
            assert_eq!(body(&mut cpu, &mut mem).unwrap(), TransferAbi::ret(STOP), "{tag}");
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
            assert_eq!(cpu.eflags & 0x400, expected.eflags & 0x400, "{tag}");
            assert_eq!(cpu.xmm, expected.xmm, "{tag}");
            assert_eq!(cpu.x87, expected.x87, "{tag}");
            assert_eq!(cpu.mxcsr, expected.mxcsr, "{tag}");
            assert_eq!(cpu.eflags_defined, expected.eflags_defined, "{tag}");
            let defined = cpu.eflags_defined;
            assert_eq!(cpu.eflags & defined, expected.eflags & defined, "{tag}");
            for &page in &pages {
                let bytes = &ram.bytes[page as usize..(page + PAGE) as usize];
                crate::callback_abi::assert_memory(&mem, page, bytes, &tag);
            }
            compared.insert(entry);
        }
    }
    assert_eq!(compared, entries().collect());
}

/// An unmasked invalid operation stops at the COMISS that raises it.
#[test]
fn an_unmasked_comparison_reports_its_instruction() {
    let mut mem = Guest::new();
    for page in [0x45_d000, BUFFER, 0x61_0000] {
        mem.map_zeroed(page, PAGE, Permissions::RW).unwrap();
    }
    mem.set_u32(ONE, 1.0f32.to_bits()).unwrap();
    mem.set_u32(MINUS_ONE, (-1.0f32).to_bits()).unwrap();
    // No weapons, and a NaN throttle.
    mem.set_u32(BUFFER + 0x20, 0x0000_ffff).unwrap();
    mem.set_u32(BUFFER + 0x50, f32::NAN.to_bits()).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: BUFFER,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    assert_eq!(action_valid(&mut cpu, &mut mem).unwrap(), TransferAbi::fault(0));
    assert_eq!((cpu.eip, cpu.esp, cpu.mxcsr), (0x0014_d227, SP - 4, 0x1f01));
}
