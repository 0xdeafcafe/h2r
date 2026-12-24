use super::*;
use lifted::image::Image;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const BLOB: u32 = WORLD;
const RECORD: u32 = WORLD + 0x8000;
const SP: u32 = WORLD + 0x1_0800;
const STOP: u32 = 0xff00_aa00;
/// Past the end of both memories: a load or store there faults.
const UNMAPPED: u32 = 0x90_0000;
/// The codecs' globals and the lerps' scratch words.
const GLOBALS: u32 = 0x50_4464;
const SCRATCH: u32 = 0x55_ebb8;

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.next() as usize % from.len()]
    }
}

/// What a case breaks to make the body fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Broken {
    Nothing,
    Stream,
    Output,
    KeyTimes,
    Values,
}

fn put(world: &mut [u8], at: u32, bytes: &[u8]) {
    let at = at as usize;
    world[at..at + bytes.len()].copy_from_slice(bytes);
}

fn word(world: &mut [u8], at: u32, v: u32) {
    put(world, at, &v.to_le_bytes());
}

/// A stream the entry can decode: header offsets, key times and values.
fn blob(entry: u32, r: &mut Random, broken: Broken) -> Vec<u8> {
    let mut b = vec![0; 0x8000];
    for at in (0..0x8000).step_by(4) {
        let odd = [0, 0x3f80_0000, 0xbf00_0000, 0x7f80_0000, 0x7fc0_0001, 1];
        let v = if r.next() % 4 == 0 {
            r.pick(&odd)
        } else {
            r.next()
        };
        word(&mut b, at, v);
    }
    // The frame codecs read +0c/+10 as value bases and +14..+1c as strides.
    let frames = [0x28_c5d0, 0x28_c880, 0x28_c6b0].contains(&entry);
    let header: [(u32, u32); 8] = if frames {
        [
            (0x0c, 0x1000),
            (0x10, 0x1800),
            (0x14, 0x80),
            (0x18, 0xc0),
            (0x1c, 0x40),
            (0x20, 0),
            (0x24, 0),
            (0x28, 0),
        ]
    } else {
        [
            (0x0c, 0x100),
            (0x10, 0x140),
            (0x14, 0x200),
            (0x18, 0x400),
            (0x1c, 0x600),
            (0x20, 0x1000),
            (0x24, 0x2000),
            (0x28, 0x3000),
        ]
    };
    for (at, v) in header {
        word(&mut b, at, v);
    }
    if !frames {
        let wide = [
            0x28_d180, 0x28_d560, 0x28_d320, 0x28_d6f0, 0x28_d470, 0x28_d840,
        ]
        .contains(&entry);
        for at in [0x200, 0x400, 0x600] {
            let mut time = 0;
            for i in 0..64 {
                if i % 16 == 0 {
                    time = r.next() % 3;
                }
                if wide {
                    put(&mut b, at + i * 2, &(time as u16).to_le_bytes());
                } else {
                    put(&mut b, at + i, &[time as u8]);
                }
                time += r.next() % 3 + 1;
            }
        }
        for track in 0..4 {
            let keys = (r.next() % 8 + 1) | (r.next() % 8) << 12;
            for at in [0x30, 0x100, 0x140] {
                word(&mut b, at + track * 4, keys);
            }
        }
        if broken == Broken::KeyTimes {
            for at in [0x14, 0x18, 0x1c] {
                word(&mut b, at, UNMAPPED);
            }
        }
        if broken == Broken::Values {
            for at in [0x20, 0x24, 0x28] {
                word(&mut b, at, UNMAPPED);
            }
        }
    } else if broken == Broken::Values || broken == Broken::KeyTimes {
        for at in [0x0c, 0x10] {
            word(&mut b, at, UNMAPPED);
        }
    }
    b
}

#[test]
fn ports_are_ordered_and_disjoint() {
    assert_eq!(PORTS.len(), 14);
    assert!(PORTS.windows(2).all(|p| p[0].0 + p[0].1 as u32 <= p[1].0));
    assert_eq!(targets().count(), 0);
}

// Every register, flag, MMX, SSE and byte against the lifted original,
// faults included.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_animation_codec_matches_retail_cpu_and_memory() {
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut compared = BTreeSet::new();
    let mut faults = 0;
    for &(entry, len, hash, body) in PORTS {
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, len).unwrap()),
            hash,
            "{entry:#x}"
        );
        for case in 0..512u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let broken = match case % 16 {
                1 => Broken::Stream,
                2 => Broken::Output,
                3 => Broken::KeyTimes,
                4 => Broken::Values,
                _ => Broken::Nothing,
            };
            let mut world = blob(entry, &mut r, broken);
            world.resize((SIZE - WORLD) as usize, 0);
            for at in (SP - 0x40..SP + 0x10)
                .chain(RECORD..RECORD + 0x40)
                .step_by(4)
            {
                word(&mut world, at - WORLD, at.wrapping_mul(0x9e37_79b9));
            }
            word(&mut world, SP - WORLD, STOP);
            assert!(ram.load(WORLD, &world));
            mem.write_bytes(WORLD, &world, 1).unwrap();
            let mut globals = [0; 0x60];
            for (at, v) in [
                (0x50_4464, r.next() % 20),
                (0x50_4468, r.next() % 8),
                (0x50_446c, ((r.next() % 1000) as f32 / 999.0).to_bits()),
                (
                    0x50_4480,
                    if broken == Broken::Stream {
                        UNMAPPED
                    } else {
                        BLOB
                    },
                ),
                (0x50_44b4, r.next() % 4),
                (0x50_44b8, r.next() % 4),
                (0x50_44bc, r.next() % 4),
                (
                    0x50_44c0,
                    if broken == Broken::Output {
                        UNMAPPED
                    } else {
                        RECORD
                    },
                ),
            ] {
                word(&mut globals, at - GLOBALS, v);
            }
            assert!(ram.load(GLOBALS, &globals));
            mem.write_bytes(GLOBALS, &globals, 1).unwrap();
            assert!(ram.load(SCRATCH, &[0; 0x30]));
            mem.write_bytes(SCRATCH, &[0; 0x30], 1).unwrap();

            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: r.next(),
                ecx: r.next(),
                edx: r.next(),
                ebx: r.next(),
                ebp: r.next(),
                esi: r.next(),
                edi: r.next(),
                eflags: if case & 1 == 0 { 2 } else { 0x8d7 },
                xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
                mxcsr: r.pick(&[0x1f80, 0x1f80, 0x7f80, 0x9f80]),
                ..CpuAbi::default()
            };
            cpu.x87.st = std::array::from_fn(|i| [i as u8 + 0x11; 10]);
            cpu.x87.status = 0x2800;

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let retail = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| {
                c.eip == STOP
            });
            let expected = lifted::cpu::from_interp(&oracle);
            let native = body(&mut cpu, &mut mem);
            let tag = format!("{entry:#x} case {case} {broken:?}");
            assert_eq!(native.is_ok(), retail.is_ok(), "{tag}: {native:?}");
            match native {
                Ok(ret) => assert_eq!(ret, TransferAbi::ret(STOP), "{tag}"),
                Err(_) => faults += 1,
            }
            assert_eq!(
                [
                    cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi
                ],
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
            assert_eq!(cpu.eflags, expected.eflags, "{tag}");
            assert_eq!(cpu.eflags_defined, expected.eflags_defined, "{tag}");
            for (at, len) in [(WORLD, SIZE - WORLD), (SCRATCH, 0x30)] {
                let mut actual = vec![0; len as usize];
                mem.read_bytes(at, &mut actual, 1).unwrap();
                let at = at as usize;
                assert!(actual == ram.bytes[at..at + len as usize], "{tag} memory");
            }
            compared.insert(entry);
        }
    }
    assert!(faults > 0);
    assert_eq!(compared, entries().collect());
}
