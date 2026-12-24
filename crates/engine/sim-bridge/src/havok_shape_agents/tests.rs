use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::*;
use ir::interp::{Exit, Flow, MemFault, Memory};
use lifted::code::StepError;
use lifted::image::Image;
use runtime::{
    Guest, Runner, Runtime, events::GuestException, guest::Permissions, runner::HARNESS_EXIT,
};

const SP: u32 = 0x61_f000;
const DATA: std::ops::Range<u32> = 0x61_0000..0x62_0000;
/// The image's constants and globals the bodies use.
const IMAGE: std::ops::Range<u32> = 0x41_0000..0x49_0000;

const THIS: u32 = 0x61_2000;
const BODY_A: u32 = 0x61_2200;
const BODY_B: u32 = 0x61_2400;
const INPUT: u32 = 0x61_2600;
const COLLECTOR: u32 = 0x61_2800;
const EXTRA: u32 = 0x61_2a00;
const SHAPE: u32 = 0x61_2c00;
const XFORM: u32 = 0x61_2e00;
const CHILD_SHAPE: u32 = 0x61_3000;
const FILTER: u32 = 0x61_3200;
const AGENT: u32 = 0x61_3400;
const CHILD: u32 = 0x61_3600;
const MADE: u32 = 0x61_3800;
const ARRAY: u32 = 0x61_3a00;
const HEAP: u32 = 0x61_3c00;
const MGR: u32 = 0x61_3e00;
/// A collision result, its contact array and the contacts.
const OUT: u32 = 0x61_4000;
const CONTACT_ARRAY: u32 = 0x61_4020;
const CONTACTS: u32 = 0x61_4100;
const LIST: u32 = 0x61_4800;
const RAYS: u32 = 0x61_4900;
const ENTRIES: u32 = 0x61_4b00;
const GROWN: u32 = 0x61_4c00;
const STREAM: u32 = 0x61_4d00;
const SCHEMA_OUT: u32 = 0x61_5200;
const POINT: u32 = 0x61_5300;
/// The response modifiers' manager, solver and mass records.
const RMGR: u32 = 0x61_5400;
const SOLVER: u32 = 0x61_5500;
const SOLVE: u32 = 0x61_5600;
const MASS_A: u32 = 0x61_5700;
const MASS_B: u32 = 0x61_5800;
const CALLBACK: u32 = 0x61_5900;
const RHS: u32 = 0x61_5a00;
const FS: u32 = 0x61_5b00;
const VTABLES: u32 = 0x61_5c00;
const DISPATCHER: u32 = 0x61_6000;
/// Retail's static empty agent, which `0x301a40` returns.
const EMPTY: u32 = 0x0048_05a4;

/// The kinds of object with virtual calls.
const SHAPES: u32 = 0;
const AGENTS: u32 = 1;
const POOLS: u32 = 2;
const MGRS: u32 = 3;
const COLLECTORS: u32 = 4;
const FILTERS: u32 = 5;
const SOLVERS: u32 = 6;

/// Sixteen stubs a kind, then the child factory and the static query.
const VIRTUAL: u32 = 0x70_0000;
const STUBS: u32 = 7 * 16;
const CREATE: u32 = VIRTUAL + 0x800;
const STATIC: u32 = VIRTUAL + 0x810;

/// The pages of the ports, resumes and callees: the runner only enters
/// executable pages.
const CODE: &[(u32, u32)] = &[
    (0x001c_f000, 0x1000),
    (0x002d_9000, 0x2000),
    (0x002e_1000, 0x1000),
    (0x002e_6000, 0x1000),
    (0x002e_c000, 0x3000),
    (0x002f_8000, 0x2000),
    (0x002f_e000, 0x1000),
    (0x0030_1000, 0x1000),
    (0x0030_9000, 0x1000),
    (0x0031_5000, 0x1000),
    (0x0031_b000, 0x2000),
    (0x0031_f000, 0x2000),
    (0x0037_9000, 0x1000),
    (VIRTUAL, 0x1000),
];

/// The callees outside this module and the argument bytes each pops.
const EXTERNAL: &[(u32, u32)] = &[
    (0x001c_f380, 0),
    (0x002d_9160, 0),
    (0x002d_91d0, 0),
    (0x002d_a450, 8),
    (0x002d_a4d0, 8),
    (0x002d_a610, 8),
    (0x002d_a6e0, 8),
    (0x002f_e830, 0),
    (0x002f_ec10, 0x14),
    (0x0030_1a40, 0),
    // The stack collectors' hit methods, which the multiray agents call.
    (0x0030_18d0, 8),
    (0x0030_18f0, 4),
    (0x0030_1970, 4),
    (0x0031_b9e0, 0),
    (0x0031_bd90, 4),
    (0x0031_bdf0, 8),
    (0x0031_c000, 0),
    (0x0031_f5e0, 0),
    (0x0032_0290, 0),
    (0x0032_0fb4, 0),
];

#[test]
fn ports_are_sorted_and_resumes_lie_inside_their_bodies() {
    assert_eq!(PORTS.len(), 87);
    assert!(PORTS.windows(2).all(|p| p[0].entry < p[1].entry));
    // Fingerprints span the three multiray loops' alignment gaps (8, 8, 10 bytes).
    assert_eq!(PORTS.iter().map(|p| p.len).sum::<usize>(), 11_596 + 26);
    let mut resumes = BTreeSet::new();
    for port in PORTS {
        let body = port.entry..port.entry + port.len as u32;
        for &pc in port.resumes {
            assert!(body.contains(&pc), "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
        for &target in port.calls {
            assert!(
                PORTS.iter().any(|p| p.entry == target) || EXTERNAL.iter().any(|e| e.0 == target),
                "{target:#x}"
            );
        }
    }
}

#[test]
fn mass_scaling_preserves_the_raising_instruction_on_fault() {
    let mut guest = Guest::new();
    guest
        .map_zeroed(SOLVE & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    let rt = Runtime::new(guest, Dispatch::default());
    let mut mem = rt.memory();
    let mut cpu = CpuAbi::default();
    let mut m = M::new(&mut cpu, &mut mem, &rt);
    let factor = SOLVE + 0x20;
    let unmapped = DATA.end;
    m.w32(factor, 1.0f32.to_bits()).unwrap();
    m.fld((0x0031_5287, 0x140), factor).unwrap();
    let before = m.c.x87;
    assert!(
        matches!(m.fstp((0x0031_528d, 0x159), unmapped), Err(Trap::Memory(f))
        if f.addr == unmapped && f.access == runtime::guest::Access::Write)
    );
    assert_eq!(m.c.x87, before);

    // An unmasked signalling NaN leaves the stack alone. The pending
    // exception wins over the following multiply's bad data pointer.
    m.c.x87.control &= !1;
    m.w32(factor, 0x7f80_0001).unwrap();
    m.fld((0x0031_5293, 0x140), factor).unwrap();
    let raised = m.c.x87;
    assert_eq!((raised.st, raised.tag), (before.st, before.tag));
    assert_eq!(raised.status & 0x8081, 0x8081);
    assert_eq!(
        (
            raised.instruction_pointer,
            raised.opcode,
            raised.data_pointer
        ),
        (0x0031_5293, 0x140, factor)
    );
    assert!(matches!(m.fmul((0x0031_5296, 0x049), unmapped),
        Err(Trap::Exception(0x0031_5296, GuestException::FpError { status })) if status == raised.status));
    assert_eq!(m.c.x87, raised);
}

/// Every slot of each stored vtable is a kept target.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn stored_tables_match_the_image() {
    let image = Image::require();
    for &(table, slots) in TABLES {
        for (i, &slot) in slots.iter().enumerate() {
            let at = table + 4 * i as u32;
            let bytes = image.xbe.bytes_at(at, 4).unwrap();
            assert_eq!(
                u32::from_le_bytes(bytes.try_into().unwrap()),
                slot,
                "{at:#x}"
            );
        }
    }
}

/// What the callees answer.
#[derive(Clone, Copy, Debug)]
struct Scene {
    /// Queries report a hit.
    hit: bool,
    /// The shape filter, the manager and the response lookups say yes.
    allow: bool,
    /// Profiling records have room.
    stream: bool,
    /// Arrays are full.
    full: bool,
    /// The filter alternates its answer child by child.
    mixed: bool,
    /// Arrays own their storage.
    owned: bool,
    /// Children, rays and points.
    count: u32,
}

const SCENES: &[Scene] = &[
    scene([true, true, false, false, false, true], 3),
    scene([false, true, true, false, true, false], 2),
    scene([true, false, true, true, false, true], 1),
    scene([false, false, false, true, true, true], 6),
    scene([true, true, true, true, true, true], 6),
    scene([false, true, false, false, false, false], 0),
    scene([true, false, false, false, true, true], 4),
    scene([false, false, true, false, false, true], 3),
];

const fn scene([hit, allow, stream, full, mixed, owned]: [bool; 6], count: u32) -> Scene {
    Scene {
        hit,
        allow,
        stream,
        full,
        mixed,
        owned,
        count,
    }
}

/// MXCSR with one more exception unmasked (invalid, denormal, overflow,
/// underflow), and the float that raises it wherever the world holds one.
const UNMASKED: &[(u32, u32)] = &[
    (0x1f00, 0x7f80_0001),
    (0x1e80, 0x0000_0001),
    (0x1b80, 0x7f7f_ffff),
    (0x1780, 0x0080_0001),
];

#[derive(Clone)]
struct Case {
    entry: u32,
    ecx: u32,
    args: [u32; 5],
    scene: usize,
    mxcsr: u32,
    /// Nonzero: the word every float of the world holds.
    poison: u32,
}

/// The arguments a well-formed caller passes in scene `n`.
fn base(entry: u32, n: usize) -> Case {
    let s = SCENES[n];
    let extra = if s.allow { EXTRA } else { 0 };
    let args = match entry {
        // Collisions, whose fourth argument takes the contacts.
        0x002e_6690 | 0x002e_6950 | 0x002e_cc80 | 0x002e_d460 | 0x002e_da30 | 0x002e_df90
        | 0x002f_90a0 | 0x002f_94a0 => [BODY_A, BODY_B, INPUT, OUT, 0],
        // Agent constructors.
        0x002e_63a0 | 0x002e_66e0 | 0x002e_6c60 | 0x002e_d170 | 0x002e_d5d0 | 0x002e_dd00
        | 0x002e_e010 | 0x002e_e1d0 | 0x002f_8ff0 | 0x002f_93e0 | 0x002f_9660 => {
            [BODY_A, BODY_B, INPUT, MGR, 0]
        }
        0x0031_5280 | 0x0031_52f0 => [INPUT, SOLVE, 0, 0, 0],
        0x0031_5340 => [RMGR, BODY_A, 0, 0x3f00_0000, 0x3f40_0000],
        0x0031_53c0 => [RMGR, BODY_A, 0x3f00_0000, 0, 0],
        0x0031_5440 => [INPUT, CALLBACK, 0, 0, 0],
        0x0031_55f0 | 0x0031_5720 => [EXTRA, 0, 0, 0, 0],
        0x0031_5620 => [INPUT, EXTRA, 0, 0, 0],
        0x0031_56d0 => [u32::from(s.owned), 0, 0, 0, 0],
        0x0031_5740 => [CALLBACK, EXTRA, 0, 0, 0],
        _ => [BODY_A, BODY_B, INPUT, COLLECTOR, extra],
    };
    Case {
        entry,
        ecx: THIS,
        args,
        scene: n,
        mxcsr: 0x1f80,
        poison: 0,
    }
}

/// The fields of `THIS` and the shape that depend on the entry's class.
fn agent_fields(entry: u32, n: usize) -> Vec<(u32, u32)> {
    let s = SCENES[n];
    let capacity = if s.owned { 0 } else { 0x8000_0000 } | if s.full { s.count } else { 8 };
    let list = (0x002e_da00..0x002e_e240).contains(&entry);
    let multiray = (0x002f_8970..0x002f_9700).contains(&entry);
    let mut out = vec![(SHAPE + 0x0c, if list { LIST } else { CHILD_SHAPE })];
    if multiray {
        out.extend([(SHAPE + 0x10, RAYS), (SHAPE + 0x14, s.count)]);
        for k in 0..8 {
            let live = (k + n as u32) % 2;
            out.push((ENTRIES + 4 * k, live | k << 16));
        }
    }
    match entry {
        0x002e_1800 | 0x0030_9930 => out.extend([(THIS, ARRAY), (THIS + 8, capacity)]),
        0x0031_5510 | 0x0031_56c0 | 0x0031_56d0 => {
            for (data, cap) in [(0x20, 0x28), (0x34, 0x3c), (0x90, 0x98)] {
                out.extend([(THIS + data, ARRAY), (THIS + cap, capacity)]);
            }
        }
        0x0031_5620 => out.push((THIS + 0x38, 2)),
        _ if list || multiray => out.extend([
            (THIS + 8, MGR),
            (THIS + 0x0c, if multiray { ENTRIES } else { ARRAY }),
            (THIS + 0x10, s.count),
            (THIS + 0x14, capacity),
        ]),
        _ => out.extend([(THIS + 8, MGR), (THIS + 0x0c, AGENT)]),
    }
    out
}

/// Small floats in every word, then the fields that hold pointers.
fn world(entry: u32, n: usize, poison: u32) -> Vec<(u32, u32)> {
    let s = SCENES[n];
    let mut seed = 0x9e37_79b9u32.wrapping_mul(n as u32 + 1);
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let value = 0.05 + (seed >> 24) as f32 / 128.0;
        if seed & 0x10_0000 != 0 { -value } else { value }
    };
    let mut out: Vec<(u32, u32)> = (THIS..FS)
        .step_by(4)
        .map(|at| {
            let value = next().to_bits();
            (at, if poison == 0 { value } else { poison })
        })
        .collect();
    for (object, kind) in [
        (SHAPE, SHAPES),
        (CHILD_SHAPE, SHAPES),
        (THIS, AGENTS),
        (AGENT, AGENTS),
        (CHILD, AGENTS),
        (MADE, AGENTS),
        (EMPTY, AGENTS),
        (HEAP, POOLS),
        (MGR, MGRS),
        (COLLECTOR, COLLECTORS),
        (EXTRA, COLLECTORS),
        (FILTER, FILTERS),
        (SOLVER, SOLVERS),
    ] {
        // `free_array` keeps its data where an object keeps its vtable.
        out.push((object, VTABLES + 0x40 * kind));
    }
    for i in 0..STUBS {
        out.push((VTABLES + 4 * i, VIRTUAL + 16 * i));
    }
    for body in [BODY_A, BODY_B] {
        out.extend([(body, SHAPE), (body + 4, MGR), (body + 8, XFORM)]);
    }
    for (offset, target) in [
        (0x18c, CREATE),
        (0x118c, STATIC),
        (0x218c, STATIC),
        (0x318c, STATIC),
    ] {
        // Both shape types are 1.
        out.push((DISPATCHER + offset + 4 * 33, target));
    }
    for (i, agent) in [AGENT, EMPTY, CHILD, EMPTY, AGENT, AGENT, EMPTY, CHILD]
        .into_iter()
        .enumerate()
    {
        out.push((ARRAY + 4 * i as u32, agent));
        out.push((LIST + 8 * i as u32, CHILD_SHAPE));
    }
    let contacts = s.count % 3;
    out.extend([
        (INPUT, DISPATCHER),
        (INPUT + 4, FILTER),
        (COLLECTOR + 4, 0),
        (OUT, CONTACT_ARRAY),
        (CONTACT_ARRAY, CONTACTS),
        (CONTACT_ARRAY + 4, contacts),
        (
            CONTACT_ARRAY + 8,
            0x8000_0000 | if s.full { contacts } else { 16 },
        ),
        (RMGR + 0x10, if s.allow { 0x1111 } else { 0x2222 }),
        (RMGR + 0x1c, if s.hit { BODY_A } else { 0 }),
        (RMGR + 0x24, SOLVER),
        (SOLVE + 0x28, MASS_A),
        (SOLVE + 0x2c, MASS_B),
        (CALLBACK, MASS_A),
        (CALLBACK + 4, MASS_B),
        (CALLBACK + 0x10, RHS),
        // The schema cursor: at the modifier's own slot or past it.
        (EXTRA, INPUT + if s.full { 96 } else { 200 }),
        (FS, 0x1234_5678),
        (0x0048_0118, HEAP),
        (0x0048_0154, STREAM),
        (0x0048_0158, if s.stream { STREAM + 0x400 } else { STREAM }),
        (0x0048_0770, 0x3333),
        (0x0048_0880, 0x4444),
        (0x0048_0990, 0x1111),
    ]);
    // `EXTRA` is the schema record for the builders and a collector elsewhere.
    if !matches!(entry, 0x0031_5620 | 0x0031_5740) {
        out.push((EXTRA, VTABLES + 0x40 * COLLECTORS));
    }
    out.extend(agent_fields(entry, n));
    out
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for port in PORTS {
        for scene in 0..SCENES.len() {
            out.push(base(port.entry, scene));
        }
        // Inexact results trap, naming the first instruction that rounds.
        out.push(Case {
            mxcsr: 0x0f80,
            ..base(port.entry, 0)
        });
    }
    for port in PORTS {
        for scene in [0, 4] {
            out.extend(UNMASKED.iter().map(|&(mxcsr, poison)| Case {
                mxcsr,
                poison,
                ..base(port.entry, scene)
            }));
        }
    }
    out
}

/// Each pointer the caller supplies, four bytes off and unmapped.
fn spoiled_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let spoil: [fn(u32) -> u32; 2] = [|v| v + 4, |_| 0xf000_0000];
    for port in PORTS {
        for spoil in spoil {
            let case = base(port.entry, 0);
            out.push(Case {
                ecx: spoil(case.ecx),
                ..case.clone()
            });
            for i in (0..5).filter(|&i| DATA.contains(&case.args[i])) {
                let mut c = case.clone();
                c.args[i] = spoil(c.args[i]);
                out.push(c);
            }
        }
    }
    out
}

/// What a callee sees.
type Seen = (u32, [u32; 8], u32, [u32; 4]);

fn seen(target: u32, c: &CpuAbi, mem: &dyn Words) -> Seen {
    (
        target,
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        c.eflags & c.eflags_defined,
        std::array::from_fn(|i| mem.r(c.esp.wrapping_add(4 * i as u32))),
    )
}

/// Match the runner's RW data and zero-filled RX pages. Flat RAM would
/// let the original follow a null pointer or overwrite a code page.
struct Mapped<'a>(&'a mut ir::interp::FlatMemory);

impl Mapped<'_> {
    fn data(addr: u32, len: usize) -> bool {
        [IMAGE, DATA]
            .iter()
            .any(|r| addr >= r.start && u64::from(addr) + len as u64 <= u64::from(r.end))
    }
}

impl Memory for Mapped<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        if Self::data(addr, buf.len()) {
            self.0.read(addr, buf)
        } else if CODE.iter().any(|&(start, len)| {
            addr >= start && u64::from(addr) + buf.len() as u64 <= u64::from(start + len)
        }) {
            buf.fill(0);
            Ok(())
        } else {
            Err(MemFault { addr, write: false })
        }
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        if Self::data(addr, data.len()) {
            self.0.write(addr, data)
        } else {
            Err(MemFault { addr, write: true })
        }
    }
}

/// The memory a stand-in writes, in either machine.
trait Words {
    fn r(&self, a: u32) -> u32;
    fn w(&mut self, a: u32, v: u32);
    fn set_b(&mut self, a: u32, v: u8) {
        let shift = 8 * (a & 3);
        let word = self.r(a & !3) & !(0xff << shift);
        self.w(a & !3, word | u32::from(v) << shift);
    }
}

impl Words for Guest {
    fn r(&self, a: u32) -> u32 {
        self.u32(a).unwrap_or(0)
    }
    fn w(&mut self, a: u32, v: u32) {
        if DATA.contains(&a) {
            self.set_u32(a, v).unwrap();
        }
    }
}

impl Words for ir::interp::FlatMemory {
    fn r(&self, a: u32) -> u32 {
        self.bytes
            .get(a as usize..a as usize + 4)
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    fn w(&mut self, a: u32, v: u32) {
        if DATA.contains(&a) {
            assert!(self.load(a, &v.to_le_bytes()));
        }
    }
}

/// The stand-in callees. Returns the argument bytes the call pops.
fn callee(target: u32, c: &mut CpuAbi, mem: &mut dyn Words, s: Scene, poison: u32) -> u32 {
    let args: [u32; 6] = std::array::from_fn(|i| mem.r(c.esp.wrapping_add(4 + 4 * i as u32)));
    let this = c.ecx;
    let float = |v: f32| if poison == 0 { v.to_bits() } else { poison };
    let mut eax = 2;
    let mut pop = EXTERNAL.iter().find(|x| x.0 == target).map_or(0, |x| x.1);
    if (VIRTUAL..VIRTUAL + 16 * STUBS).contains(&target) {
        let index = (target - VIRTUAL) / 16;
        let (kind, slot) = (index / 16, 4 * (index % 16));
        pop = match (kind, slot) {
            (SHAPES, 0x20) => 0x0c,
            (AGENTS, 0) | (MGRS, 8) | (COLLECTORS, 4) => 4,
            (AGENTS, 4 | 8 | 0x10) | (MGRS, 4) => 0x10,
            (AGENTS, 0x0c) => 0x14,
            (AGENTS, 0x1c) => 0x0c,
            (POOLS, 0x10) | (SOLVERS, 8) => 8,
            (POOLS, 0x14) => 0x0c,
            (FILTERS, 0) => 0x18,
            _ => 0,
        };
        match (kind, slot) {
            (SHAPES, 0x14) => eax = 1,
            (SHAPES, 0x28) => eax = s.count,
            // A ray cast: the answer, then the normal and fraction.
            (SHAPES, 0x20) => {
                mem.set_b(args[0], u8::from(s.hit));
                for (i, v) in [0.0, 0.6, 0.8, 0.0, 0.0, 0.5].into_iter().enumerate() {
                    mem.w(args[2].wrapping_add(4 * i as u32), float(v));
                }
                eax = args[0];
            }
            // Penetrations tell their collector.
            (AGENTS, 4) => mem.set_b(args[3].wrapping_add(4), u8::from(s.hit)),
            // A collision appends contacts.
            (AGENTS, 0x10) => {
                let array = mem.r(args[3]);
                let size = mem.r(array.wrapping_add(4));
                mem.w(array.wrapping_add(4), size + 1 + u32::from(s.hit));
            }
            (POOLS, 0x10) => eax = MADE,
            (MGRS, 4) => eax = if s.allow { 7 } else { 0xffff },
            (FILTERS, 0) => {
                let flip = s.mixed && args[5] & 1 == 1;
                mem.set_b(args[0], u8::from(s.allow ^ flip));
                eax = args[0];
            }
            _ => {}
        }
    } else {
        match target {
            CREATE => eax = MADE,
            // `setMul` and `setMulInverseMul` fill a transform.
            0x002d_a450 | 0x002d_a4d0 => {
                let rows = [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 0.8, 0.6, 0.0],
                    [0.0, -0.6, 0.8, 0.0],
                    [0.25, 0.5, 0.75, 1.0],
                ];
                for (i, v) in rows.into_iter().flatten().enumerate() {
                    mem.w(this.wrapping_add(4 * i as u32), float(v));
                }
            }
            0x002d_a610 | 0x002d_a6e0 => {
                for i in 0..4 {
                    let v = mem.r(args[1].wrapping_add(4 * i));
                    mem.w(this.wrapping_add(4 * i), v);
                }
            }
            // `hkArray` reserve and growth.
            0x002d_9160 => {
                mem.w(args[0], GROWN);
                mem.w(args[0].wrapping_add(8), 0x8000_0000 | args[1]);
            }
            0x002d_91d0 => mem.w(args[0].wrapping_add(8), 0x8000_0020),
            0x0030_1a40 => eax = EMPTY,
            0x001c_f380 => eax = if s.count == 0 { 0 } else { POINT },
            0x0032_0290 => eax = SCHEMA_OUT,
            0x0031_bd90 => mem.w(args[0].wrapping_add(8), 0x40),
            0x0031_c000 => eax = this,
            _ => {}
        }
    }
    c.eax = eax;
    c.ecx = 0xcccc;
    c.edx = 0xeeee;
    c.eflags = 0x246;
    pop
}

#[derive(Default)]
struct Ran {
    executed: BTreeSet<u32>,
    finished: usize,
    protection: usize,
    numeric: usize,
    other: usize,
}

/// Run each case through the ports and the lifted original, and compare.
fn compare(cases: &[Case]) -> Ran {
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.fixture_ram(DATA);
    let globals = IMAGE.start as usize..IMAGE.end as usize;
    let bytes = |a: u32, n: usize| image.xbe.bytes_at(a, n).ok();
    let externals: Vec<u32> = EXTERNAL
        .iter()
        .map(|x| x.0)
        .chain((0..STUBS).map(|i| VIRTUAL + 16 * i))
        .chain([CREATE, STATIC])
        .collect();
    let mut ran = Ran::default();
    for (n, case) in cases.iter().enumerate() {
        let label = format!(
            "case {n} {:#x} scene {} ecx {:#x} args {:x?} mxcsr {:#x} poison {:#x}",
            case.entry, case.scene, case.ecx, case.args, case.mxcsr, case.poison
        );
        let s = SCENES[case.scene];
        ram.bytes[globals.clone()].copy_from_slice(&image.ram.bytes[globals.clone()]);
        ram.bytes[DATA.start as usize..DATA.end as usize].fill(0);
        let stack = [(SP, HARNESS_EXIT)].into_iter().chain(
            case.args
                .iter()
                .enumerate()
                .map(|(i, &v)| (SP + 4 + 4 * i as u32, v)),
        );
        for (a, v) in world(case.entry, case.scene, case.poison)
            .into_iter()
            .chain(stack)
        {
            assert!(ram.load(a, &v.to_le_bytes()));
        }
        let mut mem = Guest::new();
        for &(start, len) in CODE {
            mem.map_zeroed(start, len, Permissions::RX).unwrap();
        }
        for range in [IMAGE, DATA] {
            mem.map_zeroed(range.start, range.end - range.start, Permissions::RW)
                .unwrap();
            mem.write_bytes(
                range.start,
                &ram.bytes[range.start as usize..range.end as usize],
                1,
            )
            .unwrap();
        }

        let mut dispatch = Dispatch::default();
        install(&mut dispatch, bytes, entries()).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<Seen>::new()));
        for &target in &externals {
            let calls = calls.clone();
            let poison = case.poison;
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut m = ctx.memory();
                calls.lock().unwrap().push(seen(target, c, &*m));
                let pop = callee(target, c, &mut *m, s, poison);
                m.ret(c, pop)
            });
        }

        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = CpuAbi {
            eip: case.entry,
            esp: SP,
            eax: 1,
            ecx: case.ecx,
            edx: 3,
            ebx: 4,
            ebp: 0x6666,
            esi: 5,
            edi: 6,
            fs_base: FS,
            eflags: 0x246,
            eflags_defined: 0x8d5,
            mxcsr: case.mxcsr,
            ..CpuAbi::default()
        };
        cpu.x87.control = 0x027f;
        cpu.x87.tag = 0xffff;
        for (i, register) in cpu.xmm.iter_mut().enumerate() {
            *register = [0x3f, i as u8, 0x80, 0x3f].repeat(4).try_into().unwrap();
        }

        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_calls = Vec::new();
        let mut steps = 0;
        // A fresh runtime's counter moves by its minimum step each read.
        let mut reads = 0;
        let ended = loop {
            steps += 1;
            assert!(steps < 200_000, "{label}: the original runs on");
            ran.executed.insert(oracle.eip);
            let at = oracle.eip as usize;
            if ram.bytes.get(at..at + 2) == Some(&[0x0f, 0x31]) {
                reads += 1;
                oracle.tsc = reads * runtime::tsc::TSC_MIN_STEP;
            }
            let flow = match lifted::code::step(&mut code, &mut oracle, &mut Mapped(&mut ram)) {
                Ok(flow) => flow,
                Err(error) => break Err(error),
            };
            let target = match flow {
                Flow::Return {
                    target: HARNESS_EXIT,
                } => break Ok(()),
                Flow::Call { target, .. } => target,
                _ => oracle.eip,
            };
            // A call inside the module runs on in the interpreter.
            if !externals.contains(&target) {
                continue;
            }
            let mut c = lifted::cpu::from_interp(&oracle);
            expected_calls.push(seen(target, &c, &ram));
            let back = ram.r(c.esp);
            let pop = callee(target, &mut c, &mut ram, s, case.poison);
            c.eip = back;
            c.esp = c.esp.wrapping_add(4 + pop);
            oracle = lifted::cpu::to_interp(&c);
            if back == HARNESS_EXIT {
                break Ok(());
            }
        };

        let result = Runner {
            max_transfers: 100_000,
        }
        .run(&mut cpu, &mut ctx, case.entry);
        let event = ctx.event(result.event_id);
        match ended {
            Ok(()) => {
                assert!(
                    matches!(event, Some(Event::HarnessExit)),
                    "{label}: {event:?}"
                );
                ran.finished += 1;
            }
            Err(StepError::Exit(Exit::Fault {
                pc,
                fault: fault @ (ir::Fault::GeneralProtection | ir::Fault::SimdException),
                ..
            })) => {
                let expected = if fault == ir::Fault::GeneralProtection {
                    ran.protection += 1;
                    GuestException::GeneralProtection
                } else {
                    ran.numeric += 1;
                    GuestException::SimdException
                };
                assert!(
                    matches!(event, Some(Event::GuestException {
                        pc: at,
                        saved_eip,
                        exception,
                        ..
                    }) if *at == pc && *saved_eip == pc && *exception == expected),
                    "{label}: {expected:?} at {pc:#x}, got {event:?}"
                );
            }
            Err(StepError::Exit(Exit::Memory { fault, .. })) => {
                let access = if fault.write {
                    runtime::guest::Access::Write
                } else {
                    runtime::guest::Access::Read
                };
                assert!(
                    matches!(event, Some(Event::MemoryFault { fault: got, .. })
                        if got.addr == fault.addr && got.access == access),
                    "{label}: {fault:?}, got {event:?}"
                );
                ran.other += 1;
            }
            Err(StepError::NoCode(pc)) => {
                assert!(
                    matches!(event, Some(Event::UnsupportedTarget { target, .. }) if *target == pc),
                    "{label}: missing target {pc:#x}, got {event:?}"
                );
                ran.other += 1;
            }
            Err(error) => panic!("{label}: {error}, got {event:?}"),
        }
        // Faulted or not, the state and every write up to there match.
        assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        for range in [IMAGE, DATA] {
            let mut after = vec![0; (range.end - range.start) as usize];
            rt.memory().read_bytes(range.start, &mut after, 1).unwrap();
            let original = &ram.bytes[range.start as usize..range.end as usize];
            if after.as_slice() != original {
                let i = after
                    .iter()
                    .zip(original)
                    .position(|(a, b)| a != b)
                    .unwrap();
                panic!("{label}: memory differs at {:#x}", range.start + i as u32);
            }
        }
    }
    eprintln!(
        "{} comparisons: {} returned, {} #GP, {} numeric, {} other faults",
        cases.len(),
        ran.finished,
        ran.protection,
        ran.numeric,
        ran.other
    );
    ran
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_shape_agent_method_matches_the_original() {
    let ran = compare(&cases());
    assert!(ran.finished > 0 && ran.numeric > 0);
    let missed: Vec<_> = PORTS
        .iter()
        .flat_map(|p| std::iter::once(&p.entry).chain(p.resumes))
        .filter(|pc| !ran.executed.contains(pc))
        .map(|pc| format!("{pc:#x}"))
        .collect();
    assert!(missed.is_empty(), "entries and resumes not run: {missed:?}");
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_shape_agent_method_faults_as_the_original_on_a_spoiled_pointer() {
    let ran = compare(&spoiled_cases());
    assert!(ran.protection > 0 && ran.other > 0);
}
