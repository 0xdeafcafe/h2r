use super::*;
use runtime::guest::Permissions;
use std::collections::{BTreeMap, BTreeSet};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x64_0000;
/// The headers the globals point at, each with its data pointer at `+0x44`.
const EFFECT_TABLE: u32 = WORLD;
const EVENT_TABLE: u32 = WORLD + 0x80;
const OBJECT_TABLE: u32 = WORLD + 0x100;
const SYSTEM_TABLE: u32 = WORLD + 0x180;
const LIGHT_TABLE: u32 = WORLD + 0x200;
const STRUCTURE: u32 = WORLD + 0x300;
const GAME: u32 = WORLD + 0x400;
const RANDOM_STATE: u32 = WORLD + 0x440;
const VECTORS: u32 = WORLD + 0x480;
const TAG_TABLE: u32 = WORLD + 0x500;
const VTABLE: u32 = WORLD + 0x600;
const VOBJECT: u32 = WORLD + 0x680;
const SYSTEM: u32 = WORLD + 0x700;
const POSITION: u32 = WORLD + 0x780;
const RANGE: u32 = WORLD + 0x800;
const CLUSTER_SOURCE: u32 = WORLD + 0x880;
const MARKER_LIST: u32 = WORLD + 0x900;
const MATRIX: u32 = WORLD + 0x940;
const NODES: u32 = WORLD + 0x980;
const CREATION: u32 = WORLD + 0xa00;
const HEADERS: u32 = WORLD + 0xb00;
const OBJECTS: u32 = WORLD + 0xc00;
const OUT: u32 = WORLD + 0x1000;
/// Four effects of `0x190` bytes.
const EFFECTS: u32 = WORLD + 0x2000;
/// Eight effect locations of `0x3c` bytes.
const LOCATIONS: u32 = WORLD + 0x3000;
const CLUSTERS: u32 = WORLD + 0x3400;
const PLANES: u32 = WORLD + 0x3800;
const SYSTEMS: u32 = WORLD + 0x3900;
const LIGHTS: u32 = WORLD + 0x3b00;
const EVENTS: u32 = WORLD + 0x4000;
const PARTS: u32 = WORLD + 0x4100;
const BEAMS: u32 = WORLD + 0x4400;
const ACCELERATIONS: u32 = WORLD + 0x4600;
const RECORDS: u32 = WORLD + 0x4700;
const VOLUME_FLAGS: u32 = WORLD + 0x4900;
/// Four tag definitions of `0x800` bytes.
const TAGS: u32 = WORLD + 0x5000;
const SP: u32 = WORLD + 0x2_0000;
const STOP: u32 = 0xff00_aa00;
/// Past the end of both memories: a load or store there faults.
const UNMAPPED: u32 = 0x90_0000;
const VCALLS: [u32; 2] = [0x00ab_0000, 0x00ab_0100];
/// Resumed only after 65536 trips.
const LOOP_HEADERS: [u32; 6] = [
    0x17_98d6, 0x17_9ed0, 0x17_a020, 0x17_a3cb, 0x17_b100, 0x17_b110,
];

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.below(from.len() as u32) as usize]
    }

    fn float(&mut self) -> u32 {
        let odd = [
            0.0,
            -0.0,
            0.5,
            1.0,
            1.0,
            -1.0,
            100.0,
            f32::NAN,
            f32::INFINITY,
        ];
        if self.below(3) == 0 {
            odd[self.below(odd.len() as u32) as usize].to_bits()
        } else {
            ((self.below(4001) as f32 - 2000.0) / 1000.0).to_bits()
        }
    }

    fn location(&mut self) -> u32 {
        self.pick(&[0, 1, 2, 3, 5, u32::MAX])
    }
}

struct World(Vec<u8>);

impl World {
    fn put(&mut self, at: u32, bytes: &[u8]) {
        let at = (at - WORLD) as usize;
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn word(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }

    fn half(&mut self, at: u32, v: u32) {
        self.put(at, &(v as u16).to_le_bytes());
    }

    fn byte(&mut self, at: u32, v: u32) {
        self.put(at, &[v as u8]);
    }
}

fn world(r: &mut Random) -> World {
    let mut w = World(vec![0; (SIZE - WORLD) as usize]);
    // Floats everywhere, then the pointers and the small fields.
    for at in (WORLD..SP + 0x100).step_by(4) {
        let v = r.float();
        w.word(at, v);
    }
    for (table, data) in [
        (EFFECT_TABLE, EFFECTS),
        (EVENT_TABLE, LOCATIONS),
        (OBJECT_TABLE, HEADERS),
        (SYSTEM_TABLE, SYSTEMS),
        (LIGHT_TABLE, LIGHTS),
    ] {
        w.word(table + 0x44, data);
    }
    w.word(EFFECT_TABLE + 0x24, 0x190);
    w.word(EFFECT_TABLE + 0x38, 4);
    w.word(STRUCTURE + 0x68, PLANES);
    w.word(STRUCTURE + 0xa0, CLUSTERS);
    w.byte(GAME + 5, r.pick(&[0, 0, 0, 1]));
    for i in 0..4 {
        effect_datum(&mut w, r, EFFECTS + i * 0x190);
        w.word(HEADERS + i * 12 + 8, OBJECTS + i * 0x100);
        w.word(OBJECTS + i * 0x100, r.below(4));
        w.word(TAG_TABLE + i * 16 + 8, TAGS + i * 0x800);
        let tag = TAGS + i * 0x800;
        w.word(tag + 8, r.below(2));
        w.word(
            tag + 0xc,
            if r.below(4) == 0 {
                VOLUME_FLAGS
            } else {
                r.below(5)
            },
        );
        w.word(tag + 0x18, EVENTS);
        w.half(tag + 0x3c, r.below(8));
        for offset in [0x28, 0x2c] {
            let v = r.pick(&[0, 0x3f00_0000, 0x4000_0000, 0x42c8_0000]);
            w.word(tag + offset, v);
        }
        w.byte(
            CLUSTERS + i * 0xb0 + 0x70,
            r.pick(&[0xff, 0, 1, 0x81, 0x82]),
        );
        w.half(PLANES + i * 24 + 2, r.pick(&[0, 0xffff]));
        w.byte(SYSTEMS + i * 0x54 + 0xc, r.below(2));
        w.byte(LIGHTS + i * 0x100 + 2, r.below(2));
    }
    w.byte(VOLUME_FLAGS, r.pick(&[0, 0x10]));
    for i in 0..8 {
        let at = LOCATIONS + i * 0x3c;
        w.half(at + 2, r.pick(&[0xffff, 0xffff, 0, 1, 0x8000]));
        // Strictly forward, so every list ends.
        let next = i + 1 + r.below(3);
        w.word(at + 4, if next < 8 { next } else { u32::MAX });
    }
    for event in 0..2 {
        let at = EVENTS + event * 0x38;
        for (count, pointer, data) in [
            (0x18, 0x1c, PARTS),
            (0x20, 0x24, BEAMS),
            (0x28, 0x2c, ACCELERATIONS),
        ] {
            w.word(at + count, r.below(4));
            w.word(at + pointer, data);
        }
        w.word(at + 0x34, RECORDS);
    }
    for i in 0..4 {
        part(&mut w, r, PARTS + i * 0x38);
        w.half(BEAMS + i * 0x3c + 8, r.below(4));
        w.word(BEAMS + i * 0x3c, r.below(4));
        w.half(ACCELERATIONS + i * 0x14 + 4, r.pick(&[0, 1, 2, 0xffff]));
        let record = RECORDS + i * 0x38;
        w.word(record + 8, r.pick(&[0, 1, 2, u32::MAX]));
        w.half(record + 0xc, r.below(2));
        w.half(record + 0xe, r.below(4));
        w.half(record + 0x12, r.below(4));
    }
    let datum = r.pick(&[u32::MAX, 0, 1, 2]);
    w.word(RANGE + 4, datum);
    w.word(
        RANGE + 0x5c,
        r.pick(&[0, CLUSTER_SOURCE, CLUSTER_SOURCE, CLUSTER_SOURCE]),
    );
    w.half(CLUSTER_SOURCE + 0x20, r.pick(&[0, 3, 31, 32, 0xffff]));
    w.half(MARKER_LIST, r.next());
    w.word(MARKER_LIST + 4, r.pick(&[0, MATRIX]));
    w.word(MARKER_LIST + 0xc, NODES);
    w.word(VOBJECT, VTABLE);
    w.word(VTABLE + 0x44, VCALLS[0]);
    w.word(VTABLE + 0x48, VCALLS[1]);
    w.word(SYSTEM + 0x30, r.next());
    w.word(CREATION, r.pick(&[0, 8, 2]));
    w.word(CREATION + 0x5c, r.pick(&[0, 1]));
    w
}

fn effect_datum(w: &mut World, r: &mut Random, at: u32) {
    w.half(at, r.pick(&[0xe174, 0xe174, 0]));
    w.half(at + 2, r.pick(&[0, 0x20, 0x400, 0x420]));
    w.word(at + 4, 3);
    w.half(at + 0x20, r.pick(&[0, 1, 2, 0xffff]));
    let object = r.pick(&[u32::MAX, 0, 1, 2]);
    w.word(at + 0x48, object);
    w.word(at + 0x58, r.pick(&[u32::MAX, 0, 7]));
    w.half(at + 0x5c, r.below(2));
    for i in 0..8 {
        let v = r.location();
        w.word(at + 0x7c + i * 4, v);
    }
}

fn part(w: &mut World, r: &mut Random, at: u32) {
    w.half(at, r.below(4));
    w.half(at + 2, r.below(3));
    w.half(at + 4, r.pick(&[0, 1, 2, 3, 0, 1, 0xffff, 7]));
    w.byte(at + 6, r.below(8));
    w.word(at + 8, r.pick(&[0x6f62_6a65, 0]));
    w.word(
        at + 0xc,
        r.pick(&[0x6c65_6e73, 0x4d47_5332, 0x7464_746c, 0]),
    );
    w.word(at + 0x10, r.pick(&[0, 1, 2, u32::MAX]));
    w.byte(at + 0x30, r.pick(&[0, 0x20]));
    w.byte(at + 0x34, r.pick(&[0, 0x20]));
}

/// The stack bytes a callee pops.
fn pops(target: u32) -> u32 {
    match target {
        0x02_dba0 => 0x24,
        0x16_a8e0 => 0x1c,
        0x0d_2a50 | 0x0b_7880 | 0x17_8c80 | 0x17_a8a0 => 0x14,
        0x03_ebd0 | 0x17_3fd0 | 0x04_2850 => 0x10,
        0x15_6b60 | 0x17_ae50 | 0x17_5270 => 0xc,
        0x0c_40f0 | 0x14_6320 => 8,
        0x17_af30 | 0x14_2a60 | 0x17_5180 | 0x17_5a80 | 0x17_8bc0 | 0x17_5070 | 0x0b_adc0
        | 0x03_ddd0 | 0x0d_2bb0 | 0x11_c120 => 4,
        _ => 0,
    }
}

/// What a stubbed callee does, decided once and applied to both sides.
struct Effect {
    eax: u32,
    xmm0: u32,
    stored: [u32; 13],
}

fn effect(target: u32, calls: usize, r: &mut Random) -> Effect {
    let eax = match target {
        0x17_ae50 => {
            if calls > 12 || r.below(4) == 0 {
                0
            } else {
                LOCATIONS + r.below(8) * 0x3c
            }
        }
        0x16_f3a0 => r.pick(&[0, POSITION]),
        0x17_51d0 => VTABLE,
        0x13_7bd0 => VOBJECT,
        0x17_8bc0 => OUT + 0x100,
        _ => r.pick(&[0, 1, 1, 2, 3, 0x100, 0x101, u32::MAX]),
    };
    Effect {
        eax,
        xmm0: r.float(),
        stored: std::array::from_fn(|_| r.float()),
    }
}

/// Where a callee leaves its result, and how many words of it.
fn output(target: u32, cpu: &CpuAbi) -> Option<(u32, usize)> {
    match target {
        0x17_aec0 | 0x17_af30 => Some((cpu.ecx, 13)),
        0x14_6320 => Some((cpu.eax, 3)),
        _ => None,
    }
}

/// Apply `effect` to a CPU stopped at a call, returning from it.
fn apply(cpu: &mut CpuAbi, target: u32, effect: &Effect) {
    cpu.esp = cpu.esp.wrapping_add(4 + pops(target));
    cpu.eax = effect.eax;
    // The player lookup keeps the loop's counter and vectors.
    if target != 0x16_f3a0 {
        cpu.ecx = 0x4444;
        cpu.edx = 0xdead;
        cpu.xmm[0] = u128::from(effect.xmm0).to_le_bytes();
    }
    cpu.eflags = 0x8d7;
    cpu.eflags_defined = 0x8d5;
}

/// The registers and stack arguments a port is entered with.
fn enter(entry: u32, cpu: &mut CpuAbi, w: &mut World, r: &mut Random) {
    let effect = EFFECTS + r.below(4) * 0x190;
    let args: Vec<u32> = match entry {
        0x17_6210 => {
            cpu.edi = RANGE;
            vec![]
        }
        0x17_63a0 => {
            (cpu.eax, cpu.ecx, cpu.edx) = (OUT, VECTORS, VECTORS + 0x10);
            vec![VECTORS + 0x20]
        }
        0x17_7c50 => {
            cpu.ebx = effect;
            vec![RANDOM_STATE, r.float(), r.float()]
        }
        0x17_86f0 => {
            (cpu.eax, cpu.esi) = (MARKER_LIST, OUT);
            cpu.edx = r.below(3);
            vec![]
        }
        0x17_8bc0 => {
            cpu.ebx = LOCATIONS + r.below(8) * 0x3c;
            (cpu.esi, cpu.edi) = (effect, OUT);
            vec![r.below(2)]
        }
        0x17_8c80 => vec![
            effect,
            SYSTEM,
            RECORDS + r.below(4) * 0x38,
            r.float(),
            r.below(2),
        ],
        0x17_8eb0 => {
            cpu.eax = r.below(3);
            vec![r.below(4)]
        }
        0x17_9880 => vec![effect, 0],
        0x17_9e80 | 0x17_a380 => vec![effect],
        0x17_9fb0 => {
            cpu.esi = effect;
            vec![]
        }
        0x17_b030 => {
            cpu.ecx = r.pick(&[u32::MAX, 9, 0xe174_0000, 0xe174_0001, 0xe174_0002]);
            cpu.eax = r.pick(&[0, VECTORS]);
            cpu.xmm[0] = u128::from(r.float()).to_le_bytes();
            vec![r.float(), r.pick(&[0, MATRIX]), r.pick(&[0, POSITION])]
        }
        _ => {
            (cpu.eax, cpu.ecx) = (r.below(4), effect);
            vec![r.pick(&[0, CREATION]), r.below(2)]
        }
    };
    w.word(SP, STOP);
    for (i, &arg) in args.iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, arg);
    }
}

/// What a case breaks to make a body fault.
fn breakage(case: u32, cpu: &mut CpuAbi, w: &mut World, r: &mut Random) {
    match case % 16 {
        1 => w.word(TAG_TABLE + r.below(4) * 16 + 8, UNMAPPED),
        2 => {
            for register in [
                &mut cpu.eax,
                &mut cpu.ecx,
                &mut cpu.edx,
                &mut cpu.ebx,
                &mut cpu.esi,
                &mut cpu.edi,
            ] {
                *register = UNMAPPED;
            }
            for i in 0..5 {
                w.word(SP + 4 + 4 * i, UNMAPPED);
            }
        }
        3 => {
            for table in [EVENT_TABLE, OBJECT_TABLE, SYSTEM_TABLE, LIGHT_TABLE] {
                w.word(table + 0x44, UNMAPPED);
            }
        }
        _ => {}
    }
}

fn globals(r: &mut Random) -> [(u32, u32); 16] {
    [
        (0x4e_3b44, TAG_TABLE),
        (0x4e_a938, EVENT_TABLE),
        (0x4e_a93c, EFFECT_TABLE),
        (0x4e_0300, OBJECT_TABLE),
        (0x4e_0348, STRUCTURE),
        (0x4e_7408, RANDOM_STATE),
        (0x50_9434, LIGHT_TABLE),
        (0x51_0c50, r.pick(&[0, GAME])),
        (0x51_0c74, SYSTEM_TABLE),
        (0x46_86cc, VECTORS),
        (0x46_87a8, VECTORS),
        (0x46_87b0, VECTORS + 0x10),
        (0x46_87bc, VECTORS + 0x20),
        (0x46_8788, VECTORS + 0x30),
        (0x4b_9ed8, r.pick(&[0, 7])),
        (0x4c_56c0, r.next()),
    ]
}

fn assert_same(cpu: &CpuAbi, expected: &CpuAbi, tag: &str) {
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
}

#[test]
fn ports_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(PORTS.len(), 13);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    // 7,612 bytes of code and 7 of `lea` padding jumped over in `0x17b030`.
    assert_eq!(PORTS.iter().map(|p| p.len).sum::<usize>(), 7619);
    for port in PORTS {
        let end = port.entry + port.len as u32;
        assert!(
            port.resumes.iter().all(|&pc| pc > port.entry && pc < end),
            "{:#x}",
            port.entry
        );
    }
}

// Every register, flag, x87, SSE and byte against the lifted original at
// each call and at the return or fault.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_effect_math_port_matches_retail_cpu_and_memory() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let same_memory = |mem: &Guest, bytes: &[u8], tag: &str| {
        let mut actual = vec![0; (SIZE - WORLD) as usize];
        mem.read_bytes(WORLD, &mut actual, 1).unwrap();
        assert!(actual == bytes[WORLD as usize..], "{tag} memory");
    };
    let mut reached = BTreeMap::<u32, BTreeSet<u32>>::new();
    for port in PORTS {
        let entry = port.entry;
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );
        let mut faults = 0;
        for case in 0..2048u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let tag = format!("{entry:#x} case {case}");
            let mut w = world(&mut r);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: r.next(),
                ecx: r.next(),
                edx: r.below(32),
                ebx: r.next(),
                ebp: r.next(),
                esi: r.next(),
                edi: r.next(),
                eflags: [2, 0x8d7, 0x402][case as usize % 3],
                xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
                mxcsr: r.pick(&[0x1f80, 0x1f80, 0x7f80, 0x9f80]),
                ..CpuAbi::default()
            };
            enter(entry, &mut cpu, &mut w, &mut r);
            breakage(case, &mut cpu, &mut w, &mut r);
            assert!(ram.load(WORLD, &w.0));
            mem.write_bytes(WORLD, &w.0, 1).unwrap();
            for (at, v) in globals(&mut r) {
                assert!(ram.load(at, &v.to_le_bytes()));
                mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut native = (port.body)(&mut cpu, &mut mem);
            for calls in 0.. {
                assert!(calls < 256, "{tag}");
                // A cyclic list hands its header back; the lift runs on.
                if LOOP_HEADERS
                    .iter()
                    .any(|&header| native == Ok(TransferAbi::resume(header)))
                {
                    break;
                }
                let retail = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000);
                assert_eq!(
                    native.is_ok(),
                    retail.is_ok(),
                    "{tag}: {native:?} {retail:?}"
                );
                let mut expected = lifted::cpu::from_interp(&oracle);
                assert_same(&cpu, &expected, &tag);
                same_memory(&mem, &ram.bytes, &tag);
                let Ok(transfer) = native else {
                    faults += 1;
                    break;
                };
                assert_eq!(Ok(transfer), retail, "{tag}");
                if transfer.target_pc == STOP {
                    break;
                }
                let (target, pc) = (transfer.target_pc, transfer.resume_pc);
                assert!(
                    port.calls.contains(&target) || VCALLS.contains(&target),
                    "{tag} {target:#x}"
                );
                assert!(port.resumes.contains(&pc), "{tag} {pc:#x}");
                reached.entry(entry).or_default().insert(pc);
                let effect = effect(target, calls, &mut r);
                if let Some((at, words)) = output(target, &cpu) {
                    for (i, v) in effect.stored.iter().take(words).enumerate() {
                        let at = at.wrapping_add(4 * i as u32);
                        // A broken case can hand a callee no memory.
                        if ram.load(at, &v.to_le_bytes()) {
                            mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
                        }
                    }
                }
                apply(&mut cpu, target, &effect);
                apply(&mut expected, target, &effect);
                expected.eip = pc;
                oracle = lifted::cpu::to_interp(&expected);
                native = (port.resume)(&mut cpu, &mut mem, pc);
            }
        }
        assert!(faults > 0, "{entry:#x} never faulted");
    }
    for port in PORTS {
        let seen = reached.remove(&port.entry).unwrap_or_default();
        assert_eq!(
            seen,
            port.resumes
                .iter()
                .copied()
                .filter(|pc| !LOOP_HEADERS.contains(pc))
                .collect(),
            "{:#x} resumes",
            port.entry
        );
    }
    let mut dispatch = Dispatch::default();
    let bytes = |va, len| image.xbe.bytes_at(va, len).ok();
    install(&mut dispatch, bytes, entries()).unwrap();
    assert!(entries().all(|e| dispatch.override_name(e) == Some(NAME)));
    assert!(install(&mut dispatch, bytes, entries()).is_err());
}

// A location list that names itself never ends; the walk hands its header
// back to dispatch once a wrap, where the lifted loop would be.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_cyclic_ping_list_yields_at_its_header() {
    const HEADER: u32 = 0x17_b110;
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut r = Random(1);
    let mut w = world(&mut r);
    w.half(EFFECTS, 0xe174);
    w.word(EFFECTS + 4, 3);
    w.word(EFFECTS + 0x7c, 0);
    w.word(TAGS + 3 * 0x800 + 0xc, 1);
    w.word(LOCATIONS + 4, 0);
    w.word(SP, STOP);
    w.word(SP + 8, MATRIX);
    w.word(SP + 12, 0);
    assert!(ram.load(WORLD, &w.0));
    for (at, v) in globals(&mut r) {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut cpu = CpuAbi {
        eip: 0x17_b030,
        esp: SP,
        ecx: 0xe174_0000,
        eflags: 2,
        mxcsr: 0x1f80,
        ..CpuAbi::default()
    };
    let mut oracle = lifted::cpu::to_interp(&cpu);
    let port = PORTS.iter().find(|port| port.entry == 0x17_b030).unwrap();
    let native = (port.body)(&mut cpu, &mut mem);
    assert_eq!(native, Ok(TransferAbi::resume(HEADER)));
    // The first arrival, then one for each of 65536 back-edges.
    let mut arrivals = 0;
    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 20_000_000, |c| {
        arrivals += u32::from(c.eip == HEADER);
        arrivals == 0x1_0001
    })
    .unwrap();
    assert_same(&cpu, &lifted::cpu::from_interp(&oracle), "cyclic list");
    let mut actual = vec![0; SIZE as usize];
    mem.read_bytes(0, &mut actual, 1).unwrap();
    assert!(actual == ram.bytes, "cyclic list memory");
}
