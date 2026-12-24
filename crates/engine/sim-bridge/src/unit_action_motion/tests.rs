//! Each port stepped beside the lifted original: every register, flag and
//! byte of the world at each call, resume, return, fault and exception.

use super::cpu::{PENDING, SIMD, raise};
use super::*;
use runtime::guest::{Access, Permissions};
use runtime::{abi, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn ports_are_ordered_disjoint_and_complete() {
    assert_eq!(PORTS.len(), 22);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(PORTS.iter().map(|p| p.len).sum::<usize>(), 8625);
    assert!(targets().all(|t| entries().all(|e| e != t)));
    let resumes: Vec<_> = PORTS.iter().flat_map(|p| p.resumes).collect();
    assert_eq!(resumes.len(), resumes.iter().collect::<BTreeSet<_>>().len());
}

#[test]
fn melee_keeps_the_default_weight_when_the_table_skips_the_clear() {
    let mut m = Guest::new();
    for page in [0x000e_7000, 0x0045_e000, WORLD, SP - 0x1000, SP] {
        m.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
    }
    // Case 4 enters at xor ecx,ecx, past the instructions clearing xmm0.
    m.set_u32(SP + 8, WORLD).unwrap();
    m.set_u32(WORLD, 4).unwrap();
    m.set_u32(0x0045_e4f4, 0x3f00_0000).unwrap();
    m.set_u8(0x000e_7666 + 4, 1).unwrap();
    m.set_u32(0x000e_7658 + 4, 0x000e_746a).unwrap();
    m.set_u8(0x000e_76ee + 4, 2).unwrap();
    m.set_u32(0x000e_76a4 + 8, 0x000e_74b5).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    let transfer = melee::select(&mut Op {
        c: &mut c,
        m: &mut m,
    })
    .unwrap();
    assert_eq!(transfer.kind, abi::CALL);
    assert_eq!(transfer.target_pc, 0x0011_3e90);
    assert_eq!(transfer.resume_pc, 0x000e_74cb);
    assert_eq!(c.ecx, 0);
    assert_eq!(c.eflags & 0x8d5, 0x44);
    assert_eq!(m.u32(c.esp + 8).unwrap(), 0x0900_0004);
    assert_eq!(m.u32(c.esp + 12).unwrap(), 0x3f00_0000);
}

#[test]
fn unmasked_scalar_comparisons_only_update_flags_on_success() {
    let mut c = CpuAbi {
        mxcsr: 0x1f00,
        eflags: 0x892,
        eflags_defined: 2,
        ..CpuAbi::default()
    };
    let mut m = Guest::new();
    let mut s = Op {
        c: &mut c,
        m: &mut m,
    };
    s.c.xmm[0] = 0x7fc0_0000u128.to_le_bytes();
    assert_eq!(s.comiss(0x000e_b661, 0, 0), Err(raise(0x000e_b661, SIMD)));
    assert_eq!(s.c.mxcsr, 0x1f01);
    assert_eq!((s.c.eflags, s.c.eflags_defined), (0x892, 2));
    s.c.mxcsr = 0x1f00;
    s.ucomiss(0x000e_ad3e, 0, 0).unwrap();
    assert_eq!(s.c.mxcsr, 0x1f00);
    assert_eq!((s.c.eflags, s.c.eflags_defined), (0x47, 0x8d7));
    s.c.xmm[0] = 0x7f80_0001u128.to_le_bytes();
    assert_eq!(s.ucomiss(0x000e_ad3e, 0, 0), Err(raise(0x000e_ad3e, SIMD)));
    assert_eq!((s.c.eflags, s.c.eflags_defined), (0x47, 0x8d7));
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const TIME: u32 = WORLD + 0x400;
const PLAYER_TABLE: u32 = WORLD + 0x500;
const PLAYERS: u32 = WORLD + 0x600;
const SEATS: u32 = WORLD + 0x1200;
const DEFS: u32 = WORLD + 0x2000;
const ARG: u32 = WORLD + 0x3000;
const SCRATCH: u32 = WORLD + 0x4000;
const BODIES: u32 = WORLD + 0x8000;
const SP: u32 = WORLD + 0x1_8000;
const NONE: u32 = u32::MAX;
const UNITS: [u32; 3] = [0xf000_0000, 0xf000_0001, 0xf000_0002];
const GLOBALS: [(u32, u32); 4] = [
    (0x004e_0300, TABLE),
    (0x004e_3b44, TAG_TABLE),
    (0x0051_0c54, TIME),
    (0x004e_8c24, PLAYER_TABLE),
];
/// The ports with an instruction that can raise a floating-point exception.
const FLOATING: [u32; 9] = [
    0x0e_ac90, 0x0e_b5d0, 0x0e_b7e0, 0x0e_bb40, 0x0e_bd30, 0x0e_c380, 0x0e_c9a0, 0x0e_cdc0,
    0x0e_d600,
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

    /// A few bits, so that a tested flag is mostly clear.
    fn rare(&mut self) -> u32 {
        self.next() & self.next() & self.next()
    }

    fn float(&mut self) -> u32 {
        match self.next() % 16 {
            0 => 0,
            1 => 0x7fc0_0000,
            2 => (-0.0f32).to_bits(),
            3 => 1.0f32.to_bits(),
            4 => (-1.0f32).to_bits(),
            5 => 0.5f32.to_bits(),
            // Signalling NaN, denormal, the largest float and infinity reach
            // the exceptions a game value does not.
            6 => 0x7fa0_0000,
            7 => 1,
            8 => 0x7f7f_ffff,
            9 => 0x7f80_0000,
            _ => ((self.next() % 2001) as f32 / 100.0 - 10.0).to_bits(),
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

    fn new(r: &mut Random) -> Self {
        let mut w = World(vec![0; (SIZE - WORLD) as usize]);
        // Distinct floats under the stack show a stray or missing write.
        for at in (SP - 0x400..SP + 0x40).step_by(4) {
            let v = r.float() ^ (at & 0xff);
            w.word(at, v);
        }
        let holder = [NONE, NONE, UNITS[0], UNITS[1], UNITS[2]];
        w.word(TABLE + 0x44, HEADERS);
        w.half(TIME + 2, r.pick(&[30, 60]));
        w.word(TIME + 8, r.next());
        w.word(PLAYER_TABLE + 0x44, PLAYERS);
        for i in 0..3 {
            let player = PLAYERS + i * 0x21c;
            w.half(player + 0x28, r.pick(&[NONE, 0, 1]));
            w.word(player + 0x2c, UNITS[r.next() as usize % 3]);
        }
        for i in 0..4 {
            let def = DEFS + i * 0x300;
            w.word(TAG_TABLE + i * 16 + 8, def);
            w.word(def + 4, (i + 1) % 4);
            w.word(def + 0x38, (i + 2) % 4);
            w.word(def + 0xbc, r.next());
            w.word(def + 0x12c, r.next() & !0x200 | r.pick(&[0, 0, 0, 0x200]));
            w.word(def + 0x1cc, SEATS);
        }
        for seat in [NONE, 0, 1, 2, 3] {
            let seat = SEATS.wrapping_add(seat.wrapping_mul(0xb0));
            w.word(seat, r.next() | r.pick(&[0, 0x800, 0x2004, 0x2804]));
            w.half(seat + 0x3e, r.pick(&[NONE, 0, 1, 2]));
        }
        for i in 0..3 {
            w.word(HEADERS + i * 12 + 8, BODIES + i * 0x1000);
            let body = BODIES + i * 0x1000;
            let high = r.pick(&[0, 0x1_0000]);
            w.word(body, high | r.pick(&[0, 1, 2]));
            w.word(body + 4, r.next() & !1 | r.pick(&[0, 1]));
            w.word(body + 8, r.next());
            w.word(body + 0x14, r.pick(&holder));
            w.byte(body + 0x18, r.pick(&[0, 1, 2]));
            for off in [0x70, 0x74, 0x78, 0x88, 0x8c, 0x90] {
                w.word(body + off, r.float());
            }
            w.byte(body + 0xaa, r.pick(&[0, 1]));
            w.word(body + 0xd4, r.pick(&[NONE, 5]));
            w.byte(body + 0x10a, r.next());
            w.half(body + 0x10e, 0x600);
            w.half(body + 0x116, 0x800);
            w.half(body + 0x12a, 0x400);
            w.word(body + 0x12c, r.pick(&holder));
            w.word(body + 0x134, r.rare() << 16);
            w.word(body + 0x13c, r.pick(&holder));
            w.word(body + 0x154, r.pick(&[NONE, NONE, 0]));
            w.half(body + 0x1fc, r.pick(&[NONE, 0, 1]));
            w.byte(body + 0x20c, r.pick(&[0, 0, 1, 2]));
            for k in 0..8 {
                w.byte(body + 0x212 + k % 4, r.pick(&[0xff, 0, 1]));
                w.word(body + 0x218 + 4 * (k % 4), r.pick(&holder));
            }
            w.byte(body + 0x348, r.next());
            w.half(body + 0x346, 0xa00);
            // The mount point nodes, from the node index and these offsets.
            for at in (body + 0x800..body + 0x900).step_by(4) {
                w.word(at, r.float());
            }
            let status = body + 0xa00;
            w.word(status + 4, r.rare() & r.next());
            w.word(status + 8, r.rare());
            w.byte(status + 0x32, r.pick(&[0, 1, 2, 0x80]));
            w.byte(status + 0x34, r.pick(&[0xff, 0, 1, 2]));
            w.half(status + 0x36, r.pick(&[0, 6, 7]));
        }
        w.word(ARG, r.pick(&[0, 1, 2, 8, 9, 31, 33]));
        w.word(ARG + 4, r.pick(&holder));
        w.word(ARG + 8, r.next());
        for off in (0x0c..0x40).step_by(4) {
            w.word(ARG + off, r.float());
        }
        w
    }
}

/// The registers, stack arguments and request fields each entry reads.
fn inputs(entry: u32, unit: u32, r: &mut Random, w: &mut World) -> CpuAbi {
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: unit,
        ecx: unit,
        edx: unit,
        ebx: unit,
        ebp: unit,
        esi: unit,
        edi: unit,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut stack = [unit, ARG, r.pick(&[0, 1]), r.next()];
    match entry {
        0x0e_7110 => stack = [r.pick(&[0, 1]), r.pick(&[0, 1]), r.next(), r.next()],
        // Indices both of the retail byte tables have a case for.
        0x0e_7440 => w.word(
            ARG,
            r.pick(&[
                0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 16, 17, 54, 55, 56, 57, 58, 59,
            ]),
        ),
        0x0e_8980 | 0x0e_8de0 => {
            w.word(ARG, r.pick(&[8, 9, 0]));
            w.byte(ARG + 4, r.pick(&[0, 1]));
        }
        0x0e_9000 => w.half(ARG + 8, r.pick(&[0, 1, 2, 3, 4, 5, 6, 7])),
        0x0e_9190 => w.word(ARG + 4, r.pick(&[0, 1, 2])),
        0x0e_9830 => {
            w.half(ARG + 4, r.pick(&[0, 1, 2, 3, 4]));
            w.byte(ARG + 6, r.pick(&[0, 1]));
        }
        0x0e_ac90 => stack[1] = r.next(),
        0x0e_b3c0 | 0x0e_c9a0 => {
            w.byte(ARG + 4, r.pick(&[0, 1]));
            w.byte(ARG + 5, r.pick(&[0, 1]));
        }
        0x0e_b7e0 => {
            w.word(ARG, r.next() % 64);
            w.byte(ARG + 0x18, r.pick(&[0, 1]));
        }
        0x0e_bb40 | 0x0e_bd30 => w.half(ARG + 0x1c, r.pick(&[0, 1, 2, 3, 4])),
        0x0e_c380 => w.half(ARG + 4, r.pick(&[NONE, 0, 1, 2, 3])),
        0x0e_d600 => cpu.esi = SCRATCH + 0x100,
        0x0e_e7f0 => cpu.eax = r.pick(&[0x13, 0x15, 0x19, 0, 7]),
        _ => {}
    }
    w.word(SP, HARNESS_EXIT);
    for (i, v) in stack.into_iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, v);
    }
    cpu
}

/// Retail's argument cleanup.
fn pops(target: u32) -> u32 {
    match target {
        0x0e_8de0 | 0x0c_d6a0 | 0x0d_12b0 | 0x0d_66d0 | 0x1b_ba70 | 0x1c_4b00 => 8,
        0x0a_8cf0 | 0x0b_75a0 | 0x0c_d0c0 | 0x0c_d7b0 | 0x0c_e920 | 0x0e_8510 | 0x0e_9780
        | 0x0e_c0d0 | 0x0e_e460 | 0x16_8896 | 0x1c_a260 => 0x0c,
        0x0b_58c0 => 8,
        0x0c_deb0 | 0x0e_8720 | 0x0e_9a20 | 0x0e_e090 | 0x10_f9b0 | 0x11_3e90 => 0x10,
        0x0b_ef30 | 0x1c_bfd0 => 0x14,
        0x10_f430 => 0x1c,
        0x0f_a1a0 => 0x2c,
        0x0b_9b90 | 0x0b_7740 | 0x0b_a160 | 0x0b_adc0 | 0x0b_d020 | 0x0c_86e0 | 0x0c_c810
        | 0x0d_b670 | 0x0e_0070 | 0x0e_56f0 | 0x0e_8460 | 0x0e_a8e0 | 0x0e_af50 | 0x10_1490
        | 0x10_29d0 | 0x10_eef0 | 0x11_0ab0 | 0x14_2a60 | 0x19_1f3a | 0x19_1fab | 0x1b_bcc0 => 4,
        _ => 0,
    }
}

fn floats(at: u32, count: u32, r: &mut Random) -> Vec<(u32, Vec<u8>)> {
    (0..count)
        .map(|i| (at + 4 * i, r.float().to_le_bytes().to_vec()))
        .collect()
}

/// What a fake callee does on a case's `n`th call: registers and bytes
/// written. Both sides run the same one; `args` are its first stack words.
fn callee(target: u32, cpu: &mut CpuAbi, args: [u32; 4], n: u32, seed: u32) -> Vec<(u32, Vec<u8>)> {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let (out, velocity, edx) = (cpu.esi, cpu.ebx, cpu.edx);
    let bytes = |v: u32| v.to_le_bytes().to_vec();
    cpu.eax = match target {
        0x0c_bd50 => r.pick(&[NONE, NONE, 0, 1]),
        0x14_de90 => r.pick(&[NONE, 0, 1, 2]),
        0x10_f5f0 => r.pick(&[0x0d00_003f, 0x0800_001e, 5]),
        0x0b_adc0 => r.pick(&[0, BODIES, BODIES + 0x1000, BODIES + 0x2000]),
        0x0b_a160 => args[0],
        _ => r.pick(&[1, 0x101, 1, 0x100, 0, NONE]),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    match target {
        0x03_0bf0 | 0x1c_6ee0 => {
            cpu.xmm[0] = u128::from(r.float()).to_le_bytes();
            vec![]
        }
        // The pickup's four flags.
        0x0c_d7b0 => vec![(
            args[2],
            (0..4).map(|_| u8::from(r.next() % 3 != 0)).collect(),
        )],
        // The 0x34-byte transform ends immediately below the saved return PC in launch.
        0x0b_a160 => floats(args[0], 13, &mut r),
        0x0b_9dd0 => floats(out, 3, &mut r),
        0x1c_bfd0 => floats(velocity, 3, &mut r),
        0x0d_66d0 => floats(edx, 3, &mut r),
        0x10_f630 => vec![(
            out,
            bytes(r.pick(&[
                0x0b00_06c4,
                0x1000_0229,
                0x1100_022a,
                0x0c00_06c3,
                0x1100_01b4,
                0x1200_01b5,
                5,
            ])),
        )],
        // The senders that name an out word.
        0x11_3e90 if (SP - 0x400..SP + 0x40).contains(&args[3]) => {
            vec![(args[3], bytes(r.pick(&[0, 1, 30])))]
        }
        _ => vec![],
    }
}

/// Where a port's walk ended, and what it went through on the way.
#[derive(Default)]
struct Coverage {
    resumes: BTreeSet<u32>,
    callees: BTreeSet<u32>,
    faults: u32,
    raised: u32,
}

struct Pair {
    code: lifted::code::Original,
    ram: ir::interp::FlatMemory,
    mem: Guest,
}

impl Pair {
    fn new() -> Self {
        let image = crate::lifted_diff::original_image();
        for port in PORTS {
            let body = image.xbe.bytes_at(port.entry, port.len).unwrap();
            assert_eq!(fnv1a(body), port.hash, "{:#x}", port.entry);
        }
        let mut ram = image.fixture_ram(WORLD..SIZE);
        for (at, v) in GLOBALS {
            assert!(ram.load(at, &v.to_le_bytes()));
        }
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &ram.bytes, 1).unwrap();
        Pair {
            code: image.original(),
            ram,
            mem,
        }
    }

    fn set(&mut self, at: u32, v: u32) {
        assert!(self.ram.load(at, &v.to_le_bytes()));
        self.mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
    }

    fn load(&mut self, world: &World) {
        assert!(self.ram.load(WORLD, &world.0));
        self.mem.write_bytes(WORLD, &world.0, 1).unwrap();
    }

    fn check_memory(&self, name: &str) {
        let mut actual = vec![0; (SIZE - WORLD) as usize];
        self.mem.read_bytes(WORLD, &mut actual, 1).unwrap();
        let expected = &self.ram.bytes[WORLD as usize..SIZE as usize];
        if actual.as_slice() != expected {
            let i = actual
                .iter()
                .zip(expected)
                .position(|(a, b)| a != b)
                .unwrap();
            panic!(
                "{name}: memory at {:#x} is {:#04x}, retail {:#04x}",
                WORLD as usize + i,
                actual[i],
                expected[i]
            );
        }
    }

    /// Steps `port` from `cpu` beside the original, faking every callee.
    fn walk(&mut self, port: &Port, mut cpu: CpuAbi, case: u32, seen: &mut Coverage) {
        let name = format!("{:#x} case {case}", port.entry);
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut step = (port.body)(&mut Op {
            c: &mut cpu,
            m: &mut self.mem,
        });
        for n in 0..40 {
            let ran =
                lifted::code::run_until(&mut self.code, &mut oracle, &mut self.ram, 20_000, |c| {
                    c.eip == HARNESS_EXIT || port.callees.contains(&c.eip)
                });
            let mut expected = lifted::cpu::from_interp(&oracle);
            let at = expected.eip;
            // A port does not keep `eip`.
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{name} at {at:#x}");
            self.check_memory(&name);
            if let Err(error) = ran {
                raised(error, step, &name, seen);
                return;
            }
            let transfer = step.unwrap_or_else(|f| panic!("{name}: {f:?}, original at {at:#x}"));
            assert_eq!(transfer.target_pc, at, "{name}");
            if at == HARNESS_EXIT {
                assert_eq!(transfer.kind, abi::RETURN, "{name}");
                return;
            }
            assert_eq!(transfer.kind, abi::CALL, "{name}");
            let esp = cpu.esp as usize;
            let word = |i: usize| {
                u32::from_le_bytes(self.ram.bytes[esp + 4 * i..][..4].try_into().unwrap())
            };
            let resume = word(0);
            let args = [word(1), word(2), word(3), word(4)];
            assert_eq!(transfer.resume_pc, resume, "{name}");
            seen.callees.insert(at);
            seen.resumes.insert(resume);
            let mut faked = expected;
            let writes = callee(at, &mut faked, args, n, case);
            let ported = callee(at, &mut cpu, args, n, case);
            assert_eq!(writes, ported, "{name}");
            for (to, bytes) in writes {
                assert!(self.ram.load(to, &bytes), "{name} fake at {to:#x}");
                self.mem.write_bytes(to, &bytes, 1).unwrap();
            }
            cpu.esp += 4 + pops(at);
            faked.esp += 4 + pops(at);
            faked.eip = resume;
            oracle = lifted::cpu::to_interp(&faked);
            step = (port.resume)(
                &mut Op {
                    c: &mut cpu,
                    m: &mut self.mem,
                },
                resume,
            );
        }
        panic!("{name}: still calling");
    }
}

/// The original stopped on `error`, and the port must have too.
fn raised(error: lifted::StepError, step: Exit, name: &str, seen: &mut Coverage) {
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
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_unit_action_motion_matches_the_original() {
    let mut pair = Pair::new();
    for port in PORTS {
        let entry = port.entry;
        let mut seen = Coverage::default();
        for case in 1..=1536u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let mut world = World::new(&mut r);
            let unit = r.pick(&UNITS);
            let mut cpu = inputs(entry, unit, &mut r, &mut world);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            // A pending x87 exception, and unmasked SSE invalid-operation.
            if case % 16 == 0 {
                cpu.x87.status = 0x8081;
                cpu.x87.control = 0x037e;
            }
            if case % 16 == 3 {
                cpu.mxcsr = 0x1f00;
            }
            // Each SSE exception unmasked in turn.
            if case % 16 == 5 {
                cpu.mxcsr = 0x1f80 & !(0x80 << (case / 16 % 6));
            }
            // x87 invalid and denormal unmasked: the operand itself raises,
            // and the next waiting instruction faults.
            if case % 16 == 7 {
                cpu.x87.control = 0x037c;
            }
            pair.load(&world);
            pair.walk(port, cpu, case, &mut seen);
        }
        assert_eq!(
            seen.raised > 0,
            FLOATING.contains(&entry),
            "{entry:#x} raised"
        );
        let all = |of: &[u32]| of.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(seen.resumes, all(port.resumes), "{entry:#x} resumes");
        assert_eq!(seen.callees, all(port.callees), "{entry:#x} callees");
    }
}

// Each pointer chain broken in turn, and the unit's body cut off at every
// field, so both sides stop on the same access with the same state.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broken_pointers_fault_like_the_original() {
    const CUTS: &[u32] = &[
        0, 4, 8, 0x14, 0x18, 0x70, 0x74, 0x78, 0x88, 0x8c, 0x90, 0xaa, 0xd4, 0x10a, 0x116, 0x12c,
        0x134, 0x13c, 0x154, 0x1fc, 0x20c, 0x210, 0x214, 0x218, 0x220, 0x250, 0x254, 0x258, 0x348,
        0x34c, 0x800, 0x840, 0x880, 0xa00, 0xa04, 0xa08, 0xa34, 0xa38,
    ];
    let pointers = [
        TABLE + 0x44,
        TAG_TABLE + 8,
        DEFS + 0x1cc,
        PLAYER_TABLE + 0x44,
    ];
    let groups = CUTS.len() + pointers.len() + GLOBALS.len() + 1;
    let mut pair = Pair::new();
    for port in PORTS {
        let entry = port.entry;
        let mut seen = Coverage::default();
        for case in 0..groups as u32 * 8 {
            let which = (case / 8) as usize;
            let mut r = Random(entry ^ (case + 1).wrapping_mul(0x9e37_79b9) | 1);
            let mut world = World::new(&mut r);
            let mut cpu = inputs(entry, UNITS[0], &mut r, &mut world);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            let mut globals = GLOBALS;
            if let Some(&cut) = CUTS.get(which) {
                let from = (BODIES - WORLD) as usize;
                let body = world.0[from..from + cut as usize].to_vec();
                world.put(SIZE - cut, &body);
                world.word(HEADERS + 8, SIZE.wrapping_sub(cut));
            } else if let Some(&pointer) = pointers.get(which - CUTS.len()) {
                if pointer == DEFS + 0x1cc {
                    for i in 0..4 {
                        world.word(pointer + i * 0x300, SIZE);
                    }
                } else if pointer == TAG_TABLE + 8 {
                    for i in 0..4 {
                        world.word(pointer + i * 16, SIZE);
                    }
                } else {
                    world.word(pointer, SIZE);
                }
            } else if let Some(global) = globals.get_mut(which - CUTS.len() - pointers.len()) {
                global.1 = SIZE;
            } else {
                // The request itself, and the grenade's record.
                world.word(SP + 8, SIZE);
                if entry == 0x0e_d600 {
                    cpu.esi = SIZE;
                }
            }
            for (at, v) in globals {
                pair.set(at, v);
            }
            pair.load(&world);
            pair.walk(port, cpu, case, &mut seen);
        }
        assert!(seen.faults > 0, "{entry:#x}");
    }
}
