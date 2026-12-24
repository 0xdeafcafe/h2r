use super::*;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

const PAGE: u32 = 0x1000;
const SP: u32 = 0x61_0800;
const STOP: u32 = 0xff00_aa00;
const SAVES: u32 = 0x60_0000;
/// Block 0 and block 1 of the cache.
const BLOCKS: [u32; 2] = [SAVES + 0xbef8, SAVES + 0xbef8 + 0x0004_0004];
const BUFFER: u32 = 0x62_0000;
/// Ids 0x3333 and 0x4444 look up blocks 3 and 4, both empty.
const PAGES: [u32; 9] = [
    0x51_e000,
    0x55_c000,
    SAVES + 0xb000,
    SAVES + 0xc000,
    SAVES + 0x4b000,
    SAVES + 0xc_b000,
    SAVES + 0x10_b000,
    0x61_0000,
    BUFFER,
];

#[derive(Clone, Default)]
struct Case {
    df: bool,
    eax: u32,
    ecx: u32,
    edx: u32,
    pokes: Vec<(u32, u32)>,
}

fn world() -> Vec<(u32, u32)> {
    let mut w = vec![(CACHE, SAVES), (0x55_c14c, 0x0100_0000), (TRACKED_COUNT, 3)];
    for (block, count) in BLOCKS.into_iter().zip([2, 0xffff_ffff]) {
        w.push((block, count));
        w.extend((0..48).map(|i| (block + 4 + 4 * i, 0x1000_0000 + block + i)));
    }
    for (row, id) in (0..).zip([0x1111, NONE, 0x3333]) {
        let at = TRACKED + TRACKED_SIZE * row;
        w.push((at, id));
        w.extend((0..16).map(|i| (at + 4 + 4 * i, row << 8 | i)));
    }
    w
}

fn cases(entry: u32) -> Vec<Case> {
    let none = Case::default;
    let registers = |values: &[u32], set: fn(&mut Case, u32)| -> Vec<Case> {
        values
            .iter()
            .map(|&value| {
                let mut case = Case::default();
                set(&mut case, value);
                case
            })
            .collect()
    };
    match entry {
        0x21_6800 => {
            let mut cases = Vec::new();
            // Rows 0, 1 and past the end; block 1's negative count; bit 21.
            for id in [0, 0x100, 0x200, 0x10, 0x20_0000, 0x1111, 0x3333, 0x4444, NONE] {
                for pokes in [
                    vec![],
                    vec![(CACHE, 0)],
                    vec![(CACHE, 0), (0x55_c14c, 0)],
                    vec![(CACHE, 0), (TRACKED_COUNT, 0)],
                ] {
                    cases.push(Case {
                        eax: BUFFER,
                        edx: id,
                        pokes,
                        ..none()
                    });
                }
            }
            cases
        }
        0x21_6ab0 => registers(&[0, 1, 2, 3, 4, 5, 6], |c, v| c.eax = v),
        0x21_6b00 => registers(&[1, 2, 4, 5, 7, 8, 9], |c, v| c.eax = v),
        0x21_6b60 | 0x21_6bd0 => registers(&[0, 1, 5, 10, 11, NONE], |c, v| c.ecx = v),
        0x21_72a0 => [0x1111, 0x3333, 0x4444]
            .iter()
            .flat_map(|&id| {
                [3, 1, 0].map(|count| Case {
                    eax: id,
                    pokes: vec![(TRACKED_COUNT, count)],
                    ..none()
                })
            })
            .collect(),
        0x21_7b70 => [0, 1, 2, 3, 4, 5, 6, 9, 254, 255, 300]
            .iter()
            .map(|&len: &u32| {
                let pokes = (0..160)
                    .map(|word| {
                        let unit = |i: u32| if i < len { 0x0041_u32 } else { 0 };
                        (BUFFER + 4 * word, unit(2 * word) | unit(2 * word + 1) << 16)
                    })
                    .collect();
                Case {
                    ecx: BUFFER,
                    pokes,
                    ..none()
                }
            })
            .collect(),
        _ => registers(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, NONE], |c, v| c.eax = v),
    }
}

/// The string users again with DF set.
fn all_cases(entry: u32) -> Vec<Case> {
    let mut all = cases(entry);
    if [0x21_6800, 0x21_72a0].contains(&entry) {
        let reversed: Vec<_> = all
            .iter()
            .cloned()
            .map(|mut case| {
                case.df = true;
                // The output is filled downwards, inside its page.
                if entry == 0x21_6800 {
                    case.eax += 0x100;
                }
                case
            })
            .collect();
        all.extend(reversed);
    }
    all
}

#[test]
fn an_arm_is_one_load_and_a_return() {
    assert_eq!(Arm::bind(&[0xb8, 1, 2, 3, 4, 0xc3]), Some(Arm::Load(0x0403_0201)));
    assert_eq!(Arm::bind(&[0x33, 0xc0, 0xc3]), Some(Arm::Zero));
    assert_eq!(Arm::bind(&[0xb8, 1, 2, 3, 4, 0x90]), None);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_saved_game_query_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut compared = BTreeSet::new();
    for &(entry, len, hash, port) in PORTS {
        assert_eq!(fnv1a(image.xbe.bytes_at(entry, len).unwrap()), hash, "{entry:#x}");
        for (index, case) in all_cases(entry).into_iter().enumerate() {
            let tag = format!("{entry:#x} case {index}");
            // The cache blocks reach above the output buffer.
            let end = PAGES.into_iter().max().unwrap() + PAGE;
            let mut ram = image.fixture_ram(SAVES..end);
            let mut mem = Guest::new();
            for page in PAGES {
                mem.map_zeroed(page, PAGE, Permissions::RW).unwrap();
                assert!(ram.load(page, &[0; PAGE as usize]));
            }
            let mut pokes = world();
            pokes.extend(case.pokes.iter().copied());
            pokes.push((SP, STOP));
            for (at, value) in pokes {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: 0x2000,
                eax: case.eax,
                ebx: 0x1111_2222,
                ecx: case.ecx,
                edx: case.edx,
                esi: 0x3333_4444,
                edi: 0x5555_6666,
                xmm: [[0x55; 16]; 8],
                eflags: if case.df { 0x403 } else { 0x3 },
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| c.eip == STOP).unwrap();
            let expected = lifted::cpu::from_interp(&oracle);
            let ret = match port {
                Port::Body(body) => body(&mut cpu, &mut mem),
                Port::Table { table, len, index } => Table::bind(image.xbe, entry, table, len, index)
                    .unwrap()
                    .run(&mut cpu, &mem),
            };
            assert_eq!(ret.unwrap(), TransferAbi::ret(STOP), "{tag}");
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
            assert_eq!(cpu.eflags_defined, expected.eflags_defined, "{tag}");
            let defined = cpu.eflags_defined;
            assert_eq!(cpu.eflags & defined, expected.eflags & defined, "{tag}");
            for page in PAGES {
                let bytes = &ram.bytes[page as usize..(page + PAGE) as usize];
                crate::callback_abi::assert_memory(&mem, page, bytes, &tag);
            }
            compared.insert(entry);
        }
    }
    assert_eq!(compared, entries().collect());
}
