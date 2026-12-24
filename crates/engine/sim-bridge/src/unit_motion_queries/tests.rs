use super::*;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

#[test]
fn ports_are_ordered_and_disjoint() {
    assert_eq!(PORTS.len(), 13);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert!(targets().all(|t| entries().all(|e| e != t)));
    let resumes: Vec<_> = PORTS.iter().flat_map(|p| p.resumes).collect();
    assert_eq!(resumes.len(), resumes.iter().collect::<BTreeSet<_>>().len());
}

#[test]
fn an_unmasked_simd_exception_leaves_the_guest_state() {
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.set_u32(SP + 8, SIGNALLING).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        mxcsr: 0x1f00,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    assert!(unit::interpolation_time(&mut cpu, &mut mem).is_err());
    assert_eq!(cpu.esp, SP);
    // The compare raised: both operands stand, and no compare flag moved.
    assert_eq!(cpu.xmm[1][..4], SIGNALLING.to_le_bytes());
    assert_eq!(cpu.xmm[0][..4], [0; 4]);
    assert_eq!(cpu.mxcsr & 1, 1);
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x70_0000;
const HEADER_TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
/// The character table, the light pool and the small records.
const CHARACTERS: u32 = WORLD + 0x300;
const CHARACTER_RECORDS: u32 = WORLD + 0x1000;
const LIGHTS: u32 = WORLD + 0x400;
const OPTIONS: u32 = WORLD + 0x500;
const GAME_TIME: u32 = WORLD + 0x600;
const SCALE: u32 = WORLD + 0x700;
const VECTORS: u32 = WORLD + 0x800;
const BODIES: u32 = WORLD + 0x1_0000;
const DEFS: u32 = WORLD + 0x2_0000;
/// Placement records, thresholds and out floats.
const RECORDS: u32 = WORLD + 0x3_0000;
const SP: u32 = WORLD + 0x8_0000;
const STOP: u32 = 0x0001_2344;
const UNMAPPED: u32 = 0x7000_0000;
const SIGNALLING: u32 = 0x7f80_0001;
const NONE: u32 = u32::MAX;
const UNITS: [u32; 3] = [0xe000_0000, 0xe000_0001, 0xe000_0002];
const FLOATS: &[u32] = &[
    0,
    0x8000_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x3dcc_cccd,
    0x4120_0000,
    0x7f7f_ffff,
    0x0000_0001,
    0x7fc0_0000,
    SIGNALLING,
];
const STATES: &[u32] = &[
    0x0900_001f,
    0x0900_0020,
    0x0900_06b2,
    0x0400_000c,
    0x0a00_0014,
    0x0900_0015,
    0x0900_0016,
    0x0a00_0017,
    0x0c00_0043,
    NONE,
    5,
];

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

/// The words a case pokes, over zeroed world memory.
fn world(r: &mut Random) -> Vec<(u32, u32)> {
    let mut w = vec![
        (0x004e_0300, HEADER_TABLE),
        (0x004e_3b44, TAG_TABLE),
        (0x004e_6948, OPTIONS),
        (0x004f_55f0, CHARACTERS),
        (0x004f_55e0, r.pick(&[0, 0x0100_0000])),
        (0x0046_7420, r.next()),
        (0x0051_0c54, GAME_TIME),
        (0x0051_e9b8, LIGHTS),
        (0x0051_e9c4, SCALE),
        (0x0046_87a8, VECTORS),
        (0x0046_87b0, VECTORS + 0x10),
        (0x0046_87bc, VECTORS + 0x20),
        (HEADER_TABLE + 0x44, HEADERS),
        (CHARACTERS + 0x44, CHARACTER_RECORDS),
        (LIGHTS + 0x44, RECORDS + 0x800),
        (OPTIONS + 8, r.pick(&[1, 2])),
        (GAME_TIME, r.next()),
        (GAME_TIME + 4, r.pick(FLOATS)),
        (SCALE, r.pick(FLOATS)),
    ];
    for i in 0..0x0c {
        w.push((VECTORS + 4 * i, r.pick(FLOATS)));
    }
    for i in 0..2 {
        w.push((CHARACTER_RECORDS + i * 0x888 + 0x54, r.next()));
    }
    for i in 0..4 {
        let (body, def) = (BODIES + i * 0x1000, DEFS + i * 0x1000);
        // The header's type byte is its last.
        w.push((HEADERS + 12 * i, r.pick(&[0, 0x0100_0000, 0x0200_0000])));
        w.push((HEADERS + 12 * i + 8, body));
        w.push((TAG_TABLE + 16 * i + 8, def));
        for off in (0..0x400).step_by(4) {
            w.push((body + off, r.pick(FLOATS)));
        }
        let parent = r.pick(&[NONE, NONE, UNITS[0], UNITS[1], UNITS[2]]);
        for (off, value) in [
            (0, r.pick(&[0, 1, 2])),
            (4, r.next()),
            (0x14, parent),
            (0x108, r.next()),
            (0x128, 0x0400_0000),
            (0x12c, r.pick(&[NONE, 0, 1])),
            (0x134, r.next()),
            (0x13c, r.pick(&[NONE, UNITS[1]])),
            (0x238, r.pick(&[NONE, UNITS[2]])),
            (0x33c, 0x0600_0000),
            (0x3a8, r.next()),
            (0x3dc, r.pick(&[0, 3])),
            // The animation at `+12a`.
            (0x400, r.pick(&[NONE, 1])),
            (0x404, r.pick(&[0, 0xffff_0000, 0x0001_0000])),
            (0x468, r.pick(&[NONE, 0, 1])),
            (0x47c, r.pick(STATES)),
        ] {
            w.push((body + off, value));
        }
        for off in (0..0x300).step_by(4) {
            w.push((def + off, r.pick(FLOATS)));
        }
        w.push((def + 0x14, r.pick(&[NONE, 0])));
        w.push((def + 0xb4, r.pick(&[NONE, 0, 1])));
        w.push((def + 0x264, r.pick(&[0, 1, 8, 0x10, 0x11, 9])));
    }
    for off in (0..0x400).step_by(4) {
        w.push((RECORDS + off, r.pick(FLOATS)));
    }
    w.push((
        RECORDS,
        r.pick(&[0, 1, 0x3f80_0000, 0xbf80_0000, SIGNALLING]),
    ));
    w.push((RECORDS + 4, r.next()));
    w
}

/// The registers and stack arguments each entry reads.
fn inputs(entry: u32, r: &mut Random) -> (CpuAbi, [u32; 6]) {
    let unit = r.pick(&UNITS);
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: unit,
        ecx: r.next(),
        edx: r.next(),
        ebx: r.next(),
        ebp: r.next(),
        esi: r.next(),
        edi: r.next(),
        xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
        mxcsr: r.pick(&[0x1f80, 0x1f80, 0x1f80, 0x7f80, 0x9fc0, 0x1f00, 0x0000]),
        ..CpuAbi::default()
    };
    let mut args = std::array::from_fn(|_| r.pick(FLOATS));
    match entry {
        0x000c_42e0 => cpu.ecx = RECORDS,
        0x000c_96b0 => cpu.edi = RECORDS + 0x100,
        0x000c_9770 => {
            cpu.ebx = r.pick(&[0, 1]);
            args[0] = r.pick(&[0, 0, 1]);
            args[1] = r.pick(&[0, 0, 1]);
        }
        0x000d_c4c0 => args[0] = RECORDS,
        0x000d_ffa0 => {
            args[0] = unit;
            args[2] = r.pick(&[0, RECORDS + 0x200]);
            args[3] = r.pick(&[0, RECORDS + 0x300]);
        }
        0x000e_0070 => {
            cpu.edi = unit;
            args[0] = r.pick(&UNITS);
        }
        0x000e_0d70 => args[0] = RECORDS + 0x100,
        0x000e_5300 => args[0] = r.pick(&[0, 1]),
        0x0010_f930 => args[1] = r.pick(&[0, 1]),
        0x0011_37b0 => {
            cpu.eax = r.pick(STATES);
            cpu.ecx = r.pick(STATES);
            cpu.edx = r.pick(&[0, 1]);
            args[0] = r.pick(&[0, 1]);
        }
        0x0011_aac0 | 0x0011_ab10 => {
            cpu.eax = r.pick(&[NONE, unit, unit]);
            args[0] = r.next();
        }
        _ => {}
    }
    (cpu, args)
}

struct Stub {
    writes: Vec<(u32, u32)>,
    pop: u32,
}

/// What a fake callee does; both sides run the same one.
fn stub(target: u32, cpu: &mut CpuAbi, seed: u32, word: impl Fn(u32) -> u32) -> Stub {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9) ^ target | 1);
    cpu.eax = match target {
        0x001e_4a10 => r.pick(&[0, RECORDS + 0x40]),
        0x000b_af40 => r.pick(&[NONE, UNITS[1]]),
        0x001c_fe70 => r.pick(&[NONE, 7]),
        0x0024_f590 => r.pick(&[1, 2]),
        _ => r.pick(&[0, 1, NONE, 0x100]),
    };
    // The dequantizer's out vector, before the callee clobbers it.
    let out = cpu.edx;
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = NONE;
    let arg = |i: u32| word(cpu.esp.wrapping_add(4 + 4 * i));
    let mut writes = Vec::new();
    match target {
        0x0003_0bf0 | 0x001c_cb40 | 0x001d_0bb0 => {
            cpu.xmm[0][..4].copy_from_slice(&r.pick(FLOATS).to_le_bytes());
        }
        0x000c_96b0 => writes.push((cpu.edi, r.pick(&[0, 1, 2]))),
        0x0024_f6b0 => writes.extend((0..3).map(|i| (out.wrapping_add(4 * i), r.pick(FLOATS)))),
        0x000d_f5f0 => writes.extend([(arg(0), r.pick(FLOATS)), (arg(1), r.pick(FLOATS))]),
        _ => {}
    }
    let pop = match target {
        0x000b_8540 | 0x000c_cff0 | 0x000b_d020 | 0x001c_6560 | 0x001c_fe70 | 0x001d_9240 => 4,
        0x000c_96b0 | 0x000d_f5f0 | 0x0010_f930 => 8,
        0x000c_98a0 => 0xc,
        0x000d_6800 => 0x10,
        0x000c_aa60 => 0x14,
        0x000c_5460 => 0x1c,
        _ => 0,
    };
    Stub { writes, pop }
}

type Seen = (u32, [u32; 8], [[u8; 16]; 8], u32, [u32; 12]);

fn seen(cpu: &CpuAbi, target: u32, word: impl Fn(u32) -> u32) -> Seen {
    let registers = [
        cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi,
    ];
    let frame = std::array::from_fn(|i| word(cpu.esp.wrapping_add(4 * i as u32)));
    (target, registers, cpu.xmm, cpu.eflags, frame)
}

// Every register, flag, MXCSR, XMM, call and byte against the lifted
// original, guest faults and SIMD exceptions included.
/// Compare every byte of the guest with retail's memory, then put the pages
/// the case changed back in both.
fn check_and_restore(mem: &mut Guest, retail: &mut [u8], pristine: &[u8], tag: &str) {
    const PAGE: usize = 0x1000;
    let mut buffer = [0; PAGE];
    let pages = retail.chunks_mut(PAGE).zip(pristine.chunks(PAGE));
    for (i, (retail, pristine)) in pages.enumerate() {
        let start = (i * PAGE) as u32;
        let actual = &mut buffer[..retail.len()];
        mem.read_bytes(start, actual, 1).unwrap();
        if actual != retail {
            let at = actual
                .iter()
                .zip(&*retail)
                .position(|(a, b)| a != b)
                .unwrap();
            panic!(
                "{tag}: memory at {:#x} is {:#04x}, retail {:#04x}",
                start as usize + at,
                actual[at],
                retail[at]
            );
        }
        // The guest equals retail here, so both changed or neither did.
        if retail != pristine {
            retail.copy_from_slice(pristine);
            mem.write_bytes(start, pristine, 1).unwrap();
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_unit_motion_query_matches_retail() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    // The scratch world sits above every section. Every case runs on this
    // one pair of memories, restored page by page afterwards.
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &pristine, 1).unwrap();
    let mut compared = BTreeSet::new();
    let mut reached_gate = false;
    let (mut faults, mut exceptions) = (0, 0);
    for port in PORTS {
        let entry = port.entry;
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );
        for case in 0..256u32 {
            let tag = format!("{entry:#x} case {case}");
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (mut cpu, args) = inputs(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0x8d7 };
            let mut pokes = world(&mut r);
            // Every sixteenth case loses the object or the tag table.
            match case % 16 {
                1 => pokes.push((0x004e_0300, UNMAPPED)),
                2 => pokes.push((0x004e_3b44, UNMAPPED)),
                _ => {}
            }
            pokes.push((SP, STOP));
            pokes.extend(
                args.iter()
                    .enumerate()
                    .map(|(i, &v)| (SP + 4 + 4 * i as u32, v)),
            );
            for (at, value) in pokes {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let retail = loop {
                let run = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| {
                    c.eip == STOP || c.eip == GHOST_GATE || port.calls.contains(&c.eip)
                });
                if run.is_err() {
                    break false;
                }
                let mut state = lifted::cpu::from_interp(&oracle);
                if state.eip == STOP || state.eip == GHOST_GATE {
                    break true;
                }
                let target = state.eip;
                let word = |at: u32| {
                    let i = at as usize;
                    u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap())
                };
                expected_calls.push(seen(&state, target, word));
                let resume = word(state.esp);
                let fake = stub(target, &mut state, case + expected_calls.len() as u32, word);
                for (at, value) in fake.writes {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                state.esp += 4 + fake.pop;
                state.eip = resume;
                assert!(expected_calls.len() < 32, "{tag}: runaway");
                oracle = lifted::cpu::to_interp(&state);
            };
            let expected = lifted::cpu::from_interp(&oracle);

            let mut calls = Vec::new();
            let mut result = (port.body)(&mut cpu, &mut mem);
            while let Ok(transfer) = result
                && transfer != TransferAbi::ret(STOP)
                && transfer != TransferAbi::jump(GHOST_GATE)
            {
                let (target, resume) = port
                    .calls
                    .iter()
                    .flat_map(|&t| port.resumes.iter().map(move |&r| (t, r)))
                    .find(|&(t, r)| transfer == TransferAbi::call(t, r))
                    .unwrap_or_else(|| panic!("{tag}: unexpected transfer {transfer:?}"));
                let word = |at: u32| mem.u32(at).unwrap();
                calls.push(seen(&cpu, target, word));
                let fake = stub(target, &mut cpu, case + calls.len() as u32, word);
                for (at, value) in fake.writes {
                    mem.set_u32(at, value).unwrap();
                }
                cpu.esp += 4 + fake.pop;
                assert!(calls.len() < 32, "{tag}: runaway");
                result = (port.resume)(&mut cpu, &mut mem, resume);
            }

            assert_eq!(result.is_ok(), retail, "{tag}: {result:?}");
            if let Ok(transfer) = result {
                let exit = if expected.eip == GHOST_GATE {
                    assert_eq!(entry, 0x000c_9770);
                    reached_gate = true;
                    TransferAbi::jump(GHOST_GATE)
                } else {
                    TransferAbi::ret(STOP)
                };
                assert_eq!(transfer, exit, "{tag}");
            }
            if let Err(fault) = result {
                faults += 1;
                exceptions += u32::from(fault.len == 0);
            }
            assert_eq!(calls, expected_calls, "{tag}");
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
            check_and_restore(&mut mem, &mut ram.bytes, &pristine, &tag);
            compared.insert(entry);
        }
    }
    assert!(reached_gate, "ping_type never reached the Ghost hook");
    assert!(faults > 0 && exceptions > 0);
    assert_eq!(compared, entries().collect());
}
