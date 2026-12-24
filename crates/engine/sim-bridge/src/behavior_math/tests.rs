use super::*;
use runtime::TransferAbi;
use runtime::guest::Permissions;
use std::collections::{BTreeMap, BTreeSet};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const OBJECT_TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const ACTOR_TABLE: u32 = WORLD + 0x200;
const PROP_TABLE: u32 = WORLD + 0x280;
const PAIR_TABLE: u32 = WORLD + 0x300;
const TIME: u32 = WORLD + 0x400;
const SEED: u32 = WORLD + 0x440;
const LEVEL: u32 = WORLD + 0x480;
const OBJECT: u32 = WORLD + 0x1000;
const ACTOR: u32 = WORLD + 0x5000;
const PROP: u32 = WORLD + 0x8000;
const PAIR: u32 = WORLD + 0x8400;
const BLOCK: u32 = WORLD + 0x9000;
const STATE: u32 = WORLD + 0xe000;
const OUT: u32 = WORLD + 0xe100;
const SP: u32 = WORLD + 0x1_4000;
const STOP: u32 = 0xff00_aa00;
/// Past the end of both memories: a load or store there faults.
const UNMAPPED: u32 = 0x90_0000;
/// The fixed bounds the origin ports read and write.
const BOUNDS: std::ops::Range<u32> = 0x52_5950..0x52_59b0;
/// Resumed only after 65536 trips; the cycle test covers it.
const PROP_LOOP: u32 = 0x1b_3a14;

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

    /// Signed zeros, both NaN kinds, infinities, denormals and finite values.
    fn float(&mut self) -> u32 {
        if self.below(3) == 0 {
            self.pick(&[
                0,
                0x8000_0000,
                0x7fc0_0000,
                0x7fa0_0000,
                0xffc0_0001,
                0x7f80_0000,
                0xff80_0000,
                1,
                0x807f_ffff,
                0x7f7f_ffff,
                0x3f80_0000,
                0x3f00_0000,
            ])
        } else {
            ((self.below(4001) as f32 - 2000.0) / 100.0).to_bits()
        }
    }

    fn byte(&mut self) -> u32 {
        self.pick(&[0, 0, 1, 2, 0x80])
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
    for at in (OBJECT..SP + 0x100).step_by(4) {
        let v = r.float();
        w.word(at, v);
    }
    w.word(OBJECT_TABLE + 0x44, HEADERS);
    w.word(ACTOR_TABLE + 0x44, ACTOR);
    w.word(PROP_TABLE + 0x44, PROP);
    w.word(PAIR_TABLE + 0x44, PAIR);
    for i in 0..8 {
        let object = OBJECT + i * 0x800;
        w.word(HEADERS + i * 12 + 8, object);
        w.half(object + 0x1fc, r.pick(&[0, 0xffff]));
        w.half(object + 0x346, r.pick(&[0, 4, 0x100]));
        w.half(object + 0x100 + 0x36, r.pick(&[5, 6]));
        w.byte(object + 0xb2, r.byte());

        let prop = PROP + i * 0x3c;
        w.word(prop + 0x14, r.datum_or_none(8));
        w.half(prop + 0x18, r.pick(&[7, 7, 3]));
        w.word(prop + 0x20, r.datum(8));
        w.half(prop + 0x24, r.pick(&[0, 1, 2, 3, 0x8000]));
        w.byte(prop + 0x27, r.pick(&[0, 1, 2, 3, 0x80]));
        // The chain only goes forward, so it ends.
        let next = if i == 7 || r.below(3) == 0 {
            u32::MAX
        } else {
            i + 1 + r.below(7 - i)
        };
        w.word(prop + 0x2c, next);
    }
    for i in 0..4 {
        let actor = ACTOR + i * 0x888;
        w.word(actor + 0x18, r.datum(8));
        w.word(actor + 0x54, r.datum(8));
        w.word(actor + 0x58, r.datum_or_none(8));
        w.word(actor + 0x26c, r.datum_or_none(8));
        w.word(actor + 0x338, r.datum_or_none(8));
        w.half(actor + 0x328, r.pick(&[0, 0xb, 0xc, 0x8000]));
        w.half(actor + 0x358, r.pick(&[0, 1]));
        for offset in [7, 0x40, 0x223, 0x225, 0x226, 0x35e, 0x5d4] {
            w.byte(actor + offset, r.byte());
        }
    }
    for i in 0..16 {
        w.half(BLOCK + i * 0x100, r.pick(&[0, 5, 6, 7, 0xffff]));
    }
    w.half(TIME + 2, r.pick(&[0, 30, 60, 0x8000, 0xffff]));
    w.word(TIME + 8, r.next());
    w.word(SEED, r.next());
    w.word(LEVEL + 4, r.next() | r.pick(&[0, u32::MAX]));
    w.word(STATE + 0x14, r.pick(&[0, 0x100]));
    w.byte(STATE + 0x17, r.byte());
    w.half(STATE + 0x20, r.pick(&[0xffff, 3]));
    w.word(STATE + 0x2c, r.pick(&[u32::MAX, 5]));
    w.word(STATE + 0xc, r.pick(&[0, 1, u32::MAX]));
    w
}

/// Globals outside the scratch region, with the values each case gives them.
fn globals(r: &mut Random) -> Vec<(u32, u32)> {
    let mut globals = vec![
        (0x4e_0300, OBJECT_TABLE),
        (0x4f_55f0, ACTOR_TABLE),
        (0x50_2418, PROP_TABLE),
        (0x50_2414, PAIR_TABLE),
        (0x51_0c54, TIME),
        (0x4e_7408, SEED),
        (0x46_ef98, LEVEL),
        (0x46_f348, r.float()),
        (0x4e_e4ec, r.pick(&[0, 1, 3])),
        (0x46_fbe4, r.next()),
        (0x46_fbe8, r.next()),
        (0x55_7c44, r.next()),
    ];
    globals.extend((0..6).map(|i| (0x52_595c + i * 4, r.float())));
    globals
}

/// The registers and stack arguments a port is entered with.
fn enter(entry: u32, cpu: &mut CpuAbi, w: &mut World, r: &mut Random) {
    let actor = r.datum(4);
    let mut args = vec![actor, STATE, r.below(2)];
    match entry {
        0x1a_cd30 => {
            cpu.eax = actor;
            cpu.edx = PROP + r.below(8) * 0x3c;
        }
        0x1a_d4c0 => {
            cpu.eax = r.datum(8);
            cpu.ecx = actor;
        }
        0x1a_9e00 => {
            cpu.ebx = actor;
            args = vec![r.pick(&[0, 0, 1])];
        }
        0x1b_0710 => {
            cpu.eax = r.datum(8);
            cpu.ecx = actor;
            cpu.edx = r.pick(&[0, OUT]);
            cpu.esi = r.pick(&[0, OUT + 4]);
        }
        0x1b_d3b0 => cpu.ecx = r.datum(8),
        0x1b_e410 => {
            cpu.eax = OUT;
            cpu.esi = r.datum(8);
            cpu.edi = actor;
        }
        _ => {}
    }
    w.word(SP, STOP);
    for (i, &arg) in args.iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, arg);
    }
}

/// What a case breaks to make a body fault.
fn breakage(case: u32, cpu: &mut CpuAbi, w: &mut World, globals: &mut [(u32, u32)]) {
    match case % 16 {
        1 => {
            for i in 0..8 {
                w.word(HEADERS + i * 12 + 8, UNMAPPED);
            }
        }
        2 => w.word(ACTOR_TABLE + 0x44, UNMAPPED),
        3 => w.word(PROP_TABLE + 0x44, UNMAPPED),
        4 => {
            w.word(SP + 8, UNMAPPED);
            cpu.edx = UNMAPPED;
            cpu.eax = if cpu.eip == 0x1b_e410 {
                UNMAPPED
            } else {
                cpu.eax
            };
        }
        5 => {
            for (at, v) in globals {
                if *at == 0x4e_7408 || *at == 0x46_ef98 {
                    *v = UNMAPPED;
                }
            }
        }
        _ => {}
    }
}

/// The stack bytes a callee pops.
fn pops(target: u32) -> u32 {
    match target {
        0x1a_8fa0 | 0x1f_4460 => 0x10,
        0x26_fc80 => 0xc,
        0x1b_c5d0 | 0x26_5c30 => 8,
        0x1e_4290 | 0x1e_5450 | 0x1f_4280 => 4,
        _ => 0,
    }
}

/// `eax` as a stubbed callee leaves it.
fn result(target: u32, case: u32, r: &mut Random) -> u32 {
    match target {
        0x1e_4a50 | 0x1e_4be0 | 0x1e_4d10 | 0x1e_4ef0 | 0x1e_5450 | 0x25_d690 | 0x25_d700 => {
            if case % 16 == 6 {
                UNMAPPED
            } else if r.below(5) == 0 {
                0
            } else {
                BLOCK + r.below(16) * 0x100
            }
        }
        0x1b_c5d0 => r.datum_or_none(8),
        _ => r.pick(&[0, 1, 0x100, 0x101]),
    }
}

/// Return from a stubbed call.
fn apply(cpu: &mut CpuAbi, target: u32, eax: u32) {
    cpu.esp = cpu.esp.wrapping_add(4 + pops(target));
    cpu.eax = eax;
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x8d7;
    cpu.eflags_defined = 0x8d5;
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
    assert_eq!(PORTS.len(), 34);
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
// at each call and at the return or fault.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_behavior_math_port_matches_retail_cpu_and_memory() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let same_memory = |mem: &Guest, bytes: &[u8], tag: &str| {
        for range in [BOUNDS, WORLD..SIZE] {
            let mut actual = vec![0; (range.end - range.start) as usize];
            mem.read_bytes(range.start, &mut actual, 1).unwrap();
            assert!(
                actual == bytes[range.start as usize..range.end as usize],
                "{tag} memory"
            );
        }
    };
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
                // Each rounding mode, flush to zero, and the invalid,
                // divide-by-zero and precision exceptions unmasked.
                mxcsr: r.pick(&[
                    0x1f80, 0x1f80, 0x3f80, 0x5f80, 0x7f80, 0x9f80, 0x1f00, 0x1d80, 0x0f80,
                ]),
                ..CpuAbi::default()
            };
            cpu.xmm[0] = u128::from(r.float()).to_le_bytes();
            cpu.x87.control =
                r.pick(&[0x37f, 0x37f, 0x27f, 0x07f, 0xc7f, 0x77f, 0x37e, 0x35f]) as u16;
            if case % 11 == 7 {
                // An exception already pending: #MF comes before any read.
                cpu.x87.status = 0x0081;
            }
            enter(entry, &mut cpu, &mut w, &mut r);
            let mut globals = globals(&mut r);
            breakage(case, &mut cpu, &mut w, &mut globals);
            assert!(ram.load(WORLD, &w.0));
            mem.write_bytes(WORLD, &w.0, 1).unwrap();
            for (at, v) in globals {
                assert!(ram.load(at, &v.to_le_bytes()));
                mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut native = (port.body)(&mut cpu, &mut mem);
            for calls in 0.. {
                assert!(calls < 64, "{tag}");
                let retail = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000);
                assert_eq!(
                    native.is_ok(),
                    retail.is_ok(),
                    "{tag}: {native:?} {retail:?}"
                );
                let mut expected = lifted::cpu::from_interp(&oracle);
                assert_same(&cpu, &expected, &tag);
                if let Err(stop) = &native {
                    if !matches!(stop, cpu::Stop::Memory(_)) {
                        assert_eq!(cpu.eip, expected.eip, "{tag}");
                    }
                    stops.insert((entry, std::mem::discriminant(stop)));
                }
                same_memory(&mem, &ram.bytes, &tag);
                let Ok(transfer) = native else {
                    break;
                };
                assert_eq!(Ok(transfer), retail, "{tag}");
                if transfer == TransferAbi::ret(STOP) {
                    break;
                }
                let (target, pc) = (transfer.target_pc, transfer.resume_pc);
                assert!(port.calls.contains(&target), "{tag} {target:#x}");
                assert!(port.resumes.contains(&pc), "{tag} {pc:#x}");
                reached.entry(entry).or_default().insert(pc);
                // The timer's query answers through its two out pointers.
                if target == 0x1a_8fa0 {
                    for (arg, value) in [(0xc, STATE), (0x10, r.byte())] {
                        let to = mem.u32(cpu.esp + arg).unwrap();
                        let value = value.to_le_bytes();
                        let len = if arg == 0xc { 4 } else { 1 };
                        assert!(ram.load(to, &value[..len]));
                        mem.write_bytes(to, &value[..len], 1).unwrap();
                    }
                }
                let eax = result(target, case, &mut r);
                apply(&mut cpu, target, eax);
                apply(&mut expected, target, eax);
                expected.eip = pc;
                oracle = lifted::cpu::to_interp(&expected);
                native = (port.resume)(&mut cpu, &mut mem, pc);
            }
        }
    }
    for port in PORTS {
        let seen = reached.remove(&port.entry).unwrap_or_default();
        assert_eq!(
            seen,
            port.resumes
                .iter()
                .copied()
                .filter(|&pc| pc != PROP_LOOP)
                .collect(),
            "{:#x} resumes",
            port.entry
        );
    }
    let seen = |entry, stop: cpu::Stop| stops.contains(&(entry, std::mem::discriminant(&stop)));
    for entry in [0x1a_9c50, 0x1a_c090, 0x1b_53a0, 0x1b_7860, 0x1b_d3b0] {
        assert!(seen(entry, cpu::Stop::X87Pending), "{entry:#x} #MF");
    }
    assert!(PORTS.iter().any(|port| seen(port.entry, cpu::Stop::Simd)));
    let mut dispatch = Dispatch::default();
    let bytes = |va, len| image.xbe.bytes_at(va, len).ok();
    install(&mut dispatch, bytes, entries()).unwrap();
    assert!(entries().all(|e| dispatch.override_name(e) == Some(NAME)));
    assert!(install(&mut dispatch, bytes, entries()).is_err());
}

// A cyclic prop chain never ends: after one wrap the port yields at the
// header in the state retail has on that arrival.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_cyclic_prop_chain_returns_to_dispatch_at_its_header() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    for (at, v) in [
        (0x4f_55f0, ACTOR_TABLE),
        (0x50_2418, PROP_TABLE),
        (ACTOR_TABLE + 0x44, ACTOR),
        (PROP_TABLE + 0x44, PROP),
        (ACTOR + 0x58, 0),
        (PROP + 0x2c, 0),
        (SP, STOP),
        (SP + 4, 0),
    ] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut cpu = CpuAbi {
        eip: 0x1b_39e0,
        esp: SP,
        ..CpuAbi::default()
    };
    let mut oracle = lifted::cpu::to_interp(&cpu);
    let port = PORTS.iter().find(|port| port.entry == cpu.eip).unwrap();
    assert_eq!(
        (port.body)(&mut cpu, &mut mem),
        Ok(TransferAbi::resume(PROP_LOOP))
    );
    let mut arrivals = 0;
    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 20_000_000, |c| {
        arrivals += u32::from(c.eip == PROP_LOOP);
        arrivals == 0x1_0001
    })
    .unwrap();
    assert_same(&cpu, &lifted::cpu::from_interp(&oracle), "cycle");
}

// `0x1bd3b0` over a quiet NaN with the invalid exception unmasked: the compare
// is suppressed, leaving ZF, PF and CF, and the next x87 instruction faults.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_suppressed_compare_keeps_its_flags_and_faults_the_next_instruction() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    for (at, v) in [
        (0x4e_0300, OBJECT_TABLE),
        (OBJECT_TABLE + 0x44, HEADERS),
        (HEADERS + 8, OBJECT),
        (OBJECT + 0x88, 0x7fc0_0000),
        (SP, STOP),
    ] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut cpu = CpuAbi {
        eip: 0x1b_d3b0,
        esp: SP,
        ..CpuAbi::default()
    };
    cpu.x87.control = 0x37e;
    let mut oracle = lifted::cpu::to_interp(&cpu);
    let native = geometry::moving(&mut cpu, &mut mem);
    assert_eq!(native, Err(cpu::Stop::X87Pending));
    assert!(lifted::code::segment(&mut code, &mut oracle, &mut ram, 100).is_err());
    let expected = lifted::cpu::from_interp(&oracle);
    assert_eq!(cpu.eip, 0x1b_d3f9);
    assert_eq!(cpu.eip, expected.eip);
    assert_same(&cpu, &expected, "suppressed compare");
}
