//! Each method stepped beside the lifted original: every register, flag and
//! byte of the world at each call, resume, return, fault and exception.

use super::*;
use runtime::{abi, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 18);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 5061);
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const TIME: u32 = WORLD + 0x400;
const PHYSICS_TABLE: u32 = WORLD + 0x500;
const PHYSICS_ROWS: u32 = WORLD + 0x600;
const VECTORS: u32 = WORLD + 0xa00;
const ARGS: u32 = WORLD + 0x1000;
const GEARS: u32 = WORLD + 0x2000;
const DEFS: u32 = WORLD + 0x3000;
const STATE: u32 = WORLD + 0x4000;
const BODIES: u32 = WORLD + 0x8000;
const SP: u32 = WORLD + 0x1_8000;

/// The callees that leave by a tail jump rather than a call.
const TAILS: [u32; 1] = [HOVER_START];

#[test]
fn trick_stack_fault_precedes_the_shift_of_cl() {
    let mut m = Guest::new();
    for page in [OBJECTS & !4095, TABLE, BODIES, SP] {
        m.map_zeroed(page, 4096, Permissions::RW).unwrap();
    }
    m.set_u32(OBJECTS, TABLE).unwrap();
    m.set_u32(TABLE + 0x44, HEADERS).unwrap();
    m.set_u32(HEADERS + 8, BODIES).unwrap();
    m.set_u8(BODIES + 0x348, 0x89).unwrap();
    let mut c = CpuAbi {
        esp: SP + 4,
        ecx: 0x1234,
        ..CpuAbi::default()
    };
    let fault = new_trick_type(
        &mut Op {
            c: &mut c,
            m: &mut m,
        },
        0x0f_4360,
    )
    .unwrap_err();
    assert_eq!(fault.addr, SP - 4);
    assert_eq!((c.esp, c.ecx), (SP, TABLE | 0x89));
    assert_eq!(m.u32(SP).unwrap(), 0x1234);
}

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

    fn pick<const N: usize>(&mut self, from: &[u32; N]) -> u32 {
        from[self.below(N as u32) as usize]
    }

    fn float(&mut self) -> u32 {
        match self.below(24) {
            0 => self.next(),
            1 => self.pick(&[0x7fc0_0000, 0x7fa0_0000, 1, 0x7f7f_ffff, 0x7f80_0000]),
            2..=6 => 0,
            7..=9 => 1.0f32.to_bits(),
            10 => (-1.0f32).to_bits(),
            11 => 30.0f32.to_bits(),
            _ => ((self.below(64) as f32 - 32.0) * 0.125).to_bits(),
        }
    }
}

struct World(Vec<u8>);

impl World {
    fn new(r: &mut Random) -> Self {
        let mut world = Self(vec![0; (SIZE - WORLD) as usize]);
        for at in (WORLD..SP + 0x100).step_by(4) {
            world.set(at, r.float());
        }
        world.set(TABLE + 0x44, HEADERS);
        world.set(PHYSICS_TABLE + 0x44, PHYSICS_ROWS);
        world.set(TIME, 30 << 16);
        let dt = r.pick(&[0x3d08_8889, 0x3d08_8889, 0x3f80_0000, 0]);
        world.set(TIME + 4, dt);
        for i in 0..4 {
            let (body, def) = (BODIES + i * 0x1000, DEFS + i * 0x400);
            world.set(HEADERS + i * 12 + 8, body);
            world.set(TAG_TABLE + i * 16 + 8, def);
            world.set(PHYSICS_ROWS + i * 0xa0 + 4, r.next());
            world.set(body, r.below(3) << 16 | r.below(4));
            let unit = r.pick(&[NONE, 0, 1, 2]);
            world.set(body + 0xb4, unit);
            let flags = r.pick(&[0, 2, 0x800, 0x802]);
            world.set(body + 0x148, flags);
            let child = r.pick(&[NONE, 0]);
            world.set(body + 0x248, child);
            for at in [0x348, 0x349, 0x34a, 0x34b, 0x351] {
                world.byte(body + at, r.next());
            }
            world.byte(body + 0x34a, r.pick(&[0, 1, 0x20, 0x7d, 0x7e, 0x7f, 0x80]));
            world.byte(body + 0x350, r.below(5));
            for at in 0x384..0x389 {
                world.byte(body + at, r.pick(&[0, 1, 2, 3, 0x20, 0xfd, 0xfe, 0xff]));
            }
            world.byte(body + 0x38b, r.pick(&[0, 1, 2, 3, 0xff, 0xfe]));
            world.byte(body + 0x38c, r.pick(&[0xfe, 0, 1, 2]));
            world.set(body + 0x38e, r.below(16));
            world.set(def + 0x1f0, r.pick(&[0, 1, 1, 2, 5, 6, 0xffff]));
            world.set(def + 0x268, 1 + r.below(5));
            world.set(def + 0x26c, GEARS);
            world.set(def + 0x2f0, r.below(5));
        }
        world.set(STATE + 4, STATE + 0x100);
        world.set(STATE + 0x144, r.below(5));
        for i in 0..5 {
            world.byte(STATE + 0xb90 + i * 0xd8, r.pick(&[0, 0, 0, 1]));
        }
        world
    }

    fn set(&mut self, at: u32, v: u32) {
        self.0[(at - WORLD) as usize..][..4].copy_from_slice(&v.to_le_bytes());
    }

    fn byte(&mut self, at: u32, v: u32) {
        self.0[(at - WORLD) as usize] = v as u8;
    }
}

/// The registers and arguments each method takes.
fn inputs(entry: u32, r: &mut Random, world: &mut World) -> CpuAbi {
    let handle = r.below(3) << 16 | r.below(4);
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: handle,
        ecx: r.next(),
        edx: r.next(),
        ebx: r.next(),
        ebp: r.next(),
        esi: r.next(),
        edi: r.next(),
        xmm: std::array::from_fn(|_| {
            let mut lanes = [0xa5; 16];
            lanes[..4].copy_from_slice(&r.float().to_le_bytes());
            lanes
        }),
        ..CpuAbi::default()
    };
    world.set(SP, HARNESS_EXIT);
    let mut args = [r.float(), r.float(), r.float()];
    match entry {
        0x0f_0fd0 => {
            cpu.eax = r.pick(&[NONE, handle, handle, handle]);
            cpu.ecx = r.below(2);
        }
        0x0f_1380 => {
            (cpu.eax, cpu.ecx, cpu.edx) = (ARGS, ARGS + 0x40, ARGS + 0x80);
        }
        0x0f_14f0 => {
            cpu.eax = r.pick(&[NONE, 0xffff, 0, 1, 2]);
            cpu.ecx = handle;
        }
        0x0f_1950 => {
            args[0] = handle;
            args[2] = r.pick(&[0xffff_fffe, NONE, 0, 1, 2, 3]);
        }
        0x0f_1c80 => cpu.edx = STATE,
        0x0f_44a0 => {
            cpu.ecx = ARGS;
            args[0] = ARGS + 0x40;
            args[1] = ARGS + 0x80;
        }
        0x0f_5bf0 => cpu.edx = handle,
        0x0f_78e0 => args[0] = r.below(9),
        0x0f_7ed0 => cpu.esi = ARGS,
        0x0f_8070 => {
            cpu.ecx = r.next();
            args[0] = ARGS;
        }
        _ => {}
    }
    for (i, v) in args.into_iter().enumerate() {
        world.set(SP + 4 + 4 * i as u32, v);
    }
    cpu
}

fn pops(target: u32) -> u32 {
    match target {
        HOVER_WAKE | ROOT_VELOCITY | OBJECT_GET => 4,
        GEAR_TORQUE => 8,
        _ => 0,
    }
}

/// A callee's effect, returning what it writes. Both sides run the same one.
fn callee(target: u32, cpu: &mut CpuAbi, mem: &mut Guest, seed: u32) -> Vec<(u32, u32)> {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9) | 1);
    let vector = |at: u32, r: &mut Random| -> Vec<(u32, u32)> {
        (0..3).map(|i| (at + 4 * i, r.float())).collect()
    };
    let (ecx, eax) = (cpu.ecx, cpu.eax);
    let mut writes = vec![];
    cpu.eax = r.next();
    match target {
        BRAKING => cpu.eax = r.below(2),
        ROOT_VELOCITY => writes = vector(ecx, &mut r),
        NORMALIZE => writes = vector(eax, &mut r),
        OBJECT_GET => cpu.eax = BODIES + r.below(4) * 0x1000,
        FLOAT_MOD if cpu.x87.status & SW_ES == 0 => {
            // Two arguments on the stack become one result.
            let at = ARGS + 0x200;
            let v = r.pick(&[0.0f32, 1.0, 2.0, 3.5, 5.0, -1.0, 6.5].map(f32::to_bits));
            mem.set_u32(at, v).unwrap();
            writes.push((at, v));
            let mut op = Op { c: cpu, m: mem };
            op.fpu(0, &[0xdd, 0xd8]).unwrap();
            op.fpu(0, &[0xdd, 0xd8]).unwrap();
            let [a, b, c, d] = at.to_le_bytes();
            op.x87m(0, &[0xd9, 0x05, a, b, c, d], at).unwrap();
        }
        _ => {}
    }
    if [
        GEAR_POWER,
        GEAR_TORQUE,
        TRICK_FRACTION,
        NORMALIZE,
        UNIT_SCALE,
        BRAKING,
    ]
    .contains(&target)
    {
        for x in 0..3 {
            cpu.xmm[x] = u128::from(r.float()).to_le_bytes();
        }
    }
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7 | (cpu.eflags & 0x400);
    cpu.eflags_defined = u32::MAX;
    writes
}

/// What a site's walks went through.
#[derive(Default)]
struct Coverage {
    resumes: BTreeSet<u32>,
    tails: BTreeSet<u32>,
    faults: u32,
    raised: u32,
}

struct Pair {
    code: lifted::code::Original,
    ram: ir::interp::FlatMemory,
    mem: Guest,
}

impl Pair {
    /// Steps `site` from `cpu` beside the original, faking every callee.
    fn walk(&mut self, site: &Site, mut cpu: CpuAbi, case: u32, seen: &mut Coverage) {
        let entry = site.entry;
        let name = format!("{entry:#x} case {case}");
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut pc = entry;
        for n in 0..12u32 {
            let step = (site.run)(
                &mut Op {
                    c: &mut cpu,
                    m: &mut self.mem,
                },
                pc,
            );
            let ran = lifted::code::segment_with_tails(
                &mut self.code,
                &mut oracle,
                &mut self.ram,
                20_000,
                &|target| TAILS.contains(&target),
            );
            let mut expected = lifted::cpu::from_interp(&oracle);
            let at = expected.eip;
            // A port does not keep `eip`.
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{name} at {at:#x}");
            crate::callback_abi::assert_memory(
                &self.mem,
                WORLD,
                &self.ram.bytes[WORLD as usize..],
                &name,
            );
            let original = match ran {
                Ok(flow) => flow,
                Err(error) => {
                    self.raised(error, step, &name, seen);
                    return;
                }
            };
            let transfer = step.unwrap_or_else(|f| panic!("{name}: {f:?}, original at {at:#x}"));
            assert_eq!(transfer, original, "{name}");
            if transfer.kind == abi::RETURN {
                assert_eq!(at, HARNESS_EXIT, "{name}");
                return;
            }
            if transfer.kind == abi::JUMP {
                assert!(TAILS.contains(&at), "{name} unexpected tail {at:#x}");
                seen.tails.insert(at);
                return;
            }
            assert_eq!(transfer.kind, abi::CALL, "{name}");
            assert!(site.calls.contains(&at), "{name} unexpected callee {at:#x}");
            let resume = self.mem.u32(cpu.esp).unwrap();
            assert_eq!(transfer.resume_pc, resume, "{name}");
            seen.resumes.insert(resume);
            let seed = case.wrapping_add(n << 20) ^ at;
            let mut faked = expected;
            let writes = callee(at, &mut cpu, &mut self.mem, seed);
            // The oracle's fake reads through the same bytes.
            let again = callee(at, &mut faked, &mut self.mem, seed);
            assert_eq!(writes, again, "{name}");
            for (to, v) in writes {
                assert!(
                    self.ram.load(to, &v.to_le_bytes()),
                    "{name} fake at {to:#x}"
                );
                self.mem.set_u32(to, v).unwrap();
            }
            cpu.esp += 4 + pops(at);
            faked.esp += 4 + pops(at);
            faked.eip = resume;
            oracle = lifted::cpu::to_interp(&faked);
            pc = resume;
        }
        panic!("{name}: still calling");
    }

    /// The original stopped on `error`, and the port must have too.
    fn raised(&self, error: lifted::StepError, step: Step, name: &str, seen: &mut Coverage) {
        use ir::interp::Exit as Stop;
        let lifted::StepError::Exit(stop) = error else {
            panic!("{name}: {error}");
        };
        let fault = step.err().unwrap_or_else(|| panic!("{name}: {stop:?}"));
        match stop {
            Stop::Memory {
                fault: original, ..
            } => {
                assert_eq!(
                    (fault.addr, fault.access == Access::Write),
                    (original.addr, original.write),
                    "{name}"
                );
                seen.faults += 1;
            }
            Stop::Fault {
                pc,
                fault: kind @ (ir::Fault::SimdException | ir::Fault::FpError),
                ..
            } => {
                let reason = if matches!(kind, ir::Fault::SimdException) {
                    SIMD
                } else {
                    PENDING
                };
                assert_eq!(fault, raise(pc, reason), "{name}");
                seen.raised += 1;
            }
            Stop::Stop {
                pc,
                reason: ir::StopReason::Unmodelled,
            } => {
                assert_eq!(fault, raise(pc, UNMODELLED), "{name}");
                seen.raised += 1;
            }
            other => panic!("{name}: {other:?}"),
        }
    }

    fn load(&mut self, world: &World) {
        assert!(self.ram.load(WORLD, &world.0));
        self.mem.write_bytes(WORLD, &world.0, 1).unwrap();
    }
}

fn pair(image: &lifted::image::Image) -> Pair {
    let mut ram = image.fixture_ram(WORLD..SIZE);
    for (at, v) in [
        (OBJECTS, TABLE),
        (TAGS, TAG_TABLE),
        (GAME_TIME, TIME),
        (PHYSICS, PHYSICS_TABLE),
        (0x46_87b0, VECTORS),
        (0x46_87a8, VECTORS + 0x10),
        (0x46_78bc, 45.0f32.to_bits()),
        (0x46_78c0, 30.0f32.to_bits()),
    ] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    for site in SITES {
        let first = site.entry & !0xfff;
        let end = (site.entry + site.len as u32 + 0xfff) & !0xfff;
        mem.protect_range(first, end - first, Permissions::RX)
            .unwrap();
    }
    for pc in targets() {
        mem.protect_range(pc & !0xfff, 0x1000, Permissions::RX)
            .unwrap();
    }
    Pair {
        code: image.original(),
        ram,
        mem,
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_vehicle_state_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    install(&mut Dispatch::default(), image.xbe, &roots).unwrap();
    let mut pair = pair(image);
    for site in SITES {
        let entry = site.entry;
        let mut seen = Coverage::default();
        for case in 1..=4096u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let mut world = World::new(&mut r);
            let mut cpu = inputs(entry, &mut r, &mut world);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            if entry == 0x0f_44a0 && case & 2 != 0 {
                cpu.eflags |= 0x400;
            }
            // A pending x87 exception, unmasked x87 and unmasked SSE ones.
            if case % 16 == 5 {
                cpu.x87.status = 0x8081;
                cpu.x87.control = 0x037e;
            }
            if case % 16 == 7 {
                cpu.x87.control = 0x0360;
            }
            if case % 16 == 3 {
                cpu.mxcsr = r.pick(&[0x1f00, 0x1e80, 0x0f80]);
            }
            if case % 16 == 11 {
                cpu.mxcsr = 0x1fc0; // DAZ
            }
            pair.load(&world);
            pair.walk(site, cpu, case, &mut seen);
        }
        assert_eq!(
            seen.resumes,
            site.resumes.iter().copied().collect(),
            "{entry:#x} resumes"
        );
        assert_eq!(
            seen.tails.len(),
            usize::from(entry == 0x0f_0fd0),
            "{entry:#x}"
        );
    }
}

// Each pointer chain cut off in turn, so both sides stop on the same access
// with the same state.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broken_pointers_fault_like_the_original() {
    const CUTS: [u32; 20] = [
        0, 4, 0x70, 0x88, 0x148, 0x1b0, 0x1b4, 0x1f0, 0x248, 0x264, 0x26c, 0x2e0, 0x2f0, 0x348,
        0x350, 0x378, 0x380, 0x384, 0x38a, 0x38e,
    ];
    let image = crate::callback_abi::image();
    let mut pair = pair(image);
    for site in SITES {
        let entry = site.entry;
        let mut seen = Coverage::default();
        let mut case = 0;
        for cut in CUTS {
            for chain in 0..4 {
                for round in 0..8u32 {
                    case += 1;
                    let mut r = Random(entry ^ (case + round).wrapping_mul(0x9e37_79b9) | 1);
                    let mut world = World::new(&mut r);
                    let cpu = inputs(entry, &mut r, &mut world);
                    let end = SIZE - cut;
                    for i in 0..4 {
                        match chain {
                            0 => world.set(HEADERS + i * 12 + 8, end),
                            1 => world.set(TAG_TABLE + i * 16 + 8, end),
                            2 => world.set(DEFS + i * 0x400 + 0x26c, end),
                            _ => world.set(TABLE + 0x44, end),
                        }
                    }
                    pair.load(&world);
                    pair.walk(site, cpu, case, &mut seen);
                }
            }
        }
        if ![0x0f_1380, 0x0f_78b0, 0x0f_8070].contains(&entry) {
            assert!(seen.faults > 0, "{entry:#x} never faulted");
        }
    }
}
