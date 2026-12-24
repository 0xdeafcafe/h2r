use super::*;
use lifted::image::Image;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

const PAGE: u32 = 0x1000;
const SP: u32 = 0x61_0800;
const STOP: u32 = 0xff00_aa00;
const TAGS: u32 = 0x60_0000;
const GLOB: u32 = 0x60_2000;
/// Globals and constants the bodies read, then the invented world.
const PAGES: [u32; 10] = [
    0x45_d000, 0x45_e000, 0x4e_0000, 0x4e_3000, 0x4e_7000, 0x4e_d000, 0x51_e000, TAGS, 0x60_1000, GLOB,
];
const STACK: u32 = 0x61_0000;

#[derive(Clone, Default)]
struct Case {
    df: bool,
    eax: u32,
    ecx: u32,
    edx: u32,
    edi: u32,
    xmm1: u32,
    args: Vec<u32>,
    pokes: Vec<(u32, u32)>,
}

/// Five tags and the structures the queries walk.
fn world() -> Vec<(u32, u32)> {
    let mut w = vec![
        (0x4e_3b44, TAGS),
        (0x4e_034c, GLOB),
        (0x4e_0350, GLOB + 0x400),
        (0x4e_7408, GLOB + 0x500),
        (0x4e_d28c, GLOB + 0x600),
        (0x51_ebd4, 0x60_1000),
        (GLOB + 0xc0, 1),
        (GLOB + 0xc4, GLOB + 0x100),
        (GLOB + 0x104, 1),
        (GLOB + 0x10c, 3),
        (GLOB + 0x114, 2),
        (GLOB + 0x724, 4), // the scenario's collection
        (GLOB + 0x504, 0x1234_5678),
        (GLOB + 0x644, GLOB + 0x700),
        (GLOB + 0x700 + 4, 0x0000_0511),
        // The gestalt: playback rows, scale rows, ranges, permutations, bits.
        (0x60_1004, 0x60_1100),
        (0x60_100c, 0x60_1200),
        (0x60_1024, 0x60_1300),
        (0x60_102c, 0x60_1400),
        (0x60_103c, 0x60_1500),
        (0x60_1100 + 0x38 + 4, 0x4120_0000),
        (0x60_1200 + 20, 0xc040_0000),
        (0x60_1200 + 24, 0x4000_0000),
        (0x60_1300 + 12 + 8, 2),
        (0x60_1400 + 16 * 3 + 4, 0x0fed_0000),
        (0x60_1500, 0xa5c3_1e78),
        (0x60_1504, 0x0000_beef),
        // The pitch range `edx` names: bit offset 16, then the count.
        (0x60_1600 + 4, 0x0010_0000),
    ];
    // Tag data pointers.
    for (tag, data) in [0x100, 0x200, 0x300, 0x400, 0x500, 0x600].into_iter().enumerate() {
        w.push((TAGS + 16 * tag as u32 + 8, TAGS + data));
    }
    w.extend([
        // Tag 0, a sound: flags, class 1, playback row 1, range base 1.
        (TAGS + 0x100, 0x0001_0000),
        (TAGS + 0x104, 0x0001_0000),
        (TAGS + 0x108, 0x0000_0000),
        // Tag 1, the sound globals: class rows.
        (TAGS + 0x204, TAGS + 0x800),
        (TAGS + 0x800 + 0x5c + 0x1c, 0x4248_0000),
        (TAGS + 0x800 + 0x5c + 0x20, 0xc0c0_0000),
        (TAGS + 0x800 + 0x5c + 0x24, 0x3fc0_0000),
        // Tag 2, the fade-out definition.
        (TAGS + 0x354, 0x3f00_0000),
        // Tags 3 and 4, effect collections of two rows.
        (TAGS + 0x400, 2),
        (TAGS + 0x404, TAGS + 0x900),
        (TAGS + 0x900, 0x1111),
        (TAGS + 0x938, 0x2222),
        (TAGS + 0x500, 1),
        (TAGS + 0x504, TAGS + 0xa00),
        (TAGS + 0xa00, 0x3333),
        // Tag 5, a looping sound of two tracks: none, then tag 0.
        (TAGS + 0x61c, 2),
        (TAGS + 0x620, TAGS + 0xb00),
        (TAGS + 0xb00 + 0x20, u32::MAX),
        (TAGS + 0xb00 + 0x58 + 0x20, 0),
        // The definition `edx` names: class 1, scale row 1.
        (TAGS + 0xc00, 0x0001_0000),
        (TAGS + 0xc08, 0x0100_0000),
    ]);
    w
}

fn cases(entry: u32) -> Vec<Case> {
    let one = |f: &dyn Fn(&mut Case)| {
        let mut case = Case::default();
        f(&mut case);
        case
    };
    let floats = [
        -1.0f32,
        -0.0,
        0.0,
        0.25,
        1.0,
        3.0,
        6.0,
        7.0,
        400.0,
        -400.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    match entry {
        0x18_8790 => floats.iter().map(|f| one(&|c| c.xmm1 = f.to_bits())).collect(),
        0x18_a5e0 | 0x18_a720 => [0, 1, 2]
            .iter()
            .map(|&a| one(&|c| (c.eax, c.args) = (0xabcd_0000 | a, vec![a])))
            .collect(),
        0x18_c960 => [
            &[][..],
            &[(0, 0x8000_0000)],
            &[(5, 0)],
            &[(9, 0x8000_0000)],
            &[(2, 0x8000_0000), (7, 0)],
        ]
        .iter()
        .map(|&differs| {
            one(&|c| {
                c.args = vec![TAGS + 0xd00, TAGS + 0xd40];
                c.pokes = (0..10)
                    .flat_map(|i| [(TAGS + 0xd00 + 4 * i, i), (TAGS + 0xd40 + 4 * i, i)])
                    .collect();
                c.pokes.extend(differs.iter().map(|&(i, v)| (TAGS + 0xd40 + 4 * i, v)));
            })
        })
        .collect(),
        0x18_d360 => [0x1f_u32, 0x20, 0x26, 0x27]
            .iter()
            .map(|&class| one(&|c| (c.ecx, c.pokes) = (0xe174_0005, vec![(TAGS + 0x100, class << 16)])))
            .chain([one(&|c| (c.ecx, c.pokes) = (5, vec![(TAGS + 0x61c, 0)]))])
            .collect(),
        0x18_d630 => [(u32::MAX, 0), (3, 0x1111), (3, 0x2222), (3, 0x9999)]
            .iter()
            .map(|&(tag, label)| one(&|c| (c.ecx, c.edi) = (tag, label)))
            .collect(),
        0x18_d5b0 => [0, u32::MAX, 0x0300_012a, 0x3333, 0x2222, 0x9999]
            .iter()
            .map(|&label| one(&|c| c.eax = label))
            .chain([one(&|c| (c.eax, c.pokes) = (0x9999, vec![(GLOB + 0xc0, 0)]))])
            .collect(),
        0x18_d6e0 => [2, u32::MAX]
            .iter()
            .map(|&tag| one(&|c| c.pokes = vec![(GLOB + 0x114, tag)]))
            .collect(),
        0x22_1810 => [0, 1, 0xffff]
            .iter()
            .map(|&class| one(&|c| c.args = vec![class]))
            .collect(),
        0x21_8d30 => [0, 0x0800]
            .iter()
            .map(|&flags| {
                one(&|c| {
                    (c.eax, c.edx, c.pokes) = (0xe174_0000, 0xdead_beef, vec![(TAGS + 0x100, 0x0001_0000 | flags)])
                })
            })
            .chain([one(&|c| c.pokes = vec![(TAGS + 0x104, 0x0001_0000)])])
            .collect(),
        0x21_8c60 => (0..4)
            .map(|p| one(&|c| (c.args, c.pokes) = (vec![0, p], vec![(TAGS + 0x108, 1)])))
            .collect(),
        0x19_14f0 => [
            0x1300_012c_u32,
            0x1300_012d,
            0x1400_0135,
            0x1600_013c,
            0x1600_013d,
            0x1600_013e,
            0x1600_013f,
            0x1600_0140,
            u32::MAX,
        ]
        .iter()
        .map(|&label| one(&|c| c.ecx = label))
        .collect(),
        0x19_1660 => [0x1100_0138, 0x1700_0137, 0x1800_0136, 0x1300_012d, 7]
            .iter()
            .flat_map(|&label| [u32::MAX, 0, 1, 2, 3, 4].map(|speaker| (label, speaker)))
            .map(|(label, speaker)| one(&|c| (c.ecx, c.edx) = (label, speaker)))
            .collect(),
        0x20_b100 => [(0, 10), (5, 6), (0xfffb, 5), (0x7fff, 0x8000), (3, 3)]
            .iter()
            .map(|&(min, max)| one(&|c| (c.ecx, c.args) = (min, vec![max])))
            .collect(),
        other => panic!("no cases for {other:#x}"),
    }
}

/// Every case, and the string comparison again with DF set.
fn all_cases(entry: u32) -> Vec<Case> {
    let mut all = cases(entry);
    if entry == 0x18_c960 {
        // It then starts at each block's last dword.
        let reversed: Vec<Case> = all
            .iter()
            .cloned()
            .map(|mut case| {
                case.args.iter_mut().for_each(|at| *at += 0x24);
                case.df = true;
                case
            })
            .collect();
        all.extend(reversed);
    }
    all
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_sound_scalar_matches_retail_cpu_and_memory() {
    let image = Image::require();
    let mut code = image.original();
    let mut compared = BTreeSet::new();
    for &(entry, len, hash, body) in PORTS {
        assert_eq!(fnv1a(image.xbe.bytes_at(entry, len).unwrap()), hash, "{entry:#x}");
        // Each case from clear and from set status flags.
        let both = all_cases(entry)
            .into_iter()
            .flat_map(|case| [(case.clone(), 0x2), (case, 0x8d7)]);
        for (case, status) in both {
            let mut ram = image.ram.clone();
            assert_eq!(ram.base, 0);
            ram.bytes.resize((STACK + PAGE) as usize, 0);
            let mut mem = Guest::new();
            let mut pokes = world();
            pokes.extend(case.pokes.iter().copied());
            pokes.push((SP, STOP));
            pokes.extend(case.args.iter().enumerate().map(|(i, &v)| (SP + 4 + 4 * i as u32, v)));
            for page in PAGES.into_iter().chain([STACK]) {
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
            for (at, value) in pokes {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            let mut xmm = [[0x55; 16]; 8];
            xmm[1][..4].copy_from_slice(&case.xmm1.to_le_bytes());
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: 0x2000,
                eax: case.eax,
                ecx: case.ecx,
                edx: case.edx,
                ebx: 0x1111_2222,
                esi: 0x3333_4444,
                edi: if case.edi != 0 { case.edi } else { 0x5555_6666 },
                xmm,
                eflags: status | if case.df { 0x400 } else { 0 },
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| c.eip == STOP).unwrap();
            let expected = lifted::cpu::from_interp(&oracle);
            let ret = body(&mut cpu, &mut mem).unwrap();
            let tag = format!(
                "{entry:#x} df {} flags {status:#x} eax {:#x} ecx {:#x} args {:x?} xmm1 {:#x}",
                case.df, case.eax, case.ecx, case.args, case.xmm1
            );
            assert_eq!(ret, TransferAbi::ret(STOP), "{tag}");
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
            // All of EFLAGS: undefined flags are zero on both sides.
            assert_eq!(cpu.eflags, expected.eflags, "{tag}");
            for page in PAGES.into_iter().chain([STACK]) {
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
