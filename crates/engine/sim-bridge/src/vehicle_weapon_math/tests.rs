use super::*;
use ir::interp::{MemFault, Memory};
use runtime::guest::Permissions;
use std::collections::{BTreeMap, BTreeSet};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const OBJECT_TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const GAME: u32 = WORLD + 0x400;
const TIME: u32 = WORLD + 0x440;
const SCENARIO: u32 = WORLD + 0x480;
const FLIP: u32 = WORLD + 0x500;
const FLIP_BLOCK: u32 = WORLD + 0x600;
const VECTOR: u32 = WORLD + 0x700;
/// Eight objects and four tag definitions of `STRIDE` bytes.
const OBJECT: u32 = WORLD + 0x1000;
const TAG: u32 = WORLD + 0x5000;
const STRIDE: u32 = 0x800;
const MAGAZINES: u32 = WORLD + 0x7000;
const LIST: u32 = WORLD + 0x7200;
const BARRELS: u32 = WORLD + 0x7400;
const CURVES: u32 = WORLD + 0x7600;
const MARKERS: u32 = WORLD + 0x7800;
const MASK: u32 = WORLD + 0x7a00;
const ELEMENTS: u32 = WORLD + 0x8000;
const OUT: u32 = WORLD + 0x9000;
const SP: u32 = WORLD + 0x1_4000;
const STOP: u32 = 0xff00_aa00;
/// Past the end of both memories: a load or store there faults.
const UNMAPPED: u32 = 0x90_0000;
const CHKSTK: u32 = 0x32_0560;
/// Resumed only after 65536 trips; the wrap test covers them.
const LOOP_HEADERS: [u32; 4] = [0x0f_7b20, 0x0f_7d60, 0x0f_fcf4, 0x0f_fd80];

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
        let odd = [0.0, -0.0, 0.5, 1.0, -1.0, 100.0, f32::NAN, f32::INFINITY];
        if self.below(3) == 0 {
            odd[self.below(odd.len() as u32) as usize].to_bits()
        } else {
            ((self.below(4001) as f32 - 2000.0) / 1000.0).to_bits()
        }
    }

    /// Two small 16-bit counts.
    fn shorts(&mut self) -> u32 {
        let from = [0, 1, 3, 5, 10, 100, 0x7fff, 0x8000, 0xffff];
        self.pick(&from) | self.pick(&from) << 16
    }

    fn datum(&mut self) -> u32 {
        self.below(8) | self.pick(&[0, 0xe174_0000])
    }

    fn datum_or_none(&mut self) -> u32 {
        if self.below(4) == 0 {
            u32::MAX
        } else {
            self.datum()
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
    // Floats everywhere, then the pointers and the small fields.
    for at in (OBJECT..SP + 0x100).step_by(4) {
        let v = r.float();
        w.word(at, v);
    }
    w.word(OBJECT_TABLE + 0x44, HEADERS);
    for i in 0..8 {
        w.word(HEADERS + i * 12 + 8, OBJECT + i * STRIDE);
        object(&mut w, r, OBJECT + i * STRIDE);
    }
    for i in 0..4 {
        w.word(TAG_TABLE + i * 16 + 8, TAG + i * STRIDE);
        tag(&mut w, r, TAG + i * STRIDE);
    }
    w.word(GAME + 8, r.below(3));
    w.byte(GAME + 0xc, r.pick(&[0, 4]));
    w.half(TIME + 2, r.pick(&[0, 30, 60]));
    w.word(TIME + 4, r.float());
    w.word(TIME + 8, r.next());
    w.word(SCENARIO + 0x24, 0x40);
    w.word(SCENARIO + 0x38, r.below(17));
    w.word(SCENARIO + 0x44, ELEMENTS);
    w.word(SCENARIO + 0x48, MASK);
    let bits = r.next() | r.pick(&[0, u32::MAX]);
    w.word(MASK, bits);
    for i in 0..16 {
        w.word(ELEMENTS + i * 0x40 + 0x2c, r.datum_or_none());
    }
    w.word(FLIP + 0xf4, FLIP_BLOCK);
    w.word(FLIP_BLOCK + 0x70, r.float());
    for i in 0..3 {
        let at = MAGAZINES + i * 0x5c;
        for offset in [4, 8, 0xc] {
            w.word(at + offset, r.shorts());
        }
        w.word(at + 0x54, r.below(4));
        w.word(at + 0x58, LIST);
    }
    for i in 0..3 {
        w.half(LIST + i * 12, r.shorts());
        w.word(LIST + i * 12 + 8, r.below(4));
    }
    w.half(BARRELS + 6, r.pick(&[2, 5, 0]));
    w.half(BARRELS + 0x18, r.below(2));
    for i in 0..4 {
        w.word(MARKERS + i * 0x1c, r.next());
    }
    w
}

fn object(w: &mut World, r: &mut Random, at: u32) {
    w.word(at, r.below(4));
    let parent = r.pick(&[u32::MAX, u32::MAX, 0]);
    w.word(at + 0x14, parent);
    w.word(at + 0x13c, r.datum_or_none());
    w.byte(at + 0x177, r.pick(&[0, 1, 5, 0x80, 0xff]));
    w.word(at + 0x194, r.datum_or_none());
    w.byte(at + 0x20c, r.pick(&[0, 2, 5, 6, 7]));
    w.half(at + 0x20e, r.shorts());
    for offset in (0x224..0x254).step_by(4) {
        w.word(at + offset, r.shorts());
    }
    w.word(at + 0xd4, r.datum_or_none());
}

/// The fields `0x0f7ca0` reads, over ones the other ports take as floats.
fn markers(w: &mut World, r: &mut Random) {
    for i in 0..8 {
        let at = OBJECT + i * STRIDE;
        w.byte(at + 0x10a, r.pick(&[0, 4]));
        w.half(at + 0x120, r.below(4) * 8);
        w.half(at + 0x122, 0x300);
        for element in 0..3 {
            w.half(at + 0x304 + element * 8, r.pick(&[0, 0, 7, 8, 0xfff8]));
        }
    }
}

fn tag(w: &mut World, r: &mut Random, at: u32) {
    // The weapon type byte: two is the one the pickup treats apart.
    w.byte(at, r.pick(&[0, 2, 2, 3]));
    w.word(at + 0x38, r.pick(&[0, 1, 2, u32::MAX]));
    w.word(at + 0x68, r.below(4));
    w.word(at + 0x6c, MARKERS);
    w.half(at + 0xc0, r.below(8));
    w.word(at + 0x12c, r.next());
    w.word(at + 0x138, r.datum_or_none());
    w.word(at + 0x268, r.datum_or_none());
    w.word(at + 0x26c, CURVES);
    w.word(at + 0x2c0, r.below(4));
    w.word(at + 0x2c4, MAGAZINES);
    w.word(at + 0x2c8, r.below(2));
    w.word(at + 0x2cc, BARRELS);
}

/// The stack bytes a callee pops.
fn pops(target: u32) -> u32 {
    match target {
        0x10_08f0 | 0x10_61c0 | 0x10_6280 | 0x20_53c0 | 0x20_54b0 | 0x0b_58c0 => 8,
        0x0b_8d30 => 0xc,
        0x0b_adc0 | 0x0b_aeb0 | 0x0b_8540 | 0x18_96c0 | 0x0a_88a0 => 4,
        _ => 0,
    }
}

/// What a stubbed callee does, decided once and applied to both sides.
struct Effect {
    eax: u32,
    xmm0: u32,
    stored: u32,
}

fn effect(target: u32, calls: usize, r: &mut Random) -> Effect {
    let eax = match target {
        // The iterators end after a few objects.
        0x0b_aeb0 | 0x0b_adc0 => {
            if calls > 5 || r.below(4) == 0 {
                0
            } else {
                OBJECT + r.below(8) * STRIDE
            }
        }
        0x10_1f20 => r.datum_or_none(),
        0x0b_8d30 => r.pick(&[0, 1, 2, 4, 0x8000]),
        _ => r.pick(&[0, 1, 0x100, 0x101, 7]),
    };
    Effect {
        eax,
        xmm0: r.float(),
        stored: r.float(),
    }
}

/// Apply `effect` to a CPU stopped at a call, returning from it.
fn apply(cpu: &mut CpuAbi, target: u32, effect: &Effect) {
    cpu.esp = cpu.esp.wrapping_add(4 + pops(target));
    if target == CHKSTK {
        cpu.esp = cpu.esp.wrapping_sub(cpu.eax);
    }
    cpu.eax = effect.eax;
    // The stepping calls keep `ecx`, which their caller reads again.
    if target != 0x20_53c0 && target != 0x20_54b0 {
        cpu.ecx = 0x4444;
        cpu.edx = 0xdead;
    }
    cpu.eflags = 0x8d7;
    cpu.eflags_defined = 0x8d5;
    if target == 0x0f_15d0 {
        cpu.xmm[0] = u128::from(effect.xmm0).to_le_bytes();
    }
    // `ftol` and `pow` each leave the x87 stack one shallower.
    if target == 0x32_2b0c || target == 0x37_2d48 {
        let mut x = x87::abi::X87Abi {
            st: cpu.x87.st,
            control: cpu.x87.control,
            status: cpu.x87.status,
            tag: cpu.x87.tag,
            opcode: cpu.x87.opcode,
            instruction_pointer: cpu.x87.instruction_pointer,
            data_pointer: cpu.x87.data_pointer,
            instruction_selector: cpu.x87.instruction_selector,
            data_selector: cpu.x87.data_selector,
        };
        x87::abi::st_st(&mut x, 0, true);
        cpu.x87.st = x.st;
        cpu.x87.status = x.status;
        cpu.x87.tag = x.tag;
    }
}

/// The registers and stack arguments a port is entered with.
fn enter(entry: u32, cpu: &mut CpuAbi, w: &mut World, r: &mut Random) {
    let args: Vec<u32> = match entry {
        0x0e_ec90 => {
            cpu.eax = r.datum();
            vec![OUT]
        }
        0x0f_1540 => {
            cpu.ebx = r.datum();
            vec![r.below(4), r.float()]
        }
        0x0f_15d0 => {
            cpu.eax = r.datum();
            cpu.ecx = CURVES;
            cpu.xmm[4] = u128::from(r.float()).to_le_bytes();
            vec![]
        }
        0x0f_5dc0 => {
            cpu.eax = r.datum();
            vec![]
        }
        0x0f_7a60 => vec![OUT],
        0x0f_7ca0 => {
            markers(w, r);
            vec![OUT]
        }
        0x0f_fc60 => vec![
            r.datum(),
            r.datum(),
            r.datum_or_none(),
            r.datum_or_none(),
            OUT,
        ],
        0x10_0430 => vec![r.datum(), r.pick(&[0, 1, 0x20, 0x1df]), r.float()],
        0x10_0520 => vec![r.datum(), OUT + 0x80],
        0x10_0b40 => {
            cpu.eax = r.below(3);
            cpu.edx = r.datum();
            vec![r.datum()]
        }
        0x10_1a10 => {
            cpu.ebx = r.datum();
            vec![r.float()]
        }
        0x10_1b80 => {
            cpu.ecx = r.datum();
            cpu.esi = OUT;
            vec![r.below(2)]
        }
        _ => {
            cpu.eax = r.datum();
            vec![r.datum()]
        }
    };
    w.word(SP, STOP);
    for (i, &arg) in args.iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, arg);
    }
}

/// What a case breaks to make a body fault.
fn breakage(case: u32, entry: u32, cpu: &mut CpuAbi, w: &mut World, r: &mut Random) {
    match case % 16 {
        1 => w.word(HEADERS + r.below(8) * 12 + 8, UNMAPPED),
        2 => {
            // Whichever argument or register is the output.
            if entry == 0x10_1b80 {
                cpu.esi = UNMAPPED;
            }
            for offset in (4..0x18).step_by(4) {
                let at = (SP + offset - WORLD) as usize;
                let v = u32::from_le_bytes(w.0[at..at + 4].try_into().unwrap());
                if v == OUT || v == OUT + 0x80 {
                    w.word(SP + offset, UNMAPPED);
                }
            }
        }
        3 => w.word(TAG_TABLE + r.below(4) * 16 + 8, UNMAPPED),
        4 => {
            for i in 0..4 {
                for offset in [0x26c, 0x2c4, 0x2cc, 0x6c] {
                    w.word(TAG + i * STRIDE + offset, UNMAPPED);
                }
            }
        }
        _ => {}
    }
}

fn globals() -> [(u32, u32); 7] {
    [
        (0x4e_0300, OBJECT_TABLE),
        (0x4e_3b44, TAG_TABLE),
        (0x4e_6948, GAME),
        (0x51_0c54, TIME),
        (0x4e_8c24, SCENARIO),
        (0x4e_034c, FLIP),
        (0x46_8788, VECTOR),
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
    // 5154 bytes of code, and 19 of `lea` padding jumped over in
    // `0x0f7a60` (3), `0x0f7ca0` (3) and `0x0ffc60` (13).
    assert_eq!(PORTS.iter().map(|p| p.len).sum::<usize>(), 5173);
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
fn every_vehicle_weapon_math_port_matches_retail_cpu_and_memory() {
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
                edx: r.next(),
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
            breakage(case, entry, &mut cpu, &mut w, &mut r);
            assert!(ram.load(WORLD, &w.0));
            mem.write_bytes(WORLD, &w.0, 1).unwrap();
            for (at, v) in globals() {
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
                same_memory(&mem, &ram.bytes, &tag);
                let Ok(transfer) = native else {
                    faults += 1;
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
                let effect = effect(target, calls, &mut r);
                // The stepping calls move the velocity behind `ecx`.
                if target == 0x20_53c0 {
                    let stored = effect.stored.to_le_bytes();
                    assert!(ram.load(cpu.ecx, &stored));
                    mem.write_bytes(cpu.ecx, &stored, 1).unwrap();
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

/// Memory that reads as zero and refuses every write.
struct ReadOnly;

impl Memory for ReadOnly {
    fn read(&mut self, _: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        buf.fill(0);
        Ok(())
    }

    fn write(&mut self, addr: u32, _: &[u8]) -> Result<(), MemFault> {
        Err(MemFault { addr, write: true })
    }
}

#[test]
fn a_faulting_word_add_or_sub_leaves_the_lifts_flags() {
    const CODE: u32 = 0x1000;
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::READ).unwrap();
    // `add word [eax], si` and `sub word [ecx + 6], dx`.
    for (bytes, add) in [
        (&[0x66, 0x01, 0x30][..], true),
        (&[0x66, 0x29, 0x51, 0x06], false),
    ] {
        for operand in [1, 0x7fff, 0x8001, 0xffff] {
            let mut cpu = CpuAbi {
                eip: CODE,
                eax: WORLD,
                ecx: WORLD,
                edx: operand,
                esi: operand,
                eflags: 0x8d7,
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut code = lifted::code::Assembled::new(CODE, bytes);
            assert!(lifted::code::step(&mut code, &mut oracle, &mut ReadOnly).is_err());
            let native = if add {
                inventory::add_word(&mut cpu, &mut mem, WORLD)
            } else {
                inventory::sub_word(&mut cpu, &mut mem, WORLD + 6, operand)
            };
            assert!(native.is_err());
            let expected = lifted::cpu::from_interp(&oracle);
            assert_eq!(
                (cpu.eflags, cpu.eflags_defined),
                (expected.eflags, expected.eflags_defined),
                "add {add} operand {operand:#x}"
            );
        }
    }
}

// The four loops whose 16-bit counter can wrap, run against the lifted
// original for one wrap: the port then yields at the header in the same state.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_wrapping_loop_returns_to_dispatch_at_its_header() {
    const LEN: u32 = 0x100_0000;
    const FRAME: u32 = 0x80_0000;
    const TABLE: u32 = 0x61_0000;
    const WALKED: u32 = 0x61_0200;
    const ITERATED: u32 = 0x70_0000;
    const HELD: u32 = 0x90_0000;
    const SOURCE: u32 = 0x93_0000;
    const DEFINITION: u32 = 0x94_0000;
    const BLOCK: u32 = 0x98_0000;
    const ENTRIES: u32 = 0xc0_0000;
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    // Where the port and the original start, and the header reached.
    for (entry, start, header) in [
        (0x0f_7a60, 0x0f_7ae6, 0x0f_7b20),
        (0x0f_7ca0, 0x0f_7d2a, 0x0f_7d60),
        (0x0f_fc60, 0x0f_fcf4, 0x0f_fcf4),
        (0x0f_fc60, 0x0f_fd80, 0x0f_fd80),
    ] {
        let port = PORTS.iter().find(|port| port.entry == entry).unwrap();
        let mut ram = image.ram.clone();
        ram.bytes.resize(LEN as usize, 0);
        let mut words = vec![
            (0x4e_0300, TABLE),
            (TABLE + 0x44, TABLE + 0x100),
            (WALKED + 0x14, 7),
            (DEFINITION + 0x2c0, 0x8000),
            (DEFINITION + 0x2c4, BLOCK),
        ];
        words.extend((0..8).map(|i| (TABLE + 0x100 + i * 12 + 8, WALKED)));
        let mut cpu = CpuAbi {
            eip: start,
            esp: FRAME,
            eflags: 2,
            mxcsr: 0x1f80,
            ..CpuAbi::default()
        };
        match start {
            0x0f_7ae6 => {
                // Every gathered object's parent is the iterator's datum.
                (cpu.eax, cpu.ebx) = (ITERATED, 0x8000);
                words.push((FRAME + 0x1c, 7));
            }
            0x0f_7d2a => {
                (cpu.eax, cpu.ebx) = (ITERATED, 0x8000);
                words.push((FRAME + 0x20, 7));
            }
            // No magazine is missing rounds.
            0x0f_fcf4 => {
                (cpu.esi, cpu.ebx) = (DEFINITION, SOURCE);
                words.extend([(FRAME + 0x18, HELD), (FRAME + 0x24, DEFINITION)]);
            }
            // No list entry names the source weapon.
            _ => {
                (cpu.eax, cpu.edi) = (ENTRIES, 1);
                words.push((FRAME + 0x1c, 0x8000));
            }
        }
        for (at, v) in words {
            assert!(ram.load(at, &v.to_le_bytes()));
        }
        let mut mem = Guest::new();
        mem.map_zeroed(0, LEN, Permissions::RW).unwrap();
        mem.write_bytes(0, &ram.bytes, 1).unwrap();
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let native = (port.resume)(&mut cpu, &mut mem, start);
        assert_eq!(native, Ok(TransferAbi::resume(header)), "{header:#x}");
        // The first arrival, then one for each of 65536 back-edges.
        let mut arrivals = 0;
        lifted::code::run_until(&mut code, &mut oracle, &mut ram, 20_000_000, |c| {
            arrivals += u32::from(c.eip == header);
            arrivals == 0x1_0001
        })
        .unwrap();
        assert_same(
            &cpu,
            &lifted::cpu::from_interp(&oracle),
            &format!("{header:#x}"),
        );
        let mut actual = vec![0; LEN as usize];
        mem.read_bytes(0, &mut actual, 1).unwrap();
        assert!(actual == ram.bytes, "{header:#x} memory");
    }
}
