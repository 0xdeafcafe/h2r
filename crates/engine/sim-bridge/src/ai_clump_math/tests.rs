use super::*;
use runtime::TransferAbi;
use runtime::guest::Permissions;
use std::collections::{BTreeMap, BTreeSet};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const ACTOR_TABLE: u32 = WORLD;
const OBJECT_TABLE: u32 = WORLD + 0x80;
const CLUMP_TABLE: u32 = WORLD + 0x100;
const PROP_TABLE: u32 = WORLD + 0x180;
const REF_TABLE: u32 = WORLD + 0x200;
const PAIR_TABLE: u32 = WORLD + 0x280;
const TIME: u32 = WORLD + 0x300;
const SETS: u32 = WORLD + 0x380;
const BITS: u32 = WORLD + 0x400;
const HEADERS: u32 = WORLD + 0x500;
const PLANE: u32 = WORLD + 0x600;
const DIR: u32 = WORLD + 0x640;
const POINT: u32 = WORLD + 0x680;
const OUT: u32 = WORLD + 0x6c0;
const RECORD: u32 = WORLD + 0x700;
const ITER: u32 = WORLD + 0x780;
const COUNT: u32 = WORLD + 0x7c0;
const CLUMPS: u32 = WORLD + 0x800;
const PROPS: u32 = WORLD + 0x1000;
const REFS: u32 = WORLD + 0x2000;
const ACTORS: u32 = WORLD + 0x3000;
const SET_ROWS: u32 = WORLD + 0x6000;
const OBJECTS: u32 = WORLD + 0x9000;
const SP: u32 = WORLD + 0x1_8000;
const STOP: u32 = 0xff00_aa00;
/// Past the end of both memories: a load or store there faults.
const UNMAPPED: u32 = 0x90_0000;
const STAMP: u32 = 0x4d_e2f8;
/// Reached only after 65536 trips; the cycle test covers them.
const YIELDS: [u32; 4] = [0x26_a4a6, 0x26_ab80, 0x26_b1f1, 0x26_bea2];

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
        if self.below(4) == 0 {
            self.pick(&[
                0,
                0x8000_0000,
                0x7fc0_0000,
                0x7fa0_0000,
                0x7f80_0000,
                1,
                0x7f7f_ffff,
            ])
        } else {
            ((self.below(401) as f32 - 200.0) / 10.0).to_bits()
        }
    }

    fn datum(&mut self, count: u32) -> u32 {
        self.below(count) | self.pick(&[0, 0xe174_0000])
    }

    fn datum_or_none(&mut self, count: u32) -> u32 {
        if self.below(4) == 0 {
            u32::MAX
        } else {
            self.datum(count)
        }
    }

    /// A link that only goes forward, so every chain ends.
    fn after(&mut self, i: u32, count: u32) -> u32 {
        if i + 1 == count || self.below(3) == 0 {
            u32::MAX
        } else {
            i + 1 + self.below(count - i - 1)
        }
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
}

fn world(r: &mut Random) -> World {
    let mut w = World(vec![0; (SIZE - WORLD) as usize]);
    for at in (PLANE..SP + 0x100).step_by(4) {
        let v = r.float();
        w.word(at, v);
    }
    for (table, data) in [
        (ACTOR_TABLE, ACTORS),
        (OBJECT_TABLE, HEADERS),
        (CLUMP_TABLE, CLUMPS),
        (PROP_TABLE, PROPS),
        (REF_TABLE, REFS),
    ] {
        w.word(table + 0x44, data);
    }
    w.word(TIME + 4, r.float());
    w.word(TIME + 8, r.below(1000));
    w.word(SETS + 0x24, 0x484);
    w.word(SETS + 0x38, r.pick(&[0, 1, 8, 40]));
    w.word(SETS + 0x44, SET_ROWS);
    w.word(SETS + 0x48, BITS);
    w.word(BITS, r.next() & r.pick(&[0xff, 0]));
    w.word(BITS + 4, 0);
    for i in 0..8 {
        let row = SET_ROWS + i * 0x484;
        w.half(row + 2, r.below(2));
        w.word(row + 4, r.below(3));
        w.half(row + 0xa, r.pick(&[0, 1, 2]));

        let object = OBJECTS + i * 0x800;
        w.word(HEADERS + i * 12 + 8, object);
        w.word(object + 0xc, r.after(i, 8));
        w.word(object + 0x10, r.datum_or_none(8));
        w.word(object + 0x14, r.after(i, 8));
        w.put(object + 0xaa, &[r.pick(&[0, 0, 0xc, 1]) as u8]);
        for offset in [0x12c, 0x348] {
            w.put(object + offset, &[r.next() as u8]);
        }
        for offset in [0x17c, 0x3dc] {
            w.put(object + offset, &[r.below(3) as u8]);
        }

        let prop = PROPS + i * 0xc4;
        w.half(prop + 0xc, r.below(8));
        w.word(prop + 0x14, r.after(i, 8));
        w.word(prop + 0x18, r.datum_or_none(8));

        let reference = REFS + i * 0x3c;
        w.word(reference + 4, r.datum(4));
        w.word(reference + 0x14, r.datum_or_none(8));
        w.half(reference + 0x24, r.pick(&[0, 1, 0x8000]));
        w.word(reference + 0x2c, r.after(i, 8));
        w.word(reference + 0x30, r.datum_or_none(8));
        w.word(reference + 0x34, r.after(i, 8));
    }
    for i in 0..4 {
        let actor = ACTORS + i * 0x888;
        w.word(actor + 0x58, r.datum_or_none(8));
        w.word(actor + 0x80, r.datum_or_none(4));
        w.word(actor + 0x3f4, r.datum(8));
        let clump = CLUMPS + i * 0x50;
        w.word(clump + 0x14, r.datum_or_none(8));
        w.word(clump + 0x28, r.below(1000));
    }
    w
}

/// Globals outside the scratch region, with the values each case gives them.
fn globals(r: &mut Random) -> Vec<(u32, u32)> {
    vec![
        (0x4f_55f0, ACTOR_TABLE),
        (0x4e_0300, OBJECT_TABLE),
        (0x50_2420, CLUMP_TABLE),
        (0x50_241c, PROP_TABLE),
        (0x50_2418, REF_TABLE),
        (0x50_2414, PAIR_TABLE),
        (0x51_0c54, TIME),
        (0x51_eca4, SETS),
        (STAMP, r.next()),
        (STAMP + 4, r.next()),
    ]
}

/// The registers and stack arguments a port is entered with.
fn enter(entry: u32, cpu: &mut CpuAbi, w: &mut World, r: &mut Random) {
    let mut args = vec![r.datum(4), r.below(3), r.below(2)];
    match entry {
        0x26_9da0 => {
            let (a, b) = (PROPS, PROPS + 0xc4);
            for prop in [a, b] {
                w.half(prop + 8, r.pick(&[0, 1, 0x8000]));
                w.word(prop + 0xc, r.pick(&[0, u32::MAX]));
            }
            args = vec![a, b];
        }
        0x26_9de0 => {
            args = vec![r.datum_or_none(8), RECORD, RECORD, COUNT];
            w.half(COUNT, r.pick(&[0, 1, 99, 100, 0x8000]));
            w.half(RECORD + 0x24, r.below(4));
        }
        0x26_a480 => {
            cpu.eax = r.datum(4);
            args = vec![r.below(8)];
        }
        0x26_a780 => cpu.ebx = RECORD,
        0x26_aaf0 => args = vec![CLUMPS + r.below(4) * 0x50, r.datum(8)],
        0x26_abd0 => cpu.esi = REFS + r.below(8) * 0x3c,
        0x26_b1d0 | 0x26_dc20 => cpu.eax = r.datum(4),
        0x26_bdd0 => {
            cpu.edx = ITER;
            w.word(ITER + 4, r.datum_or_none(4));
        }
        0x26_be60 => cpu.eax = r.datum(8),
        0x26_be90 => cpu.eax = r.datum_or_none(8),
        0x26_d370 => {
            (cpu.ecx, cpu.edx, cpu.esi) = (PLANE, DIR, POINT);
            args = vec![OUT];
        }
        0x26_db50 => args = vec![r.below(3), r.below(2)],
        0x26_e370 => cpu.ebx = r.below(3),
        _ => {}
    }
    w.word(SP, STOP);
    for (i, &arg) in args.iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, arg);
    }
}

/// What a case breaks to make a body fault.
fn breakage(case: u32, w: &mut World) {
    let table = match case % 16 {
        1 => ACTOR_TABLE,
        2 => OBJECT_TABLE,
        3 => CLUMP_TABLE,
        4 => PROP_TABLE,
        5 => REF_TABLE,
        6 => {
            w.word(SETS + 0x44, UNMAPPED);
            w.word(SETS + 0x48, UNMAPPED);
            return;
        }
        _ => return,
    };
    w.word(table + 0x44, UNMAPPED);
}

/// The stack bytes a callee pops.
fn pops(target: u32) -> u32 {
    match target {
        0x26_9e60 => 0x14,
        0x26_9de0 => 0x10,
        0x26_a4f0 | 0x26_aaf0 => 8,
        0x1e_22d0 | 0x26_a310 | 0x26_a780 => 4,
        0x1e_2150 | 0x26_abd0 | 0x26_ac60 | 0x16_ba40 => 0,
        other => panic!("no convention for {other:#x}"),
    }
}

/// Return from a stubbed call. The datum delete at `0x16ba40` only reads its
/// table in EDX, and its callers walk on with it.
fn apply(cpu: &mut CpuAbi, target: u32, eax: u32) {
    cpu.esp = cpu.esp.wrapping_add(4 + pops(target));
    if target != 0x16_ba40 {
        cpu.edx = 0xdead;
    }
    (cpu.eax, cpu.ecx) = (eax, 0x4444);
    cpu.eflags = 0x8d7;
    cpu.eflags_defined = 0x8d5;
}

fn assert_same(cpu: &CpuAbi, expected: &CpuAbi, tag: &str) {
    let registers = |c: &CpuAbi| [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi];
    assert_eq!(registers(cpu), registers(expected), "{tag}");
    assert_eq!(cpu.xmm, expected.xmm, "{tag}");
    assert_eq!(cpu.x87, expected.x87, "{tag}");
    assert_eq!(cpu.mxcsr, expected.mxcsr, "{tag}");
    assert_eq!(cpu.eflags, expected.eflags, "{tag}");
    assert_eq!(cpu.eflags_defined, expected.eflags_defined, "{tag}");
}

#[test]
fn ports_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(PORTS.len(), 17);
    assert_eq!(PORTS.iter().map(|port| port.len).sum::<usize>(), 1601);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for port in PORTS {
        let end = port.entry + port.len as u32;
        assert!(
            port.resumes.iter().all(|&pc| pc > port.entry && pc < end),
            "{:#x}",
            port.entry
        );
    }
}

// Every register, flag, x87, SSE and byte written against the lifted original
// at each call and at the return, tail jump or fault.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_ai_clump_math_port_matches_retail_cpu_and_memory() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut reached = BTreeMap::<u32, BTreeSet<u32>>::new();
    let mut stops = std::collections::HashSet::new();
    for port in PORTS {
        let entry = port.entry;
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );
        for case in 0..4096u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let tag = format!("{entry:#x} case {case}");
            let mut w = world(&mut r);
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
                eflags: [2, 0x8d7, 0x402][case as usize % 3],
                xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
                // Each rounding mode, flush to zero with denormals as zero, and
                // the invalid, denormal and precision exceptions unmasked.
                mxcsr: r.pick(&[
                    0x1f80, 0x1f80, 0x3f80, 0x5f80, 0x7f80, 0x9fc0, 0x1f00, 0x1e80, 0x0f80,
                ]),
                ..CpuAbi::default()
            };
            cpu.x87.control =
                r.pick(&[0x37f, 0x37f, 0x27f, 0x07f, 0xc7f, 0x77f, 0x37e, 0x35f]) as u16;
            if case % 11 == 7 {
                cpu.x87.status = 0x0081;
            }
            enter(entry, &mut cpu, &mut w, &mut r);
            breakage(case, &mut w);
            assert!(ram.load(WORLD, &w.0));
            mem.write_bytes(WORLD, &w.0, 1).unwrap();
            for (at, v) in globals(&mut r) {
                assert!(ram.load(at, &v.to_le_bytes()));
                mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut native = (port.body)(&mut cpu, &mut mem, entry);
            for calls in 0.. {
                assert!(calls < 128, "{tag}");
                let body = port.entry..port.entry + port.len as u32;
                let retail = lifted::code::segment_with_tails(
                    &mut code, &mut oracle, &mut ram, 100_000,
                    &|target| !body.contains(&target) && port.calls.contains(&target),
                );
                assert_eq!(native.is_ok(), retail.is_ok(), "{tag}: {retail:?}");
                let mut expected = lifted::cpu::from_interp(&oracle);
                assert_same(&cpu, &expected, &tag);
                if let Err(stop) = &native {
                    if !matches!(stop, cpu::Stop::Memory(_)) {
                        assert_eq!(cpu.eip, expected.eip, "{tag}");
                    }
                    stops.insert((entry, std::mem::discriminant(stop)));
                }
                for range in [STAMP..STAMP + 8, WORLD..SIZE] {
                    let mut actual = vec![0; (range.end - range.start) as usize];
                    mem.read_bytes(range.start, &mut actual, 1).unwrap();
                    let wanted = &ram.bytes[range.start as usize..range.end as usize];
                    assert!(actual == wanted, "{tag} memory");
                }
                let Ok(transfer) = native else {
                    break;
                };
                assert_eq!(Ok(transfer), retail, "{tag}");
                if transfer == TransferAbi::ret(STOP) {
                    break;
                }
                let (target, pc) = (transfer.target_pc, transfer.resume_pc);
                assert!(port.calls.contains(&target), "{tag} {target:#x}");
                if transfer == TransferAbi::jump(target) {
                    break;
                }
                assert!(port.resumes.contains(&pc), "{tag} {pc:#x}");
                reached.entry(entry).or_default().insert(pc);
                let eax = match target {
                    0x26_a4f0 => r.datum_or_none(8),
                    0x26_9e60 => r.below(5),
                    _ => r.next(),
                };
                apply(&mut cpu, target, eax);
                apply(&mut expected, target, eax);
                expected.eip = pc;
                oracle = lifted::cpu::to_interp(&expected);
                native = (port.body)(&mut cpu, &mut mem, pc);
            }
        }
    }
    for port in PORTS {
        let seen = reached.remove(&port.entry).unwrap_or_default();
        let wanted = port
            .resumes
            .iter()
            .copied()
            .filter(|pc| !YIELDS.contains(pc));
        assert_eq!(seen, wanted.collect(), "{:#x} resumes", port.entry);
    }
    let seen = |entry, stop: cpu::Stop| stops.contains(&(entry, std::mem::discriminant(&stop)));
    assert!(seen(0x26_b660, cpu::Stop::Simd));
    assert!(seen(0x26_d370, cpu::Stop::Simd));
    assert!(seen(0x26_d370, cpu::Stop::X87Pending));
    let mut dispatch = Dispatch::default();
    let bytes = |va, len| image.xbe.bytes_at(va, len).ok();
    install(&mut dispatch, bytes, entries()).unwrap();
    assert!(entries().all(|e| dispatch.override_name(e) == Some(NAME)));
    assert!(install(&mut dispatch, bytes, entries()).is_err());
}

// A cyclic list never ends: after 65536 trips the port yields at the header in
// the state retail has on that arrival.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn cyclic_lists_return_to_dispatch_at_their_headers() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    for (entry, header) in [0x26_a480, 0x26_aaf0, 0x26_b1d0, 0x26_be90]
        .into_iter()
        .zip(YIELDS)
    {
        let mut ram = image.fixture_ram(WORLD..SIZE);
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            ..CpuAbi::default()
        };
        for (at, v) in globals(&mut Random(1)) {
            assert!(ram.load(at, &v.to_le_bytes()));
        }
        for (at, v) in [
            (CLUMP_TABLE + 0x44, CLUMPS),
            (PROP_TABLE + 0x44, PROPS),
            (ACTOR_TABLE + 0x44, ACTORS),
            (REF_TABLE + 0x44, REFS),
            (OBJECT_TABLE + 0x44, HEADERS),
            (HEADERS + 8, OBJECTS),
            (OBJECTS + 0x14, 0),
            // The clump's first prop: newer than any age, and its own next.
            (CLUMPS + 0x14, 0),
            (PROPS + 0xc, 0x7fff),
            (PROPS + 0x14, 0),
            // Prop one has no references and is not in that cycle.
            (PROPS + 0xc4 + 0x18, u32::MAX),
            (ACTORS + 0x58, 0),
            (REFS + 0x24, 1),
            (REFS + 0x2c, 0),
            (SP, STOP),
            (SP + 4, if entry == 0x26_aaf0 { CLUMPS } else { 0 }),
            (SP + 8, 1),
        ] {
            assert!(ram.load(at, &v.to_le_bytes()));
        }
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &ram.bytes, 1).unwrap();
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let port = PORTS.iter().find(|port| port.entry == entry).unwrap();
        let yielded = (port.body)(&mut cpu, &mut mem, entry);
        assert!(
            matches!(yielded, Ok(t) if t == TransferAbi::resume(header)),
            "{entry:#x}"
        );
        let mut arrivals = 0;
        lifted::code::run_until(&mut code, &mut oracle, &mut ram, 20_000_000, |c| {
            arrivals += u32::from(c.eip == header);
            arrivals == 0x1_0001
        })
        .unwrap();
        cpu.eip = header;
        assert_same(&cpu, &lifted::cpu::from_interp(&oracle), "cycle");
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn an_unmasked_simd_exception_stops_at_its_instruction() {
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    for (at, v) in [
        (0x50_2420, CLUMP_TABLE),
        (0x51_0c54, TIME),
        // A signalling NaN as the tick length.
        (TIME + 4, 0x7fa0_0000),
        (SP, STOP),
    ] {
        mem.set_u32(at, v).unwrap();
    }
    let mut cpu = CpuAbi {
        eip: 0x26_b660,
        esp: SP,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    let result = queries::postcombat_next_state(&mut cpu, &mut mem, 0x26_b660);
    assert!(matches!(result, Err(cpu::Stop::Simd)));
    assert_eq!(cpu.eip, 0x26_b68a);
}

// A pending exception beats the unreadable operand of the first load.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_pending_x87_exception_comes_before_the_operand_read() {
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        eip: 0x26_d370,
        esp: SP,
        eax: 0x1234_5600,
        edx: UNMAPPED,
        ..CpuAbi::default()
    };
    cpu.x87.status = 0x0081;
    let result = firing::vector_plane(&mut cpu, &mut mem, 0x26_d370);
    assert_eq!(result, Err(cpu::Stop::X87Pending));
    assert_eq!(
        (cpu.eip, cpu.eax, cpu.x87.instruction_pointer),
        (0x26_d371, 0x1234_5600, 0)
    );
}
