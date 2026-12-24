//! The island solve `0x0031c100` (`sim_havok::island`, the port
//! `HAVOK_ISLAND_SOLVE`) and the contact builder `0x0031f620`
//! (`sim_havok::jacobian::contact`) against the lifted original
//! (docs/engine/sim-havok/havok-step.md, "The island solve").
//!
//! Seeded islands are laid out in the image's RAM. The lifted entry runs to
//! its return, stepping into every callee; a constraint's `vt[+0x24]` is a
//! synthetic address the harness answers with `ret 8`, so the frame runs
//! with no rows. The model's writes must leave memory as the lifted entry
//! does outside the dead stack, the solver buffer and the LIFO block
//! included (the next island reads what a solve leaves there), and `eax`
//! must match; the frame-stage test, which has no solve, skips the buffer. Islands the
//! model does not cover must be declined with nothing written. Without the
//! image the tests return.
#![cfg(feature = "differential")]

use guest_layout::points;
use engine::sim_physics::{PHYSICS_PORTS, Port, supported};
use ir::interp::{Cpu, FlatMemory};
use lifted::Code;
use lifted::cpu::from_interp as abi_cpu;
use lifted::image::{Image, Rng};
use runtime::{Guest, guest::Permissions};
use sim_havok::contact_class;
use sim_havok::island_solve::{self as island, Args, Body, Fallback, Island, Layout};
use sim_havok::jacobian::{self, ContactArgs, Cursor, Fpu, Scratch};
use sim_havok::mem::{Journal, Words};
use sim_havok::motion::{self, Accumulator, SolverClass};
use sim_havok::motion_solve::{self, Solved};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
/// A constraint builder the harness answers: `ret 8`, nothing written.
const BUILD_STUB: u32 = 0x0060_0f00;
/// A contact manager's removal the harness answers: `ret 4`, the manager
/// and the ID appended to `REMOVE_LOG` (a count, then pairs).
const REMOVE_STUB: u32 = 0x0060_0f40;
const REMOVE_LOG: u32 = 0x0078_f000;
/// A contact manager's add the harness answers: `ret 0x10`, eax the word
/// at `ADD_NEXT` (then raised by one), the manager, the four arguments
/// and the contact's eight words appended to `ADD_LOG` (a count, then
/// thirteen words each).
const ADD_STUB: u32 = 0x0060_0f80;
const ADD_LOG: u32 = 0x0079_0000;
const ADD_NEXT: u32 = 0x0079_8000;
const BUFFER_OBJECT: u32 = 0x0060_0000;
const BUFFER: u32 = 0x0062_0000;
const BUFFER_BYTES: u32 = 0x8000;
const WORLD: u32 = 0x0061_0000;
const ISLAND: u32 = 0x0061_1000;
const ENTITIES: u32 = 0x0061_2000;
const CONSTRAINTS: u32 = 0x0061_2100;
const ENTITY: u32 = 0x0061_4000;
const MOTION: u32 = 0x0061_8000;
const CONSTRAINT: u32 = 0x0061_c000;
const VTABLES: u32 = 0x0061_e000;
const MONITOR_HEAD: u32 = 0x0048_0154;
const MONITOR_END: u32 = 0x0048_0158;

struct Flat<'a>(&'a FlatMemory);

impl Words for Flat<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn ram() -> Option<(&'static Image, FlatMemory)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    Some((image, ram))
}

fn original(image: &Image) -> lifted::Original {
    let mut code = image.original();
    let motions = SolverClass::ALL.into_iter().flat_map(|c| <[u32; 2]>::from(c.slots()));
    let joints = sim_havok::joint::Joint::ALL.into_iter().map(|j| j.build_address());
    let calls = [contact_class::SCALED_BUILD, contact_class::DRIVEN_BUILD, contact_class::CALL_SCALE, contact_class::CALL_RESTORE, contact_class::CALL_OFFSET];
    for f in [0x31c100, 0x31c940, 0x31bdf0, 0x31f620].into_iter().chain(motions).chain(joints).chain(calls) {
        code.prime(f);
    }
    code
}

/// Run the lifted original from `cpu.eip` until it returns to `EXIT`.
/// A call to `BUILD_STUB` is answered as `ret 8`, one to `REMOVE_STUB`
/// as `ret 4`.
fn run(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        if cpu.eip == BUILD_STUB {
            let sp = cpu.gpr[4];
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 12;
            continue;
        }
        if cpu.eip == REMOVE_STUB {
            let sp = cpu.gpr[4];
            let n = mem.read_u32(REMOVE_LOG).unwrap();
            word(mem, REMOVE_LOG + 4 + 8 * n, cpu.gpr[1]);
            word(mem, REMOVE_LOG + 8 + 8 * n, mem.read_u32(sp + 4).unwrap());
            word(mem, REMOVE_LOG, n + 1);
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 8;
            continue;
        }
        if cpu.eip == ADD_STUB {
            let sp = cpu.gpr[4];
            let n = mem.read_u32(ADD_LOG).unwrap();
            let args: [u32; 4] = std::array::from_fn(|i| mem.read_u32(sp + 4 + 4 * i as u32).unwrap());
            let contact: [u32; 8] = std::array::from_fn(|i| mem.read_u32(args[3] + 4 * i as u32).unwrap());
            let at = ADD_LOG + 4 + 52 * n;
            for (k, v) in std::iter::once(cpu.gpr[1]).chain(args).chain(contact).enumerate() {
                word(mem, at + 4 * k as u32, v);
            }
            word(mem, ADD_LOG, n + 1);
            let id = mem.read_u32(ADD_NEXT).unwrap();
            word(mem, ADD_NEXT, id.wrapping_add(1));
            cpu.gpr[0] = id;
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 20;
            continue;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

fn random_bytes(r: &mut Rng, m: &mut FlatMemory, at: u32, len: u32) {
    for i in (0..len).step_by(4) {
        word(m, at + i, r.u32());
    }
}

fn lanes(v: u128) -> [u32; 4] {
    std::array::from_fn(|i| (v >> (32 * i)) as u32)
}

fn vector(m: &FlatMemory, at: u32) -> u128 {
    (0..4).fold(0, |v, i| v | u128::from(m.read_u32(at + 4 * i).unwrap()) << (32 * i))
}

/// The bytes a builder leaves at `at`: kind, flag, vectors; the rest as
/// they were.
fn lay(m: &mut FlatMemory, at: u32, a: &Accumulator) {
    m.bytes[at as usize] = motion::ACCUMULATOR_KIND;
    if let Some(flag) = a.flag {
        m.bytes[(at + 0xc) as usize] = flag;
    }
    for (i, v) in a.vectors.iter().enumerate() {
        for (k, w) in lanes(*v).into_iter().enumerate() {
            word(m, at + 0x10 + 0x10 * i as u32 + 4 * k as u32, w);
        }
    }
}

#[test]
fn the_fixed_and_keyframed_accumulators_match_the_lifted_builders() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for seed in 0..64u64 {
        let mut r = Rng(0xacc0_0000 + seed);
        let keyframed = seed & 1 == 1;
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, MOTION, 0x110);
        random_bytes(&mut r, &mut mem, BUFFER, 0x100);
        let mut expected = mem.clone();
        let target = if keyframed { motion::KEYFRAMED_ACCUMULATE } else { motion::FIXED_ACCUMULATE };
        let a = if keyframed {
            motion::keyframed_accumulator(vector(&mem, MOTION + 0x40), vector(&mem, MOTION + 0x50), vector(&mem, MOTION + 0x70))
        } else {
            motion::fixed_accumulator()
        };
        lay(&mut expected, BUFFER + 0x80, &a);
        for (i, v) in [EXIT, WORLD + 0x150, WORLD + 0xe0, BUFFER + 0x80].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
            word(&mut expected, STACK + 4 * i as u32, v);
        }
        let mut cpu = Cpu { gpr: [0, MOTION, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: target, ..Cpu::default() };
        run(&mut code, &mut cpu, &mut mem);
        let after = abi_cpu(&cpu);
        assert_eq!(after.eax, BUFFER + 0x100, "seed {seed}: the next accumulator");
        assert_eq!(after.esp, STACK + 16, "seed {seed}: ret 0xc");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        // The dead stack is not modelled.
        mem.bytes[(STACK - 0x100) as usize..STACK as usize].fill(0);
        expected.bytes[(STACK - 0x100) as usize..STACK as usize].fill(0);
        let first = mem.bytes.iter().zip(&expected.bytes).position(|(a, b)| a != b);
        assert_eq!(first, None, "seed {seed}: first different byte");
    }
}

/// A seeded island of `entities` fixed bodies and `constraints`
/// constraints whose builder is `build`. Entity `entities` is outside the
/// island (the level), with a stale accumulator offset.
fn island(r: &mut Rng, m: &mut FlatMemory, entities: u32, constraints: u32, build: u32, buffer: u32) -> Args {
    word(m, island::SOLVER_BUFFER, BUFFER_OBJECT);
    word(m, BUFFER_OBJECT + island::BUFFER_BASE, BUFFER);
    word(m, BUFFER_OBJECT + island::BUFFER_SIZE, buffer);
    word(m, BUFFER_OBJECT + island::BUFFER_BUSY, 0);
    m.bytes[island::TABLES_READY as usize] = 1;
    word(m, MONITOR_END, 0x0060_0800);
    word(m, MONITOR_HEAD, 0x0060_0800);
    for (off, v) in [(0x08u32, 0), (0x0c, 0), (0x10, 0), (0x14, 0x80 * entities), (0x18, 0)] {
        word(m, ISLAND + off, v);
    }
    let fixed = VTABLES;
    word(m, fixed + island::MOTION_ACCUMULATE_SLOT, motion::FIXED_ACCUMULATE);
    word(m, fixed + island::MOTION_EXPORT_SLOT, motion::FIXED_EXPORT);
    let builder = VTABLES + 0x100;
    word(m, builder + island::CONSTRAINT_BUILD_SLOT, build);
    for i in 0..=entities {
        let (entity, motion) = (ENTITY + 0x100 * i, MOTION + 0x200 * i);
        word(m, entity + island::ENTITY_MOTION, motion);
        word(m, motion, fixed);
        // Some offsets already hold the value the entry stores.
        let stale = if r.u32() % 3 == 0 { 0x80 * (i + 1) } else { 0x80 * r.below(entities + 2) };
        word(m, motion + island::MOTION_ACCUMULATOR, stale);
        if i < entities {
            word(m, ENTITIES + 4 * i, entity);
        }
    }
    for i in 0..constraints {
        let c = CONSTRAINT + 0x100 * i;
        word(m, CONSTRAINTS + 4 * i, c);
        word(m, c, builder);
        let a = r.below(entities);
        let b = r.below(entities + 1);
        word(m, c + island::CONSTRAINT_ENTITY_A, ENTITY + 0x100 * a);
        word(m, c + island::CONSTRAINT_ENTITY_B, ENTITY + 0x100 * b);
    }
    // The solver's parameters: no iterations, unit scales.
    for off in (0..0x40).step_by(4) {
        word(m, WORLD + 0x160 + off, 1.0f32.to_bits());
    }
    word(m, WORLD + 0x160 + 0x1c, 0);
    Args {
        step: WORLD + 0x150,
        info: WORLD + 0x160,
        pairs: WORLD + 0x190,
        gravity: WORLD + 0xe0,
        island: ISLAND,
        entities: ENTITIES,
        entity_count: entities,
        constraints: CONSTRAINTS,
        constraint_count: constraints,
    }
}

fn push_args(m: &mut FlatMemory, a: &Args) {
    let words = [EXIT, a.step, a.info, a.pairs, a.gravity, a.island, a.entities, a.entity_count, a.constraints, a.constraint_count];
    for (i, v) in words.into_iter().enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

#[test]
fn the_frame_writes_match_the_lifted_entry() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for seed in 0..48u64 {
        let mut r = Rng(0x31c1_0000 + seed);
        let (entities, constraints) = (1 + r.below(4), 1 + r.below(3));
        let mut mem = base.clone();
        let args = island(&mut r, &mut mem, entities, constraints, BUILD_STUB, BUFFER_BYTES);
        push_args(&mut mem, &args);
        // The model's stages, from the same bytes.
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        assert_eq!(Args::read(&j, STACK), Some(args));
        let layout = Layout::read(&j, ISLAND, BUFFER, BUFFER_BYTES).unwrap();
        assert!(layout.fits());
        let model = Island {
            buffer: BUFFER_OBJECT,
            layout,
            bodies: (0..entities)
                .map(|i| Body { motion: MOTION + 0x200 * i, class: SolverClass::Fixed })
                .collect(),
            constraints: vec![],
        };
        island::place_accumulators(&mut j, &model).unwrap();
        for i in 0..constraints {
            island::pair(&mut j, &args, BUFFER, CONSTRAINT + 0x100 * i).unwrap();
        }
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: 0x31c100, ..Cpu::default() };
        run(&mut code, &mut cpu, &mut mem);
        let after = abi_cpu(&cpu);
        assert_eq!(after.eax, 0, "seed {seed}: no LIFO block, eax 0");
        assert_eq!(after.esp, STACK + 4, "seed {seed}: cdecl");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        // Scratch: the solver buffer and the dead stack.
        for m in [&mut mem, &mut expected] {
            m.bytes[BUFFER as usize..(BUFFER + BUFFER_BYTES) as usize].fill(0);
            m.bytes[(STACK - 0x1000) as usize..STACK as usize].fill(0);
        }
        let first = mem.bytes.iter().zip(&expected.bytes).position(|(a, b)| a != b);
        assert_eq!(first.map(|f| format!("{f:#x}")), None, "seed {seed}: first different byte");
    }
}

fn port() -> &'static Port {
    PHYSICS_PORTS.iter().find(|p| p.point.base == points::HAVOK_ISLAND_SOLVE.base).unwrap()
}

fn guest(m: &FlatMemory) -> Guest {
    let mut g = Guest::new();
    g.map_zeroed(0, RAM as u32, Permissions::RW).unwrap();
    g.write_bytes(0, &m.bytes, 1).unwrap();
    g
}

/// An unported builder and an island past the buffer whose LIFO block
/// would come through an uncovered `vt[+0x24]`: the port declines, writes
/// nothing and counts why.
#[test]
fn islands_the_model_does_not_cover_are_declined_and_counted() {
    let Some((_, base)) = ram() else { return };
    for (build, buffer, reason) in [
        (BUILD_STUB, BUFFER_BYTES, Fallback::Constraint),
        (sim_havok::jacobian::CONTACT_BUILD, 0x100, Fallback::Overflow),
    ] {
        let mut r = Rng(0xfa11_0000 + u64::from(buffer));
        let mut mem = base.clone();
        let args = island(&mut r, &mut mem, 3, 2, build, buffer);
        seed_lifo(&mut mem, 0);
        push_args(&mut mem, &args);
        let g = guest(&mem);
        let cpu = runtime::CpuAbi { esp: STACK, ..runtime::CpuAbi::default() };
        let index = Fallback::ALL.iter().position(|f| *f == reason).unwrap();
        let before = island::fallbacks().0[index].1;
        assert!(!supported(port(), &cpu, &g), "{reason:?}");
        assert!(island::fallbacks().0[index].1 > before, "{reason:?} counted");
        let start = g.mappings()[0].physical_start as usize;
        assert!(g.physical_ram()[start..start + RAM] == mem.bytes[..], "{reason:?}: nothing written");
    }
}

// ---- the contact builder `0x0031f620` and contact islands -----------------

const POINTS: u32 = 0x0061_5000;
const PROPS: u32 = 0x0061_6000;
const CURSOR: u32 = 0x0061_7000;

fn float(r: &mut Rng, lo: f32, hi: f32) -> f32 {
    lo + (r.u32() >> 8) as f32 / (1u32 << 24) as f32 * (hi - lo)
}

fn bits(r: &mut Rng, lo: f32, hi: f32) -> u32 {
    float(r, lo, hi).to_bits()
}

fn put_lanes(m: &mut FlatMemory, at: u32, lanes: [f32; 4]) {
    for (i, v) in lanes.into_iter().enumerate() {
        word(m, at + 4 * i as u32, v.to_bits());
    }
}

/// The float state of a seed: each MXCSR rounding mode, each x87
/// rounding mode at 53-bit precision.
fn fpu(seed: u64) -> Fpu {
    Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f | (((seed / 4) % 4) as u16) << 10 }
}

/// One contact constraint at `c` with `n` points: the points, their
/// properties and the friction block, shaped to reach each branch of the
/// builder (parallel, cancelling and vanishing normals; a first tangent
/// along the normal; the twist radius flag; pairs of points).
fn contact(r: &mut Rng, m: &mut FlatMemory, c: u32, points: u32, props: u32, n: u32) {
    word(m, c + jacobian::CONTACT_POINTS, points);
    word(m, c + jacobian::CONTACT_COUNT, n);
    word(m, c + jacobian::CONTACT_PROPERTIES, props);
    let shape = r.below(5);
    let unit = {
        let v = [float(r, -1.0, 1.0), float(r, -1.0, 1.0), float(r, -1.0, 1.0)];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-3);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let no_impulse = r.below(8) == 0;
    let mut paired = false;
    for i in 0..n {
        let p = points + 0x20 * i;
        let pos = [float(r, -2.0, 2.0), float(r, -2.0, 2.0), float(r, -2.0, 2.0), float(r, -0.2, 0.1)];
        let normal = match shape {
            0 => [float(r, -1.0, 1.0), float(r, -1.0, 1.0), float(r, -1.0, 1.0), float(r, -0.2, 0.1)],
            1 => [unit[0], unit[1], unit[2], 0.0],
            2 => {
                let s = if i % 2 == 0 { 1.0 } else { -1.0 };
                [s * unit[0], s * unit[1], s * unit[2], 0.0]
            }
            3 => [unit[0] * 1e-3, unit[1] * 1e-3, unit[2] * 1e-3, 0.0],
            _ => [unit[0] + float(r, -0.05, 0.05), unit[1], unit[2], 0.0],
        };
        put_lanes(m, p, pos);
        put_lanes(m, p + 0x10, normal);
        let q = props + jacobian::PROPERTY_BYTES * i;
        let impulse = if no_impulse { 0.0 } else { float(r, 0.0, 3.0) };
        for (off, v) in [(0, impulse), (4, float(r, -0.5, 0.5)), (8, float(r, 0.0, 1.0)), (0x0c, float(r, -1.0, 1.0)), (0x10, float(r, -1.0, 1.0)), (0x14, float(r, -0.1, 0.0))] {
            word(m, q + off, v.to_bits());
        }
        let pair = i > 0 && !paired && r.below(3) == 0;
        paired = pair;
        word(m, q + 0x18, r.u32() & 0xffff_0000 | u32::from(pair));
    }
    let f = c + jacobian::CONTACT_FRICTION;
    let measure = if r.below(2) == 0 { jacobian::FRICTION_MEASURE } else { 0 };
    word(m, f, r.u32() & !jacobian::FRICTION_MEASURE | measure);
    for off in [4, 0x0c, 0x14] {
        word(m, f + off, bits(r, -1.0, 1.0));
    }
    for off in [8, 0x10, 0x18] {
        word(m, f + off, bits(r, -0.5, 0.5));
    }
    word(m, f + jacobian::FRICTION_RADIUS, bits(r, 0.0, 0.3));
    let u = match r.below(4) {
        0 => [unit[0], unit[1], unit[2], 0.0],
        1 => [0.0; 4],
        _ => [float(r, -1.0, 1.0), float(r, -1.0, 1.0), float(r, -1.0, 1.0), float(r, -1.0, 1.0)],
    };
    put_lanes(m, f + jacobian::FRICTION_U, u);
    put_lanes(m, f + jacobian::FRICTION_V, [float(r, -1.0, 1.0); 4]);
}

/// The pair words past the two accumulators: the right-hand-side scale,
/// the recovery cap, the pair coupling scale and the friction scale.
fn pair_scales(r: &mut Rng, m: &mut FlatMemory, pairs: u32) {
    for (off, (lo, hi)) in [(0x0c, (0.2, 1.0)), (0x10, (0.0, 0.05)), (0x18, (0.5, 1.0)), (0x1c, (0.0, 1.0))] {
        word(m, pairs + off, bits(r, lo, hi));
    }
}

fn run_cpu(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, fpu: Fpu) -> runtime::CpuAbi {
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip, ..Cpu::default() };
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87.control = fpu.control;
    run(code, &mut cpu, mem);
    abi_cpu(&cpu)
}

/// The first byte where `a` (the lifted run) and `b` (the model) differ,
/// with the aligned word on each side.
pub(super) fn first_difference(a: &FlatMemory, b: &FlatMemory) -> Option<String> {
    assert_eq!(a.bytes.len(), b.bytes.len());
    if a.bytes == b.bytes {
        return None;
    }
    a.bytes.iter().zip(&b.bytes).position(|(x, y)| x != y).map(|f| {
        let at = f as u32 & !3;
        format!("{f:#x} (word {at:#x}: lifted {:08x?}, model {:08x?})", a.read_u32(at), b.read_u32(at))
    })
}

/// Seeded accumulators, points, properties and friction blocks: the
/// model's rows, schemas, cursor and persistent words equal the lifted
/// builder's, word for word, under every rounding mode.
#[test]
fn the_contact_builder_matches_the_lifted_builder() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    let (mut built, mut declined) = (0, 0);
    for seed in 0..600u64 {
        let mut r = Rng(0x31f6_0000 + seed);
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, BUFFER, 0x800);
        // Two accumulators after the leading one; sometimes one body twice.
        let (acc_a, acc_b) = match r.below(6) {
            0 => (BUFFER + 0x80, BUFFER + 0x80),
            1 => (BUFFER + 0x80, BUFFER),
            _ => (BUFFER + 0x80, BUFFER + 0x100),
        };
        for acc in [BUFFER, BUFFER + 0x80, BUFFER + 0x100] {
            mem.bytes[(acc + 0x0c) as usize] = if r.below(2) == 0 { 0 } else { r.u32() as u8 | 1 };
            put_lanes(&mut mem, acc + 0x30, [float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 1.0)]);
            for v in [0x40, 0x50, 0x60, 0x70] {
                put_lanes(&mut mem, acc + v, [float(&mut r, -2.0, 2.0), float(&mut r, -1.0, 1.0), float(&mut r, -1.0, 1.0), float(&mut r, -1.0, 1.0)]);
            }
        }
        let n = if r.below(10) == 0 { 0 } else { 1 + r.below(6) };
        let c = CONSTRAINT;
        contact(&mut r, &mut mem, c, POINTS, PROPS, n);
        let pairs = WORLD + 0x190;
        word(&mut mem, pairs, acc_a);
        word(&mut mem, pairs + 4, acc_b);
        pair_scales(&mut r, &mut mem, pairs);
        let (rows, schemas) = (BUFFER + 0x1000, BUFFER + 0x4000);
        word(&mut mem, CURSOR, rows);
        word(&mut mem, CURSOR + 4, schemas);
        let f = c + jacobian::CONTACT_FRICTION;
        for (i, v) in [EXIT, POINTS, n, PROPS, f, pairs, CURSOR].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
        }
        let fpu = fpu(seed);

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let mut s = Scratch::new(BUFFER, BUFFER + BUFFER_BYTES).unwrap();
        for at in (BUFFER..BUFFER + 0x180).step_by(4) {
            s.put(at, before.read_u32(at).unwrap()).unwrap();
        }
        let mut cursor = Cursor { rows, schemas, limit: u32::MAX, overflow: 0 };
        let args = ContactArgs { points: POINTS, count: n, properties: PROPS, friction: f, pairs };
        if let Err(reason) = jacobian::contact(&mut j, &mut s, fpu, &args, &mut cursor) {
            assert!(matches!(reason, Fallback::Constraint | Fallback::Float), "seed {seed}: {reason:?}");
            declined += 1;
            continue;
        }
        built += 1;
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        let after = run_cpu(&mut code, &mut mem, 0x31f620, fpu);
        assert_eq!(after.esp, STACK + 4, "seed {seed}: cdecl");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        assert_eq!((mem.read_u32(CURSOR), mem.read_u32(CURSOR + 4)), (Some(cursor.rows), Some(cursor.schemas)), "seed {seed}: cursor");
        word(&mut expected, CURSOR, cursor.rows);
        word(&mut expected, CURSOR + 4, cursor.schemas);
        for (from, to) in [(rows, cursor.rows), (schemas, cursor.schemas)] {
            for at in (from..to).step_by(4) {
                assert_eq!(mem.read_u32(at), s.get(at), "seed {seed} (n {n}): buffer word {at:#x}");
            }
        }
        for m in [&mut mem, &mut expected] {
            m.bytes[BUFFER as usize..(BUFFER + BUFFER_BYTES) as usize].fill(0);
            m.bytes[(STACK - 0x1000) as usize..STACK as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} (n {n}): first different byte");
    }
    assert!(declined * 8 <= built, "the builder declined {declined} of {} seeds", built + declined);
}

/// Islands of fixed bodies joined by contact constraints, run whole: the
/// builder, the schema solve over one to three iterations and its
/// write-back pass, the exports and the busy byte. Memory outside the dead
/// stack, the solver buffer included, equals the lifted entry's.
#[test]
fn contact_islands_match_the_lifted_entry() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    let (mut solved, mut declined) = (0, 0);
    for seed in 0..160u64 {
        let mut r = Rng(0x31c9_0000 + seed);
        let (entities, constraints) = (1 + r.below(3), 1 + r.below(3));
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, BUFFER, 0x400);
        let args = island(&mut r, &mut mem, entities, constraints, jacobian::CONTACT_BUILD, BUFFER_BYTES);
        let (mut rows, mut schemas, mut impulses, mut widest) = (0, 0, 0, 0);
        for i in 0..constraints {
            let n = r.below(5);
            contact(&mut r, &mut mem, CONSTRAINT + 0x100 * i, POINTS + 0x100 * i, PROPS + 0x100 * i, n);
            rows += 0x30 * n + 0x80;
            schemas += 0x30 + 4 * n;
            impulses += n + 3;
            widest = widest.max(0x30 * n + 0x80);
        }
        for (off, v) in [(0x08u32, widest), (0x0c, rows), (0x10, schemas), (0x18, impulses)] {
            word(&mut mem, ISLAND + off, v);
        }
        pair_scales(&mut r, &mut mem, args.pairs);
        let info = args.info;
        for (off, (lo, hi)) in [(4, (0.5, 1.5)), (8, (0.05, 1.0)), (0x0c, (0.1, 1.0)), (0x10, (0.5, 1.5))] {
            word(&mut mem, info + off, bits(&mut r, lo, hi));
        }
        word(&mut mem, info + 0x1c, r.below(4));
        push_args(&mut mem, &args);
        let fpu = fpu(seed);

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let eax = match island::solve(&mut j, &args, fpu) {
            Ok(eax) => eax,
            Err(reason) => {
                assert!(!matches!(reason, Fallback::Motion | Fallback::Tables), "seed {seed}: {reason:?}");
                declined += 1;
                continue;
            }
        };
        solved += 1;
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        let after = run_cpu(&mut code, &mut mem, 0x31c100, fpu);
        assert_eq!(after.eax, eax, "seed {seed}: eax");
        assert_eq!(after.esp, STACK + 4, "seed {seed}: cdecl");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - 0x1000) as usize..STACK as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed}: first different byte");
    }
    // A constraint on the level whose stale offset points past the
    // island's accumulators declines; the rest solve.
    assert!(declined <= solved, "{declined} of {} islands declined", solved + declined);
}

/// The port answers a contact island between two bodies of the island.
#[test]
fn the_port_solves_a_contact_island() {
    let Some((_, base)) = ram() else { return };
    let mut mem = base.clone();
    let mut r = Rng(0xc0_47ac);
    let args = island(&mut r, &mut mem, 2, 1, jacobian::CONTACT_BUILD, BUFFER_BYTES);
    // Both sides in the island, so no stale offset is read.
    word(&mut mem, CONSTRAINT + island::CONSTRAINT_ENTITY_A, ENTITY);
    word(&mut mem, CONSTRAINT + island::CONSTRAINT_ENTITY_B, ENTITY + 0x100);
    contact(&mut r, &mut mem, CONSTRAINT, POINTS, PROPS, 3);
    for (off, v) in [(0x08u32, 0x110), (0x0c, 0x110), (0x10, 0x3c), (0x18, 6)] {
        word(&mut mem, ISLAND + off, v);
    }
    pair_scales(&mut r, &mut mem, args.pairs);
    word(&mut mem, args.info + 0x1c, 2);
    push_args(&mut mem, &args);
    let g = guest(&mem);
    let mut cpu = runtime::CpuAbi { esp: STACK, mxcsr: 0x1f80, ..runtime::CpuAbi::default() };
    cpu.x87.control = 0x027f;
    assert!(supported(port(), &cpu, &g));
}

// ---- the mass-scaled and the driven contact `vt[+0x24]` ---------------------

const SUBCLASS_PROPERTIES: u32 = 0x0061_9000;
const SUBCLASS_VELOCITIES: u32 = 0x0061_a000;

/// The constraint's two factors, and each entity's property array: some
/// with the `0x2003` key the driven contact reads (the vector it points
/// at random), some without, some empty.
fn seed_subclass(r: &mut Rng, m: &mut FlatMemory, c: u32, entities: u32) {
    word(m, c + 0x40, bits(r, 0.0, 2.0));
    word(m, c + 0x44, bits(r, -1.0, 2.0));
    for i in 0..=entities {
        let (entity, array, vector) = (ENTITY + 0x100 * i, SUBCLASS_PROPERTIES + 0x40 * i, SUBCLASS_VELOCITIES + 0x20 * i);
        let count = r.below(4);
        word(m, entity + 0x30, array);
        word(m, entity + 0x34, count);
        let keyed = if r.below(4) == 0 { count } else { r.below(count.max(1)) };
        for k in 0..count {
            word(m, array + 8 * k, if k == keyed { 0x2003 } else { 0x2004 + k });
            word(m, array + 8 * k + 4, vector);
        }
        put_lanes(m, vector, [float(r, -2.0, 2.0), float(r, -2.0, 2.0), float(r, -2.0, 2.0), float(r, -1.0, 1.0)]);
    }
}

/// The two subclasses' `vt[+0x24]`: the zero-output header, call records,
/// scaled masses and rows equal the lifted builders', word for word, under
/// every rounding mode, and nothing outside the buffer differs.
#[test]
fn the_contact_subclass_builders_match_the_lifted_builders() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    let (mut built, mut declined, mut records) = (0, 0, 0);
    for seed in 0..600u64 {
        let build = [contact_class::SCALED_BUILD, contact_class::DRIVEN_BUILD][seed as usize % 2];
        let mut r = Rng(0x5ca1_0000 + seed);
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, BUFFER, 0x800);
        let (acc_a, acc_b) = match r.below(6) {
            0 => (BUFFER + 0x80, BUFFER + 0x80),
            1 => (BUFFER + 0x80, BUFFER),
            _ => (BUFFER + 0x80, BUFFER + 0x100),
        };
        for acc in [BUFFER, BUFFER + 0x80, BUFFER + 0x100] {
            mem.bytes[(acc + 0x0c) as usize] = if r.below(2) == 0 { 0 } else { r.u32() as u8 | 1 };
            put_lanes(&mut mem, acc + 0x30, [float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 1.0)]);
            for v in [0x40, 0x50, 0x60, 0x70] {
                put_lanes(&mut mem, acc + v, [float(&mut r, -2.0, 2.0), float(&mut r, -1.0, 1.0), float(&mut r, -1.0, 1.0), float(&mut r, -1.0, 1.0)]);
            }
        }
        let n = if r.below(10) == 0 { 0 } else { 1 + r.below(6) };
        let c = CONSTRAINT;
        contact(&mut r, &mut mem, c, POINTS, PROPS, n);
        word(&mut mem, c + island::CONSTRAINT_ENTITY_A, ENTITY);
        word(&mut mem, c + island::CONSTRAINT_ENTITY_B, ENTITY + 0x100);
        seed_subclass(&mut r, &mut mem, c, 1);
        let pairs = WORLD + 0x190;
        word(&mut mem, pairs, acc_a);
        word(&mut mem, pairs + 4, acc_b);
        pair_scales(&mut r, &mut mem, pairs);
        let (rows, schemas) = (BUFFER + 0x1000, BUFFER + 0x4000);
        word(&mut mem, CURSOR, rows);
        word(&mut mem, CURSOR + 4, schemas);
        let fpu = fpu(seed);

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let mut s = Scratch::new(BUFFER, BUFFER + BUFFER_BYTES).unwrap();
        for at in (BUFFER..BUFFER + 0x180).step_by(4) {
            s.put(at, before.read_u32(at).unwrap()).unwrap();
        }
        let mut cursor = Cursor { rows, schemas, limit: u32::MAX, overflow: 0 };
        let class = jacobian::Class::of(build).unwrap();
        if let Err(reason) = class.build(&mut j, &mut s, fpu, c, pairs, &mut cursor) {
            assert!(matches!(reason, Fallback::Constraint | Fallback::Float), "seed {seed}: {reason:?}");
            declined += 1;
            continue;
        }
        built += 1;
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        for (i, v) in [EXIT, pairs, CURSOR].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
            word(&mut expected, STACK + 4 * i as u32, v);
        }
        let mut cpu = Cpu { gpr: [0, c, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: build, ..Cpu::default() };
        cpu.mxcsr = fpu.mxcsr;
        cpu.x87.control = fpu.control;
        run(&mut code, &mut cpu, &mut mem);
        let after = abi_cpu(&cpu);
        assert_eq!(after.esp, STACK + 12, "seed {seed} {build:#x}: ret 8");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        assert_eq!((mem.read_u32(CURSOR), mem.read_u32(CURSOR + 4)), (Some(cursor.rows), Some(cursor.schemas)), "seed {seed} {build:#x}: cursor");
        // The driven contact writes a record only past the contact's own rows.
        records += u32::from(build == contact_class::DRIVEN_BUILD && cursor.schemas > schemas + 0x18 + 4 * n);
        for (from, to) in [(rows, cursor.rows), (schemas, cursor.schemas)] {
            for at in (from..to).step_by(4) {
                assert_eq!(mem.read_u32(at), s.get(at), "seed {seed} {build:#x} (n {n}): buffer word {at:#x}");
            }
        }
        word(&mut expected, CURSOR, cursor.rows);
        word(&mut expected, CURSOR + 4, cursor.schemas);
        // The masses the scaled build put back are the buffer's again.
        for at in (BUFFER..BUFFER + 0x180).step_by(4) {
            if let Some(w) = s.get(at) {
                word(&mut expected, at, w);
            }
        }
        // The driven build keeps the cursor's start in its second argument slot (`[esp+0x1c]`), dead
        // stack once it returns.
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - 0x1000) as usize..(STACK + 0x10) as usize].fill(0);
            m.bytes[(BUFFER + 0x1000) as usize..(BUFFER + BUFFER_BYTES) as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} {build:#x} (n {n}): first different byte");
    }
    assert!(declined * 8 <= built, "the builders declined {declined} of {} seeds", built + declined);
    assert!(records > 0, "no driven contact wrote its record");
}

/// Islands of contacts of every class, run whole: the call records are
/// run by the solve once per iteration, in stream order, and the
/// write-back, the exports and the buffer equal the lifted entry's.
#[test]
fn contact_subclass_islands_match_the_lifted_entry() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    let (mut solved, mut declined) = (0, 0);
    let builds = [jacobian::CONTACT_BUILD, contact_class::SCALED_BUILD, contact_class::DRIVEN_BUILD];
    for seed in 0..240u64 {
        let mut r = Rng(0x5ca2_0000 + seed);
        let (entities, constraints) = (1 + r.below(3), 1 + r.below(3));
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, BUFFER, 0x400);
        let args = island(&mut r, &mut mem, entities, constraints, jacobian::CONTACT_BUILD, BUFFER_BYTES);
        let (mut rows, mut schemas, mut impulses, mut widest) = (0, 0, 0, 0);
        for i in 0..constraints {
            let k = r.below(3);
            let c = CONSTRAINT + 0x100 * i;
            let vt = VTABLES + 0x300 + 0x40 * k;
            word(&mut mem, vt + island::CONSTRAINT_BUILD_SLOT, builds[k as usize]);
            word(&mut mem, c, vt);
            let n = r.below(5);
            contact(&mut r, &mut mem, c, POINTS + 0x100 * i, PROPS + 0x100 * i, n);
            seed_subclass(&mut r, &mut mem, c, entities);
            rows += 0x30 * n + 0x80;
            schemas += 0x30 + 4 * n + [0, 0x88, 0x28][k as usize];
            impulses += n + 3;
            widest = widest.max(0x30 * n + 0x80);
        }
        for (off, v) in [(0x08u32, widest), (0x0c, rows), (0x10, schemas), (0x18, impulses)] {
            word(&mut mem, ISLAND + off, v);
        }
        pair_scales(&mut r, &mut mem, args.pairs);
        let info = args.info;
        for (off, (lo, hi)) in [(4, (0.5, 1.5)), (8, (0.05, 1.0)), (0x0c, (0.1, 1.0)), (0x10, (0.5, 1.5))] {
            word(&mut mem, info + off, bits(&mut r, lo, hi));
        }
        word(&mut mem, info + 0x1c, 1 + r.below(3));
        push_args(&mut mem, &args);
        let fpu = fpu(seed);

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let eax = match island::solve(&mut j, &args, fpu) {
            Ok(eax) => eax,
            Err(reason) => {
                assert!(!matches!(reason, Fallback::Motion | Fallback::Tables), "seed {seed}: {reason:?}");
                declined += 1;
                continue;
            }
        };
        solved += 1;
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        let after = run_cpu(&mut code, &mut mem, 0x31c100, fpu);
        assert_eq!(after.eax, eax, "seed {seed}: eax");
        assert_eq!(after.esp, STACK + 4, "seed {seed}: cdecl");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - 0x1000) as usize..STACK as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed}: first different byte");
    }
    assert!(declined <= solved, "{declined} of {} islands declined", solved + declined);
}

// ---- the motion virtuals `vt[+0x0c]` and `vt[+0x10]` ------------------------

const STEP: u32 = WORLD + 0x150;
const GRAVITY: u32 = WORLD + 0xe0;

/// A motion of `class` at `at`: every field the virtuals read, in ranges
/// a body holds, some damping past `1 / dt` (the clamp), the box torque
/// pending or not, the rest of the object random.
fn seed_motion(r: &mut Rng, m: &mut FlatMemory, at: u32) {
    use motion_solve::field::*;
    for off in (0..0x120).step_by(4) {
        word(m, at + off, bits(r, -2.0, 2.0));
    }
    word(m, at + SWEEP, bits(r, 0.0, 1.0));
    word(m, at + INVERSE_INERTIA, bits(r, 0.0, 2.0));
    for off in [LINEAR_DAMPING, ANGULAR_DAMPING] {
        let d = if r.below(4) == 0 { float(r, 20.0, 60.0) } else { float(r, 0.0, 0.5) };
        word(m, at + off, d.to_bits());
    }
    word(m, at + INVERSE_MASS, bits(r, 0.0, 2.0));
    let q = [float(r, -1.0, 1.0), float(r, -1.0, 1.0), float(r, -1.0, 1.0), float(r, -1.0, 1.0)];
    let l = (q.iter().map(|v| v * v).sum::<f32>()).sqrt().max(1e-3);
    put_lanes(m, at + ORIENTATION, q.map(|v| v / l));
    for off in [LINEAR, ANGULAR] {
        put_lanes(m, at + off, [float(r, -3.0, 3.0), float(r, -3.0, 3.0), float(r, -3.0, 3.0), float(r, -0.1, 0.1)]);
    }
    put_lanes(m, at + CENTER, [float(r, -10.0, 10.0), float(r, -10.0, 10.0), float(r, -10.0, 10.0), 1.0]);
    for off in [SLOT_C0, SLOT_D0, SLOT_F0] {
        put_lanes(m, at + off, [float(r, -5.0, 5.0), float(r, -5.0, 5.0), float(r, -5.0, 5.0), float(r, -1.0, 1.0)]);
    }
    put_lanes(m, at + SLOT_E0, [float(r, 0.0, 2.0), float(r, 0.0, 2.0), float(r, 0.0, 2.0), float(r, 0.0, 2.0)]);
    let pending = if r.below(2) == 0 { 0.0 } else { 1.0 };
    put_lanes(m, at + BOX_TORQUE, [float(r, -5.0, 5.0), float(r, -5.0, 5.0), float(r, -5.0, 5.0), pending]);
}

fn seed_world(r: &mut Rng, m: &mut FlatMemory) {
    let dt = [1.0 / 30.0, 1.0 / 60.0, float(r, 0.001, 0.1)][r.below(3) as usize];
    word(m, STEP, dt.to_bits());
    word(m, STEP + 4, (1.0 / dt).to_bits());
    put_lanes(m, GRAVITY, [float(r, -1.0, 1.0), float(r, -10.0, -5.0), float(r, -1.0, 1.0), 0.0]);
}

/// Run a `thiscall` virtual with three stack arguments.
fn run_virtual(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, this: u32, args: [u32; 3], fpu: Fpu) -> runtime::CpuAbi {
    for (i, v) in [EXIT, args[0], args[1], args[2]].into_iter().enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
    let mut cpu = Cpu { gpr: [0, this, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip, ..Cpu::default() };
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87.control = fpu.control;
    run(code, &mut cpu, mem);
    abi_cpu(&cpu)
}

fn check_virtual(after: &runtime::CpuAbi, seed: u64, class: SolverClass) {
    assert_eq!(after.eax, BUFFER + 0x100, "seed {seed} {class:?}: the next accumulator");
    assert_eq!(after.esp, STACK + 16, "seed {seed} {class:?}: ret 0xc");
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
}

fn clear_dead_stack(ms: [&mut FlatMemory; 2]) {
    for m in ms {
        m.bytes[(STACK - 0x1000) as usize..STACK as usize].fill(0);
    }
}

/// Every class's `vt[+0x0c]`: the motion's force integration and the
/// accumulator equal the lifted builder's, byte for byte, under every
/// rounding mode.
#[test]
fn the_motion_accumulators_match_the_lifted_builders() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for seed in 0..384u64 {
        let class = SolverClass::ALL[seed as usize % 6];
        let mut r = Rng(0x0acc_0000 + seed);
        let mut mem = base.clone();
        seed_motion(&mut r, &mut mem, MOTION);
        seed_world(&mut r, &mut mem);
        random_bytes(&mut r, &mut mem, BUFFER, 0x200);
        let fpu = fpu(seed / 6);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let a = motion_solve::accumulate(&mut j, class, MOTION, STEP, GRAVITY, fpu)
            .unwrap_or_else(|f| panic!("seed {seed} {class:?}: declined {f:?}"));
        let mut expected = before.clone();
        for (at, v) in j.finish() {
            word(&mut expected, at, v);
        }
        lay(&mut expected, BUFFER + 0x80, &a);
        let after = run_virtual(&mut code, &mut mem, class.slots().0, MOTION, [STEP, GRAVITY, BUFFER + 0x80], fpu);
        check_virtual(&after, seed, class);
        for (i, v) in [EXIT, STEP, GRAVITY, BUFFER + 0x80].into_iter().enumerate() {
            word(&mut expected, STACK + 4 * i as u32, v);
        }
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} {class:?}: first different byte");
    }
}

/// Every class's `vt[+0x10]`: the velocities from the solved accumulator
/// and the pose integration equal the lifted export's, byte for byte,
/// under every rounding mode.
#[test]
fn the_motion_exports_match_the_lifted_exports() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for seed in 0..384u64 {
        let class = SolverClass::ALL[seed as usize % 6];
        let mut r = Rng(0x0e8b_0000 + seed);
        let mut mem = base.clone();
        seed_motion(&mut r, &mut mem, MOTION);
        seed_world(&mut r, &mut mem);
        random_bytes(&mut r, &mut mem, BUFFER, 0x200);
        for off in [0x10, 0x20, 0x40, 0x50] {
            put_lanes(&mut mem, BUFFER + 0x80 + off, [float(&mut r, -3.0, 3.0), float(&mut r, -3.0, 3.0), float(&mut r, -3.0, 3.0), float(&mut r, -0.1, 0.1)]);
        }
        let scale = bits(&mut r, 0.5, 1.5);
        let fpu = fpu(seed / 6);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let solved = Solved::read(|at| before.read_u32(at), BUFFER + 0x80).unwrap();
        motion_solve::export(&mut j, class, MOTION, STEP, scale, &solved, fpu)
            .unwrap_or_else(|f| panic!("seed {seed} {class:?}: declined {f:?}"));
        let mut expected = before.clone();
        for (at, v) in j.finish() {
            word(&mut expected, at, v);
        }
        let after = run_virtual(&mut code, &mut mem, class.slots().1, MOTION, [STEP, scale, BUFFER + 0x80], fpu);
        check_virtual(&after, seed, class);
        for (i, v) in [EXIT, STEP, scale, BUFFER + 0x80].into_iter().enumerate() {
            word(&mut expected, STACK + 4 * i as u32, v);
        }
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} {class:?}: first different byte");
    }
}

/// Bodies of every motion class joined by contacts, the island's sizes
/// their bounds, random solver parameters.
fn contact_island(r: &mut Rng, mem: &mut FlatMemory, entities: u32, constraints: u32) -> Args {
    random_bytes(r, mem, BUFFER, 0x400);
    let args = island(r, mem, entities, constraints, jacobian::CONTACT_BUILD, BUFFER_BYTES);
    seed_world(r, mem);
    for (k, class) in SolverClass::ALL.into_iter().enumerate() {
        let vt = VTABLES + 0x200 + 0x40 * k as u32;
        let (accumulate, export) = class.slots();
        word(mem, vt + island::MOTION_ACCUMULATE_SLOT, accumulate);
        word(mem, vt + island::MOTION_EXPORT_SLOT, export);
    }
    for i in 0..entities {
        let at = MOTION + 0x200 * i;
        let offset = mem.read_u32(at + island::MOTION_ACCUMULATOR).unwrap();
        seed_motion(r, mem, at);
        word(mem, at, VTABLES + 0x200 + 0x40 * r.below(6));
        word(mem, at + island::MOTION_ACCUMULATOR, offset);
    }
    let (mut rows, mut schemas, mut impulses, mut widest) = (0, 0, 0, 0);
    for i in 0..constraints {
        let n = r.below(5);
        contact(r, mem, CONSTRAINT + 0x100 * i, POINTS + 0x100 * i, PROPS + 0x100 * i, n);
        rows += 0x30 * n + 0x80;
        schemas += 0x30 + 4 * n;
        impulses += n + 3;
        widest = widest.max(0x30 * n + 0x80);
    }
    for (off, v) in [(0x08u32, widest), (0x0c, rows), (0x10, schemas), (0x18, impulses)] {
        word(mem, ISLAND + off, v);
    }
    pair_scales(r, mem, args.pairs);
    let info = args.info;
    for (off, (lo, hi)) in [(4, (0.5, 1.5)), (8, (0.05, 1.0)), (0x0c, (0.1, 1.0)), (0x10, (0.5, 1.5)), (0x20, (0.5, 1.5))] {
        word(mem, info + off, bits(r, lo, hi));
    }
    word(mem, info + 0x1c, r.below(4));
    args
}

/// Islands of bodies of every motion class joined by contacts, run whole:
/// the force integration, the builder, the solve, the write-back and the
/// exports. Memory outside the dead stack, the solver buffer included, equals the
/// lifted entry's, and no island declines for its motions.
#[test]
fn dynamic_contact_islands_match_the_lifted_entry() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    let (mut solved, mut declined) = (0, 0);
    for seed in 0..192u64 {
        let mut r = Rng(0xd1a0_0000 + seed);
        let (entities, constraints) = (1 + r.below(3), 1 + r.below(3));
        let mut mem = base.clone();
        let args = contact_island(&mut r, &mut mem, entities, constraints);
        push_args(&mut mem, &args);
        let fpu = fpu(seed);

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let eax = match island::solve(&mut j, &args, fpu) {
            Ok(eax) => eax,
            Err(reason) => {
                assert!(!matches!(reason, Fallback::Motion | Fallback::Tables), "seed {seed}: {reason:?}");
                declined += 1;
                continue;
            }
        };
        solved += 1;
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        let after = run_cpu(&mut code, &mut mem, 0x31c100, fpu);
        assert_eq!(after.eax, eax, "seed {seed}: eax");
        assert_eq!(after.esp, STACK + 4, "seed {seed}: cdecl");
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - 0x1000) as usize..STACK as usize].fill(0);
        }
        let classes: Vec<_> = (0..entities)
            .map(|i| (before.read_u32(MOTION + 0x200 * i).unwrap() - VTABLES - 0x200) / 0x40)
            .map(|k| SolverClass::ALL[k as usize])
            .collect();
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} {classes:?} {fpu:x?}: first different byte");
    }
    assert!(declined <= solved, "{declined} of {} islands declined", solved + declined);
}

/// The contact solver's input at the first overlap of a rising, shortened
/// pill under a flat ceiling. See the biped low-ceiling differential for
/// the shape query and crouch transition that precede this boundary.
#[test]
fn a_rising_crouched_biped_hits_the_ceiling_as_in_the_lifted_solve() {
    use motion_solve::field::{CENTER, INVERSE_MASS, LINEAR, ORIENTATION, TRANSLATION};
    const CEILING_Z: f32 = 0.81;
    const CROUCHED_HEIGHT: f32 = 0.5;
    const ORIGIN_Z: f32 = 0.341_667;
    const RISING_SPEED: f32 = 1.975;
    const DT: f32 = 1.0 / 30.0;

    let Some((image, mut retail)) = ram() else { return };
    let args = island(&mut Rng(1), &mut retail, 1, 1, jacobian::CONTACT_BUILD, BUFFER_BYTES);
    let dynamic = VTABLES + 0x200;
    let (accumulate, export) = SolverClass::Sphere.slots();
    word(&mut retail, dynamic + island::MOTION_ACCUMULATE_SLOT, accumulate);
    word(&mut retail, dynamic + island::MOTION_EXPORT_SLOT, export);
    word(&mut retail, MOTION, dynamic);
    // The level is outside this island and uses its leading fixed accumulator.
    word(&mut retail, MOTION + 0x200 + island::MOTION_ACCUMULATOR, 0);
    word(&mut retail, CONSTRAINT + island::CONSTRAINT_ENTITY_A, ENTITY);
    word(&mut retail, CONSTRAINT + island::CONSTRAINT_ENTITY_B, ENTITY + 0x100);
    word(&mut retail, CONSTRAINT + jacobian::CONTACT_POINTS, POINTS);
    word(&mut retail, CONSTRAINT + jacobian::CONTACT_PROPERTIES, PROPS);
    word(&mut retail, CONSTRAINT + jacobian::CONTACT_COUNT, 1);
    // Capacity for one contact, its friction rows, and their schema words.
    for (field, size) in [(island::ISLAND_MAX_ROWS, 0xb0), (island::ISLAND_ROWS, 0xb0),
                          (island::ISLAND_SCHEMAS, 0x34), (island::ISLAND_IMPULSES, 4)] {
        word(&mut retail, ISLAND + field, size);
    }
    let separation = CEILING_Z - (ORIGIN_Z + CROUCHED_HEIGHT);
    put_lanes(&mut retail, POINTS, [0.0, 0.0, CEILING_Z, separation]);
    put_lanes(&mut retail, POINTS + 0x10, [0.0, 0.0, -1.0, 0.0]);
    // With zero restitution the fresh point's recovery equals its separation.
    word(&mut retail, PROPS + 0x14, separation.to_bits());
    put_lanes(&mut retail, MOTION + CENTER, [0.0, 0.0, ORIGIN_Z, 1.0]);
    put_lanes(&mut retail, MOTION + LINEAR, [0.0, 0.0, RISING_SPEED, 0.0]);
    put_lanes(&mut retail, MOTION + ORIENTATION, [0.0, 0.0, 0.0, 1.0]);
    word(&mut retail, MOTION + INVERSE_MASS, 0.008f32.to_bits());
    put_lanes(&mut retail, args.gravity, [0.0, 0.0, -4.5, 0.0]);
    word(&mut retail, args.step, DT.to_bits());
    word(&mut retail, args.step + 4, 30f32.to_bits());
    word(&mut retail, args.info + 0x1c, 8);
    word(&mut retail, args.info + 0x20, (1f32 / 8.0).to_bits());
    word(&mut retail, args.info + 4, 0.6f32.to_bits());
    word(&mut retail, args.pairs + 0xc, 240f32.to_bits());
    word(&mut retail, args.pairs + 0x10, DT.to_bits());
    push_args(&mut retail, &args);

    let before = retail.clone();
    let view = Flat(&before);
    let mut j = Journal::new(&view);
    let fpu = fpu(0);
    let eax = island::solve(&mut j, &args, fpu).expect("one dynamic body contacting the level");
    let mut native = before.clone();
    apply(&mut native, j);
    let after = run_cpu(&mut original(image), &mut retail, 0x31c100, fpu);
    assert_eq!(after.eax, eax);
    clear_dead_stack([&mut retail, &mut native]);
    assert_eq!(first_difference(&retail, &native), None, "ceiling contact");

    // Byte equality alone would also pass if the body and level were
    // disconnected. Demand a normal impulse and a loss of upward travel.
    let read = |at| f32::from_bits(retail.read_u32(at).unwrap());
    let free_vz = RISING_SPEED - 4.5 * DT;
    assert!(read(PROPS) > 0.0, "the ceiling row must deliver an impulse");
    assert!(read(MOTION + LINEAR + 8) < free_vz * 0.5, "the impact must slow the ascent");
    assert!(read(MOTION + TRANSLATION + 8) < ORIGIN_Z + DT * free_vz * 0.5,
        "the solved pose must lose upward travel on this tick");
}

/// The memory system's LIFO descriptor and the block it hands out.
const LIFO_DESCRIPTOR: u32 = 0x0060_1000;
const LIFO_BLOCK: u32 = 0x0064_0000;
const LIFO_BYTES: u32 = 0x1_0000;

/// `[0x00480118]` with `remaining` inline bytes at [`LIFO_BLOCK`] in a
/// chunk whose payload lies before it, and no vtable.
fn seed_lifo(m: &mut FlatMemory, remaining: u32) {
    use sim_havok::layout as l;
    word(m, l::MEMORY_SYSTEM, LIFO_DESCRIPTOR);
    word(m, LIFO_DESCRIPTOR, 0);
    word(m, LIFO_DESCRIPTOR + l::POOL_LIFO_CURSOR, LIFO_BLOCK);
    word(m, LIFO_DESCRIPTOR + l::POOL_LIFO_REMAINING, remaining);
    word(m, LIFO_DESCRIPTOR + l::POOL_LIFO_BLOCK, LIFO_BLOCK - 0x110);
    word(m, LIFO_DESCRIPTOR + l::POOL_LIFO_PAYLOAD, LIFO_BLOCK - 0x100);
}

/// Contact islands past the solver buffer's end, run whole: the rows
/// starting past it (every area in the block), only the impulses and
/// schemas past it, and the rows' tail past it (the cursor moving to the
/// block). The block is taken and given back inline; memory outside the
/// dead stack, the buffer and the block included, equals the lifted
/// entry's, and
/// `eax` is the block.
#[test]
fn islands_past_the_buffer_spill_into_a_lifo_block_as_the_lifted_entry_does() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    spill_islands(&mut code, &base, 0x5b11_0000, false);
}

// The class pool's builder and the directory pools, as the allocator's
// differential (`sim_physics_differential.rs`) lays them out.
const HEAP_DIR: u32 = 0x0020_0000;
const HEAP_CLASSES: u32 = 0x0021_5040;
const HEAP_BORROWED: u32 = 0x0040_0000;

fn directory_pool(m: &mut FlatMemory, at: u32) {
    for (off, v) in [(0, 0x4576a4), (4, 1), (8, 0), (0xc, 0), (0x10, 0), (0x14, u32::MAX), (0x18, at + 0x30), (0x1c, 0x15000), (0x20, 0)] {
        word(m, at + off, v);
    }
}

/// The memory system with its pools built by the lifted `0x0022c3e0`, in
/// `mode` (1: the directory pool alone; else the class pool first), and
/// an empty LIFO descriptor, so a block is pushed and popped through
/// `0x002d7020` and `0x002d7090`.
fn heap(code: &mut lifted::Original, m: &mut FlatMemory, mode: u32) {
    use sim_havok::layout as l;
    directory_pool(m, HEAP_DIR);
    directory_pool(m, HEAP_BORROWED);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0, STACK, 0, HEAP_CLASSES, 0], eip: 0x22c3e0, eflags: 0xa93, ..Cpu::default() };
    word(m, STACK, EXIT);
    run(code, &mut cpu, m);
    for (a, v) in [(l::POOL_MODE, mode), (l::DIRECTORY_POOL, HEAP_DIR), (l::CLASS_POOL, HEAP_CLASSES), (l::BORROWED_POOL, HEAP_BORROWED), (l::MEMORY_SYSTEM, l::DISPATCH_OBJECT)] {
        word(m, a, v);
    }
    // The dispatcher's vtable: allocate `+0x10`, free `+0x14`, the LIFO
    // push `+0x24` and pop `+0x28`.
    word(m, l::DISPATCH_OBJECT, 0x0045_378c);
    for off in [l::POOL_LIFO_CURSOR, l::POOL_LIFO_REMAINING, l::POOL_LIFO_BLOCK, l::POOL_LIFO_PAYLOAD] {
        word(m, l::DISPATCH_OBJECT + off, 0);
    }
}

/// Spilled islands whose block comes from the allocator: the descriptor
/// has no inline bytes, so the entry calls `vt[+0x24]` for a new chunk and,
/// the block being that chunk's payload, `vt[+0x28]` to give it back, in
/// both pool modes.
#[test]
fn spilled_islands_take_their_block_through_the_allocator_as_the_lifted_entry_does() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for f in [0x2d7020, 0x2d7090, 0x1472c0, 0x147320, 0x22c3e0] {
        code.prime(f);
    }
    for mode in [1, 2] {
        let mut heaped = base.clone();
        heap(&mut code, &mut heaped, mode);
        spill_islands(&mut code, &heaped, 0x5b12_0000 + 0x1000 * u64::from(mode), true);
    }
}

/// Seeded contact islands past the buffer in each layout, model against
/// the lifted entry. `from_heap`: the block comes from the built pools;
/// else inline from [`seed_lifo`]'s descriptor.
fn spill_islands(code: &mut lifted::Original, base: &FlatMemory, salt: u64, from_heap: bool) {
    let (mut solved, mut declined, mut why) = ([0; 3], 0, Vec::new());
    for seed in 0..96u64 {
        let mut r = Rng(salt + seed);
        let (entities, constraints) = (1 + r.below(3), 1 + r.below(3));
        let mut mem = base.clone();
        let args = contact_island(&mut r, &mut mem, entities, constraints);
        if !from_heap {
            random_bytes(&mut r, &mut mem, LIFO_BLOCK, 0x400);
            seed_lifo(&mut mem, LIFO_BYTES);
        }
        let at = |off: u32| mem.read_u32(ISLAND + off).unwrap();
        let rows = 0x80 * entities + 0x90;
        let impulses = rows + at(island::ISLAND_ROWS);
        let end = impulses + 4 * at(island::ISLAND_IMPULSES) + 8 + at(island::ISLAND_SCHEMAS) + 4;
        let case = (seed % 3) as usize;
        let size = match case {
            0 => r.below(rows + 1),
            1 => impulses + 1 + r.below(end - impulses - 1),
            _ => rows + 1 + r.below(impulses - rows),
        };
        word(&mut mem, BUFFER_OBJECT + island::BUFFER_SIZE, size);
        push_args(&mut mem, &args);
        let fpu = fpu(seed);

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let eax = match island::solve(&mut j, &args, fpu) {
            Ok(eax) => eax,
            Err(reason) => {
                assert!(
                    !matches!(reason, Fallback::Motion | Fallback::Tables | Fallback::Overflow),
                    "seed {seed} case {case}: {reason:?}"
                );
                why.push((case, reason));
                declined += 1;
                continue;
            }
        };
        solved[case] += 1;
        if !from_heap {
            // The inline release leaves the descriptor's remaining bytes.
            assert_eq!(eax, LIFO_BYTES, "seed {seed} case {case}: eax");
        }
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        let after = run_cpu(code, &mut mem, 0x31c100, fpu);
        if !from_heap {
            assert_eq!(after.eax, eax, "seed {seed} case {case}: eax");
        }
        assert_eq!(after.esp, STACK + 4, "seed {seed}: cdecl");
        // The buffer and the block hold what the lifted solve left there:
        // compared with the rest.
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} case {case}: first different byte");
    }
    assert!(solved.iter().all(|&n| n > 0), "solved by case {solved:?}, declined {why:?}");
    assert!(declined <= solved.iter().sum(), "{declined} declined, solved {solved:?}");
}

// ---- the joint builders `vt[+0x24]` ---------------------------------------

use sim_havok::joint::Joint;

/// A joint at `c` between entities A and B: random pivots and axes in the
/// bodies' frames, limits, friction (zero or not, to reach each branch), a
/// last angle within a turn or two, and each body's transform
/// (`motion+0x80`).
fn seed_joint(r: &mut Rng, m: &mut FlatMemory, c: u32) {
    word(m, c + island::CONSTRAINT_ENTITY_A, ENTITY);
    word(m, c + island::CONSTRAINT_ENTITY_B, ENTITY + 0x100);
    for off in (0x20..0xf0).step_by(4) {
        word(m, c + off, bits(r, -1.0, 1.0));
    }
    word(m, c + 0x40, bits(r, 0.0, 2.0));
    // Friction: limited hinge `+0xd0`, ragdoll `+0x94`, prismatic `+0xa8`.
    for off in [0xd0, 0x94, 0xa8] {
        let f = if r.below(3) == 0 { 0.0 } else { float(r, -0.2, 1.0) };
        word(m, c + off, f.to_bits());
    }
    word(m, c + 0xd4, bits(r, -9.0, 9.0));
    // Sometimes the ragdoll's twist axes coincide, so a cone is skipped.
    if r.below(4) == 0 {
        for i in 0..4 {
            let v = m.read_u32(c + 0x40 + 4 * i).unwrap();
            word(m, c + 0x70 + 4 * i, v);
        }
    }
    for i in 0..2 {
        let (entity, motion) = (ENTITY + 0x100 * i, MOTION + 0x200 * i);
        word(m, entity + island::ENTITY_MOTION, motion);
        for off in (0x80..0xc0).step_by(4) {
            word(m, motion + off, bits(r, -1.0, 1.0));
        }
        put_lanes(m, motion + 0xb0, [float(r, -5.0, 5.0), float(r, -5.0, 5.0), float(r, -5.0, 5.0), 1.0]);
    }
}

/// Each joint's `vt[+0x24]`: the header, rows, schemas and cursor equal
/// the lifted builder's, word for word, under every rounding mode, and
/// nothing outside the buffer differs.
#[test]
fn the_joint_builders_match_the_lifted_builders() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for seed in 0..768u64 {
        let joint = Joint::ALL[seed as usize % Joint::ALL.len()];
        let mut r = Rng(0x101e_0000 + seed);
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, BUFFER, 0x800);
        let (acc_a, acc_b) = match r.below(6) {
            0 => (BUFFER + 0x80, BUFFER),
            _ => (BUFFER + 0x80, BUFFER + 0x100),
        };
        for acc in [BUFFER, BUFFER + 0x80, BUFFER + 0x100] {
            mem.bytes[(acc + 0x0c) as usize] = if r.below(2) == 0 { 0 } else { r.u32() as u8 | 1 };
            put_lanes(&mut mem, acc + 0x30, [float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 2.0), float(&mut r, 0.0, 1.0)]);
            for v in [0x40, 0x50, 0x60, 0x70] {
                put_lanes(&mut mem, acc + v, [float(&mut r, -2.0, 2.0), float(&mut r, -1.0, 1.0), float(&mut r, -1.0, 1.0), float(&mut r, -1.0, 1.0)]);
            }
        }
        let c = CONSTRAINT;
        seed_joint(&mut r, &mut mem, c);
        let pairs = WORLD + 0x190;
        word(&mut mem, pairs, acc_a);
        word(&mut mem, pairs + 4, acc_b);
        pair_scales(&mut r, &mut mem, pairs);
        word(&mut mem, pairs + 8, bits(&mut r, 0.0, 1.0));
        let (rows, schemas) = (BUFFER + 0x1000, BUFFER + 0x4000);
        word(&mut mem, CURSOR, rows);
        word(&mut mem, CURSOR + 4, schemas);
        let fpu = fpu(seed / Joint::ALL.len() as u64);

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let mut s = Scratch::new(BUFFER, BUFFER + BUFFER_BYTES).unwrap();
        for at in (BUFFER..BUFFER + 0x180).step_by(4) {
            s.put(at, before.read_u32(at).unwrap()).unwrap();
        }
        let mut cursor = Cursor { rows, schemas, limit: u32::MAX, overflow: 0 };
        sim_havok::joint::build(&mut j, &mut s, fpu, joint, c, pairs, &mut cursor)
            .unwrap_or_else(|f| panic!("seed {seed} {joint:?}: declined {f:?}"));
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        for (i, v) in [EXIT, pairs, CURSOR].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
            word(&mut expected, STACK + 4 * i as u32, v);
        }
        let mut cpu = Cpu { gpr: [0, c, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: joint.build_address(), ..Cpu::default() };
        cpu.mxcsr = fpu.mxcsr;
        cpu.x87.control = fpu.control;
        run(&mut code, &mut cpu, &mut mem);
        let after = abi_cpu(&cpu);
        assert_eq!(after.esp, STACK + 12, "seed {seed} {joint:?}: ret 8");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        assert_eq!((mem.read_u32(CURSOR), mem.read_u32(CURSOR + 4)), (Some(cursor.rows), Some(cursor.schemas)), "seed {seed} {joint:?}: cursor");
        for (from, to) in [(rows, cursor.rows), (schemas, cursor.schemas)] {
            for at in (from..to).step_by(4) {
                assert_eq!(mem.read_u32(at), s.get(at), "seed {seed} {joint:?}: buffer word {at:#x}");
            }
        }
        for m in [&mut mem, &mut expected] {
            m.bytes[BUFFER as usize..(BUFFER + BUFFER_BYTES) as usize].fill(0);
            m.bytes[(STACK - 0x1000) as usize..STACK as usize].fill(0);
        }
        word(&mut expected, CURSOR, cursor.rows);
        word(&mut expected, CURSOR + 4, cursor.schemas);
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} {joint:?}: first different byte");
    }
}

/// Islands of dynamic bodies joined by joints and contacts, run whole:
/// the solve over the joints' free rows, the write-back to each joint's
/// outputs and the exports equal the lifted entry's.
#[test]
fn joint_islands_match_the_lifted_entry() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    let (mut solved, mut declined) = (0, 0);
    for seed in 0..384u64 {
        let mut r = Rng(0x101f_0000 + seed);
        let joint = Joint::ALL[seed as usize % Joint::ALL.len()];
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, BUFFER, 0x400);
        let args = island(&mut r, &mut mem, 2, 1, joint.build_address(), BUFFER_BYTES);
        seed_world(&mut r, &mut mem);
        for (k, class) in SolverClass::ALL.into_iter().enumerate() {
            let vt = VTABLES + 0x200 + 0x40 * k as u32;
            let (accumulate, export) = class.slots();
            word(&mut mem, vt + island::MOTION_ACCUMULATE_SLOT, accumulate);
            word(&mut mem, vt + island::MOTION_EXPORT_SLOT, export);
        }
        for i in 0..2 {
            let at = MOTION + 0x200 * i;
            let offset = mem.read_u32(at + island::MOTION_ACCUMULATOR).unwrap();
            seed_motion(&mut r, &mut mem, at);
            word(&mut mem, at, VTABLES + 0x200 + 0x40 * r.below(6));
            word(&mut mem, at + island::MOTION_ACCUMULATOR, offset);
        }
        let builder = mem.read_u32(CONSTRAINT).unwrap();
        seed_joint(&mut r, &mut mem, CONSTRAINT);
        word(&mut mem, CONSTRAINT, builder);
        // Room for the largest joint (prismatic and ragdoll: 0x150 bytes,
        // nine rows, 0x5c bytes of schemas).
        for (off, v) in [(0x08u32, 0x180), (0x0c, 0x180), (0x10, 0x80), (0x18, 12)] {
            word(&mut mem, ISLAND + off, v);
        }
        pair_scales(&mut r, &mut mem, args.pairs);
        word(&mut mem, args.pairs + 8, bits(&mut r, 0.0, 1.0));
        let info = args.info;
        for (off, (lo, hi)) in [(4, (0.5, 1.5)), (8, (0.05, 1.0)), (0x0c, (0.1, 1.0)), (0x10, (0.5, 1.5)), (0x20, (0.5, 1.5))] {
            word(&mut mem, info + off, bits(&mut r, lo, hi));
        }
        word(&mut mem, info + 0x1c, 1 + r.below(3));
        push_args(&mut mem, &args);
        let fpu = fpu(seed / Joint::ALL.len() as u64);

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let eax = match island::solve(&mut j, &args, fpu) {
            Ok(eax) => eax,
            Err(reason) => {
                assert!(!matches!(reason, Fallback::Motion | Fallback::Constraint | Fallback::Tables), "seed {seed} {joint:?}: {reason:?}");
                declined += 1;
                continue;
            }
        };
        solved += 1;
        let mut expected = before.clone();
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        let after = run_cpu(&mut code, &mut mem, 0x31c100, fpu);
        assert_eq!(after.eax, eax, "seed {seed}: eax");
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - 0x1000) as usize..STACK as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} {joint:?}: first different byte");
    }
    assert!(declined <= solved, "{declined} of {} islands declined", solved + declined);
}

// ---- the island integrate `0x00316a20` -------------------------------------

use engine::sim_physics::island_integrate as arm;
use engine::sim_physics::parity::{self, Step};
use sim_havok::island_integrate::{self as integrate, Fallback as Decline};
use sim_havok::motion_solve::FreeClass;

const INTEGRATE: u32 = 0x0031_6a20;
/// The world's step input: `{dt, 1/dt}` at `+0x10`, the solver's
/// parameters at `+0x20`, the pair words at `+0x50`.
const INPUT: u32 = WORLD + 0x140;

fn integrate_code(image: &Image) -> lifted::Original {
    let mut code = original(image);
    let free = FreeClass::ALL.into_iter().flat_map(|c| <[u32; 2]>::from(c.slots()));
    for f in std::iter::once(INTEGRATE).chain(free) {
        code.prime(f);
    }
    code
}

/// The unconstrained virtuals of a solver class's motion type.
fn free_class(class: SolverClass) -> FreeClass {
    match class {
        SolverClass::Sphere | SolverClass::StabilizedSphere => FreeClass::Sphere,
        SolverClass::Box | SolverClass::StabilizedBox => FreeClass::Box,
        SolverClass::Keyframed => FreeClass::Keyframed,
        SolverClass::Fixed => FreeClass::Fixed,
    }
}

/// Run a `thiscall` on `this` with `args` on the stack, under `fpu`.
fn run_this(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, this: u32, args: &[u32], fpu: Fpu) -> runtime::CpuAbi {
    for (i, v) in std::iter::once(EXIT).chain(args.iter().copied()).enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
    let mut cpu = Cpu { gpr: [0, this, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip, ..Cpu::default() };
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87.control = fpu.control;
    run(code, &mut cpu, mem);
    abi_cpu(&cpu)
}

fn apply(m: &mut FlatMemory, j: Journal) {
    for (a, v) in j.finish() {
        word(m, a, v);
    }
}

/// Each class's `vt[+0x08]` (forces) and `vt[+0x04]` (pose), one at a
/// time: the motion equals the lifted virtual's, byte for byte, under
/// every rounding mode.
#[test]
fn the_unconstrained_motion_virtuals_match_the_lifted_virtuals() {
    let Some((image, base)) = ram() else { return };
    let mut code = integrate_code(image);
    for seed in 0..512u64 {
        let class = FreeClass::ALL[seed as usize % 4];
        let pose = seed / 4 % 2 == 1;
        let mut r = Rng(0x0f2e_0000 + seed);
        let mut mem = base.clone();
        seed_motion(&mut r, &mut mem, MOTION);
        seed_world(&mut r, &mut mem);
        let fpu = fpu(seed / 8);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let (forces_at, pose_at) = class.slots();
        let (eip, args): (u32, &[u32]) = if pose {
            motion_solve::pose(&mut j, class, MOTION, STEP, fpu)
                .unwrap_or_else(|f| panic!("seed {seed} {class:?}: pose declined {f:?}"));
            (pose_at, &[STEP])
        } else {
            motion_solve::forces(&mut j, class, MOTION, STEP, GRAVITY, fpu)
                .unwrap_or_else(|f| panic!("seed {seed} {class:?}: forces declined {f:?}"));
            (forces_at, &[STEP, GRAVITY])
        };
        let mut expected = before.clone();
        apply(&mut expected, j);
        let after = run_this(&mut code, &mut mem, eip, MOTION, args, fpu);
        assert_eq!(after.esp, STACK + 4 + 4 * args.len() as u32, "seed {seed} {class:?}: ret");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        for (i, v) in std::iter::once(EXIT).chain(args.iter().copied()).enumerate() {
            word(&mut expected, STACK + 4 * i as u32, v);
        }
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "seed {seed} {class:?} pose {pose} {fpu:x?}: first different byte");
    }
}

/// The island words the integrate reads, over the arrays `island()` lays.
fn integrate_words(m: &mut FlatMemory, entities: u32, constraints: u32) {
    for (off, v) in [
        (integrate::ISLAND_WORLD, WORLD),
        (integrate::ISLAND_ENTITIES, ENTITIES),
        (integrate::ISLAND_ENTITY_COUNT, entities),
        (integrate::ISLAND_ACTIONS, 0x0061_7f00),
        (integrate::ISLAND_ACTION_COUNT, 0),
        (integrate::ISLAND_CONSTRAINTS, CONSTRAINTS),
        (integrate::ISLAND_CONSTRAINT_COUNT, constraints),
    ] {
        word(m, ISLAND + off, v);
    }
}

/// Vtables for every solver class at `VTABLES + 0x200`, with both the
/// solver slots and the unconstrained ones, and the fixed one `island()`
/// lays at `VTABLES`.
fn motion_vtables(m: &mut FlatMemory) {
    for (k, class) in SolverClass::ALL.into_iter().enumerate() {
        let vt = VTABLES + 0x200 + 0x40 * k as u32;
        let (accumulate, export) = class.slots();
        let (forces, pose) = free_class(class).slots();
        for (slot, f) in [
            (island::MOTION_ACCUMULATE_SLOT, accumulate),
            (island::MOTION_EXPORT_SLOT, export),
            (integrate::MOTION_FORCES_SLOT, forces),
            (integrate::MOTION_POSE_SLOT, pose),
        ] {
            word(m, vt + slot, f);
        }
    }
    let (forces, pose) = FreeClass::Fixed.slots();
    word(m, VTABLES + integrate::MOTION_FORCES_SLOT, forces);
    word(m, VTABLES + integrate::MOTION_POSE_SLOT, pose);
}

/// An island of `entities` motions of random classes and no constraint.
fn free_island(r: &mut Rng, mem: &mut FlatMemory, entities: u32) {
    island(r, mem, entities, 0, BUILD_STUB, BUFFER_BYTES);
    seed_world(r, mem);
    motion_vtables(mem);
    for i in 0..entities {
        let at = MOTION + 0x200 * i;
        seed_motion(r, mem, at);
        word(mem, at, VTABLES + 0x200 + 0x40 * r.below(6));
    }
    integrate_words(mem, entities, 0);
}

/// Run the lifted integrate on `ISLAND` and check its frame: `ret 4`, ecx
/// and the callee-saved registers as on entry.
fn run_integrate(code: &mut lifted::Original, mem: &mut FlatMemory, fpu: Fpu, why: &str) {
    let after = run_this(code, mem, INTEGRATE, ISLAND, &[INPUT], fpu);
    assert_eq!(after.esp, STACK + 8, "{why}: ret 4");
    assert_eq!((after.ecx, after.ebx, after.ebp, after.esi, after.edi), (ISLAND, 0x1111, 0x2222, 0x3333, 0x4444), "{why}");
}

/// The dead stack only: the solver buffer is compared too, since the
/// next island reads the bytes a solve leaves there.
fn clear_scratch(ms: [&mut FlatMemory; 2]) {
    clear_dead_stack(ms);
}

/// Islands with no constraint, one to five bodies of every motion type:
/// each entity's forces and pose, last to first. Memory outside the dead
/// stack equals the lifted entry's.
#[test]
fn unconstrained_islands_match_the_lifted_integrate() {
    let Some((image, base)) = ram() else { return };
    let mut code = integrate_code(image);
    for seed in 0..256u64 {
        let mut r = Rng(0x16a2_0000 + seed);
        let entities = r.below(6);
        let mut mem = base.clone();
        free_island(&mut r, &mut mem, entities);
        word(&mut mem, STACK, EXIT);
        word(&mut mem, STACK + 4, INPUT);
        let fpu = fpu(seed);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let out = integrate::integrate(&mut j, ISLAND, INPUT, fpu).unwrap_or_else(|f| panic!("seed {seed}: declined {f:?}"));
        assert!(!out.solved);
        let mut expected = before.clone();
        apply(&mut expected, j);
        let why = format!("seed {seed} ({entities} bodies) {fpu:x?}");
        run_integrate(&mut code, &mut mem, fpu, &why);
        clear_scratch([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
}

/// Islands of every motion type joined by contacts: the integrate passes
/// the solve its nine arguments, and memory outside the dead stack, the
/// solver buffer included, equals the lifted entry's.
#[test]
fn contact_islands_match_the_lifted_integrate() {
    let Some((image, base)) = ram() else { return };
    let mut code = integrate_code(image);
    let (mut solved, mut declined) = (0, 0);
    for seed in 0..192u64 {
        let mut r = Rng(0x16a3_0000 + seed);
        let (entities, constraints) = (1 + r.below(3), 1 + r.below(3));
        let mut mem = base.clone();
        contact_island(&mut r, &mut mem, entities, constraints);
        motion_vtables(&mut mem);
        integrate_words(&mut mem, entities, constraints);
        word(&mut mem, STACK, EXIT);
        word(&mut mem, STACK + 4, INPUT);
        let fpu = fpu(seed);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        match integrate::integrate(&mut j, ISLAND, INPUT, fpu) {
            Ok(out) => assert!(out.solved),
            Err(reason) => {
                assert_eq!(reason, Decline::Solve, "seed {seed}");
                declined += 1;
                continue;
            }
        }
        solved += 1;
        let mut expected = before.clone();
        apply(&mut expected, j);
        let why = format!("seed {seed} {fpu:x?}");
        run_integrate(&mut code, &mut mem, fpu, &why);
        clear_scratch([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    assert!(declined <= solved, "{declined} of {} islands declined", solved + declined);
}

fn integrate_cpu(fpu: Fpu) -> runtime::CpuAbi {
    let mut cpu = runtime::CpuAbi { ecx: ISLAND, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
    cpu.x87.control = fpu.control;
    cpu
}

/// The arm end to end on islands of both paths: an audited call's
/// prediction matches the lifted answer, and an applied prediction leaves
/// memory and the registers as the lifted entry does.
#[test]
fn the_integrate_arm_answers_as_the_lifted_entry() {
    let Some((image, base)) = ram() else { return };
    let mut code = integrate_code(image);
    for seed in 0..32u64 {
        let mut r = Rng(0x16a4_0000 + seed);
        let mut mem = base.clone();
        if seed % 2 == 0 {
            let entities = 1 + r.below(4);
            free_island(&mut r, &mut mem, entities);
        } else {
            let (entities, constraints) = (2, 1 + r.below(2));
            contact_island(&mut r, &mut mem, entities, constraints);
            motion_vtables(&mut mem);
            integrate_words(&mut mem, entities, constraints);
        }
        word(&mut mem, STACK, EXIT);
        word(&mut mem, STACK + 4, INPUT);
        // The arm's environment: nearest x87 rounding, any SSE rounding.
        let fpu = Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f };
        let cpu = integrate_cpu(fpu);
        let g = guest(&mem);
        let prediction = match arm::capture(&cpu, &g) {
            Ok(p) => p,
            Err(reason) => {
                assert_eq!(reason, Decline::Solve, "seed {seed}");
                continue;
            }
        };
        let mut lifted = mem.clone();
        run_integrate(&mut code, &mut lifted, fpu, &format!("seed {seed}"));
        let mut answered = cpu;
        answered.esp = STACK + 8;
        assert!(prediction.matches(&answered, &guest(&lifted)), "seed {seed}: the audit matches the lifted answer");
        let mut applied = guest(&mem);
        let mut regs = cpu;
        assert!(prediction.apply(&mut regs, &mut applied), "seed {seed}");
        assert_eq!((regs.esp, regs.ecx, regs.ebx, regs.ebp, regs.esi, regs.edi), (STACK + 8, ISLAND, 0x1111, 0x2222, 0x3333, 0x4444));
        let start = applied.mappings()[0].physical_start as usize;
        let mut model = FlatMemory { bytes: applied.physical_ram()[start..start + RAM].to_vec(), ..base.clone() };
        clear_scratch([&mut lifted, &mut model]);
        assert_eq!(first_difference(&lifted, &model), None, "seed {seed}: first different byte");
    }
}

/// An island with an action, one with a motion whose unconstrained slots
/// are unported, one whose solve declines and one under the monitor
/// stream: the arm declines with nothing written and counts each reason.
#[test]
fn integrates_the_model_does_not_cover_are_declined_and_counted() {
    let Some((_, base)) = ram() else { return };
    let cases: [(Decline, fn(&mut FlatMemory)); 4] = [
        (Decline::Action, |m| word(m, ISLAND + integrate::ISLAND_ACTION_COUNT, 1)),
        (Decline::Motion, |m| word(m, VTABLES + 0x200 + integrate::MOTION_POSE_SLOT, 0x0012_3456)),
        (Decline::Solve, |m| {
            word(m, ISLAND + integrate::ISLAND_CONSTRAINT_COUNT, 1);
            word(m, island::TABLES_READY & !3, 0);
        }),
        (Decline::Monitor, |m| word(m, MONITOR_END, 0x0060_0900)),
    ];
    for (reason, spoil) in cases {
        let mut r = Rng(0xdec1_0000 + reason as u64);
        let mut mem = base.clone();
        free_island(&mut r, &mut mem, 3);
        for i in 0..3 {
            word(&mut mem, MOTION + 0x200 * i, VTABLES + 0x200);
        }
        word(&mut mem, STACK, EXIT);
        word(&mut mem, STACK + 4, INPUT);
        spoil(&mut mem);
        let mut cpu = integrate_cpu(Fpu { mxcsr: 0x1f80, control: 0x027f });
        let mut g = guest(&mem);
        let index = Decline::ALL.iter().position(|f| *f == reason).unwrap();
        let before = integrate::fallbacks()[index].1;
        let declined = parity::status()[parity::index::ISLAND_INTEGRATE].3;
        assert!(matches!(parity::integrate_enter(&mut cpu, &mut g), Step::Guest), "{reason:?}");
        assert!(integrate::fallbacks()[index].1 > before, "{reason:?} counted");
        assert!(parity::status()[parity::index::ISLAND_INTEGRATE].3 > declined, "{reason:?} counted on the arm");
        assert_eq!(cpu.esp, STACK, "{reason:?}: the frame is the guest's");
        let start = g.mappings()[0].physical_start as usize;
        assert!(g.physical_ram()[start..start + RAM] == mem.bytes[..], "{reason:?}: nothing written");
    }
}

// ---- the deactivation test `0x00316b30` and the integrate phase `0x0030fef0`

use engine::sim_physics::deactivation as test_arm;
use sim_havok::deactivation::{self as deact, Deactivator, Fallback as TestDecline};
use sim_havok::integrate_phase::{self as phase, Fallback as PhaseDecline};

const DEACTIVATION: u32 = 0x0031_6b30;
const PHASE: u32 = 0x0030_fef0;
/// The out byte's slot, and the step `{dt, 1/dt}` the phase's caller passes.
const OUT: u32 = 0x0067_0000;
const STEP_IN: u32 = 0x0067_0010;
const ISLAND_LIST: u32 = 0x0067_0100;
/// Deactivator objects, 0x100 apart; their vtables after the motions'.
const DEACTIVATORS: u32 = 0x0068_0000;
const DEACTIVATOR_VTABLES: u32 = VTABLES + 0x600;
/// Halo's object tables behind `0x001d1910`.
const HALO_HEADERS: u32 = 0x0069_0000;
const HALO_DEFINITIONS: u32 = 0x0069_0800;
const HALO_TAGS: u32 = 0x0069_2000;
const HALO_NODES: u32 = 0x0069_3000;
const HALO_TAG_DATA: u32 = 0x0069_8000;
const HALO_OBJECTS: u32 = 0x006a_0000;
/// The game-time record `0x000e4050` scales: its half-word `+2`.
const HALO_TIME: u32 = 0x0069_6000;
/// Islands past the first, 0x100 apart, with their own arrays.
const MORE_ISLANDS: u32 = 0x0063_0000;

fn phase_code(image: &Image) -> lifted::Original {
    let mut code = integrate_code(image);
    let deactivators = [Deactivator::NEVER, Deactivator::HAVOK_A, Deactivator::HAVOK_B, Deactivator::HALO_A, Deactivator::HALO_B];
    for f in [DEACTIVATION, PHASE, 0x1d1910, 0xe5240, deact::OBJECT_CHECK, 0xefb60, 0x175f40, 0x318700, 0x30c180, 0x30e720].into_iter().chain(deactivators) {
        code.prime(f);
    }
    code
}

fn put_byte(m: &mut FlatMemory, at: u32, v: u8) {
    m.bytes[at as usize] = v;
}

/// The deactivator vtables: never, Havok's, Halo's (slots `+0x14` and
/// `+0x18`), at `DEACTIVATOR_VTABLES + 0x20 k`.
fn deactivator_vtables(m: &mut FlatMemory) {
    let pairs = [
        (Deactivator::NEVER, Deactivator::NEVER),
        (Deactivator::HAVOK_A, Deactivator::HAVOK_B),
        (Deactivator::HALO_A, Deactivator::HALO_B),
    ];
    for (k, (a, b)) in pairs.into_iter().enumerate() {
        let vt = DEACTIVATOR_VTABLES + 0x20 * k as u32;
        word(m, vt + deact::SLOT_A, a);
        word(m, vt + deact::SLOT_B, b);
    }
    word(m, deact::OBJECT_HEADERS, HALO_HEADERS);
    word(m, HALO_HEADERS + 0x44, HALO_HEADERS + 0x100);
    word(m, deact::OBJECT_DEFINITIONS, HALO_DEFINITIONS);
    word(m, HALO_DEFINITIONS + 0x44, HALO_DEFINITIONS + 0x100);
    word(m, deact::TAG_INSTANCES, HALO_TAGS);
}

/// A float near `x`: within `near` or past `far`.
fn nudge(r: &mut Rng, x: f32, near: f32, far: f32) -> f32 {
    let d = if r.below(2) == 0 { float(r, -near, near) } else { far * if r.below(2) == 0 { 1.0 } else { -1.0 } + float(r, -near, near) };
    x + d
}

/// Entity `n`'s deactivator (`kind`: 0 none, 1 never, 2 Havok, 3 Halo),
/// its references near the motion's state or away from it, and for Halo's
/// the object, definition, node and tag words `0x001d1910` reads.
fn seed_deactivator(r: &mut Rng, m: &mut FlatMemory, entity: u32, motion: u32, n: u32, kind: u32) {
    let d = DEACTIVATORS + 0x100 * n;
    if kind == 0 {
        word(m, entity + deact::ENTITY_DEACTIVATOR, 0);
        return;
    }
    word(m, entity + deact::ENTITY_DEACTIVATOR, d);
    word(m, d, DEACTIVATOR_VTABLES + 0x20 * (kind - 1));
    word(m, d + deact::DEACTIVATOR_SCALE, bits(r, 0.5, 2.0));
    let center: [f32; 4] = std::array::from_fn(|i| f32::from_bits(m.read_u32(motion + deact::MOTION_CENTER + 4 * i as u32).unwrap()));
    let q: [f32; 4] = std::array::from_fn(|i| f32::from_bits(m.read_u32(motion + deact::MOTION_ORIENTATION + 4 * i as u32).unwrap()));
    for (c, o) in [(0x10, 0x20), (0x30, 0x40)] {
        let near = if r.below(2) == 0 { 0.01 } else { 0.3 };
        put_lanes(m, d + c, center.map(|x| nudge(r, x, near, 0.5)));
        put_lanes(m, d + o, q.map(|x| nudge(r, x, near / 4.0, 0.3)));
    }
    for off in [0x50, 0x54, 0x58, 0x5c] {
        word(m, d + off, bits(r, 0.005, 0.2));
    }
    // A deactivator never checked yet: its constructor `0x00314710` puts
    // `FLT_MAX` in every lane of both reference centres, so the distance
    // overflows to infinity.
    if r.below(4) == 0 {
        put_lanes(m, d + 0x10, [f32::MAX; 4]);
        put_lanes(m, d + 0x30, [f32::MAX; 4]);
    }
    if kind != 3 {
        return;
    }
    let node = r.below(4);
    word(m, d + 0x60, (r.u32() & 0xffff_0000) | n);
    word(m, d + 0x64, node);
    let header = HALO_HEADERS + 0x100 + 12 * n;
    let object = HALO_OBJECTS + 0x400 * n;
    put_byte(m, header + 3, r.below(3) as u8);
    word(m, header + 8, object);
    word(m, object, (r.u32() & 0xffff_0000) | n);
    word(m, object + 0xb4, (r.u32() & 0xffff_0000) | n);
    put_byte(m, object + 0x34b, u8::from(r.below(4) == 0));
    // The kinds 1 and 3 reach `0x000e4050`; its bytes, age and word are
    // seeded either side of each test.
    put_byte(m, object + 0x3dc, [0, 1, 1, 3][r.below(4) as usize]);
    put_byte(m, object + 0xc1, u8::from(r.below(4) == 0));
    put_byte(m, object + 0x348, u8::from(r.below(4) != 0));
    put_byte(m, object + 0x399, r.below(8) as u8);
    word(m, object + 0x14, if r.below(4) == 0 { r.u32() } else { 0xffff_ffff });
    word(m, deact::GAME_TIME, HALO_TIME);
    word(m, HALO_TIME, r.below(6) << 16);
    put_byte(m, object + 0x38b, if r.below(2) == 0 { 0xff } else { r.below(8) as u8 });
    for off in [0x354, 0x35c, 0x25c, 0x260, 0x358] {
        let v = match r.below(4) {
            0 => bits(r, -1.0, 1.0),
            1 => 0x8000_0000,
            2 => 1,
            _ => 0,
        };
        word(m, object + off, v);
    }
    let nodes = HALO_NODES + 0x200 * n;
    word(m, HALO_DEFINITIONS + 0x100 + 0xa0 * n + 0x70, nodes);
    put_byte(m, nodes + 0x60 * node + 0x44, [0, 1, 2, 1][r.below(4) as usize]);
    let data = HALO_TAG_DATA + 0x200 * n;
    word(m, HALO_TAGS + 16 * n + 8, data);
    word(m, data + 0x1ec, r.u32() & 0x2f);
}

/// The deactivation words of the island at `at` with `entities` entities
/// at `entity(i)` and motions at `motion(i)`: timers that make either
/// period fire, both or neither, a counter on either side of the limit,
/// and a deactivator of every kind.
fn seed_deactivation(r: &mut Rng, m: &mut FlatMemory, at: u32, entities: u32, entity: impl Fn(u32) -> u32, motion: impl Fn(u32) -> u32, base: u32) {
    let dt = f32::from_bits(m.read_u32(STEP_IN).unwrap());
    let (pa, pb) = (f32::from_bits(m.read_u32(WORLD + deact::WORLD_PERIOD_A).unwrap()), f32::from_bits(m.read_u32(WORLD + deact::WORLD_PERIOD_B).unwrap()));
    let path = r.below(4);
    let a = if path & 1 == 1 { pa - dt * float(r, 0.0, 0.9) } else { float(r, 0.0, pa - 2.0 * dt) };
    let b = if path & 2 == 2 { pb - dt * float(r, 0.0, 0.9) } else { float(r, 0.0, pb - 2.0 * dt) };
    word(m, at + deact::ISLAND_TIMER_A, a.to_bits());
    word(m, at + deact::ISLAND_TIMER_B, b.to_bits());
    put_byte(m, at + deact::ISLAND_COUNTER, [0, 3, 4, 5, 6, 0x80][r.below(6) as usize]);
    // Most islands rest or keep only by Havok's test; some have an entity
    // that never rests.
    let awake = r.below(3) == 0;
    for i in 0..entities {
        let kind = if awake { r.below(4) } else { 2 + r.below(2) };
        seed_deactivator(r, m, entity(i), motion(i), base + i, kind);
    }
}

fn seed_periods(r: &mut Rng, m: &mut FlatMemory) {
    word(m, WORLD + deact::WORLD_PERIOD_A, bits(r, 0.2, 1.0));
    word(m, WORLD + deact::WORLD_PERIOD_B, bits(r, 1.0, 4.0));
    word(m, STEP_IN, m.read_u32(STEP).unwrap());
    word(m, STEP_IN + 4, m.read_u32(STEP + 4).unwrap());
}

/// The arithmetic probes vary bit 6 to check that it has no DAZ effect.
/// Only use this synthetic state for entries that never reload MXCSR.
fn test_fpu(seed: u64) -> Fpu {
    let f = fpu(seed);
    Fpu { mxcsr: f.mxcsr | if seed % 5 == 0 { 0x40 } else { 0 }, ..f }
}

/// The dead stack and the argument slots, which the entries use as scratch.
fn clear_frame(ms: [&mut FlatMemory; 2], args: u32) {
    for m in ms {
        m.bytes[(STACK - 0x1000) as usize..(STACK + 4 + args) as usize].fill(0);
    }
}

fn deactivation_island(r: &mut Rng, mem: &mut FlatMemory) -> u32 {
    let entities = r.below(5);
    free_island(r, mem, entities);
    deactivator_vtables(mem);
    seed_periods(r, mem);
    seed_deactivation(r, mem, ISLAND, entities, |i| ENTITY + 0x100 * i, |i| MOTION + 0x200 * i, 0);
    entities
}

/// Islands of zero to four entities with deactivators of every kind, each
/// period firing or not: the timers, the counter, the references and the
/// out byte equal the lifted entry's, and eax is the out pointer.
#[test]
fn the_deactivation_test_matches_the_lifted_test() {
    let Some((image, base)) = ram() else { return };
    let mut code = phase_code(image);
    let (mut deactivated, mut kept) = (0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x316b_0000 + seed);
        let mut mem = base.clone();
        let entities = deactivation_island(&mut r, &mut mem);
        let fpu = test_fpu(seed);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let out = deact::test(&mut j, ISLAND, Some(OUT), STEP_IN, fpu).unwrap_or_else(|f| panic!("seed {seed}: declined {f:?}"));
        if out { deactivated += 1 } else { kept += 1 }
        let mut expected = before.clone();
        apply(&mut expected, j);
        let why = format!("seed {seed} ({entities} entities) {fpu:x?}");
        let after = run_this(&mut code, &mut mem, DEACTIVATION, ISLAND, &[OUT, STEP_IN], fpu);
        assert_eq!((after.eax, after.esp), (OUT, STACK + 12), "{why}: eax and ret 8");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}");
        assert_eq!(mem.bytes[OUT as usize], u8::from(out), "{why}: the out byte");
        clear_frame([&mut mem, &mut expected], 8);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    assert!(deactivated > 32 && kept > 32, "{deactivated} deactivated, {kept} kept");
}

fn test_cpu(fpu: Fpu) -> runtime::CpuAbi {
    let mut cpu = runtime::CpuAbi { ecx: ISLAND, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
    cpu.x87.control = fpu.control;
    cpu
}

/// The deactivation arm end to end: an audited call's prediction matches
/// the lifted answer, and an applied prediction leaves memory and the
/// registers as the lifted entry does.
#[test]
fn the_deactivation_arm_answers_as_the_lifted_test() {
    let Some((image, base)) = ram() else { return };
    let mut code = phase_code(image);
    for seed in 0..32u64 {
        let mut r = Rng(0x316c_0000 + seed);
        let mut mem = base.clone();
        deactivation_island(&mut r, &mut mem);
        for (i, v) in [EXIT, OUT, STEP_IN].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
        }
        let fpu = Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f };
        let cpu = test_cpu(fpu);
        let prediction = test_arm::capture(&cpu, &guest(&mem)).unwrap_or_else(|f| panic!("seed {seed}: declined {f:?}"));
        let mut lifted = mem.clone();
        let after = run_this(&mut code, &mut lifted, DEACTIVATION, ISLAND, &[OUT, STEP_IN], fpu);
        let mut answered = cpu;
        (answered.esp, answered.eax) = (after.esp, after.eax);
        assert!(prediction.matches(&answered, &guest(&lifted)), "seed {seed}: the audit matches the lifted answer");
        let mut applied = guest(&mem);
        let mut regs = cpu;
        assert!(prediction.apply(&mut regs, &mut applied), "seed {seed}");
        assert_eq!((regs.eax, regs.esp, regs.ebx, regs.ebp, regs.esi, regs.edi), (OUT, STACK + 12, 0x1111, 0x2222, 0x3333, 0x4444));
        let start = applied.mappings()[0].physical_start as usize;
        let mut model = FlatMemory { bytes: applied.physical_ram()[start..start + RAM].to_vec(), ..base.clone() };
        clear_frame([&mut lifted, &mut model], 8);
        assert_eq!(first_difference(&lifted, &model), None, "seed {seed}: first different byte");
    }
}

/// A deactivator slot the model does not know and the monitor stream: declined with nothing
/// written, each reason counted.
#[test]
fn deactivation_tests_the_model_does_not_cover_are_declined_and_counted() {
    let Some((_, base)) = ram() else { return };
    let cases: [(TestDecline, fn(&mut FlatMemory)); 2] = [
        (TestDecline::Deactivator, |m| word(m, DEACTIVATOR_VTABLES + 0x20 + deact::SLOT_A, 0x0012_3456)),
        (TestDecline::Monitor, |m| word(m, MONITOR_END, 0x0060_0900)),
    ];
    for (reason, spoil) in cases {
        let mut r = Rng(0xdec2_0000 + reason as u64);
        let mut mem = base.clone();
        free_island(&mut r, &mut mem, 1);
        deactivator_vtables(&mut mem);
        seed_periods(&mut r, &mut mem);
        // The first period fires on one entity with a Halo deactivator for
        // the object case and a Havok one otherwise.
        let period = mem.read_u32(WORLD + deact::WORLD_PERIOD_A).unwrap();
        word(&mut mem, ISLAND + deact::ISLAND_TIMER_A, period);
        let kind = 2;
        seed_deactivator(&mut r, &mut mem, ENTITY, MOTION, 0, kind);
        for (i, v) in [EXIT, OUT, STEP_IN].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
        }
        spoil(&mut mem);
        let mut cpu = test_cpu(Fpu { mxcsr: 0x1f80, control: 0x027f });
        let mut g = guest(&mem);
        let index = TestDecline::ALL.iter().position(|f| *f == reason).unwrap();
        let before = deact::fallbacks()[index].1;
        let declined = parity::status()[parity::index::DEACTIVATION].3;
        assert!(matches!(parity::deactivation_enter(&mut cpu, &mut g), Step::Guest), "{reason:?}");
        assert!(deact::fallbacks()[index].1 > before, "{reason:?} counted");
        assert!(parity::status()[parity::index::DEACTIVATION].3 > declined, "{reason:?} counted on the arm");
        assert_eq!(cpu.esp, STACK, "{reason:?}: the frame is the guest's");
        let start = g.mappings()[0].physical_start as usize;
        assert!(g.physical_ram()[start..start + RAM] == mem.bytes[..], "{reason:?}: nothing written");
    }
}

/// Island `k` past the first: its struct, entity array, entities and
/// motions, none shared with the first island's.
fn more_island(k: u32) -> (u32, u32, impl Fn(u32) -> u32, impl Fn(u32) -> u32) {
    let at = MORE_ISLANDS + 0x100 * k;
    let entities = MORE_ISLANDS + 0x1000 + 0x100 * k;
    (at, entities, move |i| MORE_ISLANDS + 0x2000 + 0x800 * k + 0x100 * i, move |i| MORE_ISLANDS + 0x8000 + 0x1000 * k + 0x200 * i)
}

/// A world of one to four active islands in a random list order: the
/// first a contact or a free island, the rest free; the deactivation test
/// on or off with timers that never deactivate, and the split pass on or
/// off over islands with nothing to split.
fn phase_world(r: &mut Rng, mem: &mut FlatMemory) -> (u32, bool) {
    let contact = r.below(2) == 0;
    let first = if contact {
        let (entities, constraints) = (1 + r.below(3), 1 + r.below(3));
        contact_island(r, mem, entities, constraints);
        motion_vtables(mem);
        integrate_words(mem, entities, constraints);
        entities
    } else {
        let entities = 1 + r.below(3);
        free_island(r, mem, entities);
        entities
    };
    deactivator_vtables(mem);
    seed_periods(r, mem);
    let islands = 1 + r.below(4);
    let mut list = vec![(ISLAND, first, ENTITY, MOTION)];
    for k in 1..islands {
        let (at, array, entity, motion) = more_island(k);
        let n = 1 + r.below(3);
        for (off, v) in [
            (sim_havok::island_integrate::ISLAND_WORLD, WORLD),
            (sim_havok::island_integrate::ISLAND_ENTITIES, array),
            (sim_havok::island_integrate::ISLAND_ENTITY_COUNT, n),
            (sim_havok::island_integrate::ISLAND_ACTION_COUNT, 0),
            (sim_havok::island_integrate::ISLAND_CONSTRAINT_COUNT, 0),
        ] {
            word(mem, at + off, v);
        }
        for i in 0..n {
            word(mem, array + 4 * i, entity(i));
            word(mem, entity(i) + island::ENTITY_MOTION, motion(i));
            seed_motion(r, mem, motion(i));
            word(mem, motion(i), VTABLES + 0x200 + 0x40 * r.below(6));
        }
        list.push((at, n, entity(0), motion(0)));
    }
    let test = r.below(3) != 0;
    for (k, &(at, n, entity0, motion0)) in list.iter().enumerate() {
        // Timers that never reach a deactivation: the second period never
        // fires, and the first finds an entity that never rests or a counter
        // below the limit.
        seed_deactivation(r, mem, at, n, |i| entity0 + 0x100 * i, |i| motion0 + 0x200 * i, 8 * k as u32);
        word(mem, at + deact::ISLAND_TIMER_B, 0);
        put_byte(mem, at + deact::ISLAND_COUNTER, r.below(5) as u8);
        put_byte(mem, at + phase::ISLAND_SPLIT, 0);
        put_byte(mem, at + phase::ISLAND_INTEGRATED, r.u32() as u8);
    }
    let mut order: Vec<u32> = list.iter().map(|l| l.0).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, r.below(i as u32 + 1) as usize);
    }
    for (i, at) in order.into_iter().enumerate() {
        word(mem, ISLAND_LIST + 4 * i as u32, at);
    }
    for (off, v) in [
        (phase::WORLD_ISLANDS, ISLAND_LIST),
        (phase::WORLD_ISLAND_COUNT, islands),
        (phase::WORLD_PENDING, 0),
        (phase::WORLD_ISLAND_LISTENERS, 0),
        (phase::WORLD_STEP_LISTENERS, 0),
        (phase::WORLD_STEP_LISTENER, 0),
        (phase::WORLD_MERGES, 0),
        (phase::WORLD_QUEUE, 0),
        (phase::WORLD_DEACTIVATE, 0),
        (phase::WORLD_RELEASES, [0, 0, 0xffff_fff0][r.below(3) as usize]),
        (phase::WORLD_ITERATIONS, r.below(5)),
        (phase::WORLD_SCALE, bits(r, 0.5, 1.5)),
    ] {
        word(mem, WORLD + off, v);
    }
    put_byte(mem, WORLD + phase::WORLD_DEACTIVATION, u8::from(test));
    put_byte(mem, WORLD + phase::WORLD_SPLIT, r.below(2) as u8);
    put_byte(mem, WORLD + phase::WORLD_LOCK, r.u32() as u8);
    (islands, test)
}

fn run_phase(code: &mut lifted::Original, mem: &mut FlatMemory, fpu: Fpu, why: &str) {
    let after = run_this(code, mem, PHASE, WORLD, &[STEP_IN], fpu);
    assert_eq!(after.esp, STACK + 8, "{why}: ret 4");
    let monitor = (mem.read_u32(MONITOR_END).unwrap(), mem.read_u32(MONITOR_HEAD).unwrap());
    assert_eq!((after.eax, after.ecx, after.edx), (monitor.0, monitor.1, u32::MAX), "{why}: eax, ecx, edx");
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}");
}

/// Worlds of one to four islands: the step terms, every island's
/// deactivation test and integrate in the phase's order, the split pass
/// and the flags equal the lifted phase's, the solver buffer included.
#[test]
fn integrate_phases_match_the_lifted_phase() {
    let Some((image, base)) = ram() else { return };
    let mut code = phase_code(image);
    let (mut run, mut declined, mut tested) = (0, 0, 0);
    for seed in 0..256u64 {
        let mut r = Rng(0x30fe_0000 + seed);
        let mut mem = base.clone();
        let (islands, test) = phase_world(&mut r, &mut mem);
        let fpu = test_fpu(seed);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        match phase::phase(&mut j, WORLD, STEP_IN, fpu) {
            Ok(out) => assert_eq!(out.islands, islands, "seed {seed}"),
            Err(reason) => {
                assert_eq!(reason, PhaseDecline::Island, "seed {seed}");
                declined += 1;
                continue;
            }
        }
        run += 1;
        tested += u32::from(test);
        let mut expected = before.clone();
        apply(&mut expected, j);
        let why = format!("seed {seed} ({islands} islands, test {test}) {fpu:x?}");
        run_phase(&mut code, &mut mem, fpu, &why);
        clear_frame([&mut mem, &mut expected], 4);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    assert!(declined <= run / 2 && tested > 32, "{run} run, {declined} declined, {tested} tested");
}

/// Pending work, a step listener, a deactivating island, an island to
/// split and the monitor stream: the phase model declines with nothing
/// written and counts each reason.
#[test]
fn phases_the_model_does_not_cover_are_declined_and_counted() {
    let Some((_, base)) = ram() else { return };
    let cases: [(PhaseDecline, fn(&mut FlatMemory)); 8] = [
        (PhaseDecline::Pending, |m| word(m, WORLD + phase::WORLD_PENDING, 1)),
        (PhaseDecline::Pending, |m| word(m, WORLD + phase::WORLD_QUEUE, 1)),
        (PhaseDecline::Pending, |m| word(m, WORLD + phase::WORLD_MERGES, 1)),
        (PhaseDecline::Listener, |m| word(m, WORLD + phase::WORLD_STEP_LISTENER, 0x40)),
        (PhaseDecline::Listener, |m| {
            // A step listener in the array.
            array_at(m, WORLD + book::WORLD_STEP_LISTENERS_DATA, BOOK + 0x720, &[0x1234], NOT_OWNED | 4);
        }),
        (PhaseDecline::Deactivate, |m| {
            // The second period fires on an island with no entity, and
            // its deactivation reaches a listener to call.
            put_byte(m, WORLD + phase::WORLD_DEACTIVATION, 1);
            word(m, ISLAND + deact::ISLAND_ENTITY_COUNT, 0);
            word(m, ISLAND + deact::ISLAND_TIMER_A, 0);
            word(m, ISLAND + deact::ISLAND_TIMER_B, m.read_u32(WORLD + deact::WORLD_PERIOD_B).unwrap());
            array_at(m, WORLD + book::WORLD_INACTIVE, BOOK + 0x500, &[], NOT_OWNED | 4);
            array_at(m, WORLD + book::WORLD_DEACTIVATION_LISTENERS, BOOK + 0x740, &[0x1234], NOT_OWNED | 4);
        }),
        (PhaseDecline::Split, |m| {
            put_byte(m, WORLD + phase::WORLD_SPLIT, 1);
            put_byte(m, ISLAND + phase::ISLAND_SPLIT, 1);
        }),
        (PhaseDecline::Monitor, |m| word(m, MONITOR_END, 0x0060_0900)),
    ];
    for (reason, spoil) in cases {
        let mut r = Rng(0xdec3_0000 + reason as u64);
        let mut mem = loop {
            let mut m = base.clone();
            phase_world(&mut r, &mut m);
            let view = Flat(&m);
            if phase::phase(&mut Journal::new(&view), WORLD, STEP_IN, Fpu { mxcsr: 0x1f80, control: 0x027f }).is_ok() {
                break m;
            }
        };
        word(&mut mem, STACK, EXIT);
        word(&mut mem, STACK + 4, STEP_IN);
        spoil(&mut mem);
        let index = PhaseDecline::ALL.iter().position(|f| *f == reason).unwrap();
        let before = phase::fallbacks()[index].1;
        // The model declines on a journal over the spoiled world; a declined
        // journal is dropped, so the guest memory is untouched.
        let untouched = mem.clone();
        let view = Flat(&mem);
        let mut j = Journal::new(&view);
        let got = phase::phase(&mut j, WORLD, STEP_IN, Fpu { mxcsr: 0x1f80, control: 0x027f });
        assert_eq!(got.err(), Some(reason), "{reason:?}");
        phase::count(reason);
        assert!(phase::fallbacks()[index].1 > before, "{reason:?} counted");
        assert!(first_difference(&mem, &untouched).is_none(), "{reason:?}: nothing written");
    }
}

// ---- the island bookkeeping inside the phase (`sim_havok::island_ops`)

use sim_havok::island_ops as book;

/// Scratch for the bookkeeping fixtures: pending items, the arrays the
/// world and the entities keep, and the null listener slots.
const BOOK: u32 = 0x006c_0000;
const NOT_OWNED: u32 = 0x8000_0000;

/// The phase's code with every callee the bookkeeping reaches, and the
/// allocator `heap` builds.
fn book_code(image: &Image) -> lifted::Original {
    let mut code = phase_code(image);
    for f in [
        0x30ce20, 0x30cc60, 0x318620, 0x318830, 0x30d400, 0x30d320, 0x30d390, 0x317fe0, 0x317280, 0x2d91d0, 0x2d8db0, 0x2d7020, 0x2d7090,
        0x1472c0, 0x147320, 0x22c3e0,
    ] {
        code.prime(f);
    }
    code
}

/// `0x001472c0(size, class)` on the dispatcher, run by the lifted
/// allocator: the block's address.
fn allocate(code: &mut lifted::Original, mem: &mut FlatMemory, size: u32, class: u32) -> u32 {
    let fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };
    run_this(code, mem, 0x1472c0, sim_havok::layout::DISPATCH_OBJECT, &[size, class], fpu).eax
}

/// An array header at `at` over `data` with `words` and `capacity` raw.
fn array_at(m: &mut FlatMemory, at: u32, data: u32, words: &[u32], capacity: u32) {
    word(m, at, data);
    word(m, at + 4, words.len() as u32);
    word(m, at + 8, capacity);
    for (i, w) in words.iter().enumerate() {
        word(m, data + 4 * i as u32, *w);
    }
}

/// A phase world with the bookkeeping `parts` asks for (bit 0 the islands
/// to deactivate first, 1 the entities to release, 2 listener arrays of
/// null slots, 3 an empty island for the split pass, 4 an island the
/// deactivation test deactivates in the loop), on a built heap.
fn book_world(r: &mut Rng, mem: &mut FlatMemory, code: &mut lifted::Original, parts: u32) {
    let at = |off: u32| WORLD + off;
    let listed = |m: &FlatMemory| -> Vec<u32> {
        (0..m.read_u32(at(phase::WORLD_ISLAND_COUNT)).unwrap()).map(|i| m.read_u32(ISLAND_LIST + 4 * i).unwrap()).collect()
    };
    // The world's own arrays, empty.
    array_at(mem, at(book::WORLD_INACTIVE), BOOK + 0x500, &[], NOT_OWNED | (1 + r.below(3)));
    array_at(mem, at(book::WORLD_DEACTIVATION_LISTENERS), BOOK + 0x740, &[], NOT_OWNED | 4);
    if parts & 4 != 0 {
        let nulls = |r: &mut Rng| vec![0; r.below(4) as usize];
        array_at(mem, at(book::WORLD_DEACTIVATION_LISTENERS), BOOK + 0x740, &nulls(r), NOT_OWNED | 4);
        array_at(mem, at(book::WORLD_ISLAND_LISTENERS_DATA), BOOK + 0x700, &nulls(r), NOT_OWNED | 4);
        array_at(mem, at(book::WORLD_STEP_LISTENERS_DATA), BOOK + 0x720, &nulls(r), NOT_OWNED | 4);
    }
    if parts & 8 != 0 {
        // An empty island the allocator handed out, with owned and
        // borrowed arrays, at a random place in the list, under the split
        // flag and no deactivation test.
        let island = allocate(code, mem, 0xb0, 0x2d);
        for off in (0..0xb0).step_by(4) {
            word(mem, island + off, 0);
        }
        word(mem, island, book::ISLAND_VTABLE);
        word(mem, island + 4, 0xb0 | (1 << 16));
        for (off, v) in [
            (sim_havok::island_integrate::ISLAND_WORLD, WORLD),
            (sim_havok::island_integrate::ISLAND_ENTITY_COUNT, 0),
            (sim_havok::island_integrate::ISLAND_ACTION_COUNT, 0),
            (sim_havok::island_integrate::ISLAND_CONSTRAINT_COUNT, 0),
        ] {
            word(mem, island + off, v);
        }
        for (capacity, data, shift) in [(0x94, 0x8c, 3), (0x88, 0x80, 3), (0x7c, 0x74, 3), (0x70, 0x68, 4), (0x60, 0x58, 2), (0x54, 0x4c, 2), (0x44, 0x3c, 2)] {
            if r.below(2) == 0 {
                word(mem, island + capacity, NOT_OWNED | r.below(4));
                word(mem, island + data, BOOK + 0x900);
            } else {
                let n = 1 + r.below(4);
                let block = allocate(code, mem, n << shift, 0x12);
                word(mem, island + capacity, n);
                word(mem, island + data, block);
            }
        }
        // The split byte, and the timers the test would read.
        put_byte(mem, island + phase::ISLAND_SPLIT, 1);
        put_byte(mem, WORLD + phase::WORLD_SPLIT, 1);
        put_byte(mem, WORLD + phase::WORLD_DEACTIVATION, 0);
        let n = mem.read_u32(at(phase::WORLD_ISLAND_COUNT)).unwrap();
        let slot = r.below(n + 1);
        for i in (slot..n).rev() {
            let v = mem.read_u32(ISLAND_LIST + 4 * i).unwrap();
            word(mem, ISLAND_LIST + 4 * (i + 1), v);
        }
        word(mem, ISLAND_LIST + 4 * slot, island);
        word(mem, at(phase::WORLD_ISLAND_COUNT), n + 1);
    }
    let islands = listed(mem);
    for (i, &island) in islands.iter().enumerate() {
        word(mem, island + book::ISLAND_INDEX, i as u32);
        put_byte(mem, island + book::ISLAND_ACTIVE, 1);
        let entities = mem.read_u32(island + deact::ISLAND_ENTITY_COUNT).unwrap();
        let array = mem.read_u32(island + deact::ISLAND_ENTITIES).unwrap();
        for e in 0..entities {
            let entity = mem.read_u32(array + 4 * e).unwrap();
            let listeners = BOOK + 0x800 + 0x40 * (i as u32 * 4 + e);
            let n = if parts & 4 != 0 { r.below(3) } else { 0 };
            array_at(mem, entity + book::ENTITY_LISTENERS, listeners, &vec![0; n as usize], NOT_OWNED | 4);
        }
    }
    if parts & 16 != 0 && parts & 8 == 0 {
        // The last-listed island has no entity and its second period
        // fires, with the split pass off: the test deactivates it.
        put_byte(mem, WORLD + phase::WORLD_DEACTIVATION, 1);
        put_byte(mem, WORLD + phase::WORLD_SPLIT, 0);
        let island = islands[islands.len() - 1];
        word(mem, island + deact::ISLAND_ENTITY_COUNT, 0);
        word(mem, island + deact::ISLAND_TIMER_A, 0);
        word(mem, island + deact::ISLAND_TIMER_B, mem.read_u32(WORLD + deact::WORLD_PERIOD_B).unwrap());
    }
    if parts & 1 != 0 {
        let k = (1 + r.below(2)).min(islands.len() as u32);
        let mut list = Vec::new();
        for j in 0..k {
            let item = BOOK + 0x100 * j;
            let island = if j + 1 == k && r.below(3) == 0 { 0 } else { islands[r.below(islands.len() as u32) as usize] };
            word(mem, item + book::ENTITY_ISLAND, island);
            word(mem, item + 4, (2 + r.below(3)) << 16 | 0xa0);
            list.push(item);
        }
        array_at(mem, at(book::WORLD_DEACTIVATE_LIST), BOOK + 0x400, &list, NOT_OWNED | 4);
        word(mem, at(phase::WORLD_DEACTIVATE), k);
    }
    if parts & 2 != 0 {
        let m = 1 + r.below(3);
        let mut list = Vec::new();
        for e in 0..m {
            let entity = BOOK + 0x1000 + 0x200 * e;
            for (a, off) in book::ENTITY_RELEASE_ARRAYS.into_iter().enumerate() {
                let n = r.below(6);
                let words: Vec<u32> = (0..n).map(|k| if r.below(3) == 0 { 0 } else { 0x1000 + k }).collect();
                array_at(mem, entity + off, BOOK + 0x2000 + 0x100 * (3 * e + a as u32), &words, NOT_OWNED | (n + r.below(3)));
            }
            word(mem, entity + 4, (2 + r.below(3)) << 16 | 0xa0);
            list.push(entity);
        }
        array_at(mem, at(book::WORLD_RELEASE_LIST), BOOK + 0x600, &list, NOT_OWNED | 4);
        word(mem, at(phase::WORLD_RELEASES), m);
    }
}

/// Worlds with each kind of bookkeeping pending, the lists and listener
/// arrays of null slots, an empty island to remove and an island the
/// loop deactivates, in either pool mode (growing the inactive array
/// through the allocator when its capacity is short): memory, the pools
/// and the flags equal the lifted phase's.
#[test]
fn the_phases_island_bookkeeping_matches_the_lifted_phase() {
    let Some((image, base)) = ram() else { return };
    let mut code = book_code(image);
    let (mut run, mut declined) = ([0u32; 5], 0);
    for seed in 0..320u64 {
        let mut r = Rng(0x30fe_8000 + seed);
        let mut mem = base.clone();
        heap(&mut code, &mut mem, 1 + (seed % 2) as u32);
        phase_world(&mut r, &mut mem);
        let parts = 1 + (seed % 31) as u32;
        book_world(&mut r, &mut mem, &mut code, parts);
        let fpu = test_fpu(seed);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        match phase::phase(&mut j, WORLD, STEP_IN, fpu) {
            Ok(_) => {}
            Err(reason) => {
                assert_eq!(reason, PhaseDecline::Island, "seed {seed} parts {parts:#x}");
                declined += 1;
                continue;
            }
        }
        for bit in 0..5 {
            run[bit] += (parts >> bit) & 1;
        }
        let mut expected = before.clone();
        apply(&mut expected, j);
        let why = format!("seed {seed} parts {parts:#x} {fpu:x?}");
        run_phase(&mut code, &mut mem, fpu, &why);
        clear_frame([&mut mem, &mut expected], 4);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    assert!(run.iter().all(|&n| n > 16) && declined < 160, "run by part {run:?}, {declined} declined");
}

/// Give a contact world the solver inputs that persist across retail steps.
fn corpus_solver_inputs(m: &mut FlatMemory) {
    // island() randomises stale offsets, including the level's. Only
    // listed motions get new offsets at 0x31c2e5. The level must refer
    // to the zeroed leading accumulator, never the end byte or a body.
    let entities = m.read_u32(ISLAND + integrate::ISLAND_ENTITY_COUNT).unwrap();
    word(m, MOTION + 0x200 * entities + island::MOTION_ACCUMULATOR, 0);

    // The world constructor (0x31082c..0x310851) stores 1/iterations
    // twice. Independent random scales make the builder's iterations/dt
    // and write-back's scaled dt amplify cached contact terms each step.
    let iterations = m.read_u32(WORLD + phase::WORLD_ITERATIONS).unwrap();
    assert!(iterations > 0);
    let scale = (1.0 / iterations as f32).to_bits();
    word(m, WORLD + phase::WORLD_SCALE, scale);
    word(m, INPUT + integrate::INPUT_PAIRS + 0x1c, scale);
}

/// The Havok corpus (docs/engine/sim-havok/sim-rewrite-havok.md, "9.3 Differential
/// tests", multi-step): seeded worlds stepped 600 times through the
/// integrate phase, once by the lifted phase and once by the model, each
/// step's writes landing on the state the step before left. A step the
/// model declines runs lifted on both sides, so the two stay in lockstep
/// and the decline is counted. The RAM must be equal byte for byte after
/// every step; history the phase carries (poses, velocities, deactivation
/// timers and counters, the integrated byte) is what a single step cannot
/// show. No island deactivates within the run. Keep all three stress
/// worlds and also require both contact worlds to solve every step with
/// the level and iteration scales set as in retail.
#[test]
fn the_integrate_phase_corpus_holds_for_600_steps() {
    const STEPS: u32 = 600;
    let Some((image, base)) = ram() else { return };
    let mut code = phase_code(image);
    let (mut modelled, mut declined) = (0u32, 0u32);
    let worlds = [(0u64, false), (1, false), (2, false), (1, true), (2, true)];
    let mut first_declines = Vec::new();
    for (seed, retail_inputs) in worlds {
        let mut r = Rng(0x0060_0000 + seed);
        let mut lifted = base.clone();
        let (islands, _) = phase_world(&mut r, &mut lifted);
        if retail_inputs {
            corpus_solver_inputs(&mut lifted);
        }
        // Both periods outlast the run, so the timers only accumulate: a
        // deactivation would call into the island removal, which the
        // fixture has no world for.
        word(&mut lifted, WORLD + deact::WORLD_PERIOD_A, 1.0e9f32.to_bits());
        word(&mut lifted, WORLD + deact::WORLD_PERIOD_B, 1.0e9f32.to_bits());
        let mut model = lifted.clone();
        let fpu = Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: [0x027f, 0x037f][seed as usize % 2] };
        let mut reported = false;
        for step in 0..STEPS {
            let why = format!("seed {seed} ({islands} islands, retail inputs {retail_inputs}) step {step} {fpu:x?}");
            run_phase(&mut code, &mut lifted, fpu, &why);
            let before = model.clone();
            let view = Flat(&before);
            let mut j = Journal::new(&view);
            let _ = island::take_detail();
            match phase::phase(&mut j, WORLD, STEP_IN, fpu) {
                Ok(out) => {
                    assert_eq!(out.islands, islands, "{why}");
                    if retail_inputs {
                        assert_eq!(out.solved, 1, "{why}: contact solve");
                    }
                    apply(&mut model, j);
                    modelled += 1;
                }
                Err(reason) => {
                    if !reported {
                        let detail = island::take_detail();
                        let message = format!("{why}: {reason:?}, island solve: {detail}");
                        assert!(!retail_inputs && seed != 0, "{message}");
                        eprintln!("{message}");
                        first_declines.push(message);
                        reported = true;
                    }
                    assert_eq!(reason, PhaseDecline::Island, "{why}");
                    run_phase(&mut code, &mut model, fpu, &why);
                    declined += 1;
                }
            }
            clear_frame([&mut lifted, &mut model], 4);
            assert_eq!(first_difference(&lifted, &model), None, "{why}: first different byte");
        }
    }
    assert!(modelled >= worlds.len() as u32 * STEPS / 2,
        "{modelled} steps modelled, {declined} declined, first declines: {first_declines:?}");
}

// ---- the structure polygon builder `0x001edd00` ----------------------------

use engine::sim_physics::structure_polygon::{self as polygon_arm, Plan};
use sim_havok::structure::{self as structure, Refusal};

const BUILDER: u32 = 0x001e_dd00;
const POLY_BSP: u32 = 0x0070_0000;
const POLY_RECORD: u32 = 0x0070_0100;
const POLY_EDGES: u32 = 0x0070_1000;
const POLY_VERTICES: u32 = 0x0070_8000;
const POLY_SHAPE: u32 = 0x0072_0000;
const POLY_TRANSFORM: u32 = 0x0072_1000;

/// The builder's arguments for a seeded call.
struct PolyCall {
    args: structure::Args,
    vertices: u32,
}

/// A surface whose ring of three to eight edges takes each edge from
/// either side, at scattered edge and vertex indices, with raw vertex
/// words (a NaN or a denormal now and then), and on odd seeds a transform
/// whose scale is one or not.
fn poly_surface(r: &mut Rng, m: &mut FlatMemory, transformed: bool) -> PolyCall {
    let n = 3 + r.below(6);
    poly_ring(r, m, transformed, n)
}

/// [`poly_surface`] with a ring of `n` edges.
fn poly_ring(r: &mut Rng, m: &mut FlatMemory, transformed: bool, n: u32) -> PolyCall {
    let surface = r.below(0x8000);
    word(m, POLY_BSP + structure::BSP_SURFACES, POLY_RECORD.wrapping_sub(surface.wrapping_mul(8)));
    word(m, POLY_BSP + structure::BSP_EDGES, POLY_EDGES);
    word(m, POLY_BSP + structure::BSP_VERTICES, POLY_VERTICES);
    let mut edges: Vec<u32> = Vec::new();
    while edges.len() < n as usize {
        let e = r.below(2000);
        if !edges.contains(&e) {
            edges.push(e);
        }
    }
    word(m, POLY_RECORD, (edges[0] << 16) | (r.u32() & 0xffff));
    word(m, POLY_RECORD + 4, r.u32());
    for i in 0..n as usize {
        let at = POLY_EDGES + 12 * edges[i];
        let next = edges[(i + 1) % n as usize];
        let vertex = r.below(4000);
        let other = |r: &mut Rng| loop {
            let v = r.u32() & 0xffff;
            if v != surface {
                break v;
            }
        };
        let (left, right) = (other(r), other(r));
        if r.below(2) == 0 {
            // The surface on the left: start and forward.
            word(m, at, vertex | (r.u32() & 0xffff) << 16);
            word(m, at + 4, next | (r.u32() & 0xffff) << 16);
            word(m, at + 8, surface | right << 16);
        } else {
            word(m, at, (r.u32() & 0xffff) | vertex << 16);
            word(m, at + 4, (r.u32() & 0xffff) | next << 16);
            word(m, at + 8, left | surface << 16);
        }
        for k in 0..4 {
            let v = match r.below(16) {
                0 => 0x7fc0_0000 | (r.u32() & 0xffff),
                1 => r.u32() & 0x007f_ffff,
                _ => bits(r, -500.0, 500.0),
            };
            word(m, POLY_VERTICES + 16 * vertex + 4 * k, v);
        }
    }
    random_bytes(r, m, POLY_SHAPE, 0x20 + 16 * n + 0x40);
    let transform = if transformed {
        let scale = if r.below(2) == 0 { 1.0f32.to_bits() } else { bits(r, 0.5, 2.0) };
        word(m, POLY_TRANSFORM, scale);
        for i in 1..13 {
            word(m, POLY_TRANSFORM + 4 * i, bits(r, -2.0, 2.0));
        }
        POLY_TRANSFORM
    } else {
        0
    };
    PolyCall {
        args: structure::Args { shape: POLY_SHAPE, transform, bsp: POLY_BSP, flag: r.u32() as u8, owner: r.u32(), surface, tail: r.u32() },
        vertices: n,
    }
}

fn poly_stack(m: &mut FlatMemory, a: &structure::Args) {
    for (i, v) in [EXIT, a.bsp, u32::from(a.flag), a.owner, a.surface, a.tail].into_iter().enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

/// Run the lifted builder and check its registers; returns its MXCSR.
fn run_builder(code: &mut lifted::Original, m: &mut FlatMemory, a: &structure::Args, mxcsr: u32, why: &str) -> u32 {
    poly_stack(m, a);
    let mut cpu = Cpu { gpr: [0, a.shape, 0, 0x1111, STACK, 0x2222, 0x3333, a.transform], eip: BUILDER, ..Cpu::default() };
    cpu.mxcsr = mxcsr;
    run(code, &mut cpu, m);
    let after = abi_cpu(&cpu);
    assert_eq!((after.eax, after.ecx, after.edx, after.esp), (a.shape, a.shape, a.tail, STACK + 0x18), "{why}: eax, ecx, edx, ret 0x14");
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, a.transform), "{why}");
    after.mxcsr
}

fn builder_code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    code.prime(BUILDER);
    code
}

/// The builder's entry registers for `a`, with `mxcsr`.
fn poly_cpu(a: &structure::Args, mxcsr: u32) -> runtime::CpuAbi {
    runtime::CpuAbi { ecx: a.shape, edi: a.transform, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, esp: STACK, mxcsr, ..runtime::CpuAbi::default() }
}

/// The guest's RAM as a flat memory.
fn flat(g: &Guest, base: &FlatMemory) -> FlatMemory {
    let start = g.mappings()[0].physical_start as usize;
    FlatMemory { bytes: g.physical_ram()[start..start + RAM].to_vec(), ..base.clone() }
}

/// Seeded surfaces, untransformed and transformed under every rounding
/// mode: the shape's words and the MXCSR flags equal the lifted builder's,
/// byte for byte.
#[test]
fn structure_polygons_match_the_lifted_builder() {
    let Some((image, base)) = ram() else { return };
    let mut code = builder_code(image);
    for seed in 0..512u64 {
        let mut r = Rng(0x1edd_0000 + seed);
        let mut mem = base.clone();
        let call = poly_surface(&mut r, &mut mem, seed % 2 == 1);
        let mxcsr = 0x1f80 | ((seed / 2 % 4) as u32) << 13;
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let mut env = mxcsr;
        let n = structure::build_in(&mut j, &call.args, &mut env).unwrap_or_else(|f| panic!("seed {seed}: refused {f:?}"));
        assert_eq!(n, call.vertices, "seed {seed}");
        let mut expected = before.clone();
        apply(&mut expected, j);
        let why = format!("seed {seed} ({n} vertices, transform {:#x}) mxcsr {mxcsr:#x}", call.args.transform);
        let lifted_mxcsr = run_builder(&mut code, &mut mem, &call.args, mxcsr, &why);
        assert_eq!(lifted_mxcsr, env, "{why}: the MXCSR flags");
        clear_frame([&mut mem, &mut expected], 0x14);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
}

/// The entry end to end: a captured call's prediction matches the lifted
/// answer, and the answered call leaves memory and the registers as it does.
#[test]
fn the_polygon_entry_answers_as_the_lifted_builder() {
    let Some((image, base)) = ram() else { return };
    let mut code = builder_code(image);
    for seed in 0..32u64 {
        let mut r = Rng(0x1ede_0000 + seed);
        let mut mem = base.clone();
        let call = poly_surface(&mut r, &mut mem, seed % 2 == 1);
        poly_stack(&mut mem, &call.args);
        let cpu = poly_cpu(&call.args, 0x1f80);
        let Ok(Plan::Answer(prediction)) = polygon_arm::capture(&cpu, &guest(&mem)) else { panic!("seed {seed}: no held answer") };
        assert_eq!(prediction.vertices, call.vertices);
        let mut lifted = mem.clone();
        let lifted_mxcsr = run_builder(&mut code, &mut lifted, &call.args, 0x1f80, &format!("seed {seed}"));
        let mut answered = cpu;
        (answered.eax, answered.edx, answered.esp, answered.mxcsr) = (POLY_SHAPE, call.args.tail, STACK + 0x18, lifted_mxcsr);
        assert!(prediction.matches(&answered, &guest(&lifted)), "seed {seed}: the prediction matches the lifted answer");
        let mut applied = guest(&mem);
        let mut regs = cpu;
        let (target, built) = polygon_arm::answer(&mut regs, &mut applied).unwrap();
        assert_eq!((target, built), (EXIT, Ok(call.vertices)), "seed {seed}");
        assert_eq!((regs.eax, regs.ecx, regs.edx, regs.esp, regs.mxcsr), (POLY_SHAPE, POLY_SHAPE, call.args.tail, STACK + 0x18, lifted_mxcsr));
        let mut model = flat(&applied, &base);
        clear_frame([&mut lifted, &mut model], 0x14);
        assert_eq!(first_difference(&lifted, &model), None, "seed {seed}: first different byte");
    }
}

/// The calls the builder once sent to its lifted body, where retail's
/// behaviour is defined: an unaligned shape (retail's unaligned stores),
/// a transform under an MXCSR with an exception unmasked that nothing
/// raises, and stores that share physical bytes through an aliased
/// mapping (retail's order decides). Each is answered as retail answers it.
#[test]
fn polygons_retail_defines_are_answered_as_the_lifted_builder() {
    let Some((image, base)) = ram() else { return };
    let mut code = builder_code(image);
    for (case, transformed, mxcsr) in [("unaligned", false, 0x1f80), ("unaligned", true, 0x1f80), ("unmasked", true, 0x1f00), ("unmasked", false, 0x1f00)] {
        for seed in 0..16u64 {
            let mut r = Rng(0xdef0_0000 + seed);
            let mut mem = base.clone();
            let mut call = poly_surface(&mut r, &mut mem, transformed);
            if case == "unaligned" {
                call.args.shape = POLY_SHAPE + 1 + (seed % 3) as u32;
            }
            poly_stack(&mut mem, &call.args);
            let why = format!("{case} seed {seed} mxcsr {mxcsr:#x}");
            let mut lifted = mem.clone();
            let lifted_mxcsr = run_builder(&mut code, &mut lifted, &call.args, mxcsr, &why);
            let mut g = guest(&mem);
            let mut cpu = poly_cpu(&call.args, mxcsr);
            let (_, built) = polygon_arm::answer(&mut cpu, &mut g).unwrap();
            assert_eq!(built, Ok(call.vertices), "{why}");
            assert_eq!((cpu.eax, cpu.edx, cpu.esp, cpu.mxcsr), (call.args.shape, call.args.tail, STACK + 0x18, lifted_mxcsr), "{why}");
            let mut model = flat(&g, &base);
            clear_frame([&mut lifted, &mut model], 0x14);
            assert_eq!(first_difference(&lifted, &model), None, "{why}: first different byte");
        }
    }
    // Aliased: two virtual pages over one physical page, the shape across
    // them so that vertex 254 (`+0x1000`) shares bytes with the header
    // (`+0x00`). Retail stores in order: the header, the vertices over it,
    // then the tail at `+0x08` over vertex 254's `z`.
    const W1: u32 = 0x0100_0000;
    let mut r = Rng(0xa11a_5000);
    let mut mem = base.clone();
    let mut call = poly_ring(&mut r, &mut mem, false, 255);
    poly_stack(&mut mem, &call.args);
    let mut lifted = mem.clone();
    run_builder(&mut code, &mut lifted, &call.args, 0x1f80, "aliased");
    let len = 0x20 + 16 * 255;
    let mut want = lifted.bytes[POLY_SHAPE as usize..(POLY_SHAPE + len) as usize].to_vec();
    let top: Vec<u8> = want[0x1000..0x1010].to_vec();
    want[..0x10].copy_from_slice(&top);
    want[8..12].copy_from_slice(&call.args.tail.to_le_bytes());
    want[0x1008..0x100c].copy_from_slice(&call.args.tail.to_le_bytes());
    let mut g = guest(&mem);
    let page = g.mappings()[0].physical_start + 0x0074_0000;
    g.map(W1, 0x1000, page, Permissions::RW).unwrap();
    g.map(W1 + 0x1000, 0x1000, page, Permissions::RW).unwrap();
    call.args.shape = W1 + 0xff0;
    let mut cpu = poly_cpu(&call.args, 0x1f80);
    assert!(matches!(polygon_arm::capture(&cpu, &g), Ok(Plan::Direct(_))), "the stores alias");
    let (_, built) = polygon_arm::answer(&mut cpu, &mut g).unwrap();
    assert_eq!(built, Ok(255));
    assert_eq!((cpu.eax, cpu.edx, cpu.esp), (call.args.shape, call.args.tail, STACK + 0x18));
    let mut got = vec![0u8; len as usize];
    g.read_bytes(call.args.shape, &mut got, 1).unwrap();
    assert!(got == want, "aliased: the shape is retail's, in retail's order");
}

/// The calls retail has no defined answer for, one per reason: an
/// unmapped read, a ring that never closes, a raised unmasked exception,
/// an unwritable store and a store into the builder's frame. Each gets the
/// empty shape and the frame popped; nothing else is written.
#[test]
fn polygons_retail_does_not_define_get_the_empty_shape() {
    let Some((_, base)) = ram() else { return };
    for reason in Refusal::ALL {
        let mut r = Rng(0xdec4_0000 + reason as u64);
        let mut mem = base.clone();
        let mut call = poly_surface(&mut r, &mut mem, reason == Refusal::Float);
        let mut mxcsr = 0x1f80;
        match reason {
            Refusal::Fault => word(&mut mem, POLY_BSP + structure::BSP_VERTICES, 0x0f00_0000),
            Refusal::Ring => {
                // Leave room for the entire walk below the BSP and away from the stack.
                call.args.shape = POLY_BSP - (structure::field::VERTICES + 16 * structure::MAX_RING);
                random_bytes(&mut r, &mut mem, call.args.shape, structure::field::VERTICES);
                // Retail selects the next half-word by the right surface (0x1edd6c).
                // Loop the second edge to itself so the walk never returns to the first.
                let first = mem.read_u32(POLY_RECORD).unwrap() >> 16;
                let at = POLY_EDGES + 12 * first;
                let right = (mem.read_u32(at + 8).unwrap() >> 16) as i16 as u32;
                let next = mem.read_u32(at + 4).unwrap();
                let second = if right == call.args.surface { next >> 16 } else { next & 0xffff };
                word(&mut mem, POLY_EDGES + 12 * second + 4, second | second << 16);
            }
            // A signalling NaN scale under an unmasked invalid.
            Refusal::Float => {
                word(&mut mem, POLY_TRANSFORM, 0x7fa0_0000);
                mxcsr = 0x1f00;
            }
            // The vertices run past the end of the guest's memory.
            Refusal::Unwritable => call.args.shape = RAM as u32 - 0x30,
            Refusal::Frame => call.args.shape = STACK - 0x10,
        }
        poly_stack(&mut mem, &call.args);
        let mut g = guest(&mem);
        let mut cpu = poly_cpu(&call.args, mxcsr);
        assert_eq!(polygon_arm::capture(&cpu, &g).err(), Some(reason), "{reason:?}");
        let (target, built) = polygon_arm::answer(&mut cpu, &mut g).unwrap();
        assert_eq!((target, built), (EXIT, Err(reason)));
        assert_eq!((cpu.eax, cpu.ecx, cpu.esp, cpu.mxcsr), (call.args.shape, call.args.shape, STACK + 0x18, mxcsr), "{reason:?}");
        let mut want = mem.clone();
        let shape = call.args.shape;
        assert!(want.load(shape + 6, &1u16.to_le_bytes()) && want.load(shape + 8, &0u32.to_le_bytes()));
        word(&mut want, shape, structure::EMPTY_VTABLE);
        // The frame case puts the empty shape inside the frame itself.
        let got = flat(&g, &base);
        assert_eq!(first_difference(&got, &want), None, "{reason:?}: only the empty shape is written");
    }
}

/// Every surface of every collision BSP on the disc, structure and
/// ordinary tags, built as `0x001ee4d0` builds it: the shape equals the
/// lifted builder's. The BSP's surface, edge and vertex blocks are copied
/// to fresh RAM with the header's addresses rebased.
#[test]
#[ignore = "reads the owner's Halo 2 ISO (H2_DISC) and XBE (H2_XBE)"]
fn every_disc_surface_polygon_matches_the_lifted_builder() {
    use crate::sim_collision_differential::disc::{bsp_headers, for_each_tag};
    use map::FourCC;
    const BLOCKS: u32 = 0x0100_0000;
    let Some((image, base)) = ram() else { panic!("set H2_XBE to run the disc sweep") };
    let mut code = builder_code(image);
    let mut mem = base.clone();
    mem.bytes.resize(0x0400_0000, 0);
    let span = POLY_SHAPE as usize..POLY_SHAPE as usize + 0x20 + 16 * 256;
    let (mut surfaces, mut bsps, mut declined) = (0u64, 0u64, 0u64);
    let (coll, sbsp) = (FourCC(*b"coll"), FourCC(*b"sbsp"));
    for_each_tag(&[coll, sbsp], |label, group, view, address| {
        for header in bsp_headers(view, group, address) {
            let mut at = BLOCKS;
            let mut count = [0u32; 8];
            for (i, stride) in sim_collision::bsp::block::STRIDE.into_iter().enumerate() {
                let n = u32::from_le_bytes(header[8 * i..8 * i + 4].try_into().unwrap());
                let source = u32::from_le_bytes(header[8 * i + 4..8 * i + 8].try_into().unwrap());
                word(&mut mem, POLY_BSP + 8 * i as u32, n);
                if i < sim_collision::bsp::block::SURFACES {
                    continue;
                }
                let bytes = view.range(source, u64::from(n) * u64::from(stride)).unwrap();
                assert!((at as usize + bytes.len()) < mem.bytes.len(), "{label}: blocks fit");
                mem.bytes[at as usize..at as usize + bytes.len()].copy_from_slice(bytes);
                word(&mut mem, POLY_BSP + 8 * i as u32 + 4, at);
                count[i] = n;
                at = (at + bytes.len() as u32 + 15) & !15;
            }
            bsps += 1;
            for surface in 0..count[sim_collision::bsp::block::SURFACES] {
                let a = structure::Args { shape: POLY_SHAPE, transform: 0, bsp: POLY_BSP, flag: 0, owner: 0, surface, tail: 0 };
                mem.bytes[span.clone()].fill(0);
                let writes = {
                    let view = Flat(&mem);
                    let mut j = Journal::new(&view);
                    if structure::build(&mut j, &a, 0x1f80).is_err() {
                        declined += 1;
                        continue;
                    }
                    j.finish()
                };
                let mut expected = vec![0u8; span.len()];
                for (&w, &v) in &writes {
                    let off = (w as usize).checked_sub(span.start).filter(|&o| o + 4 <= span.len());
                    let off = off.unwrap_or_else(|| panic!("{label} surface {surface}: a store outside the shape at {w:#x}"));
                    expected[off..off + 4].copy_from_slice(&v.to_le_bytes());
                }
                let why = format!("{label} surface {surface}");
                run_builder(&mut code, &mut mem, &a, 0x1f80, &why);
                assert!(mem.bytes[span.clone()] == expected[..], "{why}: the shape differs");
                surfaces += 1;
            }
            mem.bytes[BLOCKS as usize..at as usize].fill(0);
        }
    });
    eprintln!("structure polygons: {surfaces} surfaces over {bsps} BSPs equal the lifted builder; {declined} declined");
    assert!(surfaces > 0 && declined == 0, "{declined} surfaces declined");
}

// The convex agent's process call `0x002eeb40` (sim_havok::convex,
// docs/engine/sim-havok/havok-convex.md): the separated-pair path against the
// lifted call.

use engine::sim_physics::convex_agent as convex_arm;
use sim_havok::convex::{self as convex, Fallback as ConvexDecline};

const CONVEX: u32 = 0x002e_eb40;
const CONVEX_AGENT: u32 = 0x0075_0000;
const CONVEX_A: u32 = 0x0075_1000;
const CONVEX_B: u32 = 0x0075_1100;
const CONVEX_MOTION_A: u32 = 0x0075_2000;
const CONVEX_MOTION_B: u32 = 0x0075_2100;
const CONVEX_MANAGER: u32 = 0x0075_3000;
const CONVEX_INPUT: u32 = 0x0075_4000;
const CONVEX_OUTPUT: u32 = 0x0075_5000;
const CONVEX_ARGS: [u32; 4] = [CONVEX_A, CONVEX_B, CONVEX_INPUT, CONVEX_OUTPUT];

fn convex_code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [CONVEX, 0x3029d0] {
        code.prime(f);
    }
    code
}

/// One pair: both collidables' motions (two positions, an allowance in the
/// first's `w`), the agent's axis and bound, no manifold points. Bounds
/// near the reach land on both sides of zero.
fn convex_pair(r: &mut Rng, m: &mut FlatMemory) {
    word(m, CONVEX_A, 0x0076_0000 + r.below(0x100) * 16);
    word(m, CONVEX_B, 0x0076_8000 + r.below(0x100) * 16);
    for (collidable, motion) in [(CONVEX_A, CONVEX_MOTION_A), (CONVEX_B, CONVEX_MOTION_B)] {
        word(m, collidable + convex::COLLIDABLE_MOTION, motion);
        let from: [f32; 3] = std::array::from_fn(|_| float(r, -10.0, 10.0));
        put_lanes(m, motion + convex::MOTION_FROM, [from[0], from[1], from[2], float(r, 0.0, 0.2)]);
        let to: [f32; 3] = std::array::from_fn(|i| from[i] + float(r, -0.3, 0.3));
        put_lanes(m, motion + convex::MOTION_TO, [to[0], to[1], to[2], float(r, -1.0, 1.0)]);
    }
    let axis: [f32; 3] = std::array::from_fn(|_| float(r, -1.0, 1.0));
    put_lanes(m, CONVEX_AGENT + convex::field::AXIS, [axis[0], axis[1], axis[2], float(r, -1.0, 1.0)]);
    let bound = if r.below(4) == 0 { float(r, 0.0, 0.8) } else { float(r, 0.5, 3.0) };
    word(m, CONVEX_AGENT + convex::field::BOUND, bound.to_bits());
    word(m, CONVEX_AGENT + convex::field::MANAGER, CONVEX_MANAGER);
    word(m, CONVEX_AGENT + convex::field::POINTS, 0);
}

fn check_convex_regs(after: &runtime::CpuAbi, head: u32, why: &str) {
    assert_eq!(
        (after.eax, after.ecx, after.edx, after.esp),
        (CONVEX_AGENT + convex::field::POINTS, head, CONVEX_MANAGER, STACK + 0x14),
        "{why}: eax, ecx, edx, ret 0x10"
    );
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}");
}

/// Seeded separated pairs under every rounding mode: the bound the model
/// stores equals the lifted call's, byte for byte, and the registers too.
/// Pairs whose bound reaches zero are the closest-feature query's.
#[test]
fn separated_convex_pairs_match_the_lifted_process_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = convex_code(image);
    let head = base.read_u32(MONITOR_HEAD).unwrap();
    let (mut answered, mut closest) = (0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x2eeb_0000 + seed);
        let mut mem = base.clone();
        convex_pair(&mut r, &mut mem);
        let fpu = test_fpu(seed);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let args = convex::Args { agent: CONVEX_AGENT, a: CONVEX_A, b: CONVEX_B };
        let cached = convex::cached_separation(&j, &args, fpu).unwrap();
        assert_eq!(j.writes().count(), 0);
        match convex::process(&mut j, &args, fpu) {
            Ok(result) => {
                assert_eq!(cached, Some(result.bound));
                answered += 1;
            }
            Err(ConvexDecline::Closest) => {
                assert_eq!(cached, None);
                closest += 1;
                continue;
            }
            Err(f) => panic!("seed {seed}: declined {f:?}"),
        }
        let mut expected = before.clone();
        apply(&mut expected, j);
        let why = format!("seed {seed} {fpu:x?}");
        let after = run_this(&mut code, &mut mem, CONVEX, CONVEX_AGENT, &CONVEX_ARGS, fpu);
        check_convex_regs(&after, head, &why);
        clear_frame([&mut mem, &mut expected], 0x10);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    assert!(answered > 256 && closest > 16, "{answered} answered, {closest} closest");
}

fn convex_cpu(fpu: Fpu) -> runtime::CpuAbi {
    let mut cpu = runtime::CpuAbi { ecx: CONVEX_AGENT, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
    cpu.x87.control = fpu.control;
    cpu
}

fn convex_stack(m: &mut FlatMemory) {
    for (i, v) in std::iter::once(EXIT).chain(CONVEX_ARGS).enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

/// The arm end to end: an audited call's prediction matches the lifted
/// answer, and an applied one leaves memory and the registers as it does.
#[test]
fn the_convex_arm_answers_as_the_lifted_process_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = convex_code(image);
    let head = base.read_u32(MONITOR_HEAD).unwrap();
    let mut checked = 0;
    for seed in 0..64u64 {
        let mut r = Rng(0x2eec_0000 + seed);
        let mut mem = base.clone();
        convex_pair(&mut r, &mut mem);
        convex_stack(&mut mem);
        let fpu = Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f };
        let cpu = convex_cpu(fpu);
        let prediction = match convex_arm::capture(&cpu, &guest(&mem)) {
            Ok(p) => p,
            Err(ConvexDecline::Closest) => continue,
            Err(f) => panic!("seed {seed}: declined {f:?}"),
        };
        let mut lifted = mem.clone();
        let after = run_this(&mut code, &mut lifted, CONVEX, CONVEX_AGENT, &CONVEX_ARGS, fpu);
        assert_eq!(lifted.read_u32(CONVEX_AGENT + convex::field::BOUND), Some(prediction.bound), "seed {seed}");
        assert!(prediction.matches(&after, &guest(&lifted)), "seed {seed}: the audit matches the lifted answer");
        let mut applied = guest(&mem);
        let mut regs = cpu;
        assert!(prediction.apply(&mut regs, &mut applied), "seed {seed}");
        check_convex_regs(&regs, head, &format!("seed {seed}"));
        let start = applied.mappings()[0].physical_start as usize;
        let mut model = FlatMemory { bytes: applied.physical_ram()[start..start + RAM].to_vec(), ..base.clone() };
        clear_frame([&mut lifted, &mut model], 0x10);
        assert_eq!(first_difference(&lifted, &model), None, "seed {seed}: first different byte");
        checked += 1;
    }
    assert!(checked > 24, "{checked} answered");
}

/// A bound at zero, a manifold with points, an unmasked MXCSR, the monitor
/// stream and an unaligned motion: declined with nothing written, each
/// reason counted.
#[test]
fn convex_calls_the_model_does_not_cover_are_declined_and_counted() {
    let Some((_, base)) = ram() else { return };
    let cases: [(ConvexDecline, fn(&mut FlatMemory, &mut runtime::CpuAbi)); 5] = [
        (ConvexDecline::Closest, |m, _| {
            // A spent bound whose shape has no ported virtual.
            word(m, CONVEX_AGENT + convex::field::BOUND, 0);
            word(m, UNPORTED_VTABLE + closest::SUPPORT, 0x0012_3450);
            word(m, UNPORTED_VTABLE + closest::VERTICES, 0x0012_3460);
            let shape = m.read_u32(CONVEX_A).unwrap();
            word(m, shape, UNPORTED_VTABLE);
        }),
        (ConvexDecline::Points, |m, _| word(m, CONVEX_AGENT + convex::field::POINTS, 2)),
        (ConvexDecline::Float, |_, cpu| cpu.mxcsr = 0x1f00),
        (ConvexDecline::Monitor, |m, _| word(m, MONITOR_END, 0x0060_0900)),
        (ConvexDecline::Memory, |m, _| word(m, CONVEX_A + convex::COLLIDABLE_MOTION, CONVEX_MOTION_A + 4)),
    ];
    for (reason, spoil) in cases {
        let mut r = Rng(0xdec5_0000 + reason as u64);
        let mut mem = base.clone();
        convex_pair(&mut r, &mut mem);
        // Far apart: separated whatever the motions.
        word(&mut mem, CONVEX_AGENT + convex::field::BOUND, 100.0f32.to_bits());
        convex_stack(&mut mem);
        let mut cpu = convex_cpu(Fpu { mxcsr: 0x1f80, control: 0x027f });
        spoil(&mut mem, &mut cpu);
        let mut g = guest(&mem);
        let index = ConvexDecline::ALL.iter().position(|f| *f == reason).unwrap();
        let before = convex::fallbacks()[index].1;
        let declined = parity::status()[parity::index::CONVEX_AGENT].3;
        assert!(matches!(parity::convex_enter(&mut cpu, &mut g), Step::Guest), "{reason:?}");
        assert!(convex::fallbacks()[index].1 > before, "{reason:?} counted");
        assert!(parity::status()[parity::index::CONVEX_AGENT].3 > declined, "{reason:?} counted on the arm");
        assert_eq!(cpu.esp, STACK, "{reason:?}: the frame is the guest's");
        let start = g.mappings()[0].physical_start as usize;
        assert!(g.physical_ram()[start..start + RAM] == mem.bytes[..], "{reason:?}: nothing written");
    }
}

// The closest-feature query's leaves (sim_havok::gjk,
// docs/engine/sim-havok/havok-convex.md, "The query path") against the lifted
// functions, each seeded under every rounding mode.

use sim_havok::gjk;

const GJK_STATE: u32 = 0x0077_0000;
const GJK_IN: u32 = 0x0077_1000;
const GJK_OUT: u32 = 0x0077_2000;

fn gjk_code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [0x2da4d0, 0x2da6e0, 0x303360, 0x308590, 0x3032c0, 0x303540, 0x303110, 0x3037a0] {
        code.prime(f);
    }
    code
}

/// A float that is sometimes zero or an exact small integer, so equal,
/// parallel and degenerate cases come up.
fn coord(r: &mut Rng) -> f32 {
    match r.below(8) {
        0 => 0.0,
        1 => (r.below(5) as f32) - 2.0,
        _ => float(r, -4.0, 4.0),
    }
}

fn seed_vector(r: &mut Rng, m: &mut FlatMemory, at: u32) -> [f32; 4] {
    let v = [coord(r), coord(r), coord(r), coord(r)];
    put_lanes(m, at, v);
    v
}

/// Run the model on a journal over `before`, then the lifted function;
/// the bytes outside the frame must agree. Returns the lifted registers.
fn gjk_compare(
    code: &mut lifted::Original,
    mem: &mut FlatMemory,
    eip: u32,
    this: u32,
    args: &[u32],
    fpu: Fpu,
    model: impl FnOnce(&mut Journal) -> Result<(), sim_havok::convex::Fallback>,
    why: &str,
) -> runtime::CpuAbi {
    let before = mem.clone();
    let view = Flat(&before);
    let mut j = Journal::new(&view);
    model(&mut j).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
    let mut expected = before.clone();
    apply(&mut expected, j);
    let after = run_this(code, mem, eip, this, args, fpu);
    clear_frame([&mut *mem, &mut expected], 4 * args.len() as u32);
    assert_eq!(first_difference(mem, &expected), None, "{why}: first different byte");
    after
}

#[test]
fn the_query_transforms_match_the_lifted_transforms() {
    let Some((image, base)) = ram() else { return };
    let mut code = gjk_code(image);
    for seed in 0..256u64 {
        let mut r = Rng(0x2da4_0000 + seed);
        let mut mem = base.clone();
        for i in 0..8 {
            seed_vector(&mut r, &mut mem, GJK_IN + 16 * i);
        }
        let fpu = test_fpu(seed);
        let (a, b) = (GJK_IN, GJK_IN + 0x40);
        // Seed 3 in 16 writes over its own A, as an in-place caller would.
        let out = if seed % 16 == 3 { a } else { GJK_OUT };
        let why = format!("relative seed {seed} {fpu:x?}");
        let after = gjk_compare(&mut code, &mut mem, 0x2da4d0, out, &[a, b], fpu, |j| gjk::relative(j, out, a, b, fpu), &why);
        assert_eq!(after.esp, STACK + 12, "{why}: ret 8");
        let why = format!("rotate seed {seed} {fpu:x?}");
        let after = gjk_compare(&mut code, &mut mem, 0x2da6e0, GJK_OUT + 0x100, &[a, b], fpu, |j| gjk::rotate(j, GJK_OUT + 0x100, a, b, fpu), &why);
        assert_eq!(after.esp, STACK + 12, "{why}: ret 8");
    }
}

#[test]
fn the_triangle_test_matches_the_lifted_test() {
    let Some((image, base)) = ram() else { return };
    let mut code = gjk_code(image);
    let mut masks = [0u32; 8];
    let mut flipped = 0;
    for seed in 0..512u64 {
        let mut r = Rng(0x3033_0000 + seed);
        let mut mem = base.clone();
        let (p, tri) = (GJK_IN, GJK_IN + 0x100);
        seed_vector(&mut r, &mut mem, p);
        for i in 0..6 {
            seed_vector(&mut r, &mut mem, tri + 16 * i);
        }
        for off in [gjk::state::SUPPORT_A, gjk::state::SUPPORT_B, gjk::state::NORMAL, gjk::state::SIDES] {
            seed_vector(&mut r, &mut mem, GJK_STATE + off);
        }
        let orient = if seed % 4 == 0 { 0 } else { 1 + r.below(3) };
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} orient {orient} {fpu:x?}");
        let mut sides = None;
        let after = gjk_compare(&mut code, &mut mem, 0x303360, GJK_STATE, &[p, tri, orient], fpu, |j| {
            sides = Some(gjk::triangle(j, GJK_STATE, p, tri, orient, fpu)?);
            Ok(())
        }, &why);
        let sides = sides.unwrap();
        assert_eq!((after.eax, after.edx, after.esp), (sides.mask, sides.edx, STACK + 16), "{why}: eax, edx, ret 0xc");
        masks[sides.mask as usize] += 1;
        if sides.edx != tri {
            flipped += 1;
        }
    }
    assert!(masks.iter().filter(|&&n| n > 0).count() >= 6 && flipped > 4, "{masks:?}, {flipped} flipped");
}

#[test]
fn closest_segment_points_match_the_lifted_solve() {
    let Some((image, base)) = ram() else { return };
    let mut code = gjk_code(image);
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x3085_0000 + seed);
        let mut mem = base.clone();
        let [p1, d1, p2, d2] = [0, 1, 2, 3].map(|i| GJK_IN + 16 * i);
        seed_vector(&mut r, &mut mem, p1);
        let dir = seed_vector(&mut r, &mut mem, d1);
        seed_vector(&mut r, &mut mem, p2);
        seed_vector(&mut r, &mut mem, d2);
        match seed % 8 {
            // Parallel, antiparallel and degenerate second segments.
            1 => put_lanes(&mut mem, d2, dir.map(|x| 2.0 * x)),
            2 => put_lanes(&mut mem, d2, dir.map(|x| -x)),
            3 => put_lanes(&mut mem, d2, [0.0; 4]),
            _ => {}
        }
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let mut closest = None;
        let after = gjk_compare(&mut code, &mut mem, 0x308590, 0, &[p1, d1, p2, d2, GJK_OUT], fpu, |j| {
            closest = Some(gjk::segments(j, p1, d1, p2, d2, GJK_OUT, fpu)?);
            Ok(())
        }, &why);
        let closest = closest.unwrap();
        assert_eq!((after.eax, after.ecx, after.edx, after.esp), (closest.flags, closest.flags, closest.distance, STACK + 4), "{why}: eax, ecx, edx, ret");
        *seen.entry(closest.flags).or_insert(0) += 1;
    }
    assert!(seen.len() >= 6, "{seen:?}");
}

#[test]
fn the_query_contact_matches_the_lifted_contact() {
    let Some((image, base)) = ram() else { return };
    let mut code = gjk_code(image);
    let mut cases = [0u32; 3];
    for seed in 0..256u64 {
        let mut r = Rng(0x3032_0000 + seed);
        let mut mem = base.clone();
        let sep = GJK_IN;
        seed_vector(&mut r, &mut mem, sep);
        for off in [gjk::state::SUPPORT_A, gjk::state::SUPPORT_B, gjk::state::MIDPOINT] {
            seed_vector(&mut r, &mut mem, GJK_STATE + off);
        }
        let case = r.below(3);
        let (na, nb) = [(1, 1 + r.below(3)), (2 + r.below(2), 1), (2 + r.below(2), 2 + r.below(2))][case as usize];
        word(&mut mem, GJK_STATE + gjk::state::COUNT_A, na);
        word(&mut mem, GJK_STATE + gjk::state::COUNT_B, nb);
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} ({na}, {nb}) {fpu:x?}");
        let mut edx = None;
        let after = gjk_compare(&mut code, &mut mem, 0x3032c0, GJK_STATE, &[0x0077_3000, sep, GJK_OUT], fpu, |j| {
            edx = Some(gjk::contact(j, GJK_STATE, sep, GJK_OUT, fpu)?);
            Ok(())
        }, &why);
        assert_eq!((after.eax, after.edx, after.esp), (GJK_OUT, edx.unwrap(), STACK + 16), "{why}: eax, edx, ret 0xc");
        cases[case as usize] += 1;
    }
    assert!(cases.iter().all(|&n| n > 32), "{cases:?}");
}

/// Seeded tetrahedra and points, some at the newest vertex and some far
/// past one face: the face `0x00303540` names (through `0x00303110` when
/// no face dominates) and ecx equal the lifted function's, and it writes
/// nothing outside its frame.
#[test]
fn the_tetrahedron_face_matches_the_lifted_choice() {
    let Some((image, base)) = ram() else { return };
    let mut code = gjk_code(image);
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x3035_0000 + seed);
        let mut mem = base.clone();
        let (verts, p) = (GJK_IN, GJK_IN + 0x100);
        for i in 0..4 {
            seed_vector(&mut r, &mut mem, verts + 16 * i);
        }
        let point = seed_vector(&mut r, &mut mem, p);
        match seed % 8 {
            0 => {
                let v3: [f32; 4] = std::array::from_fn(|i| f32::from_bits(mem.read_u32(verts + 0x30 + 4 * i as u32).unwrap()));
                put_lanes(&mut mem, p, v3);
            }
            1 => put_lanes(&mut mem, p, point.map(|x| 8.0 * x)),
            _ => {}
        }
        let s = [1.0f32, -1.0, float(&mut r, -2.0, 2.0)][r.below(3) as usize].to_bits();
        word(&mut mem, STACK, EXIT);
        word(&mut mem, STACK + 4, s);
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let face = gjk::tetrahedron(&Journal::new(&Flat(&mem)), verts, p, s, fpu).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let before = mem.clone();
        let mut cpu = Cpu { gpr: [verts, 0, 0, p, STACK, 0x2222, 0x3333, 0x4444], eip: 0x303540, ..Cpu::default() };
        cpu.mxcsr = fpu.mxcsr;
        cpu.x87.control = fpu.control;
        run(&mut code, &mut cpu, &mut mem);
        let after = abi_cpu(&cpu);
        assert_eq!((after.eax, after.ecx, after.esp), (face.eax, face.ecx, STACK + 4), "{why}: eax, ecx, ret");
        assert_eq!((after.ebx, after.edi), (p, 0x4444), "{why}");
        let mut expected = before;
        clear_frame([&mut mem, &mut expected], 4);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        *seen.entry((face.eax, face.ecx == verts + 0x30)).or_insert(0) += 1;
    }
    assert!(seen.len() >= 6, "{seen:?}");
}

/// Seeded segments against seeded triangles, fresh (the triangle's own
/// normal) or not (the state's normal and sides, the fresh byte sometimes
/// only above the low one), a quarter of them through the triangle's
/// middle: eax, ecx and edx equal the lifted function's, and the vertices,
/// counts and state words it moves match byte for byte outside its frame.
#[test]
fn the_edge_case_matches_the_lifted_case() {
    let Some((image, base)) = ram() else { return };
    let mut code = gjk_code(image);
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x3037_0000 + seed);
        let mut mem = base.clone();
        let (seg, tri, counts) = (GJK_IN, GJK_IN + 0x100, GJK_IN + 0x200);
        for i in 0..6 {
            seed_vector(&mut r, &mut mem, seg + 16 * i);
        }
        let t: Vec<[f32; 4]> = (0..7).map(|i| seed_vector(&mut r, &mut mem, tri + 16 * i)).collect();
        for off in [gjk::state::SUPPORT_A, gjk::state::SUPPORT_B, gjk::state::NORMAL, gjk::state::SIDES] {
            seed_vector(&mut r, &mut mem, GJK_STATE + off);
        }
        if seed % 4 == 1 {
            // Through the middle, with the state's normal the triangle's own.
            let mid: [f32; 4] = std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.0);
            let dir = [coord(&mut r), coord(&mut r), 1.0 + coord(&mut r).abs(), 0.0];
            put_lanes(&mut mem, seg, std::array::from_fn(|k| mid[k] + dir[k]));
            put_lanes(&mut mem, seg + 0x10, std::array::from_fn(|k| mid[k] - dir[k]));
            let sub = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] { std::array::from_fn(|k| a[k] - b[k]) };
            let (u, w) = (sub(t[1], t[2]), sub(t[0], t[2]));
            put_lanes(&mut mem, GJK_STATE + gjk::state::NORMAL, [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0], 0.0]);
        }
        word(&mut mem, counts, 2);
        word(&mut mem, counts + 4, 3);
        let fresh = [0, 0x100, 1, 0x5a][(seed % 8 / 2) as usize];
        let feature = r.u32();
        let args = [seg, tri, counts, counts + 4, fresh, feature];
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} fresh {fresh:#x} {fpu:x?}");
        let mut answer = None;
        let after = gjk_compare(&mut code, &mut mem, 0x3037a0, GJK_STATE, &args, fpu, |j| {
            answer = Some(gjk::edge(j, GJK_STATE, STACK, seg, tri, counts, counts + 4, fresh, feature, fpu)?);
            Ok(())
        }, &why);
        let edge = answer.unwrap();
        assert_eq!((after.eax, after.ecx, after.edx, after.esp), (edge.eax, edge.ecx, edge.edx, STACK + 0x1c), "{why}: eax, ecx, edx, ret 0x18");
        assert_eq!((after.ebx, after.esi, after.edi), (0x1111, 0x3333, 0x4444), "{why}");
        *seen.entry((fresh & 0xff != 0, edge.eax)).or_insert(0) += 1;
    }
    assert!(seen.len() >= 5, "{seen:?}");
}

// The convex shapes' support virtuals (sim_havok::shape_support,
// docs/engine/sim-havok/havok-convex.md, "Support virtuals") against the lifted
// functions: 1024 seeds each under every rounding mode, the x87 state
// sometimes holding a value and a sticky flag at the entry.

use sim_havok::shape_support::{self as shape, Exit};
use x87::abi::X87Abi as X87State;

const SHAPE: u32 = 0x0077_3000;
const SHAPE_CHILD: u32 = 0x0077_3100;
const SHAPE_DIR: u32 = 0x0077_3200;
const SHAPE_OUT: u32 = 0x0077_3300;
/// Halo's tag capsule vtable (type 7), the pill a biped wrapper holds.
const CAPSULE_VTABLE: u32 = 0x0045_5500;
const SUPPORT_EDX: u32 = 0x5555;

fn support_code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [
        shape::CAPSULE_SUPPORT,
        shape::BIPED_SUPPORT,
        shape::POLYGON_SUPPORT,
        shape::SPHERE_SUPPORT,
        shape::TRIANGLE_SUPPORT,
        shape::BOX_SUPPORT,
        shape::CONVEX_SUPPORT,
    ] {
        code.prime(f);
    }
    code
}

fn support_x87(r: &mut Rng, seed: u64) -> X87State {
    let mut x = X87State::default();
    x.control = test_fpu(seed).control;
    if seed % 3 == 1 {
        x87::abi::ld_f32(&mut x, float(r, -2.0, 2.0).to_bits());
    }
    if seed % 7 == 2 {
        x.status |= 0x0020;
    }
    x
}

/// A capsule at `at`: the vtable, two ends with their radius in `w`; in
/// one seed of 8 both ends the same, so every direction is perpendicular.
fn seed_capsule(r: &mut Rng, m: &mut FlatMemory, at: u32, seed: u64) {
    word(m, at, CAPSULE_VTABLE);
    let a = seed_vector(r, m, at + 0x10);
    let b = seed_vector(r, m, at + 0x20);
    put_lanes(m, at + 0x20, if seed % 8 == 2 { a } else { b });
}

/// A direction: sometimes zero, sometimes with a NaN lane.
fn seed_direction(r: &mut Rng, m: &mut FlatMemory, seed: u64) {
    let mut d = seed_vector(r, m, SHAPE_DIR);
    match seed % 8 {
        0 => d = [0.0, 0.0, 0.0, d[3]],
        1 => d[r.below(3) as usize] = f32::NAN,
        _ => {}
    }
    put_lanes(m, SHAPE_DIR, d);
}

/// Run the model on a journal over `mem`, then the lifted function at
/// `eip` (ecx `this`, the direction and the output on the stack): the
/// registers it leaves, the MXCSR, the x87 registers, status and tags,
/// and every byte outside its frame must agree.
fn support_compare(
    code: &mut lifted::Original,
    mem: &mut FlatMemory,
    eip: u32,
    seed: u64,
    x87: X87State,
    model: impl FnOnce(&mut Journal, &mut u32, &mut X87State) -> Result<Exit, sim_havok::convex::Fallback>,
    why: &str,
) -> FlatMemory {
    let fpu = test_fpu(seed);
    let before = mem.clone();
    let view = Flat(&before);
    let mut j = Journal::new(&view);
    let (mut mxcsr, mut x) = (fpu.mxcsr, x87);
    let exit = model(&mut j, &mut mxcsr, &mut x).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
    let mut expected = before.clone();
    apply(&mut expected, j);
    for (i, v) in [EXIT, SHAPE_DIR, SHAPE_OUT].into_iter().enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
    let mut cpu = Cpu { gpr: [0, SHAPE, SUPPORT_EDX, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip, ..Cpu::default() };
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87 = ir::interp::X87 {
        st: x87.st,
        control: x87.control,
        status: x87.status,
        tag: x87.tag,
        opcode: x87.opcode,
        instruction_pointer: x87.instruction_pointer,
        data_pointer: x87.data_pointer,
        instruction_selector: x87.instruction_selector,
        data_selector: x87.data_selector,
    };
    run(code, &mut cpu, mem);
    let after = abi_cpu(&cpu);
    assert_eq!((after.eax, after.ecx, after.edx), (exit.eax, exit.ecx, exit.edx), "{why}: eax, ecx, edx");
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 12), "{why}: kept, ret 8");
    assert_eq!(after.mxcsr, mxcsr, "{why}: mxcsr");
    assert_eq!((after.x87.st, after.x87.status, after.x87.tag), (x.st, x.status, x.tag), "{why}: x87");
    clear_frame([&mut *mem, &mut expected], 8);
    assert_eq!(first_difference(mem, &expected), None, "{why}: first different byte");
    expected
}

fn capsule_model(j: &mut Journal, this: u32, m: &mut u32, x: &mut X87State) -> Result<Exit, sim_havok::convex::Fallback> {
    shape::capsule(j, this, SHAPE_DIR, SHAPE_OUT, m, x).map(|eax| Exit { eax, ecx: SHAPE_OUT, edx: SUPPORT_EDX })
}

#[test]
fn the_capsule_support_matches_the_lifted_support() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    let mut ends = [0u32; 2];
    for seed in 0..1024u64 {
        let mut r = Rng(0x2ddd_0000 + seed);
        let mut mem = base.clone();
        seed_capsule(&mut r, &mut mem, SHAPE, seed);
        seed_direction(&mut r, &mut mem, seed);
        let x87 = support_x87(&mut r, seed);
        let why = format!("capsule seed {seed}");
        let out = support_compare(&mut code, &mut mem, shape::CAPSULE_SUPPORT, seed, x87, |j, m, x| capsule_model(j, SHAPE, m, x), &why);
        ends[(out.read_u32(SHAPE_OUT + 0xc).unwrap() & 0x10 != 0) as usize] += 1;
    }
    assert!(ends.iter().all(|&n| n > 200), "{ends:?}");
}

#[test]
fn the_biped_support_matches_the_lifted_support() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    let mut moved = [0u32; 2];
    for seed in 0..1024u64 {
        let mut r = Rng(0x2dbd_0000 + seed);
        let mut mem = base.clone();
        seed_capsule(&mut r, &mut mem, SHAPE_CHILD, seed / 8);
        word(&mut mem, SHAPE + shape::biped_field::CHILD, SHAPE_CHILD);
        let offset = seed_vector(&mut r, &mut mem, SHAPE + shape::biped_field::OFFSET);
        if seed % 16 == 5 {
            put_lanes(&mut mem, SHAPE + shape::biped_field::OFFSET, [0.0, 0.0, 0.0, offset[3]]);
        }
        seed_direction(&mut r, &mut mem, seed);
        let x87 = support_x87(&mut r, seed);
        let why = format!("biped seed {seed}");
        let child = mem.clone();
        let out = support_compare(
            &mut code,
            &mut mem,
            shape::BIPED_SUPPORT,
            seed,
            x87,
            |j, m, x| shape::biped(j, SHAPE, SHAPE_DIR, SHAPE_OUT, STACK, m, x, |j, at, _, m, x| capsule_model(j, at, m, x)),
            &why,
        );
        let end = SHAPE_CHILD + 0x10 + (out.read_u32(SHAPE_OUT + 0xc).unwrap() & 0x10);
        let xyz = |m: &FlatMemory, at: u32| [0, 4, 8].map(|k| m.read_u32(at + k).unwrap());
        moved[(xyz(&out, SHAPE_OUT) != xyz(&child, end)) as usize] += 1;
    }
    assert!(moved.iter().all(|&n| n > 200), "{moved:?}");
}

#[test]
fn the_polygon_support_matches_the_lifted_support() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    let mut chosen = std::collections::BTreeMap::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x1ee3_0000 + seed);
        let mut mem = base.clone();
        let count = match seed % 8 {
            0 => 0,
            1 => u32::MAX,
            _ => 1 + r.below(8) as u32,
        };
        word(&mut mem, SHAPE + 0x14, count);
        let vertex = |i: u32| SHAPE + 0x20 + 16 * i;
        let first = seed_vector(&mut r, &mut mem, vertex(0));
        for i in 1..9 {
            seed_vector(&mut r, &mut mem, vertex(i));
        }
        // A tie with vertex 0 at the end of the ring.
        if seed % 8 == 2 {
            put_lanes(&mut mem, vertex(count - 1), first);
        }
        seed_direction(&mut r, &mut mem, seed);
        let x87 = support_x87(&mut r, seed);
        let why = format!("polygon seed {seed}");
        let out = support_compare(&mut code, &mut mem, shape::POLYGON_SUPPORT, seed, x87, |j, m, _| shape::polygon(j, SHAPE, SHAPE_DIR, SHAPE_OUT, m), &why);
        let words = |at: u32| [0, 4, 8, 12].map(|k| out.read_u32(at + k).unwrap());
        let index = (0..9).position(|i| words(vertex(i)) == words(SHAPE_OUT));
        *chosen.entry(index).or_insert(0) += 1;
    }
    assert!(chosen.len() >= 6, "{chosen:?}");
}

/// Halo's tag vtables of the sphere (4), triangle (5), box (6) and
/// convex vertices (8) shapes.
const SPHERE_VTABLE: u32 = 0x0045_54c0;
const TRIANGLE_VTABLE: u32 = 0x0045_6048;
const BOX_VTABLE: u32 = 0x0045_5ef0;
const CONVEX_VTABLE: u32 = 0x0045_6008;

/// A triangle at `at`: three vertices; some seeds tie two.
fn seed_triangle(r: &mut Rng, m: &mut FlatMemory, at: u32, seed: u64) {
    word(m, at, TRIANGLE_VTABLE);
    let v0 = seed_vector(r, m, at + 0x10);
    let v1 = seed_vector(r, m, at + 0x20);
    seed_vector(r, m, at + 0x30);
    match seed % 8 {
        3 => put_lanes(m, at + 0x20, v0),
        4 => put_lanes(m, at + 0x30, v1),
        5 => put_lanes(m, at + 0x30, v0),
        _ => {}
    }
}

/// A box at `at`: half extents.
fn seed_box(r: &mut Rng, m: &mut FlatMemory, at: u32) {
    word(m, at, BOX_VTABLE);
    seed_vector(r, m, at + 0x10);
}

/// A convex vertices shape at `at` holding `count` as its block count,
/// with up to three blocks of four (four x, four y, four z) at
/// `at + 0x100`; returns the vertex IDs the blocks hold.
fn seed_convex(r: &mut Rng, m: &mut FlatMemory, at: u32, count: u32) -> Vec<u16> {
    word(m, at, CONVEX_VTABLE);
    word(m, at + 0x30, at + 0x100);
    word(m, at + 0x34, count);
    let blocks = count.min(3);
    for b in 0..blocks {
        for k in 0..3 {
            seed_vector(r, m, at + 0x100 + 0x30 * b + 0x10 * k);
        }
    }
    (0..4 * blocks as u16).collect()
}

#[test]
fn the_sphere_support_matches_the_lifted_support() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    for seed in 0..1024u64 {
        let mut r = Rng(0x2dec_0000 + seed);
        let mut mem = base.clone();
        word(&mut mem, SHAPE, SPHERE_VTABLE);
        seed_vector(&mut r, &mut mem, SHAPE_OUT);
        seed_direction(&mut r, &mut mem, seed);
        let x87 = support_x87(&mut r, seed);
        let why = format!("sphere seed {seed}");
        support_compare(
            &mut code,
            &mut mem,
            shape::SPHERE_SUPPORT,
            seed,
            x87,
            |j, _, _| shape::sphere(j, SHAPE, SHAPE_OUT).map(|e| Exit { edx: SUPPORT_EDX, ..e }),
            &why,
        );
    }
}

#[test]
fn the_triangle_support_matches_the_lifted_support() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    let mut chosen = std::collections::BTreeSet::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x2fcf_0000 + seed);
        let mut mem = base.clone();
        seed_triangle(&mut r, &mut mem, SHAPE, seed);
        seed_direction(&mut r, &mut mem, seed);
        let x87 = support_x87(&mut r, seed);
        let why = format!("triangle seed {seed}");
        let out = support_compare(&mut code, &mut mem, shape::TRIANGLE_SUPPORT, seed, x87, |j, m, x| shape::triangle(j, SHAPE, SHAPE_DIR, SHAPE_OUT, m, x), &why);
        chosen.insert(out.read_u32(SHAPE_OUT + 0xc).unwrap() & 0xff);
    }
    assert!(chosen.len() == 3, "{chosen:?}");
}

#[test]
fn the_box_support_matches_the_lifted_support() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    let mut corners = std::collections::BTreeSet::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x2fe4_0000 + seed);
        let mut mem = base.clone();
        seed_box(&mut r, &mut mem, SHAPE);
        seed_vector(&mut r, &mut mem, SHAPE_OUT);
        seed_direction(&mut r, &mut mem, seed);
        let x87 = support_x87(&mut r, seed);
        let why = format!("box seed {seed}");
        let out = support_compare(&mut code, &mut mem, shape::BOX_SUPPORT, seed, x87, |j, _, _| shape::box_support(j, SHAPE, SHAPE_DIR, SHAPE_OUT), &why);
        corners.insert(out.read_u32(SHAPE_OUT + 0xc).unwrap());
    }
    assert!(corners.len() >= 6, "{corners:?}");
}

#[test]
fn the_convex_support_matches_the_lifted_support() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    let mut chosen = std::collections::BTreeSet::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x2fd2_0000 + seed);
        let mut mem = base.clone();
        // None (zero, below zero), and a count the shift wraps to one block.
        let count = match seed % 16 {
            0 => 0,
            1 => u32::MAX,
            2 => 0x4000_0001,
            _ => 1 + r.below(3),
        };
        let convex_count = 1 + r.below(3);
        seed_convex(&mut r, &mut mem, SHAPE, convex_count);
        word(&mut mem, SHAPE + 0x34, count);
        seed_vector(&mut r, &mut mem, SHAPE_OUT);
        seed_direction(&mut r, &mut mem, seed);
        let x87 = support_x87(&mut r, seed);
        let why = format!("convex seed {seed} ({count:#x})");
        let out = support_compare(&mut code, &mut mem, shape::CONVEX_SUPPORT, seed, x87, |j, m, x| shape::convex(j, SHAPE, SHAPE_DIR, SHAPE_OUT, m, x), &why);
        chosen.insert(out.read_u32(SHAPE_OUT + 0xc).unwrap() & 0xff);
    }
    assert!(chosen.len() >= 8, "{chosen:?}");
}

/// A `vt[+0x34]` through the ported function and the lifted one: ebx,
/// ebp, esi, edi and esp past `ret 0xc`, the MXCSR, the x87 registers,
/// status and tags and every byte outside the frame match. eax, ecx and
/// edx are not read by the query and not compared. `ids` are the 16-bit
/// IDs at [`SHAPE_DIR`].
#[allow(clippy::too_many_arguments)]
fn vertices_compare(
    code: &mut lifted::Original,
    mem: &mut FlatMemory,
    eip: u32,
    seed: u64,
    ids: &[u16],
    count: u32,
    x87: X87State,
    model: impl FnOnce(&mut Journal, &mut u32) -> Result<(), sim_havok::convex::Fallback>,
    why: &str,
) {
    for (i, id) in ids.iter().enumerate() {
        let at = SHAPE_DIR as usize + 2 * i;
        mem.bytes[at..at + 2].copy_from_slice(&id.to_le_bytes());
    }
    let fpu = test_fpu(seed);
    let before = mem.clone();
    let view = Flat(&before);
    let mut j = Journal::new(&view);
    let mut mxcsr = fpu.mxcsr;
    model(&mut j, &mut mxcsr).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
    let mut expected = before.clone();
    apply(&mut expected, j);
    for (i, v) in [EXIT, SHAPE_DIR, count, SHAPE_OUT].into_iter().enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
    let mut cpu = Cpu { gpr: [0, SHAPE, SUPPORT_EDX, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip, ..Cpu::default() };
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87 = ir::interp::X87 {
        st: x87.st,
        control: x87.control,
        status: x87.status,
        tag: x87.tag,
        opcode: x87.opcode,
        instruction_pointer: x87.instruction_pointer,
        data_pointer: x87.data_pointer,
        instruction_selector: x87.instruction_selector,
        data_selector: x87.data_selector,
    };
    run(code, &mut cpu, mem);
    let after = abi_cpu(&cpu);
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 16), "{why}: kept, ret 0xc");
    assert_eq!(after.mxcsr, mxcsr, "{why}: mxcsr");
    assert_eq!((after.x87.st, after.x87.status, after.x87.tag), (x87.st, x87.status, x87.tag), "{why}: x87");
    clear_frame([&mut *mem, &mut expected], 12);
    assert_eq!(first_difference(mem, &expected), None, "{why}: first different byte");
}

/// The vertex counts of the vertex virtuals' seeds: none, below zero,
/// then one to six.
fn vertex_count(r: &mut Rng, seed: u64) -> u32 {
    match seed % 8 {
        0 => 0,
        1 => u32::MAX,
        _ => 1 + r.below(6),
    }
}

#[test]
fn the_sphere_vertices_match_the_lifted_vertices() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    code.prime(shape::SPHERE_VERTICES);
    for seed in 0..1024u64 {
        let mut r = Rng(0x2ded_1000 + seed);
        let mut mem = base.clone();
        word(&mut mem, SHAPE, SPHERE_VTABLE);
        for i in 0..8 {
            seed_vector(&mut r, &mut mem, SHAPE_OUT + 16 * i);
        }
        let count = vertex_count(&mut r, seed);
        let x87 = support_x87(&mut r, seed);
        let why = format!("sphere vertices seed {seed} ({count})");
        vertices_compare(&mut code, &mut mem, shape::SPHERE_VERTICES, seed, &[0; 8], count, x87, |j, _| shape::sphere_vertices(j, count, SHAPE_OUT), &why);
    }
}

#[test]
fn the_box_vertices_match_the_lifted_vertices() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    code.prime(shape::BOX_VERTICES);
    for seed in 0..1024u64 {
        let mut r = Rng(0x2fe4_9000 + seed);
        let mut mem = base.clone();
        seed_box(&mut r, &mut mem, SHAPE);
        for i in 0..8 {
            seed_vector(&mut r, &mut mem, SHAPE_OUT + 16 * i);
        }
        let count = vertex_count(&mut r, seed);
        let ids: Vec<u16> = (0..8).map(|_| r.below(8) as u16).collect();
        let x87 = support_x87(&mut r, seed);
        let why = format!("box vertices seed {seed} ({count})");
        vertices_compare(&mut code, &mut mem, shape::BOX_VERTICES, seed, &ids, count, x87, |j, m| shape::box_vertices(j, SHAPE, SHAPE_DIR, count, SHAPE_OUT, m), &why);
    }
}

#[test]
fn the_convex_vertices_match_the_lifted_vertices() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    code.prime(shape::CONVEX_VERTICES);
    for seed in 0..1024u64 {
        let mut r = Rng(0x2fd4_3000 + seed);
        let mut mem = base.clone();
        let blocks = 1 + r.below(3);
        seed_convex(&mut r, &mut mem, SHAPE, blocks);
        for i in 0..8 {
            seed_vector(&mut r, &mut mem, SHAPE_OUT + 16 * i);
        }
        let count = vertex_count(&mut r, seed);
        let ids: Vec<u16> = (0..8).map(|_| r.below(4 * blocks) as u16).collect();
        let x87 = support_x87(&mut r, seed);
        let why = format!("convex vertices seed {seed} ({count})");
        vertices_compare(&mut code, &mut mem, shape::CONVEX_VERTICES, seed, &ids, count, x87, |j, _| shape::convex_vertices(j, SHAPE, SHAPE_DIR, count, SHAPE_OUT), &why);
    }
}

// The closest-feature query (sim_havok::gjk::query,
// docs/engine/sim-havok/havok-convex.md, "The query path") against the lifted
// 0x003048a0, on capsules and convex polygons through the ported
// virtuals: 1024 seeds under every rounding mode.

const POLYGON_VTABLE: u32 = 0x0045_60b8;
const QUERY_A: u32 = 0x0077_4000;
const QUERY_B: u32 = 0x0077_4200;
const QUERY_T: u32 = 0x0077_4400;
const QUERY_CACHE: u32 = 0x0077_4500;
const QUERY_OUT: u32 = 0x0077_4600;

fn query_code(image: &Image) -> lifted::Original {
    let mut code = gjk_code(image);
    for f in [0x3048a0, shape::CAPSULE_SUPPORT, shape::POLYGON_SUPPORT, shape::CAPSULE_VERTICES, shape::POLYGON_VERTICES] {
        code.prime(f);
    }
    code
}

/// A capsule (two ends), or a convex polygon of three to eight vertices
/// with each `w` its index; returns the IDs a cache may name.
fn seed_query_shape(r: &mut Rng, m: &mut FlatMemory, at: u32, polygon: bool) -> Vec<u16> {
    if !polygon {
        word(m, at, CAPSULE_VTABLE);
        seed_vector(r, m, at + 0x10);
        seed_vector(r, m, at + 0x20);
        return vec![0, 0x10];
    }
    word(m, at, POLYGON_VTABLE);
    let n = 3 + r.below(6);
    word(m, at + 0x14, n);
    for i in 0..n {
        put_lanes(m, at + 0x20 + 16 * i, [coord(r), coord(r), coord(r), 0.0]);
        word(m, at + 0x2c + 16 * i, i);
    }
    (0..n as u16).collect()
}

/// The shapes' virtuals by vtable through the ported functions; the
/// triangle case declines.
struct QueryCalls {
    fpu: Fpu,
    triangle: bool,
}

impl gjk::Calls for QueryCalls {
    fn vertices(&mut self, j: &mut Journal, shape: u32, ids: u32, count: u32, out: u32, _: u32) -> Result<(), sim_havok::convex::Fallback> {
        match j.get(shape) {
            Some(CAPSULE_VTABLE) => shape::capsule_vertices(j, shape, ids, count, out),
            Some(POLYGON_VTABLE) => shape::polygon_vertices(j, shape, ids, count, out),
            _ => Err(sim_havok::convex::Fallback::Memory),
        }
    }

    fn support(&mut self, j: &mut Journal, shape: u32, dir: u32, out: u32, _: u32) -> Result<(), sim_havok::convex::Fallback> {
        let mut x = X87State::default();
        x87::abi::init(&mut x);
        x.control = self.fpu.control;
        let mut m = self.fpu.mxcsr;
        match j.get(shape) {
            Some(CAPSULE_VTABLE) => shape::capsule(j, shape, dir, out, &mut m, &mut x).map(|_| ()),
            Some(POLYGON_VTABLE) => shape::polygon(j, shape, dir, out, &mut m).map(|_| ()),
            _ => Err(sim_havok::convex::Fallback::Memory),
        }
    }

    fn triangle_case(&mut self, _: &mut Journal, _: u32, _: gjk::Args, _: u32) -> Result<u32, sim_havok::convex::Fallback> {
        self.triangle = true;
        Err(sim_havok::convex::Fallback::Closest)
    }
}

/// Seeded pairs of capsules and polygons, a transform sometimes a pure
/// translation, cached simplices of one to three vertices each, the
/// state's normal and sides left over: eax, ecx and edx equal the lifted
/// query's, ebx, ebp, esi and edi are kept, and every byte outside its
/// frame (the state, the cache, the output) matches. A query that
/// stalls with the `+0x0c` byte clear reaches the triangle case, which
/// the model declines.
#[test]
fn the_query_matches_the_lifted_query() {
    let Some((image, base)) = ram() else { return };
    let mut code = query_code(image);
    let (mut sizes, mut answers, mut declined) = (std::collections::BTreeMap::new(), std::collections::BTreeMap::new(), 0);
    for seed in 0..1024u64 {
        let mut r = Rng(0x3048_0000 + seed);
        let mut mem = base.clone();
        let ids_a = seed_query_shape(&mut r, &mut mem, QUERY_A, seed & 1 != 0);
        let ids_b = seed_query_shape(&mut r, &mut mem, QUERY_B, seed & 2 != 0);
        for i in 0..4 {
            seed_vector(&mut r, &mut mem, QUERY_T + 16 * i);
        }
        if seed % 4 == 3 {
            for (i, column) in [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]].into_iter().enumerate() {
                put_lanes(&mut mem, QUERY_T + 16 * i as u32, column);
            }
        }
        // Consecutive IDs from a seeded start, A's then B's, four at most
        // in all: the cache holds four 16-bit IDs before its counts at
        // `+0x08`, so a fifth would be read from the counts.
        let mut pick = |ids: &[u16], most: usize| -> Vec<u16> {
            let n = 1 + r.below(ids.len().min(most) as u32) as usize;
            let start = r.below(ids.len() as u32) as usize;
            (0..n).map(|k| ids[(start + k) % ids.len()]).collect()
        };
        let cached_a = pick(&ids_a, 3);
        let cached_b = pick(&ids_b, 4 - cached_a.len());
        let mut halves = [0u16; 8];
        for (slot, id) in halves.iter_mut().zip(cached_a.iter().chain(&cached_b)) {
            *slot = *id;
        }
        for i in 0..4 {
            word(&mut mem, QUERY_CACHE + 4 * i as u32, u32::from(halves[2 * i]) | u32::from(halves[2 * i + 1]) << 16);
        }
        let (max_a, max_b) = (2 + r.below(3), 2 + r.below(3));
        word(&mut mem, QUERY_CACHE + 8, cached_a.len() as u32 | (cached_b.len() as u32) << 8 | max_a << 16 | max_b << 24);
        for off in [gjk::state::NORMAL, gjk::state::SIDES] {
            seed_vector(&mut r, &mut mem, GJK_STATE + off);
        }
        word(&mut mem, GJK_STATE + gjk::state::LAST_B, 1 + r.below(3));
        word(&mut mem, GJK_STATE + gjk::state::SETTLE, if seed % 8 == 7 { 0 } else { 1 + r.below(255) });
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} ({}, {}) {fpu:x?}", cached_a.len(), cached_b.len());
        let args = gjk::Args { a: QUERY_A, b: QUERY_B, transform: QUERY_T, cache: QUERY_CACHE, out: QUERY_OUT };
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let mut calls = QueryCalls { fpu, triangle: false };
        let answer = match gjk::query(&mut j, GJK_STATE, STACK, args, fpu, &mut calls) {
            Ok(q) => q,
            Err(f) => {
                assert!(calls.triangle, "{why}: declined {f:?}");
                declined += 1;
                continue;
            }
        };
        let mut expected = before.clone();
        apply(&mut expected, j);
        let after = run_this(&mut code, &mut mem, 0x3048a0, GJK_STATE, &[QUERY_A, QUERY_B, QUERY_T, QUERY_CACHE, QUERY_OUT], fpu);
        assert_eq!((after.eax, after.ecx, after.edx, after.esp), (answer.eax, answer.ecx, answer.edx, STACK + 0x18), "{why}: eax, ecx, edx, ret 0x14");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}: kept");
        clear_frame([&mut mem, &mut expected], 0x14);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        let counts = mem.read_u32(QUERY_CACHE + 8).unwrap();
        *sizes.entry((counts & 0xff, counts >> 8 & 0xff)).or_insert(0) += 1;
        *answers.entry(answer.eax).or_insert(0) += 1;
    }
    assert!(sizes.len() >= 4 && answers.len() >= 2 && declined < 128, "{sizes:?} {answers:?}, {declined} declined");
}

// The manifold refresh `0x00302eb0` (sim_havok::manifold,
// docs/engine/sim-havok/havok-convex.md, "The manifold") against the lifted
// function: points kept and dropped, the manager's removals logged by
// `REMOVE_STUB`.

use sim_havok::manifold;

const MANIFOLD_A: u32 = 0x0078_0000;
const MANIFOLD_B: u32 = 0x0078_0100;
const MANIFOLD_MOTION_A: u32 = 0x0078_1000;
const MANIFOLD_MOTION_B: u32 = 0x0078_1100;
const MANIFOLD_INPUT: u32 = 0x0078_2000;
const MANIFOLD_TOLERANCES: u32 = 0x0078_2100;
const MANIFOLD_SLOTS: u32 = 0x0078_3000;
const MANIFOLD_COUNT: u32 = 0x0078_3200;
const MANIFOLD_COLLECTOR: u32 = 0x0078_3300;
const MANIFOLD_ARRAY: u32 = 0x0078_3400;
const MANIFOLD_DATA: u32 = 0x0078_4000;
const MANIFOLD_MANAGER: u32 = 0x0078_5000;
const MANIFOLD_VTABLE: u32 = 0x0078_5100;

fn manifold_code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    code.prime(0x302eb0);
    code
}

struct ManifoldCalls;

impl manifold::Calls for ManifoldCalls {
    fn reserve(&mut self, _: &mut Journal, _: u32, _: u32, _: u32) -> Result<(), sim_havok::convex::Fallback> {
        // The seeds leave room; the lifted reserve calls the system allocator.
        Err(sim_havok::convex::Fallback::Memory)
    }
    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, _: u32) -> Result<(), sim_havok::convex::Fallback> {
        let n = j.get(REMOVE_LOG).unwrap();
        j.put(REMOVE_LOG + 4 + 8 * n, manager).unwrap();
        j.put(REMOVE_LOG + 8 + 8 * n, id).unwrap();
        j.put(REMOVE_LOG, n + 1).unwrap();
        Ok(())
    }
}

/// Seeded manifolds of zero to four points, B's points near A's so some
/// hold: the contacts, slots, count, array size and the removals equal
/// the lifted function's, byte for byte, under every rounding mode.
#[test]
fn the_manifold_refresh_matches_the_lifted_refresh() {
    let Some((image, base)) = ram() else { return };
    let mut code = manifold_code(image);
    let (mut kept, mut dropped) = (0u32, 0u32);
    for seed in 0..1024u64 {
        let mut r = Rng(0x302e_0000 + seed);
        let mut mem = base.clone();
        word(&mut mem, MANIFOLD_A + manifold::COLLIDABLE_MOTION, MANIFOLD_MOTION_A);
        word(&mut mem, MANIFOLD_B + manifold::COLLIDABLE_MOTION, MANIFOLD_MOTION_B);
        let ta = MANIFOLD_MOTION_A + manifold::MOTION_TRANSFORM;
        let tb = MANIFOLD_MOTION_B + manifold::MOTION_TRANSFORM;
        // B shares A's rotation; its translation is A's on even seeds, near
        // it on most odd ones, anywhere on the rest.
        let shift = if seed % 2 == 0 { 0.0 } else { 0.25 };
        for i in 0..4 {
            let column = seed_vector(&mut r, &mut mem, ta + 16 * i);
            let near = if i == 3 { column.map(|x| x + float(&mut r, -shift, shift)) } else { column };
            put_lanes(&mut mem, tb + 16 * i, if seed % 8 == 5 { [coord(&mut r), coord(&mut r), coord(&mut r), 0.0] } else { near });
        }
        let count = r.below(5);
        word(&mut mem, MANIFOLD_COUNT, count);
        for i in 0..4 {
            let s = MANIFOLD_SLOTS + manifold::slot::BYTES * i;
            let mut pa = seed_vector(&mut r, &mut mem, s);
            pa[3] = [0.0, 1.0, 0.5, float(&mut r, 0.0, 1.0)][r.below(4) as usize];
            put_lanes(&mut mem, s, pa);
            // Half the points have B's where A's is.
            let jitter = if r.below(2) == 0 { 0.0 } else { 0.25 };
            let pb = pa.map(|x| x + float(&mut r, -jitter, jitter));
            put_lanes(&mut mem, s + manifold::slot::POINT_B, pb);
            word(&mut mem, s + manifold::slot::ID, r.u32());
            seed_vector(&mut r, &mut mem, s + manifold::slot::NORMAL);
        }
        word(&mut mem, MANIFOLD_INPUT + manifold::INPUT_KEEP, bits(&mut r, 0.0, 1.0));
        word(&mut mem, MANIFOLD_INPUT + manifold::INPUT_TOLERANCES, MANIFOLD_TOLERANCES);
        word(&mut mem, MANIFOLD_TOLERANCES + manifold::TOLERANCE_DRIFT, bits(&mut r, 0.0, 1.0));
        let size = r.below(3);
        let owned = if seed % 3 == 0 { 0x8000_0000 } else { 0 };
        word(&mut mem, MANIFOLD_COLLECTOR, MANIFOLD_ARRAY);
        word(&mut mem, MANIFOLD_ARRAY + manifold::ARRAY_DATA, MANIFOLD_DATA);
        word(&mut mem, MANIFOLD_ARRAY + manifold::ARRAY_SIZE, size);
        word(&mut mem, MANIFOLD_ARRAY + manifold::ARRAY_CAPACITY, owned | (size + count + r.below(3)));
        random_bytes(&mut r, &mut mem, MANIFOLD_DATA, manifold::slot::BYTES * 9);
        word(&mut mem, MANIFOLD_MANAGER, MANIFOLD_VTABLE);
        word(&mut mem, MANIFOLD_VTABLE + 8, REMOVE_STUB);
        word(&mut mem, REMOVE_LOG, 0);
        let floor = bits(&mut r, -1.0, 0.0);
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} count {count} {fpu:x?}");
        let args = manifold::Args {
            a: MANIFOLD_A,
            b: MANIFOLD_B,
            input: MANIFOLD_INPUT,
            floor,
            slots: MANIFOLD_SLOTS,
            count: MANIFOLD_COUNT,
            collector: MANIFOLD_COLLECTOR,
            manager: MANIFOLD_MANAGER,
            esp: STACK,
        };
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let exit = manifold::refresh(&mut j, &args, fpu, &mut ManifoldCalls).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let stack = [MANIFOLD_A, MANIFOLD_B, MANIFOLD_INPUT, floor, MANIFOLD_SLOTS, MANIFOLD_COUNT, MANIFOLD_COLLECTOR, MANIFOLD_MANAGER];
        let after = run_this(&mut code, &mut mem, 0x302eb0, 0, &stack, fpu);
        assert_eq!((after.eax, after.ecx, after.edx, after.esp), (exit.eax, exit.ecx, exit.edx, STACK + 4), "{why}: eax, ecx, edx, ret");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}: kept");
        clear_frame([&mut mem, &mut expected], 4 * stack.len() as u32);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        let removed = mem.read_u32(REMOVE_LOG).unwrap();
        dropped += removed;
        kept += count - removed;
    }
    assert!(kept > 128 && dropped > 128, "{kept} kept, {dropped} dropped");
}

// The query's triangle case (sim_havok::gjk::triangle_case,
// docs/engine/sim-havok/havok-convex.md, "The triangle case") against the lifted
// 0x00303dd0, on capsules and convex polygons, every pair of sizes up to
// four, under every rounding mode. The penetration call 0x0030a6b0 runs
// lifted for both.

const TRIANGLE_CASE: u32 = 0x0030_3dd0;
const PENETRATION: u32 = 0x0030_a6b0;
/// The stack below `STACK` the case and its penetration call use as
/// scratch: the latter's `_alloca` alone takes 0x3004 bytes.
const TRIANGLE_STACK: u32 = 0x1_0000;

/// The penetration call run lifted on a copy of the guest's memory as
/// the model has it so far; every word it changes, its frame included,
/// goes into the journal.
struct LiftedPenetration<'c> {
    code: &'c mut lifted::Original,
    base: &'c FlatMemory,
    fpu: Fpu,
}

impl gjk::Penetration for LiftedPenetration<'_> {
    fn penetration(&mut self, j: &mut Journal, args: [u32; 6], esp: u32) -> Result<u32, sim_havok::convex::Fallback> {
        let mut mem = self.base.clone();
        for (a, v) in j.writes() {
            word(&mut mem, a, v);
        }
        for (i, v) in std::iter::once(EXIT).chain(args).enumerate() {
            word(&mut mem, esp + 4 * i as u32, v);
        }
        let before = mem.clone();
        let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, esp, 0x2222, 0x3333, 0x4444], eip: PENETRATION, ..Cpu::default() };
        cpu.mxcsr = self.fpu.mxcsr;
        cpu.x87.control = self.fpu.control;
        run(self.code, &mut cpu, &mut mem);
        const PAGE: usize = 4096;
        for (p, (now, was)) in mem.bytes.chunks(PAGE).zip(before.bytes.chunks(PAGE)).enumerate() {
            if now == was {
                continue;
            }
            for k in (0..now.len()).step_by(4) {
                if now[k..k + 4] != was[k..k + 4] {
                    let v = u32::from_le_bytes(now[k..k + 4].try_into().unwrap());
                    j.put((p * PAGE + k) as u32, v).ok_or(sim_havok::convex::Fallback::Memory)?;
                }
            }
        }
        Ok(cpu.gpr[0])
    }
}

/// Vertex `i` of a shape [`seed_query_shape`] laid out: a capsule's end
/// or a polygon's corner, its `w` as stored.
fn shape_vertex(m: &FlatMemory, at: u32, i: u32) -> [f32; 4] {
    let v = if m.read_u32(at) == Some(CAPSULE_VTABLE) {
        at + 0x10 + 16 * (i % 2)
    } else {
        at + 0x20 + 16 * (i % m.read_u32(at + 0x14).unwrap())
    };
    std::array::from_fn(|k| f32::from_bits(m.read_u32(v + 4 * k as u32).unwrap()))
}

/// Seeded simplices of one to four vertices each, from the shapes'
/// vertices (B's placed into A's frame on the host), with the state's
/// normal, sides, parallel array and last size left over: eax equals the
/// lifted case's, ebx, ebp, esi and edi are kept, and every byte outside
/// the stack (the state, the shapes) matches. The penetration call is
/// the lifted one on both sides, so this pins the case's own code: the
/// pairs it hands over, the duplicate tests, the cut to four
/// (`0x00303b80`) and the query's cases after.
#[test]
fn the_triangle_case_matches_the_lifted_triangle_case() {
    let Some((image, base)) = ram() else { return };
    let mut code = query_code(image);
    for f in [TRIANGLE_CASE, 0x303b80, PENETRATION, 0x309b50] {
        code.prime(f);
    }
    let sizes_in = [(1, 1), (1, 2), (2, 1), (1, 3), (3, 1), (2, 2), (2, 3), (3, 2), (3, 3), (1, 4), (4, 1)];
    let mut sizes = std::collections::BTreeMap::new();
    for seed in 0..512u64 {
        let mut r = Rng(0x303d_0000 + seed);
        let mut mem = base.clone();
        seed_query_shape(&mut r, &mut mem, QUERY_A, seed & 1 != 0);
        seed_query_shape(&mut r, &mut mem, QUERY_B, seed & 2 != 0);
        let mut t = [[0f32; 4]; 4];
        for (i, column) in t.iter_mut().enumerate() {
            *column = seed_vector(&mut r, &mut mem, QUERY_T + 16 * i as u32);
        }
        if seed % 4 == 3 {
            for (i, column) in [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]].into_iter().enumerate() {
                put_lanes(&mut mem, QUERY_T + 16 * i as u32, column);
                t[i] = column;
            }
        }
        let (na, nb) = sizes_in[seed as usize % sizes_in.len()];
        word(&mut mem, GJK_STATE + gjk::state::COUNT_A, na);
        word(&mut mem, GJK_STATE + gjk::state::COUNT_B, nb);
        // Consecutive vertices from a seeded start; sometimes one twice.
        let (start_a, start_b) = (r.below(8), r.below(8));
        let twice = seed % 8 == 5;
        for i in 0..4u32 {
            let k = if twice && i == 2 { 1 } else { i };
            let v = shape_vertex(&mem, QUERY_A, start_a + k);
            put_lanes(&mut mem, GJK_STATE + gjk::state::SUPPORT_A + 16 * i, v);
            let l = shape_vertex(&mem, QUERY_B, start_b + k);
            put_lanes(&mut mem, GJK_STATE + gjk::state::LOCAL_B + 16 * i, l);
            let placed: [f32; 4] = std::array::from_fn(|c| t[0][c] * l[0] + t[1][c] * l[1] + (t[2][c] * l[2] + t[3][c]));
            put_lanes(&mut mem, GJK_STATE + gjk::state::SUPPORT_B + 16 * i, placed);
            seed_vector(&mut r, &mut mem, GJK_STATE + gjk::state::PARALLEL_A + 16 * i);
        }
        for off in [gjk::state::NORMAL, gjk::state::SIDES, gjk::state::MIDPOINT] {
            seed_vector(&mut r, &mut mem, GJK_STATE + off);
        }
        word(&mut mem, GJK_STATE + gjk::state::LAST_B, 1 + r.below(3));
        word(&mut mem, GJK_STATE + gjk::state::FEATURE, r.below(3));
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} ({na}, {nb}) {fpu:x?}");
        let args = gjk::Args { a: QUERY_A, b: QUERY_B, transform: QUERY_T, cache: QUERY_CACHE, out: 0 };
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let mut calls = LiftedPenetration { code: &mut code, base: &before, fpu };
        let eax = gjk::triangle_case(&mut j, GJK_STATE, STACK, args, fpu, &mut calls).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let after = run_this(&mut code, &mut mem, TRIANGLE_CASE, GJK_STATE, &[QUERY_A, QUERY_B, QUERY_T, QUERY_CACHE], fpu);
        assert_eq!((after.eax, after.esp), (eax, STACK + 0x14), "{why}: eax, ret 0x10");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}: kept");
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - TRIANGLE_STACK) as usize..(STACK + 0x14) as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        let counts = (mem.read_u32(GJK_STATE + gjk::state::COUNT_A).unwrap(), mem.read_u32(GJK_STATE + gjk::state::COUNT_B).unwrap());
        *sizes.entry(counts).or_insert(0) += 1;
    }
    assert!(sizes.len() >= 4, "{sizes:?}");
}

// The penetration call 0x0030a6b0 and its solver 0x00309b50 with the
// expanding polytope (sim_havok::penetration, docs/engine/sim-havok/havok-convex.md,
// "The penetration call") against the lifted function, on capsules and
// convex polygons, simplices of one to four vertex pairs, under every
// rounding mode. The shapes' supports run through the ported virtuals.

use sim_havok::penetration;

const PEN_SIMPLEX: u32 = 0x0077_5000;
const PEN_DIFFERENCES: u32 = 0x0077_5100;
const PEN_OUT: u32 = 0x0077_5180;

impl penetration::Calls for QueryCalls {
    fn support(&mut self, j: &mut Journal, shape: u32, dir: u32, out: u32, esp: u32) -> Result<(), sim_havok::convex::Fallback> {
        gjk::Calls::support(self, j, shape, dir, out, esp)
    }
}

/// Seeded pairs, some moved apart, with one to four vertex pairs from
/// the shapes (sometimes one vertex repeated, sometimes all one) and the
/// differences `A - B` taken on the host, the output seeded: eax equals
/// the lifted call's, ebx, ebp, esi and edi are kept, and every byte
/// outside the stack (the simplex, the differences, the output) matches.
/// The one decline is `monitor`, with the monitor stream on.
#[test]
fn the_penetration_call_matches_the_lifted_penetration_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = query_code(image);
    for f in [PENETRATION, 0x309b50] {
        code.prime(f);
    }
    let (mut answers, mut declined) = (std::collections::BTreeMap::new(), 0);
    for seed in 0..1024u64 {
        let mut r = Rng(0x30a6_0000 + seed);
        let mut mem = base.clone();
        seed_query_shape(&mut r, &mut mem, QUERY_A, seed & 1 != 0);
        seed_query_shape(&mut r, &mut mem, QUERY_B, seed & 2 != 0);
        let mut t = [[0f32; 4]; 4];
        for (i, column) in t.iter_mut().enumerate() {
            *column = seed_vector(&mut r, &mut mem, QUERY_T + 16 * i as u32);
        }
        if seed % 4 == 3 {
            for (i, column) in [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]].into_iter().enumerate() {
                put_lanes(&mut mem, QUERY_T + 16 * i as u32, column);
                t[i] = column;
            }
        }
        if seed % 3 == 1 {
            t[3][0] += 24.0;
            put_lanes(&mut mem, QUERY_T + 0x30, t[3]);
        }
        let n = 1 + (seed / 4 % 4) as u32;
        let (start_a, start_b) = (r.below(8), r.below(8));
        for i in 0..4u32 {
            let k = match seed % 8 {
                5 if i == 2 => 1,
                6 => 0,
                _ => i,
            };
            let a = shape_vertex(&mem, QUERY_A, start_a + k);
            let l = shape_vertex(&mem, QUERY_B, start_b + k);
            put_lanes(&mut mem, PEN_SIMPLEX + 16 * i, a);
            put_lanes(&mut mem, PEN_SIMPLEX + 0x40 + 16 * i, l);
            let placed: [f32; 4] = std::array::from_fn(|c| t[0][c] * l[0] + t[1][c] * l[1] + (t[2][c] * l[2] + t[3][c]));
            put_lanes(&mut mem, PEN_DIFFERENCES + 16 * i, std::array::from_fn(|c| a[c] - placed[c]));
        }
        word(&mut mem, PEN_SIMPLEX + 0x80, n);
        for i in 0..3 {
            seed_vector(&mut r, &mut mem, PEN_OUT + 16 * i);
        }
        let monitor = seed % 64 == 63;
        word(&mut mem, MONITOR_HEAD, 0);
        word(&mut mem, MONITOR_END, if monitor { 0x100 } else { 0 });
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} ({n}) {fpu:x?}");
        let args = [QUERY_A, QUERY_B, QUERY_T, PEN_SIMPLEX, PEN_DIFFERENCES, PEN_OUT];
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let mut calls = QueryCalls { fpu, triangle: false };
        let eax = match penetration::penetration(&mut j, args, STACK, fpu, &mut calls) {
            Ok(eax) => eax,
            Err(f) => {
                assert!(monitor && f == sim_havok::convex::Fallback::Monitor, "{why}: declined {f:?}");
                declined += 1;
                continue;
            }
        };
        assert!(!monitor, "{why}: answered with the monitor stream on");
        let mut expected = before.clone();
        apply(&mut expected, j);
        let after = run_this(&mut code, &mut mem, PENETRATION, 0, &args, fpu);
        assert_eq!((after.eax, after.esp), (eax, STACK + 4), "{why}: eax, ret");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}: kept");
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - TRIANGLE_STACK) as usize..(STACK + 4 + 0x18) as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        let distance = mem.read_u32(PEN_OUT + 0x20).unwrap();
        *answers.entry((eax, distance == 0)).or_insert(0) += 1;
    }
    let answered: u32 = answers.values().sum();
    assert!(answered >= 64 && answers.len() >= 2, "{answers:?}, {declined} declined");
}

// The biped wrapper's `vt[+0x34]` and the closest-feature query arm
// (sim_havok::closest, engine::sim_physics::convex_query,
// docs/engine/sim-havok/havok-convex.md, "The query arm"): the query with every
// call out in Rust against the lifted query with every call out lifted.

use engine::sim_physics::convex_query as query_arm;
use sim_havok::closest::{self as closest, Fallback as QueryDecline};

/// Havok's biped wrapper vtable (type `0x17`).
const BIPED_VTABLE: u32 = 0x0041_22f0;
/// A vtable whose `vt[+0x30]` and `vt[+0x34]` have no port.
const UNPORTED_VTABLE: u32 = 0x0077_6000;

/// A biped wrapper around a capsule at `wrapper + 0x80`, its IDs the
/// capsule's.
fn seed_biped(r: &mut Rng, m: &mut FlatMemory, at: u32, seed: u64) -> Vec<u16> {
    let child = at + 0x80;
    seed_capsule(r, m, child, seed);
    word(m, at, BIPED_VTABLE);
    word(m, at + shape::biped_field::CHILD, child);
    let offset = seed_vector(r, m, at + shape::biped_field::OFFSET);
    if seed % 16 == 5 {
        put_lanes(m, at + shape::biped_field::OFFSET, [0.0, 0.0, 0.0, offset[3]]);
    }
    vec![0, 0x10]
}

/// The wrapper's vertices: the child's by the cached IDs, moved by the
/// offset with each `w` through the x87. eax, ecx and edx are not read by
/// the query and not compared; ebx, ebp, esi, edi, esp past `ret 0xc`,
/// the MXCSR, the x87 registers, status and tags and every byte outside
/// the frame match the lifted function.
#[test]
fn the_biped_vertices_match_the_lifted_vertices() {
    let Some((image, base)) = ram() else { return };
    let mut code = support_code(image);
    for f in [shape::BIPED_VERTICES, shape::CAPSULE_VERTICES] {
        code.prime(f);
    }
    let mut counts = std::collections::BTreeMap::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x2dbd_b000 + seed);
        let mut mem = base.clone();
        seed_biped(&mut r, &mut mem, SHAPE, seed / 8);
        let count = match seed % 8 {
            0 => 0,
            1 => u32::MAX,
            _ => 1 + r.below(2),
        };
        let ids = [r.below(2) * 0x10, r.below(2) * 0x10];
        word(&mut mem, SHAPE_DIR, ids[0] | ids[1] << 16);
        for i in 0..2 {
            seed_vector(&mut r, &mut mem, SHAPE_OUT + 16 * i);
        }
        if seed % 16 == 3 {
            // A signalling NaN in end A's `w` comes back quiet.
            word(&mut mem, SHAPE + 0x80 + 0x1c, 0x7f80_0001);
        }
        let x87 = support_x87(&mut r, seed);
        let fpu = test_fpu(seed);
        let why = format!("biped vertices seed {seed} ({count})");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let (mut mxcsr, mut x) = (fpu.mxcsr, x87);
        shape::biped_vertices(&mut j, SHAPE, SHAPE_DIR, count, SHAPE_OUT, STACK, &mut mxcsr, &mut x, |j, child, _, _, _| {
            shape::capsule_vertices(j, child, SHAPE_DIR, count, SHAPE_OUT)
        })
        .unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        for (i, v) in [EXIT, SHAPE_DIR, count, SHAPE_OUT].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
        }
        let mut cpu = Cpu { gpr: [0, SHAPE, SUPPORT_EDX, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: shape::BIPED_VERTICES, ..Cpu::default() };
        cpu.mxcsr = fpu.mxcsr;
        cpu.x87 = ir::interp::X87 {
            st: x87.st,
            control: x87.control,
            status: x87.status,
            tag: x87.tag,
            opcode: x87.opcode,
            instruction_pointer: x87.instruction_pointer,
            data_pointer: x87.data_pointer,
            instruction_selector: x87.instruction_selector,
            data_selector: x87.data_selector,
        };
        run(&mut code, &mut cpu, &mut mem);
        let after = abi_cpu(&cpu);
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 16), "{why}: kept, ret 0xc");
        assert_eq!(after.mxcsr, mxcsr, "{why}: mxcsr");
        assert_eq!((after.x87.st, after.x87.status, after.x87.tag), (x.st, x.status, x.tag), "{why}: x87");
        clear_frame([&mut mem, &mut expected], 12);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        *counts.entry(count.min(3)).or_insert(0) += 1;
    }
    assert!(counts.len() >= 3, "{counts:?}");
}

/// A capsule, a convex polygon, a biped wrapper around a capsule, a
/// sphere, a triangle, a box or a convex vertices shape.
fn seed_arm_shape(r: &mut Rng, m: &mut FlatMemory, at: u32, kind: u64, seed: u64) -> Vec<u16> {
    match kind % 7 {
        0 => seed_query_shape(r, m, at, false),
        1 => seed_query_shape(r, m, at, true),
        2 => seed_biped(r, m, at, seed),
        3 => {
            word(m, at, SPHERE_VTABLE);
            vec![0]
        }
        4 => {
            seed_triangle(r, m, at, seed);
            vec![0, 0x10, 0x20]
        }
        5 => {
            seed_box(r, m, at);
            (0..8).collect()
        }
        _ => {
            let blocks = 1 + r.below(2);
            seed_convex(r, m, at, blocks)
        }
    }
}

const QUERY_ARGS: [u32; 5] = [QUERY_A, QUERY_B, QUERY_T, QUERY_CACHE, QUERY_OUT];

/// A seeded query as the query test lays it out, over every pair of
/// shape kinds, the stall byte clear in one seed of four so stalls reach
/// the triangle case and its penetration call; the stack holds the
/// return and the five arguments.
fn query_world(r: &mut Rng, mem: &mut FlatMemory, seed: u64) {
    let ids_a = seed_arm_shape(r, mem, QUERY_A, seed, seed);
    let ids_b = seed_arm_shape(r, mem, QUERY_B, seed / 7, seed);
    for i in 0..4 {
        seed_vector(r, mem, QUERY_T + 16 * i);
    }
    if seed % 4 == 3 {
        for (i, column) in [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]].into_iter().enumerate() {
            put_lanes(mem, QUERY_T + 16 * i as u32, column);
        }
    }
    let mut pick = |ids: &[u16], most: usize| -> Vec<u16> {
        let n = 1 + r.below(ids.len().min(most) as u32) as usize;
        let start = r.below(ids.len() as u32) as usize;
        (0..n).map(|k| ids[(start + k) % ids.len()]).collect()
    };
    let cached_a = pick(&ids_a, 3);
    let cached_b = pick(&ids_b, 4 - cached_a.len());
    let mut halves = [0u16; 8];
    for (slot, id) in halves.iter_mut().zip(cached_a.iter().chain(&cached_b)) {
        *slot = *id;
    }
    for i in 0..4 {
        word(mem, QUERY_CACHE + 4 * i as u32, u32::from(halves[2 * i]) | u32::from(halves[2 * i + 1]) << 16);
    }
    let (max_a, max_b) = (2 + r.below(3), 2 + r.below(3));
    word(mem, QUERY_CACHE + 8, cached_a.len() as u32 | (cached_b.len() as u32) << 8 | max_a << 16 | max_b << 24);
    for off in [gjk::state::NORMAL, gjk::state::SIDES] {
        seed_vector(r, mem, GJK_STATE + off);
    }
    word(mem, GJK_STATE + gjk::state::LAST_B, 1 + r.below(3));
    word(mem, GJK_STATE + gjk::state::SETTLE, if seed % 4 == 1 { 0 } else { 1 + r.below(255) });
    word(mem, MONITOR_HEAD, 0);
    word(mem, MONITOR_END, 0);
    for (i, v) in std::iter::once(EXIT).chain(QUERY_ARGS).enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
}

fn query_code_all(image: &Image) -> lifted::Original {
    let mut code = query_code(image);
    for f in [
        TRIANGLE_CASE,
        PENETRATION,
        0x309b50,
        shape::BIPED_SUPPORT,
        shape::BIPED_VERTICES,
        shape::SPHERE_SUPPORT,
        shape::SPHERE_VERTICES,
        shape::TRIANGLE_SUPPORT,
        shape::BOX_SUPPORT,
        shape::BOX_VERTICES,
        shape::CONVEX_SUPPORT,
        shape::CONVEX_VERTICES,
    ] {
        code.prime(f);
    }
    code
}

fn query_cpu(fpu: Fpu) -> runtime::CpuAbi {
    let mut cpu = runtime::CpuAbi { ecx: GJK_STATE, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
    cpu.x87.control = fpu.control;
    cpu
}

/// The arm end to end on capsules, polygons and biped wrappers: an
/// audited query's prediction matches the lifted answer (eax, ecx, edx,
/// the kept registers, esp past `ret 0x14`, every predicted word), and an
/// applied one leaves every byte outside the dead stack as the lifted
/// query does, the triangle case and the penetration call included.
#[test]
fn the_query_arm_answers_as_the_lifted_query() {
    let Some((image, base)) = ram() else { return };
    let mut code = query_code_all(image);
    let (mut answers, mut armed, mut memory, mut float) = (std::collections::BTreeMap::new(), 0, 0, 0);
    for seed in 0..1024u64 {
        let mut r = Rng(0x3048_a000 + seed);
        let mut mem = base.clone();
        query_world(&mut r, &mut mem, seed);
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let cpu = query_cpu(fpu);
        let prediction = match query_arm::capture(&cpu, &guest(&mem)) {
            Ok(p) => p,
            // An array past the port's bounds, or a float a leaf refuses:
            // rare. A shape or monitor decline is a wiring fault.
            Err(QueryDecline::Memory) => {
                memory += 1;
                continue;
            }
            Err(QueryDecline::Float) => {
                float += 1;
                continue;
            }
            Err(f) => panic!("{why}: declined {f:?}"),
        };
        let mut lifted = mem.clone();
        let after = run_this(&mut code, &mut lifted, 0x3048a0, GJK_STATE, &QUERY_ARGS, fpu);
        assert_eq!((after.eax, after.ecx, after.edx), (prediction.query.eax, prediction.query.ecx, prediction.query.edx), "{why}: eax, ecx, edx");
        assert!(prediction.matches(&after, &guest(&lifted)), "{why}: the audit matches the lifted answer");
        let mut applied = guest(&mem);
        let mut regs = cpu;
        assert!(prediction.apply(&mut regs, &mut applied), "{why}");
        assert_eq!((regs.ebx, regs.ebp, regs.esi, regs.edi, regs.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x18), "{why}: kept, ret 0x14");
        let start = applied.mappings()[0].physical_start as usize;
        let mut model = FlatMemory { bytes: applied.physical_ram()[start..start + RAM].to_vec(), ..base.clone() };
        for m in [&mut lifted, &mut model] {
            m.bytes[(STACK - query_arm::DEAD_STACK) as usize..(STACK + 4 + query_arm::ARGS) as usize].fill(0);
        }
        assert_eq!(first_difference(&lifted, &model), None, "{why}: first different byte");
        armed += u32::from(seed % 4 == 1);
        *answers.entry(prediction.query.eax).or_insert(0) += 1;
    }
    // `test_fpu` gives three seeds in four a control word or MXCSR the port
    // refuses by name (`float`); the game runs the default one.
    assert!(answers.len() >= 2 && armed > 32 && memory < 64 && float <= 800, "{answers:?}, {armed} with the stall byte clear, {memory} memory and {float} float declined");
}

/// A polygon at `at` as a wide structure's type 7 child is written
/// (`sim_havok::structure::build_live_bits`: the polygon vtable, one
/// reference, the radius word, the key as the surface word, no tail, flag
/// 1, owner -1, `w = 0x3f000000 | i`): three to eight seeded points, a
/// seeded type 7 key and material. Returns the vertex IDs.
fn seed_wide_polygon(r: &mut Rng, m: &mut FlatMemory, at: u32) -> Vec<u16> {
    let n = 3 + r.below(6);
    let ring: Vec<[u32; 3]> = (0..n).map(|_| [coord(r).to_bits(), coord(r).to_bits(), coord(r).to_bits()]).collect();
    let key = 0xe000_0000 | r.below(1 << 20);
    let material = r.below(64) as u16;
    let before = m.clone();
    let view = Flat(&before);
    let mut j = Journal::new(&view);
    let count = sim_havok::structure::build_live_bits(&mut j, at, key, ring.into_iter(), material).expect("a short ring builds");
    apply(m, j);
    assert_eq!(m.read_u32(at), Some(POLYGON_VTABLE));
    (0..count as u16).collect()
}

/// The closest-feature query the agent a level child is made for makes
/// (a sphere, a box or a convex vertices shape against the polygon), on a
/// polygon written as a wide structure's type 7 child, through the arm
/// against the lifted query `0x003048a0`: eax, ecx, edx, the kept
/// registers and every byte outside the dead stack, seeded under every
/// rounding mode. The layout is [`query_world`]'s with these shapes.
#[test]
fn the_query_arm_answers_on_a_type_7_polygon_as_the_lifted_query() {
    let Some((image, base)) = ram() else { return };
    let mut code = query_code_all(image);
    let (mut kinds, mut declined) = (std::collections::BTreeMap::new(), 0);
    for seed in 0..768u64 {
        let mut r = Rng(0x7e00_0000 + seed);
        let mut mem = base.clone();
        query_world(&mut r, &mut mem, seed);
        // The shapes a level child meets: A a sphere (3), a box (5) or a
        // convex vertices shape (6) in `seed_arm_shape`'s kinds; B the
        // type 7 polygon. The cache is re-seeded from their IDs.
        let kind = [3, 5, 6][(seed % 3) as usize];
        let ids_a = seed_arm_shape(&mut r, &mut mem, QUERY_A, kind, seed);
        let ids_b = seed_wide_polygon(&mut r, &mut mem, QUERY_B);
        let mut pick = |ids: &[u16], most: usize| -> Vec<u16> {
            let n = 1 + r.below(ids.len().min(most) as u32) as usize;
            let start = r.below(ids.len() as u32) as usize;
            (0..n).map(|k| ids[(start + k) % ids.len()]).collect()
        };
        let cached_a = pick(&ids_a, 3);
        let cached_b = pick(&ids_b, 4 - cached_a.len());
        let mut halves = [0u16; 8];
        for (slot, id) in halves.iter_mut().zip(cached_a.iter().chain(&cached_b)) {
            *slot = *id;
        }
        for i in 0..4 {
            word(&mut mem, QUERY_CACHE + 4 * i as u32, u32::from(halves[2 * i]) | u32::from(halves[2 * i + 1]) << 16);
        }
        let (max_a, max_b) = (2 + r.below(3), 2 + r.below(3));
        word(&mut mem, QUERY_CACHE + 8, cached_a.len() as u32 | (cached_b.len() as u32) << 8 | max_a << 16 | max_b << 24);
        let fpu = test_fpu(seed);
        let why = format!("type 7 polygon seed {seed} (shape kind {kind}) {fpu:x?}");
        let cpu = query_cpu(fpu);
        let prediction = match query_arm::capture(&cpu, &guest(&mem)) {
            Ok(p) => p,
            Err(QueryDecline::Memory | QueryDecline::Float) => {
                declined += 1;
                continue;
            }
            Err(f) => panic!("{why}: declined {f:?}"),
        };
        let mut lifted = mem.clone();
        let after = run_this(&mut code, &mut lifted, 0x3048a0, GJK_STATE, &QUERY_ARGS, fpu);
        assert_eq!((after.eax, after.ecx, after.edx), (prediction.query.eax, prediction.query.ecx, prediction.query.edx), "{why}: eax, ecx, edx");
        assert!(prediction.matches(&after, &guest(&lifted)), "{why}: the audit matches the lifted answer");
        let mut applied = guest(&mem);
        let mut regs = cpu;
        assert!(prediction.apply(&mut regs, &mut applied), "{why}");
        assert_eq!((regs.ebx, regs.ebp, regs.esi, regs.edi, regs.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x18), "{why}: kept, ret 0x14");
        let start = applied.mappings()[0].physical_start as usize;
        let mut model = FlatMemory { bytes: applied.physical_ram()[start..start + RAM].to_vec(), ..base.clone() };
        for m in [&mut lifted, &mut model] {
            m.bytes[(STACK - query_arm::DEAD_STACK) as usize..(STACK + 4 + query_arm::ARGS) as usize].fill(0);
        }
        assert_eq!(first_difference(&lifted, &model), None, "{why}: first different byte");
        *kinds.entry(kind).or_insert(0) += 1;
    }
    // `test_fpu` gives three seeds in four a control word or MXCSR the port
    // refuses by name; each shape kind is still answered on the default.
    assert!(kinds.len() == 3 && kinds.values().all(|&n| n > 32), "{kinds:?}, {declined} declined");
}
/// An unported shape virtual, an unmasked MXCSR, the monitor stream and
/// an unmapped cache: declined with nothing written, each reason counted.
#[test]
fn queries_the_model_does_not_cover_are_declined_and_counted() {
    let Some((_, base)) = ram() else { return };
    let cases: [(QueryDecline, fn(&mut FlatMemory, &mut runtime::CpuAbi)); 4] = [
        (QueryDecline::Shape, |m, _| {
            word(m, UNPORTED_VTABLE + closest::SUPPORT, 0x0012_3450);
            word(m, UNPORTED_VTABLE + closest::VERTICES, 0x0012_3460);
            word(m, QUERY_A, UNPORTED_VTABLE);
        }),
        (QueryDecline::Float, |_, cpu| cpu.mxcsr = 0x1f00),
        (QueryDecline::Monitor, |m, _| word(m, MONITOR_END, 0x0060_0900)),
        (QueryDecline::Memory, |m, _| word(m, STACK + 16, 0x00ff_fff0 + RAM as u32)),
    ];
    for (reason, spoil) in cases {
        let mut r = Rng(0xdec6_0000 + reason as u64);
        let mut mem = base.clone();
        query_world(&mut r, &mut mem, 0);
        let mut cpu = query_cpu(Fpu { mxcsr: 0x1f80, control: 0x027f });
        spoil(&mut mem, &mut cpu);
        let mut g = guest(&mem);
        let index = QueryDecline::ALL.iter().position(|f| *f == reason).unwrap();
        let before = closest::fallbacks()[index].1;
        let declined = parity::status()[parity::index::CONVEX_QUERY].3;
        assert!(matches!(parity::query_enter(&mut cpu, &mut g), Step::Guest), "{reason:?}");
        assert!(closest::fallbacks()[index].1 > before, "{reason:?} counted");
        assert!(parity::status()[parity::index::CONVEX_QUERY].3 > declined, "{reason:?} counted on the arm");
        // The query is `replaces_guest`: the hook stops by this name.
        assert_eq!(parity::query_refusal(&cpu, &g), reason.name(), "{reason:?} named for the hook");
        assert_eq!(cpu.esp, STACK, "{reason:?}: the frame is the guest's");
        let start = g.mappings()[0].physical_start as usize;
        assert!(g.physical_ram()[start..start + RAM] == mem.bytes[..], "{reason:?}: nothing written");
    }
}

// The add-point call `0x00302c70` with its cut `0x00302a10`
// (sim_havok::manifold::add_point, docs/engine/sim-havok/havok-convex.md, "The
// add-point call") against the lifted functions, the manager's add and
// removal answered by `ADD_STUB` and `REMOVE_STUB`; then its arm.

use engine::sim_physics::contact_point as point_arm;
use sim_havok::contact_point::{self as contact_point, Fallback as PointDecline};
use sim_havok::manifold::{Added, PointArgs, PointCalls};

const PT_A: u32 = 0x007a_0000;
const PT_B: u32 = 0x007a_0100;
const PT_MOTION_A: u32 = 0x007a_1000;
const PT_MOTION_B: u32 = 0x007a_1100;
const PT_INPUT: u32 = 0x007a_2000;
const PT_TOLERANCES: u32 = 0x007a_2100;
const PT_POINT: u32 = 0x007a_3000;
const PT_SLOTS: u32 = 0x007a_4000;
const PT_COUNT: u32 = 0x007a_4200;
const PT_MANAGER: u32 = 0x007a_5000;
const PT_VTABLE: u32 = 0x007a_5100;
const PT_ARGS: [u32; 7] = [PT_A, PT_B, PT_INPUT, PT_POINT, PT_MANAGER, PT_SLOTS, PT_COUNT];

fn point_code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [0x302c70, 0x302a10, 0x2da610] {
        code.prime(f);
    }
    code
}

/// The stubs' logs on the journal, word for word as the harness writes them.
struct StubManager;

impl PointCalls for StubManager {
    fn add(&mut self, j: &mut Journal, manager: u32, args: [u32; 4], _: u32) -> Result<u32, sim_havok::convex::Fallback> {
        let n = j.get(ADD_LOG).unwrap();
        let contact: [u32; 8] = std::array::from_fn(|i| j.get(args[3] + 4 * i as u32).unwrap());
        let at = ADD_LOG + 4 + 52 * n;
        for (k, v) in std::iter::once(manager).chain(args).chain(contact).enumerate() {
            j.put(at + 4 * k as u32, v).unwrap();
        }
        j.put(ADD_LOG, n + 1).unwrap();
        let id = j.get(ADD_NEXT).unwrap();
        j.put(ADD_NEXT, id.wrapping_add(1)).unwrap();
        Ok(id)
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(), sim_havok::convex::Fallback> {
        manifold::Calls::remove(&mut ManifoldCalls, j, manager, id, esp)
    }
}

/// A pair of seeded motions, zero to five slots of `count`, a new point
/// that lies near one slot in most seeds (its normal near the slot's in
/// most of those), and the manager's stubs; the stack holds the return
/// and the seven arguments.
fn point_world(r: &mut Rng, m: &mut FlatMemory, seed: u64) {
    word(m, PT_A + manifold::COLLIDABLE_MOTION, PT_MOTION_A);
    word(m, PT_B + manifold::COLLIDABLE_MOTION, PT_MOTION_B);
    for i in 0..4 {
        seed_vector(r, m, PT_MOTION_A + manifold::MOTION_TRANSFORM + 16 * i);
        seed_vector(r, m, PT_MOTION_B + manifold::MOTION_TRANSFORM + 16 * i);
    }
    word(m, PT_INPUT + manifold::INPUT_TOLERANCES, PT_TOLERANCES);
    word(m, PT_TOLERANCES + manifold::TOLERANCE_MATCH, bits(r, 0.0, 0.5));
    let count = match seed % 8 {
        6 => 4,
        7 => 5,
        _ => r.below(5),
    };
    word(m, PT_COUNT, count);
    for i in 0..6 {
        let s = PT_SLOTS + manifold::slot::BYTES * i;
        seed_vector(r, m, s);
        seed_vector(r, m, s + manifold::slot::POINT_B);
        let id = if seed % 16 == 13 && i == 0 { 0x7f80_0001 } else { 0x3f00_0000 | r.below(0x100) };
        word(m, s + manifold::slot::ID, id);
        seed_vector(r, m, s + manifold::slot::NORMAL);
    }
    let near = r.below(count.max(1));
    let jitter = if r.below(4) == 0 { 2.0 } else { 0.05 };
    let at = PT_SLOTS + manifold::slot::BYTES * near;
    let lanes = |m: &FlatMemory, a: u32| -> [f32; 4] { std::array::from_fn(|k| f32::from_bits(m.read_u32(a + 4 * k as u32).unwrap())) };
    let slot_a = lanes(m, at);
    put_lanes(m, PT_POINT + manifold::point::WORLD_A, slot_a.map(|x| x + float(r, -jitter, jitter)));
    let slot_n = lanes(m, at + manifold::slot::NORMAL);
    let tilt = if r.below(3) == 0 { 0.5 } else { 0.02 };
    put_lanes(m, PT_POINT + manifold::point::NORMAL, slot_n.map(|x| x + float(r, -tilt, tilt)));
    seed_vector(r, m, PT_POINT + manifold::point::LOCAL_B);
    word(m, PT_POINT + manifold::point::DISTANCE, bits(r, -0.5, 0.5));
    word(m, PT_POINT + manifold::point::WEIGHT, bits(r, 0.0, 1.0));
    word(m, PT_MANAGER, PT_VTABLE);
    word(m, PT_VTABLE + 4, ADD_STUB);
    word(m, PT_VTABLE + 8, REMOVE_STUB);
    word(m, ADD_LOG, 0);
    word(m, REMOVE_LOG, 0);
    word(m, ADD_NEXT, if seed % 16 == 9 { 0xffff } else { 0x5a5a_0000 | r.below(0x8000) });
    for (i, v) in std::iter::once(EXIT).chain(PT_ARGS).enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

fn point_args() -> PointArgs {
    PointArgs { a: PT_A, b: PT_B, input: PT_INPUT, point: PT_POINT, manager: PT_MANAGER, slots: PT_SLOTS, count: PT_COUNT, esp: STACK }
}

/// Seeded new points against zero to five slots: moved, taken, refused
/// and cut back to four. eax equals the lifted call's (ecx and edx too
/// where no call out came last), ebx, ebp, esi and edi are kept, and
/// every byte outside the frame (the slots, the count, the stubs' logs)
/// matches, under every rounding mode.
#[test]
fn the_add_point_call_matches_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = point_code(image);
    let mut exits = std::collections::BTreeMap::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x302c_0000 + seed);
        let mut mem = base.clone();
        point_world(&mut r, &mut mem, seed);
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let added = manifold::add_point(&mut j, &point_args(), fpu, &mut StubManager).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let after = run_this(&mut code, &mut mem, 0x302c70, 0, &PT_ARGS, fpu);
        let kind = match added {
            Added::Moved { slot, ecx, edx } => {
                assert_eq!((after.eax, after.ecx, after.edx), (slot, ecx, edx), "{why}: moved");
                "moved"
            }
            Added::Refused { eax } => {
                assert_eq!(after.eax, eax, "{why}: refused");
                "refused"
            }
            Added::Taken { count, id } => {
                assert_eq!((after.eax, after.ecx, after.edx), (count, count, id), "{why}: taken");
                "taken"
            }
            Added::Cut { count } => {
                assert_eq!(after.eax, count, "{why}: cut");
                "cut"
            }
        };
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 4), "{why}: kept, ret");
        clear_frame([&mut mem, &mut expected], 4 * PT_ARGS.len() as u32);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        *exits.entry(kind).or_insert(0) += 1;
    }
    assert!(exits.len() == 4 && exits.values().all(|&n| n >= 16), "{exits:?}");
}

fn point_cpu(fpu: Fpu) -> runtime::CpuAbi {
    let mut cpu = runtime::CpuAbi { ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
    cpu.x87.control = fpu.control;
    cpu
}

/// The arm end to end: a moved point's prediction matches the lifted
/// answer and an applied one leaves memory as it does; a point the
/// manager must add declines (`commit`) here, the harness's manager being
/// no contact commit.
#[test]
fn the_add_point_arm_answers_as_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = point_code(image);
    let (mut moved, mut committed) = (0, 0);
    for seed in 0..256u64 {
        let mut r = Rng(0x302c_8000 + seed);
        let mut mem = base.clone();
        point_world(&mut r, &mut mem, seed);
        let fpu = Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f };
        let cpu = point_cpu(fpu);
        let prediction = match point_arm::capture(&cpu, &guest(&mem)) {
            Ok(p) => p,
            Err(PointDecline::Commit) => {
                committed += 1;
                continue;
            }
            Err(f) => panic!("seed {seed}: declined {f:?}"),
        };
        let mut lifted = mem.clone();
        let after = run_this(&mut code, &mut lifted, 0x302c70, 0, &PT_ARGS, fpu);
        assert!(prediction.matches(&after, &guest(&lifted)), "seed {seed}: the audit matches the lifted answer");
        let mut applied = guest(&mem);
        let mut regs = cpu;
        assert!(prediction.apply(&mut regs, &mut applied), "seed {seed}");
        assert!(matches!(prediction.added, Added::Moved { .. }), "seed {seed}: {:?}", prediction.added);
        assert_eq!((regs.eax, regs.esp), (prediction.added.eax(), STACK + 4), "seed {seed}");
        let start = applied.mappings()[0].physical_start as usize;
        let mut model = FlatMemory { bytes: applied.physical_ram()[start..start + RAM].to_vec(), ..base.clone() };
        clear_frame([&mut lifted, &mut model], 4 * PT_ARGS.len() as u32);
        assert_eq!(first_difference(&lifted, &model), None, "seed {seed}: first different byte");
        moved += 1;
    }
    assert!(moved > 32 && committed > 32, "{moved} moved, {committed} committed");
}

/// A point no slot matches, an unmasked MXCSR and an unmapped count:
/// declined with nothing written, each reason counted.
#[test]
fn add_points_the_model_does_not_cover_are_declined_and_counted() {
    let Some((_, base)) = ram() else { return };
    let cases: [(PointDecline, fn(&mut FlatMemory, &mut runtime::CpuAbi)); 3] = [
        (PointDecline::Commit, |m, _| word(m, PT_TOLERANCES + manifold::TOLERANCE_MATCH, 0)),
        (PointDecline::Float, |_, cpu| cpu.mxcsr = 0x1f00),
        (PointDecline::Memory, |m, _| word(m, STACK + 28, 0x00ff_fff0 + RAM as u32)),
    ];
    for (reason, spoil) in cases {
        let mut r = Rng(0xdec7_0000 + reason as u64);
        let mut mem = base.clone();
        point_world(&mut r, &mut mem, 0);
        let mut cpu = point_cpu(Fpu { mxcsr: 0x1f80, control: 0x027f });
        spoil(&mut mem, &mut cpu);
        let mut g = guest(&mem);
        let index = PointDecline::ALL.iter().position(|f| *f == reason).unwrap();
        let before = contact_point::fallbacks()[index].1;
        let declined = parity::status()[parity::index::CONTACT_POINT].3;
        assert!(matches!(parity::point_enter(&mut cpu, &mut g), Step::Guest), "{reason:?}");
        assert!(contact_point::fallbacks()[index].1 > before, "{reason:?} counted");
        assert!(parity::status()[parity::index::CONTACT_POINT].3 > declined, "{reason:?} counted on the arm");
        assert_eq!(cpu.esp, STACK, "{reason:?}: the frame is the guest's");
        let start = g.mappings()[0].physical_start as usize;
        assert!(g.physical_ram()[start..start + RAM] == mem.bytes[..], "{reason:?}: nothing written");
    }
}

// The contact commit `0x00318c10` (sim_havok::commit, docs/engine/sim-havok/havok-convex.md,
// "The contact commit") against the lifted call, the listeners answered by
// `LISTEN_STUB` and the removal by `REMOVE_STUB`; then its arm, at the
// world listener walk's entry.

use engine::sim_physics::contact_commit as commit_arm;
use sim_havok::commit::{self as commit, Committed, Fallback as CommitDecline};

/// A listener's `vt[+0x00]` the harness answers: `ret 4`, the listener
/// and the event's nine words appended to `LISTEN_LOG` (a count, then ten
/// words each). The listener's `+0x04` says what else it does: bit 0
/// rejects the contact, bit 1 clears the word at its `+0x08` (its own
/// entry), bit 2 stores its `+0x0c` as the property's restitution.
const LISTEN_STUB: u32 = 0x0060_0fc0;
const LISTEN_LOG: u32 = 0x0079_c000;

const CM_MANAGER: u32 = 0x007b_0000;
const CM_VTABLE: u32 = 0x007b_0200;
const CM_WORLD: u32 = 0x007b_0400;
const CM_ISLAND: u32 = 0x007b_0600;
const CM_A: u32 = 0x007b_0800;
const CM_B: u32 = 0x007b_0900;
const CM_PARENT: u32 = 0x007b_0a00;
const CM_ENTITY_A: u32 = 0x007b_1000;
const CM_ENTITY_B: u32 = 0x007b_1100;
const CM_MOTION_A: u32 = 0x007b_2000;
const CM_MOTION_B: u32 = 0x007b_2100;
const CM_INPUT: u32 = 0x007b_3000;
const CM_CONTACT: u32 = 0x007b_3100;
const CM_POINTS: u32 = 0x007b_4000;
const CM_PROPERTIES: u32 = 0x007b_5000;
const CM_IDS: u32 = 0x007b_6000;
const CM_LISTENERS: u32 = 0x007b_7000;
const CM_LISTENER: u32 = 0x007b_7100;
const CM_LISTENER_VTABLE: u32 = 0x007b_7800;
const CM_ARGS: [u32; 4] = [CM_A, CM_B, CM_INPUT, CM_CONTACT];
/// The island vtable (`vt[+0x08]` `0x00315f60`) and a sphere motion's
/// (`vt[+0x58]` `0x003198b0`), from the image.
const ISLAND_VTABLE: u32 = 0x0041_4fd0;
const SPHERE_MOTION_VTABLE: u32 = 0x0041_43a8;

fn commit_code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [0x318c10, 0x31be80, 0x31be20, 0x315f60, 0x3198b0, 0x318320, 0x315d20] {
        code.prime(f);
    }
    code
}

/// Run the lifted code from `cpu.eip` until it returns to `EXIT`, or until
/// it enters `stop` from the commit's walk site; the listeners and the
/// removal answered by their stubs.
fn run_commit(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory, stop: Option<u32>) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        let sp = cpu.gpr[4];
        if Some(cpu.eip) == stop && mem.read_u32(sp) == Some(commit::WALK_SITE) {
            return;
        }
        if cpu.eip == REMOVE_STUB {
            let n = mem.read_u32(REMOVE_LOG).unwrap();
            word(mem, REMOVE_LOG + 4 + 8 * n, cpu.gpr[1]);
            word(mem, REMOVE_LOG + 8 + 8 * n, mem.read_u32(sp + 4).unwrap());
            word(mem, REMOVE_LOG, n + 1);
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 8;
            continue;
        }
        if cpu.eip == LISTEN_STUB {
            let listener = cpu.gpr[1];
            let event = mem.read_u32(sp + 4).unwrap();
            listen(mem, listener, event);
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 8;
            continue;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

/// `LISTEN_STUB` on any memory.
fn listen_on(get: &dyn Fn(u32) -> u32, put: &mut dyn FnMut(u32, u32), listener: u32, event: u32) {
    let n = get(LISTEN_LOG);
    put(LISTEN_LOG + 4 + 40 * n, listener);
    for k in 0..9 {
        put(LISTEN_LOG + 8 + 40 * n + 4 * k, get(event + 4 * k));
    }
    put(LISTEN_LOG, n + 1);
    let does = get(listener + 4);
    if does & 1 != 0 {
        put(event + commit::event::REJECT, 1);
    }
    if does & 2 != 0 {
        put(get(listener + 8), 0);
    }
    if does & 4 != 0 {
        put(get(event + commit::event::PROPERTY) + 0x0c, get(listener + 0x0c));
    }
}

fn listen(mem: &mut FlatMemory, listener: u32, event: u32) {
    let mut writes = Vec::new();
    // No read follows a store to the same word.
    listen_on(&|a: u32| mem.read_u32(a).unwrap(), &mut |a: u32, v: u32| writes.push((a, v)), listener, event);
    for (a, v) in writes {
        word(mem, a, v);
    }
}

/// The stubs on the journal.
struct StubCommit;

impl commit::Calls for StubCommit {
    fn world_add(&mut self, j: &mut Journal, world: u32, constraint: u32, _: u32) -> Result<(), CommitDecline> {
        commit::world_add(j, world, constraint)
    }

    fn reserve(&mut self, j: &mut Journal, array: u32, capacity: u32, bytes: u32, _: u32) -> Result<(), CommitDecline> {
        commit::grow_array(j, array, Some(capacity), bytes)
    }

    fn expand(&mut self, j: &mut Journal, array: u32, bytes: u32, _: u32) -> Result<(), CommitDecline> {
        commit::grow_array(j, array, None, bytes)
    }

    fn listener(&mut self, j: &mut Journal, listener: u32, event: u32, _: u32) -> Result<(), CommitDecline> {
        let mut writes = Vec::new();
        {
            let view = &*j;
            listen_on(&|a: u32| view.get(a).unwrap(), &mut |a: u32, v: u32| writes.push((a, v)), listener, event);
        }
        for (a, v) in writes {
            j.put(a, v).unwrap();
        }
        Ok(())
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, _: u32) -> Result<u32, CommitDecline> {
        let n = j.get(REMOVE_LOG).unwrap();
        j.put(REMOVE_LOG + 4 + 8 * n, manager).unwrap();
        j.put(REMOVE_LOG + 8 + 8 * n, id).unwrap();
        j.put(REMOVE_LOG, n + 1).unwrap();
        // The stub leaves eax as the call found it: the manager's vtable.
        Ok(j.get(manager).unwrap())
    }
}

/// A manager whose constraint holds one to six properties and up to as
/// many points, room in every array, two bodies (A's collidable sometimes
/// a child), up to three world listeners and sometimes one per body;
/// seed 15 of 16 past the property limit.
fn commit_world(r: &mut Rng, m: &mut FlatMemory, seed: u64) {
    word(m, CM_MANAGER, CM_VTABLE);
    word(m, CM_VTABLE + 8, REMOVE_STUB);
    word(m, CM_MANAGER + commit::manager::WORLD, CM_WORLD);
    let k = CM_MANAGER + commit::manager::CONSTRAINT;
    word(m, k + commit::constraint::ISLAND, CM_ISLAND);
    word(m, CM_ISLAND, ISLAND_VTABLE);
    for o in [0x08, 0x0c, 0x10, 0x18] {
        word(m, CM_ISLAND + o, r.below(0x400));
    }
    word(m, k + commit::constraint::FLAGS, r.u32());
    let n = if seed % 16 == 15 { 251 } else { 1 + r.below(6) };
    let p = r.below(n.min(6) + 1);
    word(m, k + commit::constraint::POINTS, CM_POINTS);
    word(m, k + commit::constraint::POINTS + 4, p);
    word(m, k + commit::constraint::POINTS + 8, p + 1 + r.below(3) | if r.below(2) == 0 { 0x8000_0000 } else { 0 });
    random_bytes(r, m, CM_POINTS, 0x200);
    word(m, k + commit::constraint::PROPERTIES, CM_PROPERTIES);
    word(m, k + commit::constraint::PROPERTIES + 4, n);
    word(m, k + commit::constraint::PROPERTIES + 8, n + 1 + r.below(3));
    random_bytes(r, m, CM_PROPERTIES, 0x200);
    // Half-words at `+0x18` that are zero in some properties.
    for i in 0..8 {
        if r.below(2) == 0 {
            let at = CM_PROPERTIES + 0x1c * i + 0x18;
            let w = m.read_u32(at).unwrap();
            word(m, at, w & 0xffff_0000);
        }
    }
    let ids = r.below(7);
    word(m, k + commit::constraint::ID_MAP, CM_IDS);
    word(m, k + commit::constraint::ID_MAP + 4, ids);
    word(m, k + commit::constraint::ID_MAP + 8, ids + 1 + r.below(2));
    for i in 0..2 {
        let bytes: [u8; 4] = std::array::from_fn(|_| if r.below(3) == 0 { 0xff } else { r.below(8) as u8 });
        word(m, CM_IDS + 4 * i, u32::from_le_bytes(bytes));
    }
    // A's collidable is a child in some seeds; the root holds the entity.
    let (root_a, child) = if r.below(3) == 0 { (CM_PARENT, true) } else { (CM_A, false) };
    word(m, CM_A + commit::COLLIDABLE_PARENT, if child { CM_PARENT } else { 0 });
    word(m, CM_PARENT + commit::COLLIDABLE_PARENT, 0);
    word(m, root_a + commit::COLLIDABLE_ENTITY, CM_ENTITY_A);
    word(m, CM_B + commit::COLLIDABLE_PARENT, 0);
    word(m, CM_B + commit::COLLIDABLE_ENTITY, CM_ENTITY_B);
    for (e, motion) in [(CM_ENTITY_A, CM_MOTION_A), (CM_ENTITY_B, CM_MOTION_B)] {
        word(m, e + commit::entity::MOTION, motion);
        word(m, e + commit::entity::FRICTION, bits(r, 0.0, 1.0));
        word(m, e + commit::entity::RESTITUTION, bits(r, 0.0, 1.0));
        word(m, e + commit::entity::LISTENERS, CM_LISTENERS + 0x40);
        word(m, e + commit::entity::LISTENERS + 4, 0);
        word(m, motion, SPHERE_MOTION_VTABLE);
        word(m, motion + 0x2c, if r.below(4) == 0 { 0 } else { bits(r, 0.0, 2.0) });
        for o in [0x40, 0x50, 0x70] {
            seed_vector(r, m, motion + o);
        }
    }
    word(m, CM_INPUT + commit::INPUT_RESTITUTION, bits(r, 0.0, 1.0));
    seed_vector(r, m, CM_CONTACT);
    word(m, CM_CONTACT + 0x0c, bits(r, -0.1, 0.1));
    seed_vector(r, m, CM_CONTACT + 0x10);
    // The world's listeners; a body's own in one seed of four.
    let listeners = r.below(4);
    word(m, CM_WORLD + commit::WORLD_LISTENERS, CM_LISTENERS);
    word(m, CM_WORLD + commit::WORLD_LISTENERS + 4, listeners);
    word(m, CM_LISTENER_VTABLE, LISTEN_STUB);
    for i in 0..4 {
        let l = CM_LISTENER + 0x10 * i;
        word(m, CM_LISTENERS + 4 * i, if r.below(6) == 0 { 0 } else { l });
        word(m, l, CM_LISTENER_VTABLE);
        let does = match r.below(8) {
            0 => 1,
            1 => 2,
            2 => 4,
            _ => 0,
        };
        word(m, l + 4, does);
        word(m, l + 8, CM_LISTENERS + 4 * i);
        word(m, l + 0x0c, bits(r, 0.0, 1.0));
    }
    if seed % 4 == 1 {
        let owner = if r.below(2) == 0 { CM_ENTITY_A } else { CM_ENTITY_B };
        word(m, owner + commit::entity::LISTENERS + 4, 1);
        word(m, CM_LISTENERS + 0x40, CM_LISTENER + 0x30);
        word(m, CM_LISTENER + 0x38, CM_LISTENERS + 0x40);
    }
    word(m, LISTEN_LOG, 0);
    word(m, REMOVE_LOG, 0);
}

fn commit_args() -> commit::Args {
    commit::Args {
        manager: CM_MANAGER,
        a: CM_A,
        b: CM_B,
        input: CM_INPUT,
        contact: CM_CONTACT,
        esp: STACK,
        eax: 0,
        ebx: 0x1111,
        ebp: 0x2222,
        esi: 0x3333,
        edi: 0x4444,
    }
}

fn commit_cpu(fpu: Fpu) -> runtime::CpuAbi {
    let mut cpu = runtime::CpuAbi { ecx: CM_MANAGER, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
    cpu.x87.control = fpu.control;
    cpu
}

fn commit_stack(m: &mut FlatMemory) {
    for (i, v) in std::iter::once(EXIT).chain(CM_ARGS).enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

/// Seeded commits: added, rejected and refused past the property limit.
/// eax equals the lifted call's (ecx and edx too when added), ebx, ebp,
/// esi and edi are kept, esp is past the four arguments, and every byte
/// outside the frame (the constraint, the island, the listener arrays,
/// the stubs' logs) matches, under every rounding mode.
#[test]
fn the_contact_commit_matches_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = commit_code(image);
    let mut exits = std::collections::BTreeMap::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x318c_0000 + seed);
        let mut mem = base.clone();
        commit_world(&mut r, &mut mem, seed);
        commit_stack(&mut mem);
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let done = commit::add(&mut j, &commit_args(), fpu, &mut StubCommit).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let mut cpu = lifted::cpu::to_interp(&commit_cpu(fpu));
        cpu.eip = commit::ADD;
        run_commit(&mut code, &mut cpu, &mut mem, None);
        let after = abi_cpu(&cpu);
        let kind = match done {
            Committed::Added { eax, ecx, edx } => {
                assert_eq!((after.eax, after.ecx, after.edx), (eax, ecx, edx), "{why}: added");
                "added"
            }
            Committed::Rejected { eax } => {
                assert_eq!(after.eax, eax, "{why}: rejected");
                "rejected"
            }
            Committed::Full { eax, ecx, edx } => {
                assert_eq!((after.eax, after.ecx, after.edx), (eax, ecx, edx), "{why}: full");
                "full"
            }
        };
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x14), "{why}: kept, ret 0x10");
        clear_frame([&mut mem, &mut expected], 4 * CM_ARGS.len() as u32);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        *exits.entry(kind).or_insert(0) += 1;
    }
    assert!(exits.len() == 3 && exits.values().all(|&n| n >= 16), "{exits:?}");
}

/// Commits whose point, property or ID arrays are at capacity (never
/// owned, so nothing is freed): the model grows them through the
/// allocator model as the lifted `0x002d9160` and `0x002d91d0` do, in both
/// pool modes, so the new blocks, the allocator's words and the copies
/// equal the lifted call's.
#[test]
fn the_contact_commit_grows_its_arrays_as_the_lifted_call() {
    use sim_havok::layout::ARRAY_NOT_OWNED;
    let Some((image, base)) = ram() else { return };
    let mut code = commit_code(image);
    for f in [0x2d9160, 0x2d91d0, 0x2d8db0, 0x2d7020, 0x2d7090, 0x1472c0, 0x147320, 0x22c3e0] {
        code.prime(f);
    }
    let k = CM_MANAGER + commit::manager::CONSTRAINT;
    let mut grown = 0;
    for seed in 0..256u64 {
        if seed % 16 == 15 {
            continue;
        }
        let mut r = Rng(0x318d_0000 + seed);
        let mut mem = base.clone();
        heap(&mut code, &mut mem, 1 + (seed % 2) as u32);
        commit_world(&mut r, &mut mem, seed);
        commit_stack(&mut mem);
        let (points, properties, ids) = (seed % 4 != 3, seed % 3 != 0, seed % 2 == 0 || (seed % 4 == 3 && seed % 3 == 0));
        if points {
            let p = mem.read_u32(k + commit::constraint::POINTS + 4).unwrap();
            word(&mut mem, k + commit::constraint::POINTS + 8, p | ARRAY_NOT_OWNED);
        }
        if properties {
            let n = mem.read_u32(k + commit::constraint::PROPERTIES + 4).unwrap();
            word(&mut mem, k + commit::constraint::PROPERTIES + 8, n | ARRAY_NOT_OWNED);
        }
        if ids {
            // No free byte among the IDs: the map appends and, at capacity, grows.
            let n = mem.read_u32(k + commit::constraint::ID_MAP + 4).unwrap();
            for i in 0..2 {
                let bytes: [u8; 4] = std::array::from_fn(|_| r.below(8) as u8);
                word(&mut mem, CM_IDS + 4 * i, u32::from_le_bytes(bytes));
            }
            word(&mut mem, k + commit::constraint::ID_MAP + 8, n | ARRAY_NOT_OWNED);
        }
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} {fpu:x?} points {points} properties {properties} ids {ids}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let done = commit::add(&mut j, &commit_args(), fpu, &mut StubCommit).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let mut cpu = lifted::cpu::to_interp(&commit_cpu(fpu));
        cpu.eip = commit::ADD;
        run_commit(&mut code, &mut cpu, &mut mem, None);
        let after = abi_cpu(&cpu);
        if let Committed::Added { eax, ecx, edx } = done {
            assert_eq!((after.eax, after.ecx, after.edx), (eax, ecx, edx), "{why}: added");
            grown += 1;
        }
        clear_frame([&mut mem, &mut expected], 4 * CM_ARGS.len() as u32);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    assert!(grown > 100, "{grown}");
}

const FW_ISLANDS: u32 = 0x007c_0000;
const FW_ACTIVE: u32 = 0x007c_1000;
const FW_INACTIVE: u32 = 0x007c_1100;
const FW_QUEUE: u32 = 0x007c_1200;
const FW_CONSTRAINTS: u32 = 0x007c_1400;
const FW_ENTITIES: u32 = 0x007c_1800;

/// A manager whose constraint has no property yet, two bodies in the
/// fixed island, one island or two others (each active or not), and the
/// world's active, inactive and merge-queue arrays and each island's
/// constraint array with room or at capacity (never owned).
fn first_world(r: &mut Rng, m: &mut FlatMemory, seed: u64) {
    use sim_havok::layout::ARRAY_NOT_OWNED;
    commit_world(r, m, seed);
    let k = CM_MANAGER + commit::manager::CONSTRAINT;
    word(m, k + commit::constraint::PROPERTIES + 4, 0);
    word(m, k + commit::constraint::POINTS + 4, 0);
    word(m, k + commit::constraint::ID_MAP + 4, 0);
    word(m, k, commit::CONSTRAINT_VTABLE);
    word(m, k + 4, 0x1234_0003);
    word(m, k + 0x0c, CM_ENTITY_A);
    word(m, k + 0x10, CM_ENTITY_B);
    let island = |i: u32| FW_ISLANDS + 0x100 * i;
    let a = if r.below(3) == 0 { 0 } else { 1 };
    let b = [0, 1, 2, 2][r.below(4) as usize];
    word(m, CM_ENTITY_A + 0x44, island(a));
    word(m, CM_ENTITY_B + 0x44, island(b));
    word(m, CM_ENTITY_A + 0x74, 0);
    word(m, CM_ENTITY_B + 0x74, 0);
    word(m, CM_WORLD + 0x2c, island(0));
    word(m, CM_WORLD + 0x64, 0);
    word(m, CM_WORLD + 0x7c, 0);
    let mut inactive = Vec::new();
    for i in 0..3 {
        let at = island(i);
        word(m, at, ISLAND_VTABLE);
        for o in [0x08, 0x0c, 0x10, 0x18] {
            word(m, at + o, r.below(0x400));
        }
        let active = r.below(2) == 0;
        put_byte(m, at + 0x29, u8::from(active));
        if active {
            word(m, at + 0x24, r.u32());
        } else {
            word(m, at + 0x24, inactive.len() as u32);
            inactive.push(at);
        }
        word(m, at + 0x34, r.u32());
        word(m, at + 0x38, r.u32());
        put_byte(m, at + 0x30, 1);
        word(m, at + 0x3c, FW_ENTITIES + 0x10 * i);
        word(m, at + 0x40, 1);
        word(m, FW_ENTITIES + 0x10 * i, CM_ENTITY_A);
        let c = r.below(3);
        random_bytes(r, m, FW_CONSTRAINTS + 0x100 * i, 0x40);
        word(m, at + 0x58, FW_CONSTRAINTS + 0x100 * i);
        word(m, at + 0x5c, c);
        word(m, at + 0x60, if r.below(3) == 0 { c | ARRAY_NOT_OWNED } else { c + 1 + r.below(2) });
    }
    random_bytes(r, m, FW_ACTIVE, 0x20);
    let active = r.below(3);
    word(m, CM_WORLD + 0x08, FW_ACTIVE);
    word(m, CM_WORLD + 0x0c, active);
    word(m, CM_WORLD + 0x10, if r.below(3) == 0 { active | ARRAY_NOT_OWNED } else { active + 1 + r.below(2) });
    for (i, at) in inactive.iter().enumerate() {
        word(m, FW_INACTIVE + 4 * i as u32, *at);
    }
    word(m, CM_WORLD + 0x14, FW_INACTIVE);
    word(m, CM_WORLD + 0x18, inactive.len() as u32);
    random_bytes(r, m, FW_QUEUE, 0x40);
    let queued = r.below(3);
    word(m, CM_WORLD + 0x20, FW_QUEUE);
    word(m, CM_WORLD + 0x24, queued);
    word(m, CM_WORLD + 0x28, if r.below(3) == 0 { queued | ARRAY_NOT_OWNED } else { queued + 1 + r.below(3) });
}

/// A constraint's first point: the model adds it to its island, queues the
/// merge, activates an inactive island and grows what is full, as the
/// lifted world add `0x0030d2b0` does, so the commit's memory and
/// registers equal the lifted call's, in both pool modes.
#[test]
fn the_contact_commit_adds_its_first_point_as_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = commit_code(image);
    for f in [0x30d2b0, 0x316cf0, 0x30d160, 0x30ccd0, 0x318540, 0x318240, 0x31bd90, 0x2d9160, 0x2d91d0, 0x2d8db0, 0x2d7020, 0x2d7090, 0x1472c0, 0x147320, 0x22c3e0] {
        code.prime(f);
    }
    let mut added = 0;
    for seed in 0..256u64 {
        if seed % 16 == 15 {
            continue;
        }
        let mut r = Rng(0x30d2_0000 + seed);
        let mut mem = base.clone();
        heap(&mut code, &mut mem, 1 + (seed % 2) as u32);
        first_world(&mut r, &mut mem, seed);
        commit_stack(&mut mem);
        let fpu = test_fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let done = commit::add(&mut j, &commit_args(), fpu, &mut StubCommit).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let mut cpu = lifted::cpu::to_interp(&commit_cpu(fpu));
        cpu.eip = commit::ADD;
        run_commit(&mut code, &mut cpu, &mut mem, None);
        let after = abi_cpu(&cpu);
        if let Committed::Added { eax, ecx, edx } = done {
            assert_eq!((after.eax, after.ecx, after.edx), (eax, ecx, edx), "{why}: added");
            added += 1;
        }
        clear_frame([&mut mem, &mut expected], 4 * CM_ARGS.len() as u32);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    assert!(added > 100, "{added}");
}

/// The arm end to end: its state at the world listener walk's entry
/// matches the lifted call's there, and the lifted call carried on from
/// an applied one (the walk, the listeners, the tail) leaves memory and
/// the registers as the lifted call does.
#[test]
fn the_commit_arm_stops_at_the_walk_as_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = commit_code(image);
    let mut answered = 0;
    for seed in 0..512u64 {
        if seed % 16 == 15 {
            continue;
        }
        let mut r = Rng(0x318c_8000 + seed);
        let mut mem = base.clone();
        commit_world(&mut r, &mut mem, seed);
        commit_stack(&mut mem);
        let fpu = Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f | (((seed / 4) % 4) as u16) << 10 };
        let entry = commit_cpu(fpu);
        let why = format!("seed {seed} {fpu:x?}");
        let prediction = commit_arm::capture(&entry, &guest(&mem)).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        // The lifted call to its walk.
        let mut at_walk = mem.clone();
        let mut cpu = lifted::cpu::to_interp(&entry);
        cpu.eip = commit::ADD;
        run_commit(&mut code, &mut cpu, &mut at_walk, Some(commit::WORLD_WALK));
        assert_eq!(cpu.eip, commit::WORLD_WALK, "{why}: the walk is reached");
        assert!(prediction.matches(&abi_cpu(&cpu), &guest(&at_walk)), "{why}: the audit matches the lifted state");
        // The lifted call whole.
        let mut lifted_mem = mem.clone();
        let mut whole = lifted::cpu::to_interp(&entry);
        whole.eip = commit::ADD;
        run_commit(&mut code, &mut whole, &mut lifted_mem, None);
        // The applied answer, then the lifted walk and tail.
        let mut applied = guest(&mem);
        let mut regs = entry;
        assert!(prediction.apply(&mut regs, &mut applied), "{why}");
        assert_eq!(regs.esp, prediction.head.walk_esp(), "{why}");
        let start = applied.mappings()[0].physical_start as usize;
        let mut model = FlatMemory { bytes: applied.physical_ram()[start..start + RAM].to_vec(), ..base.clone() };
        let mut rest = lifted::cpu::to_interp(&regs);
        rest.eip = commit::WORLD_WALK;
        run_commit(&mut code, &mut rest, &mut model, None);
        let (a, b) = (abi_cpu(&whole), abi_cpu(&rest));
        assert_eq!((a.eax, a.ebx, a.ebp, a.esi, a.edi, a.esp), (b.eax, b.ebx, b.ebp, b.esi, b.edi, b.esp), "{why}: registers");
        clear_frame([&mut lifted_mem, &mut model], 4 * CM_ARGS.len() as u32);
        assert_eq!(first_difference(&lifted_mem, &model), None, "{why}: first different byte");
        answered += 1;
    }
    assert!(answered > 400, "{answered}");
}

/// A first point, a full point array with no memory system, a motion and an island whose
/// virtual has no port, an unmasked MXCSR, an unmapped contact and a
/// constraint past the property limit: declined with nothing written,
/// each reason counted.
#[test]
fn commits_the_arm_does_not_cover_are_declined_and_counted() {
    let Some((_, base)) = ram() else { return };
    let cases: [(CommitDecline, fn(&mut FlatMemory, &mut runtime::CpuAbi)); 7] = [
        (CommitDecline::First, |m, _| word(m, CM_MANAGER + commit::manager::PROPERTIES, 0)),
        (CommitDecline::Grow, |m, _| {
            let p = m.read_u32(CM_MANAGER + 0x10 + commit::constraint::POINTS + 4).unwrap();
            word(m, CM_MANAGER + 0x10 + commit::constraint::POINTS + 8, p);
            // No memory system to allocate from: the growth is the guest's.
            word(m, sim_havok::layout::MEMORY_SYSTEM, 0);
        }),
        (CommitDecline::Motion, |m, _| word(m, CM_MOTION_B, CM_VTABLE)),
        (CommitDecline::Island, |m, _| word(m, CM_ISLAND, CM_VTABLE)),
        (CommitDecline::Float, |_, cpu| cpu.mxcsr = 0x1f00),
        (CommitDecline::Memory, |m, _| word(m, STACK + 16, 0x00ff_fff0 + RAM as u32)),
        (CommitDecline::Full, |m, _| word(m, CM_MANAGER + commit::manager::PROPERTIES, 251)),
    ];
    for (reason, spoil) in cases {
        let mut r = Rng(0xc0_0000 + reason as u64);
        let mut mem = base.clone();
        commit_world(&mut r, &mut mem, 0);
        commit_stack(&mut mem);
        let mut cpu = commit_cpu(Fpu { mxcsr: 0x1f80, control: 0x027f });
        spoil(&mut mem, &mut cpu);
        let mut g = guest(&mem);
        let index = CommitDecline::ALL.iter().position(|f| *f == reason).unwrap();
        let before = commit::fallbacks()[index].1;
        let declined = parity::status()[parity::index::CONTACT_COMMIT].3;
        assert_eq!(parity::commit_enter(&mut cpu, &mut g), parity::Commit::Guest, "{reason:?}");
        assert!(commit::fallbacks()[index].1 > before, "{reason:?} counted");
        assert!(parity::status()[parity::index::CONTACT_COMMIT].3 > declined, "{reason:?} counted on the arm");
        assert_eq!(cpu.esp, STACK, "{reason:?}: the frame is the guest's");
        let start = g.mappings()[0].physical_start as usize;
        assert!(g.physical_ram()[start..start + RAM] == mem.bytes[..], "{reason:?}: nothing written");
    }
}

// The overflow marks (docs/engine/havok-world-design.md, slice HV1).
use sim_havok::overflow::{self, Scope};

const OV_BORROWED: u32 = 0x006c_0000;
const OV_OVERFLOW: u32 = 0x006c_0100;
const OV_BLOCK_A: u32 = 0x006d_0000;
const OV_BLOCK_B: u32 = 0x006e_0000;
const OV_BLOCK_BYTES: u32 = 0x1000;
/// The subjects: islands 0x100 apart, each with its flag byte at `+0xae`.
const OV_SUBJECTS: u32 = 0x006c_1000;

/// One directory pool at `pool` over `block` with zero to six live
/// entries of any size (the sum wraps), or, one time in eight, a
/// negative count. The entry words are seeded past the count too.
fn overflow_pool(r: &mut Rng, m: &mut FlatMemory, pool: u32, block: u32) {
    random_bytes(r, m, pool, 0x30);
    random_bytes(r, m, block, OV_BLOCK_BYTES);
    word(m, pool + sim_havok::layout::DIR_BASE, block);
    word(m, pool + sim_havok::layout::DIR_BYTES, OV_BLOCK_BYTES);
    let count = if r.below(8) == 0 { 0x8000_0000 | r.below(7) } else { r.below(7) };
    word(m, pool + sim_havok::layout::DIR_COUNT, count);
    for i in 0..8 {
        let small = r.below(3) != 0;
        let bytes = if small { 0x10 * r.below(0x400) } else { r.u32() };
        word(m, block + OV_BLOCK_BYTES - 4 - 8 * i, bytes);
    }
}

/// Both pools, either of them null one time in five, with Halo's mark
/// words and the subjects as noise.
fn overflow_world(r: &mut Rng, m: &mut FlatMemory) {
    use sim_havok::layout as l;
    overflow_pool(r, m, OV_BORROWED, OV_BLOCK_A);
    overflow_pool(r, m, OV_OVERFLOW, OV_BLOCK_B);
    let borrowed = if r.below(5) == 0 { 0 } else { OV_BORROWED };
    let spare = if r.below(5) == 0 { 0 } else { OV_OVERFLOW };
    word(m, l::BORROWED_POOL, borrowed);
    word(m, l::OVERFLOW_POOL, spare);
    random_bytes(r, m, overflow::FLAGGED_ANY, 0x14);
    random_bytes(r, m, OV_SUBJECTS, 0x400);
}

/// The lifted hook at `eip` with its one stack argument: its `eax`, with
/// `esp` and the callee-saved registers checked against cdecl.
fn run_mark(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, subject: u32, why: &str) -> u32 {
    let after = run_this(code, mem, eip, 0x5555, &[subject], Fpu { mxcsr: 0x1f80, control: 0x027f });
    assert_eq!(after.esp, STACK + 4, "{why}: the caller pops the argument");
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}");
    after.eax
}

/// Seeded pools around both brackets, the pools changed or left alone
/// between the opening and the closing call: the mark words, the
/// subject's flag byte, the global byte and `eax` equal the lifted
/// hooks' (`0x278e60`, `0x278e80`, `0x278eb0`, `0x278ed0`, each stepping
/// into `0x147090`), and nothing else is written.
#[test]
fn the_overflow_marks_match_the_lifted_hooks() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    let hooks = Scope::ALL.into_iter().flat_map(|s| [s.open(), s.close()]);
    for f in std::iter::once(overflow::USED).chain(hooks) {
        code.prime(f);
    }
    let (mut changed, mut unchanged, mut empty) = (0, 0, 0);
    for seed in 0..1024u64 {
        let mut r = Rng(0x0014_7090_0000 + seed);
        let scope = Scope::ALL[(seed % 2) as usize];
        let subject = OV_SUBJECTS + 0x100 * r.below(4);
        let mut mem = base.clone();
        overflow_world(&mut r, &mut mem);
        let why = format!("seed {seed} {scope:?} subject {subject:#x}");

        // The opening call.
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let used = overflow::open(&mut j, scope, subject).unwrap_or_else(|| panic!("{why}: open declined"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let eax = run_mark(&mut code, &mut mem, scope.open(), subject, &why);
        assert_eq!(eax, used, "{why}: the opening call's eax is the use");
        clear_frame([&mut mem, &mut expected], 4);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: open, first different byte");
        if used == 0 {
            empty += 1;
        }

        // What the bracket holds: nothing, or allocations and frees.
        if r.below(2) == 0 {
            overflow_pool(&mut r, &mut mem, OV_BORROWED, OV_BLOCK_A);
            overflow_pool(&mut r, &mut mem, OV_OVERFLOW, OV_BLOCK_B);
        }

        // The closing call.
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let closed = overflow::close(&mut j, scope, subject).unwrap_or_else(|| panic!("{why}: close declined"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let eax = run_mark(&mut code, &mut mem, scope.close(), subject, &why);
        assert_eq!(eax, closed.eax, "{why}: the closing call's eax");
        let flag = expected.bytes[(subject + overflow::SUBJECT_FLAG) as usize];
        assert!(!closed.changed || flag == 1, "{why}: a changed use sets the flag byte");
        clear_frame([&mut mem, &mut expected], 4);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: close, first different byte");
        if closed.changed {
            changed += 1;
        } else {
            unchanged += 1;
        }
    }
    assert!(changed > 128 && unchanged > 128 && empty > 8, "{changed} changed, {unchanged} unchanged, {empty} empty");
}

// ---- the broadphase batch update `0x002e0350` -----------------------------
// (docs/engine/sim-havok/sim-rewrite-havok.md, "Capture arms and the answering arms")

const BP_WORLD: u32 = 0x0050_0000;
const BP_NODES: u32 = 0x0050_1000;
const BP_AXES: [u32; 3] = [0x0050_2000, 0x0050_3000, 0x0050_4000];
const BP_HANDLES: u32 = 0x0050_5000;
const BP_OBJECTS: u32 = 0x0050_5100;
const BP_BOXES: u32 = 0x0050_6000;
const BP_ADDED: u32 = 0x0050_7000;
const BP_REMOVED: u32 = 0x0050_7010;
const BP_ADDED_DATA: u32 = 0x0050_8000;
const BP_REMOVED_DATA: u32 = 0x0050_9000;
const BP_MARKERS: u32 = 0x0050_a000;
const BP_MARKER_DATA: [u32; 2] = [0x0050_b000, 0x0050_c000];

fn bp16(m: &mut FlatMemory, at: u32, v: u16) {
    assert!(m.load(at, &v.to_le_bytes()));
}

/// An array header at `header` over `data`: `count` live elements, `spare`
/// slots left, owning its data one time in three (which the growth frees).
fn bp_header(r: &mut Rng, m: &mut FlatMemory, header: u32, data: u32, count: u32, spare: u32) {
    random_bytes(r, m, data, 0x100);
    let flag = if r.below(3) == 0 { 0 } else { 0x8000_0000 };
    word(m, header, data);
    word(m, header + 4, count);
    word(m, header + 8, (count + spare) | flag);
}

/// A world of a sentinel node and two to six others on three axes (a
/// third of them phantom markers), the batch of one to three boxes that
/// move them (one axis in eight inverted), and pair lists and marker
/// arrays with no, one or two slots to spare. The quantizer maps a float
/// of `128 * end` to the endpoint `end`. Returns the stack arguments and
/// whether a box is inverted. A directed case sends node 1 into phantom
/// node 2 from either side on X, with a full list of nodes 3 and up.
fn bp_world(r: &mut Rng, m: &mut FlatMemory, directed: Option<(u32, u32, bool)>) -> ([u32; 5], bool) {
    let others = 2 + directed.map_or_else(|| r.below(5), |(_, count, _)| count);
    let total = others + 1;
    for (at, v) in [(0x0041_25c0, 8388608.0f32), (0x0041_25d0, 8388607.0), (0x0041_25e0, 0.0)] {
        put_lanes(m, at, [v; 4]);
    }
    for (off, v) in [(0x10, 0.0), (0x20, 0.0), (0x30, 1.0)] {
        put_lanes(m, BP_WORLD + off, [v; 4]);
    }
    // Per node and axis, the slots of the lower and the upper endpoint.
    let mut slots = vec![[[0u16; 2]; 3]; total as usize];
    for axis in 0..3 {
        let mut ends = vec![(0u32, 0u32, 0u32), (0x0fff, u32::MAX, 0)];
        for node in 1..total {
            let (lower, upper) = if let Some((_, _, from_right)) = directed {
                match (axis, node) {
                    (0, 1) if from_right => (20, 23),
                    (0, 1) => (2, 5),
                    (0, 2) => (8, 17),
                    (0, _) => (12, 13),
                    _ => (2, 5),
                }
            } else {
                let lower = 2 * (1 + r.below(28));
                (lower, lower + 1 + 2 * r.below(10))
            };
            ends.push((lower, r.u32(), node));
            ends.push((upper, r.u32(), node));
        }
        ends.sort_by_key(|&(value, tie, _)| (value, tie));
        for (slot, &(value, _, node)) in ends.iter().enumerate() {
            let at = BP_AXES[axis] + 4 * slot as u32;
            bp16(m, at, value as u16);
            bp16(m, at + 2, node as u16);
            slots[node as usize][axis][(value & 1) as usize] = slot as u16;
        }
        let header = BP_WORLD + [0x4c, 0x58, 0x64][axis];
        word(m, header, BP_AXES[axis]);
        word(m, header + 4, ends.len() as u32);
        word(m, header + 8, ends.len() as u32 + 8);
    }
    for node in 0..total {
        let handle = match (node, directed) {
            (0, _) => 0x20,
            (2, Some((mk, _, _))) => 16 * mk | 1,
            (_, None) if node >= 2 && r.below(3) == 0 => 16 * r.below(2) | 1,
            _ => 0x1000 + 16 * node,
        };
        let at = BP_NODES + 16 * node;
        let s = &slots[node as usize];
        for (off, v) in [(0, s[1][0]), (2, s[2][0]), (4, s[1][1]), (6, s[2][1]), (8, s[0][0]), (10, s[0][1])] {
            bp16(m, at + off, v);
        }
        word(m, at + 12, handle);
    }
    word(m, BP_WORLD + 0x40, BP_NODES);
    word(m, BP_WORLD + 0x44, total);
    word(m, BP_WORLD + 0x48, total + 4);
    word(m, BP_WORLD + 0x78, BP_MARKERS);
    for (header, data) in [(BP_ADDED, BP_ADDED_DATA), (BP_REMOVED, BP_REMOVED_DATA)] {
        let (count, spare) = (r.below(3), r.below(3));
        bp_header(r, m, header, data, count, spare);
    }
    for (mk, data) in BP_MARKER_DATA.into_iter().enumerate() {
        let (header, count, spare) = (BP_MARKERS + 16 * mk as u32 + 4, r.below(4), r.below(3));
        bp_header(r, m, header, data, count, spare);
        for i in 0..count {
            bp16(m, data + 2 * i, (1 + r.below(others + 1)) as u16);
        }
    }
    if let Some((mk, count, from_right)) = directed {
        let header = BP_MARKERS + 16 * mk + 4;
        let data = BP_MARKER_DATA[mk as usize];
        word(m, header + 4, count);
        word(m, header + 8, NOT_OWNED | count);
        for i in 0..count {
            bp16(m, data + 2 * i, (3 + i) as u16);
        }
        // Stop overlapping the marker, short of the bodies already in its list.
        let x = if from_right { 14.0 } else { 6.0 };
        word(m, BP_OBJECTS, 1);
        word(m, BP_HANDLES, BP_OBJECTS);
        put_lanes(m, BP_BOXES, [128.0 * x, 256.0, 256.0, 0.0]);
        put_lanes(m, BP_BOXES + 16, [128.0 * (x + 3.0), 640.0, 640.0, 0.0]);
        return ([BP_HANDLES, BP_BOXES, 1, BP_ADDED, BP_REMOVED], false);
    }
    let n = 1 + r.below(3);
    let mut inverted = false;
    for i in 0..n {
        word(m, BP_OBJECTS + 16 * i, 1 + r.below(others));
        word(m, BP_HANDLES + 4 * i, BP_OBJECTS + 16 * i);
        let (mut min, mut max) = ([0f32; 4], [0f32; 4]);
        for axis in 0..3 {
            let lower = 2 * (1 + r.below(28));
            let upper = lower + 1 + 2 * r.below(12);
            let (lower, upper) = if r.below(8) == 0 {
                inverted = true;
                (upper + 1 + 2 * r.below(3), upper)
            } else {
                (lower, upper)
            };
            min[axis] = (128 * lower) as f32;
            max[axis] = (128 * upper) as f32;
        }
        put_lanes(m, BP_BOXES + 32 * i, min);
        put_lanes(m, BP_BOXES + 32 * i + 16, max);
    }
    ([BP_HANDLES, BP_BOXES, n, BP_ADDED, BP_REMOVED], inverted)
}

/// Seeded worlds and batches in both pool modes, pair lists and marker
/// arrays full or nearly so (the growth: the allocator's words, the copy,
/// the free of owned data, the new pointer and capacity), markers that are
/// not listed, and inverted boxes: the arm's answer (registers, the
/// advanced box pointer and every byte of RAM outside the dead stack)
/// equals the lifted entry's.
#[test]
fn the_broadphase_batch_matches_the_lifted_entry() {
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for f in [0x2e0350, 0x2d91d0, 0x2d8db0, 0x1472c0, 0x147320, 0x22c300, 0x22c320, 0x22c0d0, 0x22c280, 0x22c830, 0x22ca00, 0x22c3e0] {
        code.prime(f);
    }
    let before = parity::broadphase_fallbacks();
    let (mut answered, mut declined, mut inverted_seen) = (0, 0, 0);
    let (mut grew_pairs, mut grew_markers) = (0, 0);
    for mode in [1u32, 2] {
        let mut heaped = base.clone();
        heap(&mut code, &mut heaped, mode);
        // Keep all random batches. Cross both marker slots from both
        // directions at each full count, including empty and odd lengths.
        let crossings = (0..2).flat_map(|mk| (0..4).flat_map(move |count| {
            [false, true].map(|right| Some((mk, count, right)))
        }));
        for (seed, directed) in (0..320).map(|_| None).chain(crossings).enumerate() {
            let seed = seed as u64;
            let mut r = Rng(0x2e03_5000_0000 + 0x1_0000 * u64::from(mode) + seed);
            let mut mem = heaped.clone();
            let (args, inverted) = bp_world(&mut r, &mut mem, directed);
            for (i, v) in std::iter::once(EXIT).chain(args).enumerate() {
                word(&mut mem, STACK + 4 * i as u32, v);
            }
            let why = format!("mode {mode} seed {seed}");
            let fpu = fpu(seed);
            let start = mem.clone();

            let mut g = guest(&start);
            let mut cpu = runtime::CpuAbi { ecx: BP_WORLD, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
            cpu.x87.control = fpu.control;
            let step = parity::broadphase_enter(&mut cpu, &mut g);
            if matches!(step, Step::Guest) {
                assert!(directed.is_none(), "{why}: marker crossing declined");
                declined += 1;
                continue;
            }
            assert!(matches!(step, Step::Answered { target: EXIT }), "{why}");
            // Keep the response-rate check on the original random corpus.
            answered += usize::from(directed.is_none());
            inverted_seen += usize::from(inverted);

            let after = run_this(&mut code, &mut mem, 0x2e0350, BP_WORLD, &args, fpu);
            assert_eq!((cpu.eax, cpu.ecx, cpu.edx), (after.eax, after.ecx, after.edx), "{why}: eax, ecx, edx");
            assert_eq!((cpu.esp, cpu.ebx, cpu.ebp, cpu.esi, cpu.edi), (after.esp, after.ebx, after.ebp, after.esi, after.edi), "{why}: esp and callee-saved");
            assert_eq!(cpu.eflags & 0x8d5, after.eflags & 0x8d5, "{why}: flags");
            assert_eq!(cpu.mxcsr, after.mxcsr, "{why}: mxcsr");
            assert!(cpu.xmm == after.xmm, "{why}: xmm");
            assert_eq!(g.u32(STACK + 8).unwrap(), mem.read_u32(STACK + 8).unwrap(), "{why}: the advanced box pointer");
            grew_pairs += usize::from(mem.read_u32(BP_ADDED) != start.read_u32(BP_ADDED) || mem.read_u32(BP_REMOVED) != start.read_u32(BP_REMOVED));
            grew_markers += usize::from((0..2).any(|mk| mem.read_u32(BP_MARKERS + 16 * mk + 4) != start.read_u32(BP_MARKERS + 16 * mk + 4)));
            if let Some((mk, count, _)) = directed {
                let header = BP_MARKERS + 16 * mk + 4;
                assert_ne!(mem.read_u32(header), start.read_u32(header), "{why}: marker growth");
                assert_eq!(mem.read_u32(header + 4), Some(count + 1), "{why}: marker append");
            }

            let first = g.mappings()[0].physical_start as usize;
            let mut arm = start.clone();
            arm.bytes.copy_from_slice(&g.physical_ram()[first..first + RAM]);
            clear_frame([&mut mem, &mut arm], 0x14);
            assert_eq!(first_difference(&mem, &arm), None, "{why}: first different byte");
        }
    }
    let after = parity::broadphase_fallbacks();
    let delta = |name: &str| {
        let at = |f: [(&str, u64); 6]| f.iter().find(|(n, _)| *n == name).unwrap().1;
        at(after) - at(before)
    };
    for environment in ["memory", "float", "sweep", "alias", "apply"] {
        assert_eq!(delta(environment), 0, "no seed should decline as {environment}");
    }
    assert!(answered >= 4 * declined, "{answered} answered, {declined} declined as grow ({})", delta("grow"));
    assert!(grew_pairs > 16 && grew_markers > 16 && inverted_seen > 16, "pairs grew {grew_pairs}, markers {grew_markers}, inverted {inverted_seen}");
}

// ---- the step's shell `0x001c3d30` (slice HV2) -----------------------------
// (docs/engine/havok-world-design.md, "Oracles"; `engine::havok_shell`)

use engine::havok_shell::{self as shell, Callee as ShellCallee, Next as ShellNext, Shell};

const SH_BASE: u32 = 0x0073_0000;
const SH_TIME: u32 = SH_BASE;
const SH_RECORD: u32 = SH_BASE + 0x100;
const SH_LIST: u32 = SH_BASE + 0x200;
const SH_WORLD: u32 = SH_BASE + 0x4000;
const SH_INPUT: u32 = SH_BASE + 0x4400;
const SH_ARRAYS: [u32; 2] = [SH_BASE + 0x400, SH_BASE + 0x500];
const SH_BODIES: u32 = SH_BASE + 0x1000;
const SH_ENTITIES: u32 = SH_BASE + 0x2000;
const SH_ENTRIES: u32 = SH_BASE + 0x3000;
const SH_TABLE: u32 = SH_BASE + 0x3800;
/// Halo's two overflow pools (`[0x47989c]`, `[0x4798a0]`) and their data, which `0x147090` sums.
const SH_POOLS: u32 = SH_BASE + 0xc000;
/// The broadphase stub allocates from the first entry of the seeded pool.
const SH_POOL_WORD: u32 = SH_POOLS + 0x100 + 0x40 - 4;
/// The destructor every entry's table names: a stub the harness answers.
const SH_DESTRUCTOR: u32 = SH_BASE + 0xff00;
/// The virtual every listener's table names, slot 1.
const SH_LISTENER: u32 = SH_BASE + 0xfe00;
/// The virtual the deactivation listeners' table names, slots 1 and 2.
const SH_LISTENER1: u32 = SH_BASE + 0xfe80;
/// The pair records a merge folds together, and the objects they name, past the shell's other words.
const SH_RECORDS: u32 = SH_BASE + 0x10000;
const SH_MERGE: u32 = SH_RECORDS + 0x4000;
const SH_ACTIVE_ENTITIES: u32 = SH_MERGE + 0x1000;
const SH_SHAPE: u32 = SH_MERGE + 0x2000;
const SH_AABB: u32 = SH_BASE + 0xf780;
/// The broadphase's virtual, slot 3: the proxies of a key into an array.
const SH_BP_QUERY: u32 = SH_BASE + 0xfb80;
/// What the query returns, and the pair manager's collector's second home.
const SH_QDATA: u32 = SH_BASE + 0xb800;
/// The removal islands and their arrays, separate from the pending pairs in SH_MERGE.
const SH_ISLAND: u32 = SH_BASE + 0xd000;
/// The active islands' entity arrays, and the table their entities' motion states name.
const SH_INTEG: u32 = SH_BASE + 0xe000;
/// The motions the integrate steps and the deactivators read (`entity+0x3c`): the active
/// islands' six, then the pending islands' three, 0x200 apart, and after them one table per
/// [`FreeClass`] whose `vt[+8]` and `vt[+4]` are the image's own, run lifted beside the kernels.
const SH_MOTIONS: u32 = SH_BASE + 0x18000;
const SH_MOTION_TABLES: u32 = SH_MOTIONS + 0x1800;
/// The deactivation case: islands, entities and listeners, the items to deactivate
/// first, and the entities to release with their arrays.
const SH_DEACT: u32 = SH_BASE + 0x8000;
const SH_REL: u32 = SH_BASE + 0xa000;
const SH_LISTENERS: u32 = SH_BASE + 0x6000;
/// The pending pairs, the removal lists and the objects they name.
const SH_PAIRS: u32 = SH_BASE + 0x7000;
/// Where the model keeps its locals; inside the dead stack the compare skips.
const SH_BLOCK: u32 = STACK - 0x800;
/// The broadphase object's table and its batch update, a stub the harness answers.
const SH_BROADPHASE: u32 = SH_BASE + 0x4f00;
const SH_BROADPHASE_TABLE: u32 = SH_BASE + 0x4f40;
const SH_BP_UPDATE: u32 = SH_BASE + 0xfd00;
/// The entities the integrate phase releases (`W+0x114`).
const SH_RELEASES: u32 = SH_BASE + 0x3c00;
/// The thread LIFO (`[0x480118]`): its object, table and the four virtuals the arrays call, the
/// block its cursor starts in, and the heap its `vt[+0x10]` and `vt[+0x24]` hand storage from
/// (the bump pointer is the word at `+0x10` of the object).
const SH_LIFO: u32 = 0x007d_0000;
const SH_LIFO_TABLE: u32 = SH_LIFO + 0x100;
const SH_LIFO_BLOCK: u32 = SH_LIFO + 0x1000;
const SH_LIFO_HEAP: u32 = SH_LIFO + 0x8000;
const SH_LIFO_TAKE: u32 = SH_BASE + 0xf800;
const SH_LIFO_GROW: u32 = SH_BASE + 0xf840;
const SH_LIFO_BLOCK_FN: u32 = SH_BASE + 0xf880;
const SH_LIFO_RELEASE: u32 = SH_BASE + 0xf8c0;

/// The LIFO the arrays take their storage from: inline room that is sometimes short (so
/// `vt[+0x24]` runs), a top block that is sometimes the cursor's own (so frees go by `vt[+0x28]`),
/// and the stack arrays' element counts in the worlds that name them.
fn sh_lifo(r: &mut Rng, mem: &mut FlatMemory) {
    word(mem, 0x0048_0118, SH_LIFO);
    word(mem, SH_LIFO, SH_LIFO_TABLE);
    word(mem, SH_LIFO + 8, SH_LIFO_BLOCK);
    word(mem, SH_LIFO + 0xc, [0x8000u32, 0x60, 0x10, 0][r.below(4) as usize]);
    word(mem, SH_LIFO + 0x10, SH_LIFO_HEAP);
    word(mem, SH_LIFO + 0x14, [0u32, 0x1234, SH_LIFO_BLOCK][r.below(3) as usize]);
    for (slot, stub) in [(0x10, SH_LIFO_TAKE), (0x14, SH_LIFO_GROW), (0x24, SH_LIFO_BLOCK_FN), (0x28, SH_LIFO_RELEASE)] {
        word(mem, SH_LIFO_TABLE + slot, stub);
    }
    // The count the stack arrays of a world's removal and an island's broadphase pass hold.
    for world in [SH_WORLD, SH_BASE + 0x4800, SH_BASE + 0x4c00, SH_BASE + 0x5000] {
        word(mem, world + 0x234, [0u32, 1, 3, 6][r.below(4) as usize]);
        word(mem, world + 0x238, [0u32, 1, 3, 6][r.below(4) as usize]);
    }
}

/// One guest call as both sides log it: the registers and arguments the
/// callee reads (stack addresses folded to one value) and the MXCSR it runs under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShellCall {
    target: u32,
    ecx: u32,
    edi: u32,
    esi: u32,
    edx: u32,
    eax: u32,
    a0: u32,
    a1: u32,
    a2: u32,
    mxcsr: u32,
}

/// The pressure check runs lifted in the oracle: its level read, the heap's usage, the
/// teardown-and-rebuild `0x146da0` and the heap pool `0x146b80`; the four callouts are stubbed.
fn prime_pressure(code: &mut lifted::Original) {
    for entry in [0x0014_6bf0, 0x0014_6fd0, 0x0022_cb90, 0x0014_6da0, 0x0014_6b80] {
        code.prime(entry);
    }
}

/// The level 3 report `0x1c4590(1)` (`ret 4`). The model makes no call for it, so the lifted side
/// skips it unlogged and counts it ([`sh_skip_report`]); `pressure_report_writes_nothing` proves
/// the skip changes no byte.
const SH_REPORT: u32 = 0x001c_4590;
thread_local! {
    static SH_REPORTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Answers a stop at the report as `ret 4` with nothing written.
fn sh_skip_report(cpu: &mut Cpu, mem: &FlatMemory) -> bool {
    if cpu.eip != SH_REPORT {
        return false;
    }
    SH_REPORTS.with(|n| n.set(n.get() + 1));
    let sp = cpu.gpr[4];
    cpu.eip = sh_word(&mem.bytes, sp);
    cpu.gpr[4] = sp + 8;
    true
}

/// The callees the lifted shell reaches, stubbed: entry, kind, stack
/// arguments, bytes the callee pops.
const SH_STUBS: [(u32, ShellCallee, u32, u32); 20] = [
    (0x0032_12d6, ShellCallee::Control, 2, 0),
    (SH_LISTENER, ShellCallee::Listener, 2, 8),
    (SH_BP_QUERY, ShellCallee::BroadphaseQuery, 2, 8),
    (0x0032_12c5, ShellCallee::Clear, 0, 0),
    (0x0027_8f00, ShellCallee::Overflow, 0, 0),
    (0x001c_4260, ShellCallee::Bodies, 0, 0),
    (0x0027_97a0, ShellCallee::Next, 0, 0),
    (0x001c_4a20, ShellCallee::Sync, 0, 0),
    (SH_DESTRUCTOR, ShellCallee::Destroy, 1, 4),
    // What the island passes call (they and the agent pass run lifted in the oracle).
    (0x0037_28c0, ShellCallee::PairUpdate, 5, 0x14),
    (SH_BP_UPDATE, ShellCallee::BroadphaseUpdate, 5, 0x14),
    (SH_AABB, ShellCallee::Aabb, 3, 12),
    // What the integrate phase calls (it runs lifted in the oracle, with the islands to
    // deactivate first `0x30ce20`, the deactivation `0x30cc60` and its listener walk
    // `0x318620`, the release `0x30d400`, and the motions' and deactivators' virtuals, which
    // are kernels in the model): the deactivation listeners.
    (SH_LISTENER1, ShellCallee::Listener1, 1, 4),
    // The thread LIFO's virtuals, which the arrays (lifted in the oracle, `engine::havok_array`
    // in the model) call: slots 4, 5, 9 and 10.
    (SH_LIFO_TAKE, ShellCallee::LifoTake, 2, 8),
    (SH_LIFO_GROW, ShellCallee::LifoGrow, 3, 12),
    (SH_LIFO_BLOCK_FN, ShellCallee::LifoBlock, 1, 4),
    (SH_LIFO_RELEASE, ShellCallee::LifoRelease, 2, 8),
    // The pressure loop (`0x146bf0`, lifted in the oracle and `engine::havok_pressure::Check` in the
    // model): the eviction, the teardown and rebuild, and the level 3 report.
    (0x001c_4040, ShellCallee::Evict, 3, 12),
    (0x001c_27a0, ShellCallee::Teardown, 0, 0),
    (0x001c_2690, ShellCallee::Rebuild, 0, 0),
];

/// What the stubs answer, drawn once per case so both sides get the same.
#[derive(Clone)]
struct ShellScript {
    /// The iterator's hits: array selector, body index, entity slot.
    hits: std::collections::VecDeque<(u8, u32, u32)>,
    /// What a merge or a broadphase update adds to the overflow pool's first entry.
    bumps: std::collections::VecDeque<u32>,
    /// How many proxies a broadphase query finds, and how many islands a pair update collects.
    queries: std::collections::VecDeque<u32>,
    collects: std::collections::VecDeque<u32>,
    /// What the pressure eviction answers: 0 nothing evicted, 1 evicted, 2 evicted and the world relieved.
    evicts: std::collections::VecDeque<u8>,
    /// Whether a rebuild leaves no heap pool (`[0x47989c]` is 0), so the pool is made again.
    drops: std::collections::VecDeque<bool>,
}

/// What a stub does: fills the iterator its caller passed, and returns
/// `eax` (only `al` is read for the iterator).
enum ShellReply {
    Iterator { it: u32, hit: Option<(u8, u32, u32)> },
    Eax(u32),
    /// Raises the overflow pool's first entry (the callee used overflow stack) and returns.
    Bump(u32),
    /// The broadphase finds `n` proxies: the array's data and count.
    Query { array: u32, n: u32 },
    /// The pair manager's update found islands for the removal's collector, when that is its
    /// collector (its table word is the marker).
    Collect { manager: u32, n: u32 },
    /// The LIFO hands out `bytes` (16-aligned) of its heap.
    Take { bytes: u32 },
    /// The pressure eviction: `al`, and at 2 the pools' entry counts fall to 0 (level 0).
    Evicted(u8),
    /// The world's rebuild, which leaves the heap pool in place or not.
    Rebuilt { drop: bool },
}

impl ShellScript {
    fn new(r: &mut Rng) -> Self {
        let hits = (0..r.below(5)).map(|_| (r.below(2) as u8, r.below(3), r.below(4))).collect();
        // Keep the seed sequence for the remaining answers after the
        // 32 keep decisions and 16 deactivator decisions.
        for _ in 0..(32 + 16) {
            let _ = r.below(2);
        }
        let bumps = (0..32).map(|_| if r.below(3) == 0 { 1 + r.below(5) } else { 0 }).collect();
        let queries = (0..8).map(|_| r.below(4)).collect();
        let collects = (0..16).map(|_| r.below(4)).collect();
        let evicts = (0..16).map(|_| r.below(3) as u8).collect();
        let drops = (0..8).map(|_| r.below(2) == 1).collect();
        ShellScript { hits, bumps, queries, collects, evicts, drops }
    }

    /// The answer for `callee`, whose first stack argument or `ecx` is `it`.
    fn reply(&mut self, callee: ShellCallee, ecx: u32, args: [u32; 3]) -> ShellReply {
        let arg = args[0];
        match callee {
            ShellCallee::Next => ShellReply::Iterator { it: ecx, hit: self.hits.pop_front() },
            ShellCallee::LifoTake | ShellCallee::LifoBlock => ShellReply::Take { bytes: arg },
            ShellCallee::BroadphaseUpdate => ShellReply::Bump(self.bumps.pop_front().unwrap_or(0)),
            ShellCallee::BroadphaseQuery => ShellReply::Query { array: args[1], n: self.queries.pop_front().unwrap_or(0) },
            ShellCallee::PairUpdate => ShellReply::Collect { manager: ecx, n: self.collects.pop_front().unwrap_or(0) },
            ShellCallee::Evict => ShellReply::Evicted(self.evicts.pop_front().unwrap_or(0)),
            ShellCallee::Rebuild => ShellReply::Rebuilt { drop: self.drops.pop_front().unwrap_or(false) },
            _ => ShellReply::Eax(0xdead_beef),
        }
    }
}

/// The world's wrappers reload MXCSR (e.g. 0x1c3dd7). Keep the sticky
/// flags and vary flush-to-zero. On the Xbox Pentium III, bit 6 (DAZ)
/// is reserved and would fault on LDMXCSR.
fn sh_mxcsr(r: &mut Rng) -> u32 {
    shell::MXCSR_MASKS | r.below(0x40) | (r.below(2) << 15)
}

/// The stubs' first three arguments as logged.
fn sh_wide(_callee: ShellCallee, args: [u32; 3], _arg: &dyn Fn(u32) -> u32) -> [u32; 3] {
    args
}

/// Fold a stack address (either side's) to one value.
fn sh_norm(v: u32) -> u32 {
    if (STACK - 0x1000..STACK + 0x10).contains(&v) { 0x5ac5_5ac5 } else { v }
}

/// The broadphase and integrate walk the same entity. Leave enough room
/// for its listener headers as well as the collidable and its motion state;
/// the motion the integrate steps (`+0x3c`, `motion`) lies apart, since a
/// stepped motion writes 0x110 bytes ([`sh_motions`]).
fn sh_entity(mem: &mut FlatMemory, entity: u32, island: u32, slot: u32, motion: u32) {
    let state = entity + 0xa0;
    word(mem, entity + 0xc, SH_SHAPE);
    word(mem, entity + 0x14, state);
    word(mem, entity + 0x3c, motion);
    word(mem, entity + 0x44, island);
    word(mem, entity + 0x58, slot);
    word(mem, state, SH_INTEG + 0x700);
}

/// The motions and deactivators of the entities the integrate phase meets, from a stream of
/// their own so the rest of each seed is what it was: a motion of each [`FreeClass`] with every
/// field its virtuals read ([`seed_motion`]), a deactivator of each kind or none
/// ([`seed_deactivator`]: never, Havok's and, with `halo`, Halo's), and each island world's
/// gravity. The lifted integrate runs the image's virtuals on them; the model runs the kernels.
/// The bracket's world keeps its own words in Halo's object tables, so it has no Halo kind.
fn sh_motions(r: &mut Rng, mem: &mut FlatMemory, halo: bool) {
    if halo {
        deactivator_vtables(mem);
    } else {
        for (k, (a, b)) in [(Deactivator::NEVER, Deactivator::NEVER), (Deactivator::HAVOK_A, Deactivator::HAVOK_B)].into_iter().enumerate() {
            word(mem, DEACTIVATOR_VTABLES + 0x20 * k as u32 + deact::SLOT_A, a);
            word(mem, DEACTIVATOR_VTABLES + 0x20 * k as u32 + deact::SLOT_B, b);
        }
    }
    for (k, class) in FreeClass::ALL.into_iter().enumerate() {
        let table = SH_MOTION_TABLES + 0x40 * k as u32;
        let (forces, pose) = class.slots();
        word(mem, table + 8, forces);
        word(mem, table + 4, pose);
        // The body's bytes, the slot every body class shares (`engine::havok_array::entity_bytes`).
        word(mem, table + 0x14, 0x0031_aac0);
    }
    let active = (0..6).map(|n| SH_ACTIVE_ENTITIES + 0x100 * n);
    let pending = (0..3).map(|j| SH_MERGE + 0x300 * j + 0x100);
    for (n, entity) in active.chain(pending).enumerate() {
        let motion = SH_MOTIONS + 0x200 * n as u32;
        seed_motion(r, mem, motion);
        word(mem, motion, SH_MOTION_TABLES + 0x40 * r.below(4));
        let kind = r.below(if halo { 4 } else { 3 });
        seed_deactivator(r, mem, entity, motion, n as u32, kind);
    }
    for world in [SH_WORLD, SH_BASE + 0x4800, SH_BASE + 0x4c00, SH_BASE + 0x5000] {
        put_lanes(mem, world + 0xe0, [float(r, -1.0, 1.0), float(r, -10.0, -5.0), float(r, -1.0, 1.0), 0.0]);
    }
    // Halo's deactivator points the game-time record at its own (`deact::GAME_TIME` is the shell's
    // `TIME`): the shell's comes back, and the object check reads its half-word `+2`.
    word(mem, shell::TIME, SH_TIME);
}

/// The image's motion virtuals ([`FreeClass`]) and deactivators with Halo's object check, which
/// the lifted integrate phase reaches through tables.
fn prime_motions(code: &mut lifted::Original) {
    let free = FreeClass::ALL.into_iter().flat_map(|c| <[u32; 2]>::from(c.slots()));
    let deactivators = [Deactivator::NEVER, Deactivator::HAVOK_A, Deactivator::HAVOK_B, Deactivator::HALO_A, Deactivator::HALO_B];
    for f in free.chain(deactivators).chain([0x001d_1910, 0x000e_5240, deact::OBJECT_CHECK, 0x000e_fb60]) {
        code.prime(f);
    }
}

/// The calls of one seed, the model's and the lifted side's. The integrate phase's motion and
/// deactivator virtuals run lifted on one side and as kernels on the other, and a kernel raises
/// its SSE flags in its own MXCSR copy, not the guest's (`engine::havok_shell`): up to the step's
/// `_clearfp`, whose `and` clears them, the lifted side's sticky flags hold the model's and may
/// hold more. Every other word is equal, and so is the MXCSR from `_clearfp` on.
fn sh_same_calls(model: &[ShellCall], lifted: &[ShellCall], why: &str) {
    let clear = lifted.iter().position(|c| c.target == 0x0032_12c5).unwrap_or(lifted.len());
    let flags = shell::MXCSR_FLAGS;
    let strip = |log: &[ShellCall]| -> Vec<ShellCall> {
        log.iter().enumerate().map(|(i, c)| ShellCall { mxcsr: if i < clear { c.mxcsr & !flags } else { c.mxcsr }, ..*c }).collect()
    };
    assert_eq!(strip(model), strip(lifted), "{why}: the calls, in order");
    for (i, (m, l)) in model.iter().zip(lifted).enumerate().take(clear) {
        assert_eq!(m.mxcsr & flags & !l.mxcsr, 0, "{why}: call {i}: the model's sticky flags {:#x}, the lifted side's {:#x}", m.mxcsr & flags, l.mxcsr & flags);
    }
}

fn sh_world(r: &mut Rng, mem: &mut FlatMemory) {
    word(mem, SH_SHAPE, SH_SHAPE + 0x40);
    word(mem, SH_SHAPE + 0x58, SH_AABB);
    let (bodies, entities) = (3, 4);
    word(mem, shell::WORLD, SH_WORLD);
    word(mem, shell::TIME, SH_TIME);
    word(mem, SH_TIME + 4, [0.0333f32, 1.0 / 30.0, 0.0166, 0.5][r.below(4) as usize].to_bits());
    word(mem, shell::ONE, 1.0f32.to_bits());
    word(mem, shell::MONITOR_TIMER, 0);
    sh_pools(r, mem);
    // The pressure loop's clock: the tick, and the tick of the last rebuild (never, recent or long ago).
    let tick = 100 + r.below(900);
    word(mem, SH_TIME + 8, tick);
    word(mem, 0x0047_9884, [u32::MAX, tick - 3, tick - 30, tick][r.below(4) as usize]);
    // The heap pool a rebuild makes again over `[0x510c44]`, at `SH_POOLS + 0x800`.
    word(mem, 0x0047_9888, (SH_POOLS + 0x800).wrapping_sub(0x0010_5410));
    word(mem, 0x0051_0c44, 0x0070_0000 + r.below(0x40));
    assert!(mem.load(shell::MONITOR_BYTE, &[0x55]));
    assert!(mem.load(shell::WALK_DEPTH, &(r.below(0x100) as u16).to_le_bytes()));
    word(mem, shell::STEP_RECORD, SH_RECORD);
    let count = [0u32, 1, 2, 3, 5, 0xffff_fffe][r.below(6) as usize];
    let cursor = [u32::MAX, 0, 1][r.below(3) as usize];
    word(mem, SH_RECORD + 8, SH_LIST);
    word(mem, SH_RECORD + 0xc, count);
    word(mem, SH_RECORD + 0x14, cursor);
    assert!(mem.load(SH_RECORD + 0x18, &[0x77]));
    word(mem, SH_WORLD + 8, SH_ARRAYS[0]);
    word(mem, SH_WORLD + 0x14, SH_ARRAYS[1]);
    for (a, array) in SH_ARRAYS.into_iter().enumerate() {
        for b in 0..bodies {
            let body = SH_BODIES + 0x100 * (bodies * a as u32 + b);
            let ents = SH_ENTITIES + 0x100 * (bodies * a as u32 + b);
            word(mem, array + 4 * b, body);
            // The split pass destroys an island with no entity through its table's first slot.
            word(mem, body, SH_TABLE);
            word(mem, body + 0x3c, ents);
            if a == 0 {
                // An island: its world says which pair pass runs.
                let world = SH_BASE + 0x4800 + 0x400 * b;
                word(mem, body + 0x20, world);
                assert!(mem.load(world + 0x23e, &[r.below(2) as u8]));
                // What the integrate steps: its entities' motions, or pairs. No actions: the image
                // builds none, and the model holds one as a named gap (the draw keeps the seed's
                // later words).
                let at = SH_INTEG + 0x200 * b;
                word(mem, body + 0x4c, at);
                let _ = r.below(3);
                word(mem, body + 0x50, 0);
                word(mem, body + 0x58, at + 0x100);
                // No pairs: the island solve `0x31c100` is `sim_havok::island_solve` in the model and
                // has its own differential test over islands it can read; random words would stop it.
                let _ = r.below(5);
                word(mem, body + 0x5c, 0);
                word(mem, body + 0x3c, at + 0x40);
                word(mem, body + 0x40, r.below(3));
                // The island's times and count, against the world's limits. The times are finite:
                // the deactivation kernel holds a non-finite one as a named gap.
                let times = [0.0f32, 0.05, 0.3, 1.5, 2.0, 0.7];
                word(mem, body + 0x34, times[r.below(6) as usize].to_bits());
                word(mem, body + 0x38, times[r.below(6) as usize].to_bits());
                assert!(mem.load(body + 0x2c, &[r.below(8) as u8]));
                word(mem, world + 0x30, [0.1f32, 0.5, 1.0][r.below(3) as usize].to_bits());
                word(mem, world + 0x34, [0.1f32, 0.5, 1.0][r.below(3) as usize].to_bits());
                for k in 0..2 {
                    let n = 2 * b + k;
                    let entity = SH_ACTIVE_ENTITIES + 0x100 * n;
                    word(mem, at + 0x40 + 4 * k, entity);
                    sh_entity(mem, entity, body, k, SH_MOTIONS + 0x200 * n);
                    // The deactivator is `sh_motions`'s; the draw keeps the seed's later words.
                    let _ = r.below(5);
                }
            }
            for e in 0..entities {
                word(mem, ents + 4 * e, 0x0074_0000 + 0x10 * r.below(0x400));
            }
        }
    }
    // The collide phase's world words (docs/engine/sim-havok/havok-collide.md).
    word(mem, SH_WORLD + 0xc, [0u32, 1, 2, 3, u32::MAX][r.below(5) as usize]);
    word(mem, SH_WORLD + 0x24, [0u32, 1, 2, 4, u32::MAX][r.below(5) as usize]);
    // The pending pairs (some of one island, some of two) and the removal lists:
    // objects in an island or not, with reference counts that reach 0.
    word(mem, SH_WORLD + 0x20, SH_PAIRS);
    // A pending pair must name real members. A merge rewrites every
    // member's island (+0x44), including later pairs in the queue.
    let members: [u32; 3] = std::array::from_fn(|_| SH_MERGE + 0x100 + 0x300 * r.below(3));
    for k in 0..4 {
        word(mem, SH_PAIRS + 8 * k, members[r.below(3) as usize]);
        word(mem, SH_PAIRS + 8 * k + 4, members[r.below(3) as usize]);
    }
    word(mem, SH_WORLD + 0xf0, SH_PAIRS + 0x40);
    word(mem, SH_WORLD + 0xfc, SH_PAIRS + 0x60);
    // The removals' listeners: the world's two lists (`+0x48`, `+0x60`), each object's three, over
    // listeners whose tables name the deactivation stub in slots 2 and 3 (and, for the embedded
    // ones, at `+8`).
    let (table, listeners) = (SH_LISTENERS + 0x800, SH_LISTENERS + 0x900);
    word(mem, table + 8, SH_LISTENER1);
    word(mem, table + 0xc, SH_LISTENER1);
    for k in 0..3 {
        word(mem, listeners + 0x20 * k, table);
        word(mem, listeners + 0x20 * k + 8, table);
    }
    let listener_array = |r: &mut Rng, mem: &mut FlatMemory, array: u32| {
        for k in 0..3 {
            word(mem, array + 4 * k, if r.below(3) == 0 { 0 } else { listeners + 0x20 * r.below(3) });
        }
    };
    for (n, (list, count)) in [(0x48, 0x4c), (0x60, 0x64)].into_iter().enumerate() {
        let array = SH_LISTENERS + 0xa00 + 0x40 * n as u32;
        word(mem, SH_WORLD + list, array);
        word(mem, SH_WORLD + count, [0u32, 1, 2, 3, 3, u32::MAX][r.below(6) as usize]);
        listener_array(r, mem, array);
    }
    // Islands a removed constraint's entities are in: the table's slot 1 is the island's constraint
    // leave `0x316060`, slot 3 the island's leave `0x315fb0`, and slot 10 the constraints' scratch
    // virtual (a contact's `0x31bd90`), all the model's own and run lifted on the other side.
    word(mem, SH_TABLE + 4, 0x0031_6060);
    word(mem, SH_TABLE + 0xc, 0x0031_5fb0);
    word(mem, SH_TABLE + 0x28, 0x0031_bd90);
    // The islands' adjust is the model's own and runs lifted on the other side.
    word(mem, SH_TABLE + 0x10, 0x0031_5fe0);
    // The body's bytes (slot 5 of the shared table) is the model's own and runs lifted.
    word(mem, SH_TABLE + 0x14, 0x0031_aac0);
    for j in 0..3 {
        let island = SH_ISLAND + 0x200 * j;
        word(mem, island, SH_TABLE);
        // The slot in the world's array (sometimes none), the collided, awake and flag bytes.
        word(mem, island + 0x24, [j, j, u32::MAX][r.below(3) as usize]);
        assert!(mem.load(island + 0x28, &[r.below(2) as u8, r.below(2) as u8]));
        assert!(mem.load(island + 0xae, &[r.below(2) as u8]));
        // The agent pass: the island's world, and the proxies it lost.
        word(mem, island + 0x20, SH_WORLD);
        word(mem, island + 0x8c, SH_QDATA);
        word(mem, island + 0x90, r.below(3));
        let pending = SH_MERGE + 0x300 * j;
        // The amounts a merge adds.
        for offset in [8, 0xc, 0x10, 0x14, 0x18] {
            let value = r.below(100);
            word(mem, island + offset, value);
            word(mem, pending + offset, value);
        }
        // The pending islands can become active, unlike the separate
        // removal fixtures with synthetic constraints. Give each a real
        // member and sorted agent records. The island solve has its own
        // fixtures, as for the other active islands above.
        let entity = pending + 0x100;
        sh_entity(mem, entity, pending, 0, SH_MOTIONS + 0x200 * (6 + j));
        word(mem, pending, SH_TABLE);
        word(mem, pending + 0x20, SH_WORLD);
        word(mem, pending + 0x3c, pending + 0x200);
        word(mem, pending + 0x40, 1);
        word(mem, pending + 0x44, 0x8000_0001);
        word(mem, pending + 0x200, entity);
        let records = SH_RECORDS + 0x400 * j;
        let count = r.below(4);
        word(mem, pending + 0x68, records);
        word(mem, pending + 0x6c, count);
        word(mem, pending + 0x70, (count + r.below(3)) | (r.below(4) / 3) << 31);
        for k in 0..count {
            let first = SH_RECORDS + 0x1000 + 0x40 * (4 * j + k);
            let second = first + 0x20;
            word(mem, first + 4, 10 * k + j);
            word(mem, second + 4, r.below(5));
            let agent = SH_RECORDS + 0x2000 + 0x20 * (4 * j + k);
            word(mem, agent, 0x0041_357c); // the empty agent, ret 0x10
            word(mem, agent + 4, r.u32());
            for (w, v) in [first, second, agent, r.u32()].into_iter().enumerate() {
                word(mem, records + 0x10 * k + 4 * w as u32, v);
            }
        }
        // The arrays a merge or a removal moves: entities, constraints, pairs and the eight-byte
        // records, each with a count and a capacity that is short or not, and room behind them.
        for (n, (data, count, capacity)) in [(0x3c, 0x40, 0x44), (0x4c, 0x50, 0x54), (0x58, 0x5c, 0x60), (0x74, 0x78, 0x7c)].into_iter().enumerate() {
            let array = SH_ISLAND + 0x800 + 0x200 * n as u32 + 0x40 * j;
            word(mem, island + data, array);
            word(mem, island + count, [0u32, 1, 1, 2, 3][r.below(5) as usize]);
            word(mem, island + capacity, [0u32, 1, 2, 3, 4][r.below(5) as usize] | (r.below(4) / 3) << 31);
            for e in 0..8 {
                let entry = match n {
                    1 => SH_PAIRS + 0x300 + 0x40 * r.below(4),
                    3 => r.below(0x100),
                    _ => SH_PAIRS + 0x600 + 0x100 * r.below(4),
                };
                word(mem, array + 4 * e, entry);
            }
            // Exercise the record merge copy over the same randomized lengths and capacities,
            // with real proxy keys. The pending islands' actions (`+0x4c`) are empty, with the
            // same capacities: the image builds no action, and a merged island integrates, where
            // the model holds an action as a named gap.
            if data == 0x4c || data == 0x74 {
                let storage = pending + if data == 0x4c { 0x210 } else { 0x220 };
                word(mem, pending + data, storage);
                let len = if data == 0x4c { 0 } else { sh_word(&mem.bytes, island + count) };
                let cap = sh_word(&mem.bytes, island + capacity);
                word(mem, pending + count, len);
                word(mem, pending + capacity, (cap & 0x7fff_ffff).max(len) | (cap & 0x8000_0000));
                for i in 0..len {
                    for k in [2 * i, 2 * i + 1] {
                        let proxy = pending + 0x2a0 + 0x10 * k;
                        let key = sh_word(&mem.bytes, array + 4 * k);
                        word(mem, storage + 4 * k, proxy);
                        word(mem, proxy + 4, key);
                    }
                }
            }
        }
    }
    for k in 0..4 {
        let (object, constraint, entity) = (SH_PAIRS + 0x600 + 0x100 * k, SH_PAIRS + 0x300 + 0x40 * k, SH_PAIRS + 0x400 + 0x80 * k);
        let entity2 = SH_PAIRS + 0xe00 + 0x80 * k;
        let island = |r: &mut Rng| SH_ISLAND + 0x200 * r.below(3);
        word(mem, SH_PAIRS + 0x40 + 4 * k, SH_PAIRS + 0x600 + 0x100 * r.below(4));
        word(mem, SH_PAIRS + 0x60 + 4 * k, SH_PAIRS + 0x300 + 0x40 * r.below(4));
        word(mem, object, SH_TABLE);
        word(mem, constraint, SH_TABLE);
        word(mem, object + 0x44, if r.below(3) == 0 { 0 } else { island(r) });
        word(mem, object + 0x3c, SH_BODIES + 0x100 * r.below(6));
        word(mem, object + 0x58, r.below(4));
        word(mem, object + 0xc, [0u32, 1, 1, 2][r.below(4) as usize]);
        // The entity's own listeners a woken island tells (slot 2 of the table).
        let own = SH_LISTENERS + 0xd00 + 0x20 * k;
        word(mem, object + 0x70, own);
        word(mem, object + 0x74, [0u32, 1, 2, 3, 3, u32::MAX][r.below(6) as usize]);
        listener_array(r, mem, own);
        assert!(mem.load(object + 0x40, &[r.below(2) as u8]));
        for (n, (list, count)) in [(0x7c, 0x80), (0x88, 0x8c), (0x94, 0x98)].into_iter().enumerate() {
            let array = SH_LISTENERS + 0xb00 + 0x20 * (3 * k + n as u32);
            word(mem, object + list, array);
            word(mem, object + count, [0u32, 1, 2, 3, 3, u32::MAX][r.below(6) as usize]);
            listener_array(r, mem, array);
        }
        word(mem, constraint + 0xc, entity);
        word(mem, constraint + 0x10, entity2);
        word(mem, entity + 0x44, if r.below(3) == 0 { 0 } else { island(r) });
        word(mem, entity2 + 0x44, island(r));
        assert!(mem.load(object + 6, &(1 + r.below(3) as u16).to_le_bytes()));
        assert!(mem.load(constraint + 6, &(1 + r.below(3) as u16).to_le_bytes()));
    }
    // The island and step listeners: up to three entries, some already null, so the
    // walks' compaction runs; a count below 1 is no walk at all.
    for (list, count) in [(0xa8, 0xac), (0x90, 0x94)] {
        let array = SH_LISTENERS + if list == 0xa8 { 0 } else { 0x100 };
        word(mem, SH_WORLD + list, array);
        word(mem, SH_WORLD + count, [0u32, 1, 2, 3, 3, u32::MAX][r.below(6) as usize]);
        for k in 0..3 {
            let listener = SH_LISTENERS + 0x200 + 0x20 * r.below(3);
            word(mem, array + 4 * k, if r.below(3) == 0 { 0 } else { listener });
        }
    }
    for k in 0..3 {
        word(mem, SH_LISTENERS + 0x200 + 0x20 * k, SH_LISTENERS + 0x300);
    }
    word(mem, SH_LISTENERS + 0x304, SH_LISTENER);
    // The integrate phase's own walks: `W+0x9c` (count `+0xa0`) and `W+0x84` (count `+0x88`),
    // and sometimes a post-step listener at `W+0xc0`.
    for (n, (list, count)) in [(0x9c, 0xa0), (0x84, 0x88)].into_iter().enumerate() {
        let array = SH_LISTENERS + 0x400 + 0x100 * n as u32;
        word(mem, SH_WORLD + list, array);
        word(mem, SH_WORLD + count, [0u32, 1, 2, 3, 3, u32::MAX][r.below(6) as usize]);
        for k in 0..3 {
            let listener = SH_LISTENERS + 0x200 + 0x20 * r.below(3);
            word(mem, array + 4 * k, if r.below(3) == 0 { 0 } else { listener });
        }
    }
    word(mem, SH_WORLD + 0xc0, [0, SH_LISTENERS + 0x200][r.below(2) as usize]);
    word(mem, SH_WORLD + 0xc4, SH_BROADPHASE);
    word(mem, SH_BROADPHASE, SH_BROADPHASE_TABLE);
    word(mem, SH_BROADPHASE_TABLE + 0xc, SH_BP_QUERY);
    // The pair manager and the filter the agent pass for a removal uses.
    word(mem, SH_WORLD + 0x138, SH_BASE + 0x5800);
    word(mem, SH_WORLD + 0xd0, [0, SH_BASE + 0x5900][r.below(2) as usize]);
    word(mem, SH_WORLD + 0x114, SH_RELEASES);
    word(mem, SH_WORLD + 0x118, r.below(4));
    for k in 0..3 {
        word(mem, SH_RELEASES + 4 * k, SH_REL + 0x100 * r.below(4));
    }
    sh_island_bookkeeping(r, mem);
    // A pending merge wakes its inactive members. The active and
    // inactive indices must point back to the islands they describe.
    if (sh_word(&mem.bytes, SH_WORLD + 0x24) as i32) > 0 {
        let mut active = (sh_word(&mem.bytes, SH_WORLD + 0xc) as i32).max(0) as u32;
        let mut inactive = sh_word(&mem.bytes, SH_WORLD + 0x18);
        for j in 0..3 {
            let island = SH_MERGE + 0x300 * j;
            let awake = mem.bytes[(SH_ISLAND + 0x200 * j + 0x29) as usize];
            let (array, count) = if awake != 0 { (SH_ARRAYS[0], &mut active) } else { (SH_ARRAYS[1], &mut inactive) };
            word(mem, array + 4 * *count, island);
            word(mem, island + 0x24, *count);
            mem.bytes[(island + 0x29) as usize] = awake;
            *count += 1;
        }
        word(mem, SH_WORLD + 0xc, active);
        word(mem, SH_WORLD + 0x10, 0x8000_0000 | active);
        word(mem, SH_WORLD + 0x18, inactive);
        word(mem, SH_WORLD + 0x1c, 0x8000_0000 | inactive);
    }
    word(mem, SH_BROADPHASE_TABLE + 0x14, SH_BP_UPDATE);
    word(mem, SH_WORLD + 0xcc, SH_INPUT);
    word(mem, SH_WORLD + 0xf4, [0u32, 1, 2, 4, u32::MAX][r.below(5) as usize]);
    word(mem, SH_WORLD + 0x100, [0u32, 1, 2, 4, u32::MAX][r.below(5) as usize]);
    assert!(mem.load(SH_WORLD + 0x12c, &[r.below(2) as u8, r.below(2) as u8]));
    random_bytes(r, mem, SH_INPUT, 0x10);
    word(mem, SH_WORLD + 0x17c, [0u32, 1, 3, 4, 0xffff_fffe][r.below(5) as usize]);
    word(mem, SH_WORLD + 0x180, [0.5f32, 1.0, 0.0333, -2.0, 3.0e38][r.below(5) as usize].to_bits());
    word(mem, 0x0048_0154, 0x10 * r.below(4));
    let head = u32::from_le_bytes(mem.bytes[0x0048_0154..0x0048_0158].try_into().unwrap());
    word(mem, 0x0048_0158, head);
    word(mem, SH_TABLE, SH_DESTRUCTOR);
    sh_lifo(r, mem);
    for k in 0..8 {
        let entry = SH_ENTRIES + 0x80 * k;
        word(mem, SH_LIST + 4 * k, SH_ENTRIES + 0x80 * r.below(4));
        word(mem, entry, SH_TABLE);
        // The entry's component, sometimes none, with a random flag byte at `+0x29`.
        word(mem, entry + 0x44, if r.below(3) == 0 { 0 } else { SH_ENTRIES + 0x80 * r.below(4) });
        assert!(mem.load(entry + 0x29, &[r.below(2) as u8]));
        assert!(mem.load(entry + 6, &(1 + r.below(3) as u16).to_le_bytes()));
    }
}

/// The island bookkeeping the integrate phase runs inline: the bodies' index and active
/// byte, the inactive array (full or not), the deactivation flag, the world's
/// deactivation listeners, the islands to deactivate first (with entities that have
/// listeners of their own) and the entities to release, whose three arrays hold nulls
/// and sometimes a count past their capacity.
fn sh_island_bookkeeping(r: &mut Rng, mem: &mut FlatMemory) {
    for a in 0..2u32 {
        for b in 0..3u32 {
            let body = SH_BODIES + 0x100 * (3 * a + b);
            word(mem, body + 0x24, b);
            assert!(mem.load(body + 0x29, &[r.below(2) as u8]));
        }
    }
    let inactive = r.below(3);
    word(mem, SH_WORLD + 0x18, inactive);
    word(mem, SH_WORLD + 0x1c, (inactive + r.below(3)) | (r.below(2) << 31));
    assert!(mem.load(SH_WORLD + 0x23c, &[r.below(2) as u8, r.below(2) as u8]));
    // The listeners: two objects over one table whose slots 1 and 2 are the one-argument virtual.
    for k in 0..2 {
        word(mem, SH_DEACT + 0xc00 + 0x20 * k, SH_DEACT + 0xe00);
    }
    word(mem, SH_DEACT + 0xe04, SH_LISTENER1);
    word(mem, SH_DEACT + 0xe08, SH_LISTENER1);
    let listener = |r: &mut Rng| if r.below(3) == 0 { 0 } else { SH_DEACT + 0xc00 + 0x20 * r.below(2) };
    word(mem, SH_WORLD + 0x78, SH_DEACT + 0x1c00);
    word(mem, SH_WORLD + 0x7c, [0u32, 1, 2, 3, u32::MAX][r.below(5) as usize]);
    for k in 0..3 {
        let l = listener(r);
        word(mem, SH_DEACT + 0x1c00 + 4 * k, l);
    }
    // Three islands of their own, each with up to two entities, and the entities' listeners.
    for d in 0..3u32 {
        let island = SH_DEACT + 0x100 * d;
        word(mem, island + 0x24, r.below(3));
        assert!(mem.load(island + 0x29, &[r.below(2) as u8]));
        word(mem, island + 0x3c, SH_DEACT + 0x800 + 0x10 * d);
        word(mem, island + 0x40, [0u32, 1, 2, 2][r.below(4) as usize]);
        for e in 0..4 {
            word(mem, SH_DEACT + 0x800 + 0x10 * d + 4 * e, SH_DEACT + 0x400 + 0x100 * r.below(3));
        }
    }
    for e in 0..3u32 {
        let (entity, array) = (SH_DEACT + 0x400 + 0x100 * e, SH_DEACT + 0xa00 + 0x20 * e);
        word(mem, entity + 0x70, array);
        word(mem, entity + 0x74, [0u32, 1, 2, 3, u32::MAX][r.below(5) as usize]);
        for k in 0..3 {
            let l = listener(r);
            word(mem, array + 4 * k, l);
        }
    }
    // The items: each names an island (none, one of the three, or an active body) and
    // holds a reference that may reach zero.
    word(mem, SH_WORLD + 0x108, SH_DEACT + 0x1000);
    word(mem, SH_WORLD + 0x10c, [0u32, 1, 2, 3, 3, u32::MAX][r.below(6) as usize]);
    for k in 0..3u32 {
        // The island at +0x44 must not alias the next item's refcount at +6.
        let item = SH_DEACT + 0x1100 + 0x80 * k;
        let islands = [0, SH_DEACT + 0x100 * r.below(3), SH_BODIES + 0x100 * r.below(3)];
        word(mem, SH_DEACT + 0x1000 + 4 * k, item);
        word(mem, item, SH_TABLE);
        word(mem, item + 0x44, islands[r.below(3) as usize]);
        assert!(mem.load(item + 6, &(1 + r.below(3) as u16).to_le_bytes()));
    }
    // The entities to release.
    for e in 0..4u32 {
        let entity = SH_REL + 0x100 * e;
        word(mem, entity, SH_TABLE);
        assert!(mem.load(entity + 6, &(1 + r.below(3) as u16).to_le_bytes()));
        for (n, offset) in [0x7cu32, 0x88, 0x94].into_iter().enumerate() {
            let data = SH_REL + 0x800 + 0x40 * (3 * e + n as u32);
            let count = r.below(5);
            word(mem, entity + offset, data);
            word(mem, entity + offset + 4, count);
            word(mem, entity + offset + 8, [count, count + 1, count.saturating_sub(1), 2][r.below(4) as usize] | (r.below(2) << 31));
            for k in 0..4 {
                word(mem, data + 4 * k, if r.below(2) == 0 { 0 } else { 0x0100_0000 + 0x10 * r.below(0x100) });
            }
        }
    }
}

/// The overflow marks' words and the two pools `0x147090` sums: a pool may be absent, empty or
/// have a negative count, and the entries are small numbers.
fn sh_pools(r: &mut Rng, mem: &mut FlatMemory) {
    for at in [0x0055_e4fc, 0x0055_e500, 0x0055_e504, 0x0055_e508, 0x0055_e50c] {
        word(mem, at, 0);
    }
    // `0x279740` keeps an object from `0x80061000` up by the span: never, a little, or all of RAM.
    word(mem, 0x0054_76f8, r.below(2));
    word(mem, 0x0054_771c, [0, 0x1000, 0x8100_0000][r.below(3) as usize]);
    for (k, slot) in [0x0047_989c, 0x0047_98a0].into_iter().enumerate() {
        let pool = SH_POOLS + 0x200 * k as u32;
        let data = pool + 0x100;
        word(mem, slot, if k == 1 && r.below(4) == 0 { 0 } else { pool });
        word(mem, pool + 0x18, data);
        word(mem, pool + 0x1c, 0x40);
        word(mem, pool + 0x20, [0u32, 1, 2, 4, u32::MAX][r.below(5) as usize]);
        for e in 0..8 {
            word(mem, data + 0x40 - 4 - 8 * e, r.below(0x100));
        }
    }
}

/// A stub's answer applied to `bytes` (RAM from address 0): the `eax` it returns.
fn sh_apply(bytes: &mut [u8], reply: ShellReply) -> u32 {
    match reply {
        ShellReply::Iterator { it, hit } => {
            let Some((sel, index, slot)) = hit else { return 0x4321_0000 };
            let it = it as usize;
            bytes[it + 1] = sel;
            bytes[it + 4..it + 8].copy_from_slice(&index.to_le_bytes());
            bytes[it + 8..it + 12].copy_from_slice(&slot.to_le_bytes());
            0x4321_0001
        }
        ShellReply::Eax(v) => v,
        ShellReply::Query { array, n } => {
            let at = array as usize;
            bytes[at..at + 4].copy_from_slice(&SH_QDATA.to_le_bytes());
            bytes[at + 4..at + 8].copy_from_slice(&n.to_le_bytes());
            0xdead_beef
        }
        ShellReply::Collect { manager, n } => {
            let collector = sh_word(bytes, manager + 0x24);
            if sh_word(bytes, collector) == 0x0041_38f0 {
                let data = sh_word(bytes, collector + 8) as usize;
                bytes[collector as usize + 0xc..collector as usize + 0x10].copy_from_slice(&n.to_le_bytes());
                for k in 0..n {
                    let island = SH_ISLAND + 0x200 * (k % 3);
                    bytes[data + 4 * k as usize..data + 4 * k as usize + 4].copy_from_slice(&island.to_le_bytes());
                }
            }
            0xdead_beef
        }
        ShellReply::Bump(by) => {
            // Eviction can empty the pool before the first island. A new
            // allocation then creates a live entry, starting at zero.
            // A rebuilt pool no longer owns this fixture's backing store.
            if by != 0 && sh_word(bytes, 0x0047_989c) == SH_POOLS {
                let count = SH_POOLS + 0x20;
                let used = if sh_word(bytes, count) as i32 > 0 {
                    sh_word(bytes, SH_POOL_WORD)
                } else {
                    bytes[count as usize..count as usize + 4].copy_from_slice(&1u32.to_le_bytes());
                    0
                };
                let at = SH_POOL_WORD as usize;
                bytes[at..at + 4].copy_from_slice(&used.wrapping_add(by).to_le_bytes());
            }
            0xdead_beef
        }
        ShellReply::Evicted(how) => {
            if how == 2 {
                for slot in [0x0047_989c, 0x0047_98a0] {
                    let pool = sh_word(bytes, slot) as usize;
                    if pool != 0 {
                        bytes[pool + 0x20..pool + 0x24].copy_from_slice(&0u32.to_le_bytes());
                    }
                }
            }
            u32::from(how != 0)
        }
        ShellReply::Rebuilt { drop } => {
            if drop {
                bytes[0x0047_989c..0x0047_98a0].copy_from_slice(&0u32.to_le_bytes());
            }
            0xdead_beef
        }
        ShellReply::Take { bytes: n } => {
            let heap = sh_word(bytes, SH_LIFO + 0x10);
            let next = heap.wrapping_add(n.wrapping_add(15) & !15);
            bytes[SH_LIFO as usize + 0x10..SH_LIFO as usize + 0x14].copy_from_slice(&next.to_le_bytes());
            heap
        }
    }
}

/// Compare live RAM in bulk. Only locate a byte individually on failure.
/// The lifted and native frames may use different scratch below the return.
fn assert_live_ram(lifted: &[u8], model: &[u8], why: &str) {
    assert_eq!(lifted.len(), model.len(), "{why}: RAM size");
    let dead = (STACK - 0x1000) as usize..(STACK + 0x10) as usize;
    for range in [0..dead.start, dead.end..lifted.len()] {
        if lifted[range.clone()] != model[range.clone()] {
            let at = range.into_iter().find(|&i| lifted[i] != model[i]).unwrap();
            panic!("{why}: first different byte at {at:#x}: lifted {:#x}, model {:#x}", lifted[at], model[at]);
        }
    }
}

fn sh_word(bytes: &[u8], at: u32) -> u32 {
    u32::from_le_bytes(bytes[at as usize..at as usize + 4].try_into().unwrap())
}

fn sh_call(callee: ShellCallee, target: u32, ecx: u32, eax: u32, args: [u32; 3], mxcsr: u32) -> ShellCall {
    let (mut call, [a0, a1, a2]) = (ShellCall { target, ecx: 0, edi: 0, esi: 0, edx: 0, eax: 0, a0: 0, a1: 0, a2: 0, mxcsr }, args);
    match callee {
        ShellCallee::Control => (call.a0, call.a1) = (a0, a1),
        // The pressure loop's callouts: `al` and the stack words' bytes are what retail sets (the rest of each is stack residue).
        ShellCallee::Evict => (call.ecx, call.eax, call.a0, call.a1, call.a2) = (ecx, eax & 0xff, a0 & 0xff, a1 & 0xff, a2),
        ShellCallee::LifoTake | ShellCallee::LifoRelease => (call.ecx, call.a0, call.a1) = (ecx, a0, a1),
        ShellCallee::LifoGrow => (call.ecx, call.a0, call.a1, call.a2) = (ecx, a0, a1, a2),
        ShellCallee::LifoBlock => (call.ecx, call.a0) = (ecx, a0),
        ShellCallee::Listener1 => (call.ecx, call.a0) = (ecx, a0),
        ShellCallee::Aabb => (call.ecx, call.a0, call.a1, call.a2) = (ecx, a0, a1, a2),
        ShellCallee::BroadphaseQuery => (call.ecx, call.a0, call.a1) = (ecx, a0, sh_norm(a1)),
        // The island passes' callees: stack-held arrays and frames folded to one value.
        ShellCallee::PairUpdate | ShellCallee::BroadphaseUpdate => (call.ecx, call.a0, call.a1, call.a2) = (ecx, sh_norm(a0), sh_norm(a1), a2),
        ShellCallee::Listener => (call.ecx, call.a0, call.a1) = (ecx, a0, sh_norm(a1)),
        ShellCallee::Next | ShellCallee::Sync => call.ecx = sh_norm(ecx),
        ShellCallee::Destroy => (call.ecx, call.a0) = (ecx, a0),
        _ => {}
    }
    call
}

/// The lifted shell, every callee answered by `script` and logged.
fn sh_lifted(code: &mut lifted::Original, mem: &mut FlatMemory, mut script: ShellScript, mxcsr: u32) -> (Vec<ShellCall>, u32) {
    word(mem, STACK, EXIT);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: shell::ENTRY, ..Cpu::default() };
    cpu.mxcsr = mxcsr;
    cpu.x87.control = 0x027f;
    let mut log = Vec::new();
    loop {
        let stop = |c: &Cpu| c.eip == EXIT || c.eip == SH_REPORT || SH_STUBS.iter().any(|s| s.0 == c.eip);
        lifted::code::run_until(code, &mut cpu, mem, 5_000_000, stop).unwrap_or_else(|e| panic!("the lifted shell: {e}"));
        if cpu.eip == EXIT {
            return (log, cpu.mxcsr);
        }
        if sh_skip_report(&mut cpu, mem) {
            continue;
        }
        let &(target, callee, count, pop) = SH_STUBS.iter().find(|s| s.0 == cpu.eip).unwrap();
        let sp = cpu.gpr[4];
        let arg = |i: u32| sh_word(&mem.bytes, sp + 4 + 4 * i);
        let args = [if count > 0 { arg(0) } else { 0 }, if count > 1 { arg(1) } else { 0 }, if count > 2 { arg(2) } else { 0 }];
        let args = sh_wide(callee, args, &arg);
        let ecx = cpu.gpr[1];
        log.push(sh_call(callee, target, ecx, cpu.gpr[0], args, cpu.mxcsr));
        let reply = script.reply(callee, ecx, args);
        cpu.gpr[0] = sh_apply(&mut mem.bytes, reply);
        cpu.eip = sh_word(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + pop;
    }
}

/// The model's shell over a copy of the same memory, answered by the same script.
fn sh_model(bytes: Vec<u8>, mut script: ShellScript, mxcsr: u32) -> (Vec<ShellCall>, u32, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let (mut shell, mut eax, mut mx, mut log) = (Shell::new(SH_BLOCK), 0, mxcsr, Vec::new());
    loop {
        match shell.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's shell: {f:?}, {shell:?}")) {
            ShellNext::Done => return (log, mx, port.bytes),
            ShellNext::Call(want) => {
                if let Some((and, or)) = want.mxcsr {
                    mx = (mx & and) | or;
                }
                let args = [want.args.first().copied().unwrap_or(0), want.args.get(1).copied().unwrap_or(0), want.args.get(2).copied().unwrap_or(0)];
                let args = sh_wide(want.callee, args, &|i| want.args.get(i as usize).copied().unwrap_or(0));
                let ecx = want.ecx.unwrap_or(0);
                log.push(sh_call(want.callee, want.target, ecx, want.eax.unwrap_or(0), args, mx));
                let reply = script.reply(want.callee, ecx, args);
                eax = sh_apply(&mut port.bytes, reply);
            }
        }
    }
}

/// The shell on seeded worlds: the lifted `0x1c3d30` with every callee
/// stubbed, its motions' and deactivators' virtuals run for real, and the
/// model's [`Shell`] with its kernels make the same calls in the same order
/// with the same registers, arguments and MXCSR (the sticky flags as
/// [`sh_same_calls`] allows), leave the same RAM outside the dead stack, the
/// stepped motions and deactivators included, and the same MXCSR; no world
/// is no call; a live monitor timer stops the model by name.
#[test]
fn havok_shell_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    code.prime(shell::ENTRY);
    prime_pressure(&mut code);
    code.prime(0x002e_90a0);
    // The lifted wrapper, collide phase and island collide run for real; only their callees are stubbed.
    code.prime(0x0031_1100);
    code.prime(0x0030_fcb0);
    code.prime(0x0031_7d30);
    code.prime(0x0031_88c0);
    code.prime(0x0031_5fe0);
    code.prime(0x0031_aac0);
    code.prime(0x0031_87a0);
    code.prime(0x0030_f6b0);
    code.prime(0x0030_fc30);
    code.prime(0x0030_cda0);
    code.prime(0x0030_fef0);
    code.prime(0x0031_8830);
    code.prime(0x0031_8700);
    // The island bookkeeping the integrate phase calls runs lifted too, and the split pass
    // (the islands marked for splitting here have no entities).
    for entry in [0x0030_ce20, 0x0030_cc60, 0x0031_8620, 0x0030_d400, 0x0030_d320, 0x0030_d390, 0x0030_e720, 0x0027_8e60, 0x0027_8e80, 0x0027_8eb0, 0x0027_8ed0, 0x0014_7090, 0x0030_bc40, 0x0027_9740, 0x0030_f800, 0x0030_ca30, 0x0031_80f0, 0x0031_82b0, 0x0031_5c90, 0x0030_e2c0, 0x0031_6000, 0x0030_e140, 0x0030_dc80, 0x0030_f030, 0x0030_ccd0, 0x0031_8540, 0x0027_8300, 0x0031_6a20, 0x0031_6b30, 0x0030_ed40, 0x0031_6060, 0x0031_bd90, 0x0031_5fb0] {
        code.prime(entry);
    }
    // The island passes run lifted beside the model's machines; their callees are stubbed.
    for pass in [0x002e_d7f0, 0x0031_75e0, 0x0031_73f0, 0x0031_7950, 0x0031_7c00, 0x0030_d870, 0x0030_d900, 0x002d_9160, 0x002d_91d0, 0x002d_8db0, 0x0037_2b50, 0x0037_2a80, 0x0030_d9a0, 0x0030_da30, 0x0031_7060, 0x0031_7100, 0x0031_63c0] {
        code.prime(pass);
    }
    // The motions' and deactivators' virtuals run lifted beside the model's kernels.
    prime_motions(&mut code);
    let (mut walked, mut destroyed, mut empty, mut islands, mut listeners) = (0, 0, 0, 0, 0);
    let (mut stepped, mut moved, mut tested) = (0, 0, 0);
    let (mut merged, mut shape_queries) = (0, 0);
    let (mut removed, mut grown, mut heard, mut flagged) = (0, 0, 0, 0);
    let (mut evicted, mut torn, mut remade) = (0, 0, 0);
    SH_REPORTS.with(|n| n.set(0));
    for seed in 0..640u64 {
        let mut r = Rng(0x001c_3d30_0000 + seed);
        let mut mem = base.clone();
        sh_world(&mut r, &mut mem);
        sh_motions(&mut Rng(0x0030_fef0_0000 + seed), &mut mem, true);
        if seed % 16 == 15 {
            word(&mut mem, shell::WORLD, 0);
        }
        let script = ShellScript::new(&mut r);
        let mxcsr = sh_mxcsr(&mut r);
        let why = format!("seed {seed}");
        let motions = SH_MOTIONS as usize..(SH_MOTIONS + 0x1200) as usize;
        let motions_before = mem.bytes[motions.clone()].to_vec();
        // The first times of the three islands `sh_world` makes active.
        let timers = |bytes: &[u8]| (0..3).map(|b| sh_word(bytes, SH_BODIES + 0x100 * b + 0x34)).collect::<Vec<_>>();
        let timers_before = timers(&mem.bytes);

        let (model_log, model_mxcsr, model_bytes) = sh_model(mem.bytes.clone(), script.clone(), mxcsr);
        let (lifted_log, lifted_mxcsr) = sh_lifted(&mut code, &mut mem, script, mxcsr);
        sh_same_calls(&model_log, &lifted_log, &why);
        assert_eq!(model_mxcsr, lifted_mxcsr, "{why}: MXCSR at the return");
        stepped += usize::from(lifted_log.iter().any(|c| c.target == 0x0032_12c5));
        moved += usize::from(mem.bytes[motions] != motions_before[..]);
        tested += usize::from(timers(&mem.bytes) != timers_before);
        assert_live_ram(&mem.bytes, &model_bytes, &why);

        walked += lifted_log.iter().filter(|c| c.target == 0x001c_4a20).count();
        destroyed += lifted_log.iter().filter(|c| c.target == SH_DESTRUCTOR).count();
        merged += lifted_log.iter().filter(|c| c.target == SH_DESTRUCTOR && (SH_MERGE..SH_MERGE + 0x900).contains(&c.ecx)).count();
        shape_queries += lifted_log.iter().filter(|c| c.target == SH_AABB).count();
        empty += usize::from(lifted_log.is_empty());
        islands += lifted_log.iter().filter(|c| c.target == SH_BP_UPDATE).count();
        flagged += usize::from(mem.bytes[0x0055_e4fc] != 0);
        listeners += lifted_log.iter().filter(|c| c.target == SH_LISTENER).count();
        removed += lifted_log.iter().filter(|c| c.target == SH_BP_QUERY).count();
        grown += lifted_log.iter().filter(|c| c.target == SH_LIFO_TAKE).count();
        heard += lifted_log.iter().filter(|c| c.target == SH_LISTENER1).count();
        evicted += lifted_log.iter().filter(|c| c.target == 0x001c_4040).count();
        torn += lifted_log.iter().filter(|c| c.target == 0x001c_27a0).count();
        remade += usize::from(sh_word(&mem.bytes, 0x0047_989c) == SH_POOLS + 0x800);
    }
    // The pools hold entries in most seeds, so the check runs the level 3 path: a report, the
    // evictions, the teardowns and rebuilds, and the heap pool made again when a rebuild drops it.
    let reported = SH_REPORTS.with(|n| n.get());
    // A world is present in 15 of 16 seeds; its three active islands hold up to two entities
    // each, a fixed motion one time in four, and the deactivation flag is set half the time.
    assert!(stepped > 400 && moved > 128 && tested > 128, "{stepped} steps, {moved} with motions stepped, {tested} with an island tested");
    assert!(merged > 16 && shape_queries > 64, "{merged} merged islands, {shape_queries} shape queries");
    assert!(reported > 128 && evicted > 128 && torn > 32 && remade > 8, "{reported} reports, {evicted} evictions, {torn} teardowns, {remade} heap pools remade");
    // A removal is one `vt[+0x0c]` query of the broadphase, made for an object of the world's removal
    // list (`W+0xf0`, `sh_world`) that is still in an island, with the world unlocked (`+0x12c` is 0
    // half the time) and the entity's key flag (`+0x0c`) set (three of four). The list's count is
    // 0, 1, 2, 4 or -1, each a fifth of the seeds, over four objects drawn with replacement, and
    // an object leaves its island at its first removal, so the entries that count are the distinct
    // objects among the first `n`: 0, 1, 1.75, 2.73 and 0, 1.1 on average. Two thirds of the objects
    // start in an island. A world is present in 15 of 16 seeds:
    // 640 * 15/16 * 1.1 * 2/3 * 1/2 * 3/4 = 165 expected.
    assert!(
        walked > 64 && destroyed > 16 && empty > 16 && islands > 128 && listeners > 64 && removed > 64 && grown > 8 && heard > 32 && flagged > 8,
        "{flagged} flagged by a changed overflow use, {walked} syncs, {destroyed} destroyed, {empty} empty, {islands} island collides, {listeners} listeners, {removed} removals, {grown} array growths, {heard} deactivation listeners"
    );
}

// ---- the checkpoint bracket `0x001c2b10` (slice HV11, first piece) ---------
// (docs/engine/havok-world-design.md, "Oracles"; `engine::havok_bracket`)

use engine::havok_bracket::{self as bracket, Bracket, BracketNext, Callee as BracketCallee};

const BR_BASE: u32 = 0x0076_0000;
const BR_POOL: u32 = BR_BASE;
const BR_DATA: u32 = BR_BASE + 0x100;
const BR_OBJECTS: u32 = BR_BASE + 0x400;
const BR_COMPONENTS: u32 = BR_BASE + 0x1000;
const BR_RECORDS: u32 = BR_BASE + 0x1100;
const BR_COUNTER: u32 = BR_BASE + 0x1800;

/// The bracket's own callees: entry, stack arguments, bytes the callee pops.
const BR_STUBS: [(u32, u32, u32); 5] = [
    (0x0027_8300, 0, 0),
    (0x000b_aeb0, 1, 4),
    (0x001c_f9f0, 0, 0),
    (0x0016_ba40, 0, 0),
    (0x0027_8f00, 0, 0),
];

/// What the stubs answer, drawn once per case: the objects the iterator
/// hands out (a handle, or the end of a pass) and the shell leaves' replies.
#[derive(Clone)]
struct BracketScript {
    items: std::collections::VecDeque<Option<u32>>,
    shell: ShellScript,
}

impl BracketScript {
    fn new(r: &mut Rng) -> Self {
        let items = (0..r.below(12)).map(|_| if r.below(10) < 7 { Some((r.below(0x100) << 16) | r.below(4)) } else { None }).collect();
        BracketScript { items, shell: ShellScript::new(r) }
    }

    /// The iterator's answer: fills the handle at `+8` and returns `eax`.
    fn next(&mut self, bytes: &mut [u8], it: u32) -> u32 {
        match self.items.pop_front().flatten() {
            Some(handle) => {
                bytes[it as usize + 8..it as usize + 12].copy_from_slice(&handle.to_le_bytes());
                0x4321_0001
            }
            None => 0,
        }
    }
}

/// The registers a bracket callee reads, and the iterator it is handed.
/// `regs` is `[eax, ecx, edx, esi, edi]`.
fn br_log(target: u32, regs: [u32; 5], a0: u32, bytes: &[u8], mxcsr: u32) -> ShellCall {
    let [eax, _, edx, esi, edi] = regs;
    let mut call = ShellCall { target, ecx: 0, edi: 0, esi: 0, edx: 0, eax: 0, a0: 0, a1: 0, a2: 0, mxcsr };
    match target {
        0x0027_8300 => call.edi = edi,
        0x000b_aeb0 => {
            let it = a0 as usize;
            call.a0 = sh_norm(a0);
            call.a1 = sh_word(bytes, a0);
            // The class byte at `+4` and the position word at `+6`.
            call.a2 = u32::from(bytes[it + 4]) | (u32::from(bytes[it + 6]) | (u32::from(bytes[it + 7]) << 8)) << 8;
            // The guard word.
            call.ecx = sh_word(bytes, a0 + 0xc);
        }
        0x001c_f9f0 => (call.esi, call.edi) = (esi, edi),
        0x0016_ba40 => (call.eax, call.edx) = (eax, edx),
        _ => {}
    }
    call
}

/// The shell's callee a bracket pressure callout is logged as.
fn br_pressure(callee: BracketCallee) -> Option<ShellCallee> {
    match callee {
        BracketCallee::Evict => Some(ShellCallee::Evict),
        BracketCallee::Teardown => Some(ShellCallee::Teardown),
        BracketCallee::Rebuild => Some(ShellCallee::Rebuild),
        _ => None,
    }
}

fn br_world(r: &mut Rng, mem: &mut FlatMemory, teardown: bool) {
    sh_world(r, mem);
    word(mem, 0x004e_0300, BR_POOL);
    word(mem, BR_POOL + 0x44, BR_DATA);
    word(mem, 0x0051_e9a0, BR_COUNTER);
    word(mem, BR_COUNTER, 8 + r.below(8));
    for i in 0..4 {
        let object = BR_OBJECTS + 0x100 * i;
        word(mem, BR_DATA + 12 * i + 8, object);
        assert!(mem.load(object + 0xc0, &[r.below(256) as u8]));
        let body = if r.below(3) == 0 { u32::MAX } else { (r.below(0x100) << 16) | r.below(4) };
        word(mem, object + 0xb4, body);
        word(mem, BR_RECORDS + 0xa0 * i + 8, (r.below(0x100) << 16) | r.below(4));
    }
    // The teardown always walks a live pool. The bracket also covers
    // the one-pass case with no pool and no component handles.
    let pool = if r.below(3) == 2 && !teardown { 0 } else { BR_COMPONENTS };
    word(mem, 0x0051_e9b8, pool);
    if pool == 0 {
        for i in 0..4 {
            word(mem, BR_OBJECTS + 0x100 * i + 0xb4, u32::MAX);
        }
    }
    word(mem, BR_COMPONENTS + 0x44, BR_RECORDS);
    word(mem, BR_COMPONENTS + 0x3c, r.below(3));
}

/// The lifted bracket, every callee below the step answered by `script`
/// and logged; the lifted `0x311100` and `0x30fcb0` run for real.
fn br_lifted(code: &mut lifted::Original, mem: &mut FlatMemory, mut script: BracketScript, mxcsr: u32) -> (Vec<ShellCall>, u32) {
    word(mem, STACK, EXIT);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: bracket::ENTRY, ..Cpu::default() };
    cpu.mxcsr = mxcsr;
    cpu.x87.control = 0x027f;
    let mut log = Vec::new();
    loop {
        let stop = |c: &Cpu| c.eip == EXIT || c.eip == SH_REPORT || BR_STUBS.iter().any(|s| s.0 == c.eip) || SH_STUBS.iter().any(|s| s.0 == c.eip);
        lifted::code::run_until(code, &mut cpu, mem, 5_000_000, stop).unwrap_or_else(|e| panic!("the lifted bracket: {e}"));
        if cpu.eip == EXIT {
            return (log, cpu.mxcsr);
        }
        if sh_skip_report(&mut cpu, mem) {
            continue;
        }
        let sp = cpu.gpr[4];
        let arg = |i: u32| sh_word(&mem.bytes, sp + 4 + 4 * i);
        if let Some(&(target, count, pop)) = BR_STUBS.iter().find(|s| s.0 == cpu.eip) {
            let a0 = if count > 0 { arg(0) } else { 0 };
            let regs = [cpu.gpr[0], cpu.gpr[1], cpu.gpr[2], cpu.gpr[6], cpu.gpr[7]];
            log.push(br_log(target, regs, a0, &mem.bytes, cpu.mxcsr));
            cpu.gpr[0] = if target == 0x000b_aeb0 { script.next(&mut mem.bytes, a0) } else { 0xdead_beef };
            cpu.eip = sh_word(&mem.bytes, sp);
            cpu.gpr[4] = sp + 4 + pop;
            continue;
        }
        let &(target, callee, count, pop) = SH_STUBS.iter().find(|s| s.0 == cpu.eip).unwrap();
        let args = [if count > 0 { arg(0) } else { 0 }, if count > 1 { arg(1) } else { 0 }, if count > 2 { arg(2) } else { 0 }];
        let args = sh_wide(callee, args, &arg);
        let ecx = cpu.gpr[1];
        log.push(sh_call(callee, target, ecx, cpu.gpr[0], args, cpu.mxcsr));
        let reply = script.shell.reply(callee, ecx, args);
        cpu.gpr[0] = sh_apply(&mut mem.bytes, reply);
        cpu.eip = sh_word(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + pop;
    }
}

/// The lifted bracket's functions, lifted for the test: its own, the step's and the island passes'.
fn prime_bracket(code: &mut lifted::Original) {
    code.prime(bracket::ENTRY);
    prime_pressure(code);
    code.prime(0x0031_1100);
    code.prime(0x0030_fcb0);
    code.prime(0x0031_5fe0);
    code.prime(0x0031_aac0);
    code.prime(0x0031_7d30);
    code.prime(0x0031_88c0);
    code.prime(0x0031_87a0);
    code.prime(0x0030_f6b0);
    code.prime(0x0030_fc30);
    code.prime(0x0030_cda0);
    code.prime(0x0030_fef0);
    code.prime(0x0031_8830);
    code.prime(0x0031_8700);
    // The island bookkeeping the integrate phase calls runs lifted too.
    for entry in [0x0030_ce20, 0x0030_cc60, 0x0031_8620, 0x0030_d400, 0x0030_d320, 0x0030_d390, 0x0030_e720, 0x0027_8e60, 0x0027_8e80, 0x0027_8eb0, 0x0027_8ed0, 0x0014_7090, 0x0030_bc40, 0x0027_9740, 0x0030_f800, 0x0030_ca30, 0x0031_80f0, 0x0031_82b0, 0x0031_5c90, 0x0030_e2c0, 0x0031_6000, 0x0030_e140, 0x0030_dc80, 0x0030_f030, 0x0030_ccd0, 0x0031_8540, 0x0031_6a20, 0x0031_6b30, 0x0030_ed40, 0x0031_6060, 0x0031_bd90, 0x0031_5fb0] {
        code.prime(entry);
    }
    for pass in [0x002e_d7f0, 0x0031_75e0, 0x0031_73f0, 0x0031_7950, 0x0031_7c00, 0x0030_d870, 0x0030_d900, 0x002d_9160, 0x002d_91d0, 0x002d_8db0, 0x0037_2b50, 0x0037_2a80, 0x0030_d9a0, 0x0030_da30, 0x0031_7060, 0x0031_7100, 0x0031_63c0] {
        code.prime(pass);
    }
    prime_motions(code);
}

/// What the model's side does for one call of the bracket: logs it as the lifted side's stub does,
/// answers it from `script` and returns the `eax` it leaves.
fn br_handle(port: &mut guest_layout::FlatMemory, script: &mut BracketScript, log: &mut Vec<ShellCall>, mx: &mut u32, next: BracketNext) -> u32 {
    match next {
        BracketNext::Done => unreachable!("the caller ends at the bracket's end"),
        BracketNext::Call(call) if br_pressure(call.callee).is_some() => {
            // The pressure loop's callouts log and answer as the shell's do.
            let callee = br_pressure(call.callee).unwrap();
            let args = [call.args.first().copied().unwrap_or(0), call.args.get(1).copied().unwrap_or(0), call.args.get(2).copied().unwrap_or(0)];
            let ecx = call.ecx.unwrap_or(0);
            log.push(sh_call(callee, call.target, ecx, call.eax.unwrap_or(0), args, *mx));
            let reply = script.shell.reply(callee, ecx, args);
            sh_apply(&mut port.bytes, reply)
        }
        BracketNext::Call(call) => {
            let regs = [call.eax.unwrap_or(0), 0, call.edx.unwrap_or(0), call.esi.unwrap_or(0), call.edi.unwrap_or(0)];
            let a0 = call.args.first().copied().unwrap_or(0);
            log.push(br_log(call.target, regs, a0, &port.bytes, *mx));
            if call.callee == BracketCallee::Next { script.next(&mut port.bytes, a0) } else { 0xdead_beef }
        }
        BracketNext::Step(want) => {
            if let Some((and, or)) = want.mxcsr {
                *mx = (*mx & and) | or;
            }
            let args = [want.args.first().copied().unwrap_or(0), want.args.get(1).copied().unwrap_or(0), want.args.get(2).copied().unwrap_or(0)];
            let args = sh_wide(want.callee, args, &|i| want.args.get(i as usize).copied().unwrap_or(0));
            let ecx = want.ecx.unwrap_or(0);
            log.push(sh_call(want.callee, want.target, ecx, want.eax.unwrap_or(0), args, *mx));
            let reply = script.shell.reply(want.callee, ecx, args);
            sh_apply(&mut port.bytes, reply)
        }
    }
}

/// The model's bracket over a copy of the same memory, answered by the same script.
fn br_model(bytes: Vec<u8>, mut script: BracketScript, mxcsr: u32, seed: u64) -> (Vec<ShellCall>, u32, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let (mut model, mut eax, mut mx, mut log) = (Bracket::new(SH_BLOCK), 0, mxcsr, Vec::new());
    loop {
        match model.advance(&mut port, eax).unwrap_or_else(|f| panic!("seed {seed}: the model's bracket: {f:?}, {model:?}")) {
            BracketNext::Done => return (log, mx, port.bytes),
            next => eax = br_handle(&mut port, &mut script, &mut log, &mut mx, next),
        }
    }
}

/// The bracket on seeded worlds: the lifted `0x1c2b10` (its callees stubbed,
/// `0x311100` and `0x30fcb0` lifted) and the model make the same calls in
/// the same order with the same registers, iterator words and MXCSR, and
/// leave the same RAM outside the dead stack and the same MXCSR.
#[test]
fn havok_bracket_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    prime_bracket(&mut code);
    let (mut released, mut overflowed, mut nexts, mut stepped, mut freed) = (0, 0, 0, 0, 0);
    let (mut evicted, mut torn) = (0, 0);
    SH_REPORTS.with(|n| n.set(0));
    for seed in 0..512u64 {
        let mut r = Rng(0x001c_2b10_0000 + seed);
        let mut mem = base.clone();
        br_world(&mut r, &mut mem, false);
        sh_motions(&mut Rng(0x0030_fef1_0000 + seed), &mut mem, false);
        let script = BracketScript::new(&mut r);
        let mxcsr = sh_mxcsr(&mut r);
        let why = format!("seed {seed}");

        let (model_log, model_mxcsr, model_bytes) = br_model(mem.bytes.clone(), script.clone(), mxcsr, seed);
        let (lifted_log, lifted_mxcsr) = br_lifted(&mut code, &mut mem, script, mxcsr);
        sh_same_calls(&model_log, &lifted_log, &why);
        assert_eq!(model_mxcsr, lifted_mxcsr, "{why}: MXCSR at the return");
        assert_live_ram(&mem.bytes, &model_bytes, &why);

        released += lifted_log.iter().filter(|c| c.target == 0x001c_f9f0).count();
        overflowed += lifted_log.iter().filter(|c| c.target == 0x0027_8f00).count();
        nexts += lifted_log.iter().filter(|c| c.target == 0x000b_aeb0).count();
        stepped += lifted_log.iter().filter(|c| c.target == 0x0032_12c5).count();
        freed += lifted_log.iter().filter(|c| c.target == 0x0016_ba40).count();
        evicted += lifted_log.iter().filter(|c| c.target == 0x001c_4040).count();
        torn += lifted_log.iter().filter(|c| c.target == 0x001c_27a0).count();
    }
    let reported = SH_REPORTS.with(|n| n.get());
    assert!(reported > 128 && evicted > 128 && torn > 32, "{reported} reports, {evicted} evictions, {torn} teardowns");
    assert!(
        released > 128 && overflowed > 128 && nexts > 512 && stepped == 512 && freed == released,
        "{released} releases, {overflowed} overflows, {nexts} iterator calls, {stepped} steps, {freed} frees"
    );
}

// ---- Physics' teardown `0x001c27a0` (docs/engine/engine/world-teardown.md, lane T2) ----

use engine::havok_teardown::{self as teardown, Callee as TdCallee, Teardown};

const TD_BASE: u32 = 0x0077_0000;
const TD_TABLE: u32 = TD_BASE + 0x100;
const TD_OBJECT: u32 = TD_BASE + 0x200;
const TD_SHAPE: u32 = TD_BASE + 0x240;
const TD_BODY: u32 = TD_BASE + 0x280;
const TD_ARRAY: u32 = TD_BASE + 0x304;
const TD_LISTENER: u32 = TD_BASE + 0x400;
const TD_WORLD_LISTENER: u32 = TD_BASE + 0x440;
const TD_RECORD: u32 = TD_BASE + 0x480;
const TD_ACTIVITY: u32 = TD_BASE + 0x500;

/// The teardown's own callees: entry, stack arguments, bytes the callee pops. (The bracket's are
/// `BR_STUBS` and the destructor is `SH_DESTRUCTOR`.)
const TD_STUBS: [(u32, u32, u32); 6] = [(0x0030_f800, 2, 8), (0x0030_c3e0, 1, 4), (0x0027_9740, 1, 0), (0x0032_1379, 1, 0), (0x002d_7f00, 0, 0), (0x0014_6ac0, 0, 0)];

/// What the stubs answer: the bracket's, and whether `0x279740` keeps an object alive.
#[derive(Clone)]
struct TeardownScript {
    bracket: BracketScript,
    keeps: std::collections::VecDeque<bool>,
}

impl TeardownScript {
    fn new(r: &mut Rng) -> Self {
        TeardownScript { bracket: BracketScript::new(r), keeps: (0..16).map(|_| r.below(2) == 1).collect() }
    }

    /// `eax` for `0x279740`: only `al` is read.
    fn keep(&mut self) -> u32 {
        0xdead_be00 | u32::from(self.keeps.pop_front().unwrap_or(false))
    }
}

/// What a teardown callee reads, as both sides log it.
fn td_log(target: u32, ecx: u32, args: [u32; 2], mxcsr: u32) -> ShellCall {
    let mut call = ShellCall { target, ecx: 0, edi: 0, esi: 0, edx: 0, eax: 0, a0: 0, a1: 0, a2: 0, mxcsr };
    match target {
        0x0030_f800 => (call.ecx, call.a0, call.a1) = (ecx, sh_norm(args[0]), args[1]),
        0x0030_c3e0 => (call.ecx, call.a0) = (ecx, args[0]),
        0x0027_9740 | 0x0032_1379 => call.a0 = args[0],
        _ => {}
    }
    call
}

/// The world the teardown leaves: the bracket's world, with the level body, the listeners, the
/// counted objects and the pools the teardown walks.
fn td_world(r: &mut Rng, mem: &mut FlatMemory) {
    br_world(r, mem, true);
    assert!(mem.load(0x0047_f05b, &[r.below(2) as u8]));
    assert!(mem.load(0x0051_0c58, &[r.below(2) as u8]));
    word(mem, 0x0046_1df4, 0x002d_7f00);
    for slot in 0..16 {
        word(mem, TD_TABLE + 4 * slot, SH_DESTRUCTOR);
    }
    let counted = |mem: &mut FlatMemory, at: u32, refs: u32| {
        word(mem, at, TD_TABLE);
        assert!(mem.load(at + 6, &(refs as u16).to_le_bytes()));
    };
    // The world (`[0x51e9a4]` is the shell's), the object it holds, the shape and the body, and the
    // world's listener and the step record.
    counted(mem, SH_WORLD, 1 + r.below(2));
    counted(mem, TD_OBJECT, 1 + r.below(2));
    counted(mem, TD_SHAPE, 1 + r.below(2));
    counted(mem, TD_BODY, 1 + r.below(2));
    counted(mem, TD_WORLD_LISTENER, 1);
    counted(mem, TD_RECORD, 1);
    word(mem, 0x0051_e9ac, TD_OBJECT);
    word(mem, 0x004f_55b0, if r.below(4) == 0 { 0 } else { TD_SHAPE });
    word(mem, 0x0047_f048, TD_BODY);
    word(mem, 0x0051_e9a8, if r.below(3) == 0 { 0 } else { TD_WORLD_LISTENER });
    word(mem, 0x0051_eca8, if r.below(3) == 0 { 0 } else { TD_RECORD });
    word(mem, 0x0051_ecac, TD_LISTENER);
    word(mem, 0x0047_f050, 1 + r.below(5));
    word(mem, 0x0047_f04c, r.below(8));
    // The level body's listener array: the listener sometimes, and a word before the array that an
    // absent listener has zeroed.
    let count = [0u32, 1, 2, 4, u32::MAX][r.below(5) as usize];
    word(mem, TD_BODY + 0x64, count);
    word(mem, TD_BODY + 0x60, TD_ARRAY);
    word(mem, TD_ARRAY - 4, 0xabcd);
    for i in 0..4 {
        word(mem, TD_ARRAY + 4 * i, [TD_LISTENER, 0x1111, 0x2222][r.below(3) as usize]);
    }
    // The activity pools and the component pool's live records.
    for (k, slot) in [0x0051_ebfc, 0x0051_ec00].into_iter().enumerate() {
        let pool = TD_ACTIVITY + 0x40 * k as u32;
        word(mem, slot, pool);
        assert!(mem.load(pool + 0x29, &[1]));
    }
    word(mem, BR_COMPONENTS + 0x24, 0xa0);
    word(mem, BR_COMPONENTS + 0x38, r.below(5));
    word(mem, BR_COMPONENTS + 0x48, BR_COMPONENTS + 0x80);
    word(mem, BR_COMPONENTS + 0x80, r.below(1 << 4));
    assert!(mem.load(BR_COMPONENTS + 0x29, &[1]));
}

/// The lifted teardown, every callee below the bracket's step answered by `script` and logged.
fn td_lifted(code: &mut lifted::Original, mem: &mut FlatMemory, mut script: TeardownScript, mxcsr: u32) -> (Vec<ShellCall>, u32) {
    word(mem, STACK, EXIT);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: teardown::ENTRY, ..Cpu::default() };
    cpu.mxcsr = mxcsr;
    cpu.x87.control = 0x027f;
    let mut log = Vec::new();
    // Only the outer teardown runs here. A pressure call to this same
    // entry inside the bracket is one of the shell's scripted callees.
    lifted::code::step_original(code, &mut cpu, mem).unwrap();
    // The bracket runs 0x30f800 and 0x279740 lifted. The teardown
    // calls them as leaves only after the bracket returns at 0x1c27bd.
    let mut after_bracket = false;
    loop {
        let stop = |c: &Cpu| {
            after_bracket |= c.eip == 0x001c_27bd;
            c.eip == EXIT
                || c.eip == SH_REPORT
                || (after_bracket && TD_STUBS.iter().any(|s| s.0 == c.eip))
                || BR_STUBS.iter().any(|s| s.0 == c.eip)
                || SH_STUBS.iter().any(|s| s.0 == c.eip)
        };
        lifted::code::run_until(code, &mut cpu, mem, 5_000_000, stop).unwrap_or_else(|e| panic!("the lifted teardown: {e}"));
        if cpu.eip == EXIT {
            return (log, cpu.mxcsr);
        }
        if sh_skip_report(&mut cpu, mem) {
            continue;
        }
        let sp = cpu.gpr[4];
        let arg = |i: u32| sh_word(&mem.bytes, sp + 4 + 4 * i);
        if let Some(&(target, count, pop)) = TD_STUBS.iter().find(|s| s.0 == cpu.eip) {
            let args = [if count > 0 { arg(0) } else { 0 }, if count > 1 { arg(1) } else { 0 }];
            log.push(td_log(target, cpu.gpr[1], args, cpu.mxcsr));
            cpu.gpr[0] = if target == 0x0027_9740 { script.keep() } else { 0xdead_beef };
            cpu.eip = sh_word(&mem.bytes, sp);
            cpu.gpr[4] = sp + 4 + pop;
            continue;
        }
        if let Some(&(target, count, pop)) = BR_STUBS.iter().find(|s| s.0 == cpu.eip) {
            let a0 = if count > 0 { arg(0) } else { 0 };
            let regs = [cpu.gpr[0], cpu.gpr[1], cpu.gpr[2], cpu.gpr[6], cpu.gpr[7]];
            log.push(br_log(target, regs, a0, &mem.bytes, cpu.mxcsr));
            cpu.gpr[0] = if target == 0x000b_aeb0 { script.bracket.next(&mut mem.bytes, a0) } else { 0xdead_beef };
            cpu.eip = sh_word(&mem.bytes, sp);
            cpu.gpr[4] = sp + 4 + pop;
            continue;
        }
        let &(target, callee, count, pop) = SH_STUBS.iter().find(|s| s.0 == cpu.eip).unwrap();
        let args = [if count > 0 { arg(0) } else { 0 }, if count > 1 { arg(1) } else { 0 }, if count > 2 { arg(2) } else { 0 }];
        let args = sh_wide(callee, args, &arg);
        let ecx = cpu.gpr[1];
        log.push(sh_call(callee, target, ecx, cpu.gpr[0], args, cpu.mxcsr));
        let reply = script.bracket.shell.reply(callee, ecx, args);
        cpu.gpr[0] = sh_apply(&mut mem.bytes, reply);
        cpu.eip = sh_word(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + pop;
    }
}

/// The model's teardown over a copy of the same memory, answered by the same script.
fn td_model(bytes: Vec<u8>, mut script: TeardownScript, mxcsr: u32) -> (Vec<ShellCall>, u32, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let (mut model, mut eax, mut mx, mut log) = (Teardown::new(SH_BLOCK), 0, mxcsr, Vec::new());
    loop {
        match model.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's teardown: {f:?}")) {
            teardown::Step::Done => return (log, mx, port.bytes),
            teardown::Step::Bracket(next) => eax = br_handle(&mut port, &mut script.bracket, &mut log, &mut mx, next),
            teardown::Step::Call(call) => {
                let a = |i: usize| call.args.get(i).copied().unwrap_or(0);
                match call.callee {
                    TdCallee::Overflow => {
                        log.push(br_log(call.target, [0; 5], 0, &port.bytes, mx));
                        eax = 0xdead_beef;
                    }
                    TdCallee::Component => {
                        log.push(br_log(call.target, [0, 0, 0, call.esi.unwrap_or(0), call.edi.unwrap_or(0)], 0, &port.bytes, mx));
                        eax = 0xdead_beef;
                    }
                    TdCallee::Destroy => {
                        let ecx = call.ecx.unwrap_or(0);
                        log.push(sh_call(ShellCallee::Destroy, call.target, ecx, 0, [a(0), 0, 0], mx));
                        let reply = script.bracket.shell.reply(ShellCallee::Destroy, ecx, [a(0), 0, 0]);
                        eax = sh_apply(&mut port.bytes, reply);
                    }
                    TdCallee::Release => {
                        log.push(td_log(call.target, 0, [a(0), 0], mx));
                        eax = script.keep();
                    }
                    _ => {
                        log.push(td_log(call.target, call.ecx.unwrap_or(0), [a(0), a(1)], mx));
                        eax = 0xdead_beef;
                    }
                }
            }
        }
    }
}

/// The teardown on seeded worlds: the lifted `0x1c27a0` (the bracket and the helpers `0x30bd50`,
/// `0x1c34a0`, `0x1c2890` and `0x1cec80` lifted, every callee below them stubbed) and the model make
/// the same calls in the same order with the same registers, and leave the same RAM outside the
/// dead stack and the same MXCSR.
#[test]
fn havok_teardown_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    prime_bracket(&mut code);
    for entry in [teardown::ENTRY, 0x0030_bd50, 0x001c_34a0, 0x001c_2890, 0x001c_ec80] {
        code.prime(entry);
    }
    let (mut left, mut detached, mut released, mut destroyed, mut components, mut quit) = (0, 0, 0, 0, 0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x001c_27a0_0000 + seed);
        let mut mem = base.clone();
        td_world(&mut r, &mut mem);
        sh_motions(&mut Rng(0x0030_fef2_0000 + seed), &mut mem, false);
        let script = TeardownScript::new(&mut r);
        let mxcsr = sh_mxcsr(&mut r);
        let why = format!("seed {seed}");

        let (model_log, model_mxcsr, model_bytes) = td_model(mem.bytes.clone(), script.clone(), mxcsr);
        let (lifted_log, lifted_mxcsr) = td_lifted(&mut code, &mut mem, script, mxcsr);
        sh_same_calls(&model_log, &lifted_log, &why);
        assert_eq!(model_mxcsr, lifted_mxcsr, "{why}: MXCSR at the return");
        assert_live_ram(&mem.bytes, &model_bytes, &why);

        left += lifted_log.iter().filter(|c| c.target == 0x0030_f800).count();
        detached += lifted_log.iter().filter(|c| c.target == 0x0030_c3e0).count();
        released += lifted_log.iter().filter(|c| c.target == 0x0027_9740).count();
        destroyed += lifted_log.iter().filter(|c| c.target == SH_DESTRUCTOR).count();
        components += lifted_log.iter().filter(|c| c.target == 0x001c_f9f0).count();
        quit += lifted_log.iter().filter(|c| c.target == 0x0014_6ac0).count();
    }
    assert!(
        left == 512 && quit == 512 && detached > 128 && released > 128 && destroyed > 512 && components > 256,
        "{left} leaves, {detached} detaches, {released} reference tests, {destroyed} destructors, {components} component releases, {quit} quits"
    );
}

// ---- Halo's island deactivation pass `0x001c50c0` (slice HV11) -------------
// (docs/engine/sim-havok/havok-step.md, "Save, revert and rebuild"; `engine::havok_rebuild`)

use engine::havok_rebuild::{self as rebuild, Rebuild};

const RB_BASE: u32 = 0x0078_0000;
const RB_WORLD: u32 = RB_BASE;
const RB_ACTIVE: u32 = RB_BASE + 0x100;
const RB_INACTIVE: u32 = RB_BASE + 0x200;
const RB_LISTENERS: u32 = RB_BASE + 0x300;
const RB_LISTENER_OBJECTS: u32 = RB_BASE + 0x380;
const RB_LISTENER_TABLE: u32 = RB_BASE + 0x3c0;
const RB_ISLANDS: u32 = RB_BASE + 0x1000;
const RB_ISLAND_ENTITIES: u32 = RB_BASE + 0x2000;
const RB_ENTITIES: u32 = RB_BASE + 0x3000;
const RB_PROPERTIES: u32 = RB_BASE + 0x4000;
const RB_ENTITY_LISTENERS: u32 = RB_BASE + 0x5000;
const RB_COMPONENTS: u32 = RB_BASE + 0x6000;
const RB_OBJECT_POOL: u32 = RB_BASE + 0x7000;
const RB_OBJECTS: u32 = RB_BASE + 0x7200;

/// Seeded islands, entities with component properties, the component and
/// object pools, and the deactivation listeners.
fn rb_world(r: &mut Rng, mem: &mut FlatMemory) {
    sh_lifo(r, mem);
    word(mem, shell::WORLD, RB_WORLD);
    // `0x279740` keeps an object up to `0x80061000` plus the span: never here, or all of RAM.
    word(mem, 0x0054_76f8, r.below(2));
    word(mem, 0x0054_771c, [0, 0x8100_0000][r.below(2) as usize]);
    let islands = [0u32, 1, 2, 3, 4, 4][r.below(6) as usize];
    word(mem, RB_WORLD + 8, RB_ACTIVE);
    word(mem, RB_WORLD + 0xc, islands);
    // The inactive array, full or not (the growth callout is stubbed).
    let inactive = r.below(3);
    word(mem, RB_WORLD + 0x14, RB_INACTIVE);
    word(mem, RB_WORLD + 0x18, inactive);
    word(mem, RB_WORLD + 0x1c, (inactive + r.below(2)) | (r.below(2) << 31));
    // The world's deactivation listeners over one table whose slots 1 and 2 are a stub.
    word(mem, RB_WORLD + 0x78, RB_LISTENERS);
    word(mem, RB_WORLD + 0x7c, [0u32, 1, 2, 3][r.below(4) as usize]);
    word(mem, RB_LISTENER_OBJECTS, RB_LISTENER_TABLE);
    word(mem, RB_LISTENER_OBJECTS + 0x20, RB_LISTENER_TABLE);
    word(mem, RB_LISTENER_TABLE + 4, SH_LISTENER1);
    word(mem, RB_LISTENER_TABLE + 8, SH_LISTENER1);
    let listener = |r: &mut Rng| if r.below(3) == 0 { 0 } else { RB_LISTENER_OBJECTS + 0x20 * r.below(2) };
    for k in 0..3 {
        let l = listener(r);
        word(mem, RB_LISTENERS + 4 * k, l);
    }
    for i in 0..4u32 {
        let island = RB_ISLANDS + 0x100 * i;
        word(mem, RB_ACTIVE + 4 * i, island);
        word(mem, island + 0x24, i);
        assert!(mem.load(island + 0x29, &[1]));
        word(mem, island + 0x3c, RB_ISLAND_ENTITIES + 0x10 * i);
        word(mem, island + 0x40, [0u32, 1, 1, 2, 3, 4][r.below(6) as usize]);
        for e in 0..4 {
            word(mem, RB_ISLAND_ENTITIES + 0x10 * i + 4 * e, RB_ENTITIES + 0x100 * r.below(6));
        }
    }
    for e in 0..6u32 {
        let entity = RB_ENTITIES + 0x100 * e;
        let props = RB_PROPERTIES + 0x40 * e;
        word(mem, entity + 0x30, props);
        word(mem, entity + 0x34, [0u32, 1, 2, 3][r.below(4) as usize]);
        for k in 0..3 {
            // The component key mostly; a value that is -1, or a record's index with high bits.
            word(mem, props + 8 * k, [0x2001u32, 0x2001, 0x2001, 0x1000, 0x2000][r.below(5) as usize]);
            word(mem, props + 8 * k + 4, if r.below(6) == 0 { u32::MAX } else { (r.below(0x100) << 16) | r.below(4) });
        }
        let array = RB_ENTITY_LISTENERS + 0x20 * e;
        word(mem, entity + 0x70, array);
        word(mem, entity + 0x74, [0u32, 1, 2, 3][r.below(4) as usize]);
        for k in 0..3 {
            let l = listener(r);
            word(mem, array + 4 * k, l);
        }
    }
    word(mem, 0x0051_e9b8, RB_COMPONENTS);
    word(mem, RB_COMPONENTS + 0x44, RB_COMPONENTS + 0x100);
    word(mem, 0x004e_0300, RB_OBJECT_POOL);
    word(mem, RB_OBJECT_POOL + 0x44, RB_OBJECT_POOL + 0x100);
    for k in 0..4u32 {
        word(mem, RB_COMPONENTS + 0x100 + 0xa0 * k + 8, (r.below(0x100) << 16) | r.below(4));
        word(mem, RB_OBJECT_POOL + 0x100 + 12 * k + 8, RB_OBJECTS + 0x100 * k);
        // Mostly marked, so whole islands deactivate.
        assert!(mem.load(RB_OBJECTS + 0x100 * k + 0xc1, &[if r.below(4) == 0 { 0 } else { r.below(256) as u8 | 1 }]));
    }
}

fn rb_lifted(code: &mut lifted::Original, mem: &mut FlatMemory, mut script: ShellScript) -> Vec<ShellCall> {
    word(mem, STACK, EXIT);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: rebuild::ENTRY, mxcsr: 0, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    let mut log = Vec::new();
    loop {
        let stop = |c: &Cpu| c.eip == EXIT || SH_STUBS.iter().any(|s| s.0 == c.eip);
        lifted::code::run_until(code, &mut cpu, mem, 5_000_000, stop).unwrap_or_else(|e| panic!("the lifted rebuild pass: {e}"));
        if cpu.eip == EXIT {
            return log;
        }
        let &(target, callee, count, pop) = SH_STUBS.iter().find(|s| s.0 == cpu.eip).unwrap();
        let sp = cpu.gpr[4];
        let arg = |i: u32| sh_word(&mem.bytes, sp + 4 + 4 * i);
        let args = [if count > 0 { arg(0) } else { 0 }, if count > 1 { arg(1) } else { 0 }, if count > 2 { arg(2) } else { 0 }];
        let args = sh_wide(callee, args, &arg);
        let ecx = cpu.gpr[1];
        log.push(sh_call(callee, target, ecx, cpu.gpr[0], args, cpu.mxcsr));
        let reply = script.reply(callee, ecx, args);
        cpu.gpr[0] = sh_apply(&mut mem.bytes, reply);
        cpu.eip = sh_word(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + pop;
    }
}

fn rb_model(bytes: Vec<u8>, mut script: ShellScript) -> (Vec<ShellCall>, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let (mut pass, mut eax, mut log) = (Rebuild::new(SH_BLOCK), 0, Vec::new());
    loop {
        match pass.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's rebuild pass: {f:?}")) {
            ShellNext::Done => return (log, port.bytes),
            ShellNext::Call(want) => {
                let args = [want.args.first().copied().unwrap_or(0), want.args.get(1).copied().unwrap_or(0), want.args.get(2).copied().unwrap_or(0)];
                let args = sh_wide(want.callee, args, &|i| want.args.get(i as usize).copied().unwrap_or(0));
                let ecx = want.ecx.unwrap_or(0);
                log.push(sh_call(want.callee, want.target, ecx, want.eax.unwrap_or(0), args, 0));
                let reply = script.reply(want.callee, ecx, args);
                eax = sh_apply(&mut port.bytes, reply);
            }
        }
    }
}

/// The pass on seeded worlds: the lifted `0x1c50c0` (with the lifted
/// `0x30cc60` and `0x318620`, the array growth and the listener virtual
/// stubbed) and the model make the same calls in the same order and leave
/// the same RAM outside the dead stack.
#[test]
fn havok_rebuild_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for entry in [rebuild::ENTRY, 0x0030_cc60, 0x0031_8620, 0x0027_9740, 0x002d_91d0, 0x002d_8db0] {
        code.prime(entry);
    }
    let (mut deactivated, mut grown, mut heard, mut left) = (0, 0, 0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x001c_50c0_0000 + seed);
        let mut mem = base.clone();
        rb_world(&mut r, &mut mem);
        let script = ShellScript::new(&mut r);
        let why = format!("seed {seed}");
        let before = sh_word(&mem.bytes, RB_WORLD + 0xc);

        let (model_log, model_bytes) = rb_model(mem.bytes.clone(), script.clone());
        let lifted_log = rb_lifted(&mut code, &mut mem, script);
        assert_eq!(model_log, lifted_log, "{why}: the calls, in order");
        assert_live_ram(&mem.bytes, &model_bytes, &why);

        let after = sh_word(&mem.bytes, RB_WORLD + 0xc);
        deactivated += before.saturating_sub(after) as usize;
        left += after as usize;
        grown += lifted_log.iter().filter(|c| c.target == SH_LIFO_TAKE).count();
        heard += lifted_log.iter().filter(|c| c.target == SH_LISTENER1).count();
    }
    assert!(deactivated > 256 && left > 128 && grown > 8 && heard > 64, "{deactivated} deactivated, {left} left, {grown} growths, {heard} listeners");
}

// ---- the island split pass `0x0030e720` (slice HV5) ------------------------
// (docs/engine/sim-havok/havok-integrate.md, "The split pass"; `engine::havok_split`)

use engine::havok_split::Split;

const SP_BASE: u32 = 0x007a_0000;
const SP_WORLD: u32 = SP_BASE;
const SP_ISLAND_ARRAY: u32 = SP_BASE + 0x100;
const SP_LIFO: u32 = SP_BASE + 0x200;
/// The island's table (slot 0 the destructor, 2 the join, 3 the leave), the
/// body's (slot 5), the constraint's (slot 6), the pair's (slot 10) and the
/// LIFO object's (slots 0, 1, 4, 5, 9, 10).
const SP_TABLE: u32 = SP_BASE + 0x800;
const SP_BODY_TABLE: u32 = SP_BASE + 0x840;
const SP_PAIR_TABLE: u32 = SP_BASE + 0x8c0;
const SP_LIFO_TABLE: u32 = SP_BASE + 0x900;
const SP_ISLANDS: u32 = SP_BASE + 0x1000;
const SP_ENTITY_ARRAYS: u32 = SP_BASE + 0x3000;
const SP_ENTITIES: u32 = SP_BASE + 0x4000;
const SP_BODIES: u32 = SP_BASE + 0x5000;
const SP_CONSTRAINT_ARRAYS: u32 = SP_BASE + 0x5400;
const SP_PAIR_ARRAYS: u32 = SP_BASE + 0x5c00;
const SP_PAIRS: u32 = SP_BASE + 0x6000;
const SP_RECORD_ARRAYS: u32 = SP_BASE + 0x6400;
const SP_RECORD_OBJECTS: u32 = SP_BASE + 0x6800;
const SP_DUMMY_ISLAND: u32 = SP_BASE + 0x7000;
const SP_DUMMY_ENTITY: u32 = SP_BASE + 0x7100;
const SP_LIFO_HEAP: u32 = SP_BASE + 0x10000;
const SP_HEAP: u32 = SP_BASE + 0x20000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpKind {
    Take,
    Alloc,
    Free,
    StorageGrow,
    Block,
    Release,
    Destroy,
}

/// The callees answered by the harness: entry, kind, stack arguments, bytes the callee pops.
const SP_STUBS: [(u32, SpKind, u32, u32); 7] = [
    (SP_BASE + 0xff00, SpKind::Take, 2, 8),
    (SP_BASE + 0xff10, SpKind::Alloc, 2, 8),
    (SP_BASE + 0xff20, SpKind::Free, 1, 4),
    (SP_BASE + 0xff30, SpKind::StorageGrow, 3, 12),
    (SP_BASE + 0xff40, SpKind::Block, 1, 4),
    (SP_BASE + 0xff50, SpKind::Release, 2, 8),
    (SH_DESTRUCTOR, SpKind::Destroy, 1, 4),
];

/// The stub's entry for a kind.
fn sp_stub(kind: SpKind) -> u32 {
    SP_STUBS.iter().find(|s| s.1 == kind).unwrap().0
}

struct Sp {
    mem: FlatMemory,
    heap: u32,
    log: Vec<ShellCall>,
}

impl Sp {
    fn word(&self, at: u32) -> u32 {
        sh_word(&self.mem.bytes, at)
    }

    fn bump(&mut self, bytes: u32) -> u32 {
        let at = self.heap;
        self.heap += (bytes + 15) & !15;
        at
    }

    /// Log the call and answer it with the same stub on both sides.
    fn stub(&mut self, target: u32, kind: SpKind, ecx: u32, args: [u32; 3]) -> u32 {
        self.log.push(ShellCall { target, ecx: sh_norm(ecx), edi: 0, esi: 0, edx: 0, eax: 0, a0: sh_norm(args[0]), a1: sh_norm(args[1]), a2: sh_norm(args[2]), mxcsr: 0 });
        match kind {
            SpKind::Take | SpKind::Alloc | SpKind::Block => self.bump(args[0]),
            _ => 0xdead_beef,
        }
    }
}

/// Seeded islands with entities, constraints, pairs and records, the tables and the LIFO object
/// the callees read.
fn sp_world(r: &mut Rng, mem: &mut FlatMemory) {
    let islands = 1 + r.below(3);
    word(mem, shell::WORLD, SP_WORLD);
    word(mem, SP_WORLD + 8, SP_ISLAND_ARRAY);
    word(mem, SP_WORLD + 0xc, islands);
    word(mem, SP_WORLD + 0x10, islands + 2 * r.below(2));
    // The tables the islands, bodies, constraints, pairs and the LIFO object call through.
    word(mem, SP_TABLE, sp_stub(SpKind::Destroy));
    // The islands' join and leave are the model's own and run lifted on the other side.
    word(mem, SP_TABLE + 8, 0x0031_5f60);
    word(mem, SP_TABLE + 0xc, 0x0031_5fb0);
    word(mem, SP_BODY_TABLE + 0x14, 0x0031_aac0);
    // The pairs' scratch virtual is one of the nine constraint classes' (the model's own, run lifted
    // on the other side); no island holds an action, whose entities virtual no class answers.
    let classes = [0x0031_bd90u32, 0x0031_41f0, 0x0031_3c90, 0x0031_49b0, 0x0031_3520, 0x0031_4dd0, 0x0031_2b30];
    word(mem, SP_PAIR_TABLE + 0x28, classes[r.below(7) as usize]);
    for (slot, kind) in [(0, SpKind::Alloc), (4, SpKind::Free), (0x10, SpKind::Take), (0x14, SpKind::StorageGrow), (0x24, SpKind::Block), (0x28, SpKind::Release)] {
        word(mem, SP_LIFO_TABLE + slot, sp_stub(kind));
    }
    word(mem, 0x0048_0118, SP_LIFO);
    word(mem, SP_LIFO, SP_LIFO_TABLE);
    word(mem, SP_LIFO + 8, SP_LIFO_HEAP);
    word(mem, SP_LIFO + 0xc, [0x8000u32, 0x40][r.below(2) as usize]);
    word(mem, SP_LIFO + 0x14, [0u32, 0x1234][r.below(2) as usize]);
    // A pair can have two unplaced endpoints. Its second island still
    // receives the pair and must answer the join virtual.
    word(mem, SP_DUMMY_ISLAND, SP_TABLE);
    word(mem, SP_DUMMY_ISLAND + 0x24, u32::MAX);
    word(mem, SP_DUMMY_ENTITY + 0x44, SP_DUMMY_ISLAND);
    for i in 0..islands {
        let island = SP_ISLANDS + 0x100 * i;
        word(mem, SP_ISLAND_ARRAY + 4 * i, island);
        word(mem, island, SP_TABLE);
        word(mem, island + 0x14, 100 + r.below(50));
        word(mem, island + 0x24, i);
        assert!(mem.load(island + 0x28, &[(r.below(5) != 0) as u8]));
        assert!(mem.load(island + 0x30, &[r.below(2) as u8]));
        assert!(mem.load(island + 0xae, &[r.below(2) as u8]));
        word(mem, island + 0x20, SP_WORLD);
        let count = [0u32, 2, 3, 4, 5, 6][r.below(6) as usize];
        let array = SP_ENTITY_ARRAYS + 0x40 * i;
        word(mem, island + 0x3c, array);
        word(mem, island + 0x40, count);
        word(mem, island + 0x44, count | [0, 0x8000_0000][r.below(2) as usize]);
        for e in 0..count {
            let entity = SP_ENTITIES + 0x80 * (6 * i + e);
            let body = SP_BODIES + 0x20 * (6 * i + e);
            word(mem, array + 4 * e, entity);
            word(mem, entity + 0x3c, body);
            word(mem, entity + 0x44, island);
            word(mem, entity + 0x58, e);
            assert!(mem.load(entity + 0x40, &[(r.below(5) == 0) as u8]));
            word(mem, body, SP_BODY_TABLE);
        }
        let pick = |r: &mut Rng| -> u32 {
            if count == 0 || r.below(7) == 0 { SP_DUMMY_ENTITY } else { SP_ENTITIES + 0x80 * (6 * i + r.below(count)) }
        };
        let constraints = 0u32;
        let (data, cap) = (SP_CONSTRAINT_ARRAYS + 0x40 * i, constraints + 2 * r.below(2));
        word(mem, island + 0x4c, data);
        word(mem, island + 0x50, constraints);
        word(mem, island + 0x54, cap);
        let pairs = r.below(4);
        let (data, cap) = (SP_PAIR_ARRAYS + 0x40 * i, pairs + 2 * r.below(2));
        word(mem, island + 0x58, data);
        word(mem, island + 0x5c, pairs);
        word(mem, island + 0x60, cap);
        for k in 0..pairs {
            let pair = SP_PAIRS + 0x40 * (4 * i + k);
            word(mem, data + 4 * k, pair);
            word(mem, pair, SP_PAIR_TABLE);
            let (a, b) = (pick(r), pick(r));
            word(mem, pair + 0xc, a);
            word(mem, pair + 0x10, b);
        }
        let records = r.below(4);
        let (data, cap) = (SP_RECORD_ARRAYS + 0x80 * i, records + 2 * r.below(2));
        word(mem, island + 0x68, data);
        word(mem, island + 0x6c, records);
        word(mem, island + 0x70, cap);
        for k in 0..records {
            let first = SP_RECORD_OBJECTS + 0x40 * (8 * i + 2 * k);
            let second = first + 0x40;
            let (a, b) = (pick(r), pick(r));
            word(mem, first + 0x10, a);
            word(mem, second + 0x10, b);
            for (w, v) in [first, second, r.u32(), r.u32()].into_iter().enumerate() {
                word(mem, data + 0x10 * k + 4 * w as u32, v);
            }
        }
    }
}

/// The lifted split, every callee below the stubbed set run for real.
fn sp_lifted(code: &mut lifted::Original, mem: FlatMemory) -> (Vec<ShellCall>, Vec<u8>) {
    let mut sp = Sp { mem, heap: SP_HEAP, log: Vec::new() };
    word(&mut sp.mem, STACK, EXIT);
    let mut cpu = Cpu { gpr: [0, SP_WORLD, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: 0x0030_e720, mxcsr: 0, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    loop {
        let stop = |c: &Cpu| c.eip == EXIT || SP_STUBS.iter().any(|s| s.0 == c.eip);
        lifted::code::run_until(code, &mut cpu, &mut sp.mem, 5_000_000, stop).unwrap_or_else(|e| panic!("the lifted split: {e}"));
        if cpu.eip == EXIT {
            return (sp.log, sp.mem.bytes);
        }
        let &(target, kind, count, pop) = SP_STUBS.iter().find(|s| s.0 == cpu.eip).unwrap();
        let stack = cpu.gpr[4];
        let arg = |i: u32| if i < count { sp.word(stack + 4 + 4 * i) } else { 0 };
        let args = [arg(0), arg(1), arg(2)];
        cpu.gpr[0] = sp.stub(target, kind, cpu.gpr[1], args);
        cpu.eip = sp.word(stack);
        cpu.gpr[4] = stack + 4 + pop;
    }
}

/// The model implements the split and makes only the stubbed calls.
fn sp_model(mem: FlatMemory) -> (Vec<ShellCall>, Vec<u8>) {
    let mut sp = Sp { mem, heap: SP_HEAP, log: Vec::new() };
    let (mut split, mut eax) = (Split::new(SH_BLOCK, SP_WORLD), 0);
    loop {
        // The model works on the harness's RAM, lent for the step.
        let mut port = guest_layout::FlatMemory { base: 0, bytes: std::mem::take(&mut sp.mem.bytes) };
        let next = split.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's split: {f:?}"));
        sp.mem.bytes = port.bytes;
        let want = match next {
            engine::havok_passes::Step::Done => return (sp.log, sp.mem.bytes),
            engine::havok_passes::Step::Call(want) => want,
        };
        let arg = |i: usize| want.args.get(i).copied().unwrap_or(0);
        let args = [arg(0), arg(1), arg(2)];
        let ecx = want.ecx.unwrap_or(0);
        let &(target, kind, _, _) = SP_STUBS.iter().find(|s| s.0 == want.target)
            .unwrap_or_else(|| panic!("the model called {:#x}", want.target));
        eax = sp.stub(target, kind, ecx, args);
    }
}

/// The split on seeded worlds: the lifted `0x30e720` and the model make the same calls in the same
/// order and leave the same RAM outside the dead stack. The union-find, the pair collector, the
/// array constructors and destructors and the regrowths are the model's own and run lifted on the
/// other side; the LIFO's virtuals and the bodies', constraints', pairs' and islands' virtuals are the
/// harness's.
#[test]
fn havok_split_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for entry in [0x0030_e720, 0x0030_d870, 0x0030_d900, 0x0031_aac0, 0x0031_7d90, 0x0037_2200, 0x0037_2390, 0x0037_2300, 0x0037_20c0, 0x0037_2180, 0x002d_9160, 0x002d_91d0, 0x002d_8db0, 0x0031_5f60, 0x0031_5fb0, 0x0031_bd90, 0x0031_41f0, 0x0031_3c90, 0x0031_49b0, 0x0031_3520, 0x0031_4dd0, 0x0031_2b30, 0x0031_5720, 0x0031_55f0] {
        code.prime(entry);
    }
    let (mut created, mut grouped, mut destroyed) = (0, 0, 0);
    for seed in 0..256u64 {
        let mut r = Rng(0x0030_e720_0000 + seed);
        let mut mem = base.clone();
        sp_world(&mut r, &mut mem);
        let why = format!("seed {seed}");

        let (model_log, model_bytes) = sp_model(mem.clone());
        let (lifted_log, lifted_bytes) = sp_lifted(&mut code, mem);
        assert_eq!(model_log, lifted_log, "{why}: the calls, in order");
        assert_live_ram(&lifted_bytes, &model_bytes, &why);

        created += lifted_log.iter().filter(|c| c.target == sp_stub(SpKind::Take) && c.a1 == 0x2d).count();
        grouped += lifted_log.iter().filter(|c| c.target == sp_stub(SpKind::Alloc)).count();
        destroyed += lifted_log.iter().filter(|c| c.target == SH_DESTRUCTOR).count();
    }
    assert!(created > 0 && grouped > 0 && destroyed > 0, "{created} islands made, {grouped} groupings, {destroyed} destroyed");
}

// ---- the dispatcher's overflow pool ------------------------------------------

/// The overflow pool `0x00146e30` builds: a directory pool at `[0x004798a0]`
/// with the directory vtable. Here it sits clear of the other fixtures and
/// holds `OVERFLOW_BYTES`.
const OVERFLOW_AT: u32 = 0x0066_0000;
const OVERFLOW_BYTES: u32 = 0x4000;

/// Mode 2 with the class pool out of pages and a borrowed pool too small
/// for any block, so the dispatcher's allocate falls through both and asks
/// the overflow object (`0x00146e30`, which returns `[0x004798a0]` once
/// built) for its pool.
fn overflow_heap(code: &mut lifted::Original, m: &mut FlatMemory) {
    use sim_havok::layout as l;
    heap(code, m, 2);
    word(m, HEAP_CLASSES + l::CLASS_PAGE_COUNT, l::CLASS_PAGE_MAX);
    word(m, HEAP_BORROWED + l::DIR_BYTES, 0x10);
    directory_pool(m, OVERFLOW_AT);
    word(m, OVERFLOW_AT + l::DIR_BYTES, OVERFLOW_BYTES);
    word(m, l::OVERFLOW_POOL, OVERFLOW_AT);
}

/// The dispatcher's allocate `0x001472c0` and free `0x00147320` with the
/// class and borrowed pools unable to answer and the overflow pool built
/// (`[0x004798a0]`), seeded with live blocks the lifted allocator handed
/// out: the model's `Call::Allocate` and `Call::Free` write every byte the
/// lifted entries write (the class pool's counters, the directory's count
/// and slots, the dead stack aside) and return the same block. Four cases:
/// an allocation the overflow pool grants, a free of a live overflow block,
/// a free of an address no pool holds (the overflow pool's directory
/// misses), and an allocation too big for the overflow pool, which the
/// lifted entry answers null and the model leaves to the guest.
#[test]
fn the_dispatcher_routes_to_a_built_overflow_pool_as_the_lifted_entries_do() {
    use sim_havok::layout as l;
    use sim_havok::mem::{Call, Returned};
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for f in [0x1472c0, 0x147320, 0x146e30, 0x22c300, 0x22c320, 0x22c0d0, 0x22c280, 0x22c830, 0x22ca00, 0x22c3e0] {
        code.prime(f);
    }
    let fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };
    let mut heaped = base.clone();
    overflow_heap(&mut code, &mut heaped);
    let count = |m: &FlatMemory| m.read_u32(OVERFLOW_AT + l::DIR_COUNT).unwrap();
    let mut seen = [0usize; 4];
    for seed in 0..256u64 {
        let mut r = Rng(0x1472_c000 + seed);
        let case = (seed % 4) as usize;
        let why = format!("seed {seed} case {case}");
        let mut mem = heaped.clone();
        // Live blocks the lifted allocator put in the overflow pool.
        let mut live = Vec::new();
        for _ in 0..r.below(4) {
            let size = 0x20 + 0x10 * r.below(0x20);
            let at = allocate(&mut code, &mut mem, size, 0x12);
            assert!(at > OVERFLOW_AT && at < OVERFLOW_AT + 0x30 + OVERFLOW_BYTES, "{why}: the lifted allocate left the overflow pool ({at:#x})");
            live.push((at, size));
        }
        assert_eq!(count(&mem) as usize, live.len(), "{why}: the overflow pool's live blocks");

        let (call, entry, args) = match case {
            0 => {
                let size = 0x20 + 0x10 * r.below(0x20);
                (Call::Allocate { size }, 0x1472c0, vec![size, 0x12])
            }
            1 if !live.is_empty() => {
                let (block, size) = live[r.below(live.len() as u32) as usize];
                (Call::Free { block, size }, 0x147320, vec![block, size, 0x12])
            }
            // A pool the directory does not hold: past every pool's range.
            1 | 2 => {
                let block = 0x0068_0000 + 0x10 * r.below(0x100);
                let size = 0x20 + 0x10 * r.below(0x20);
                (Call::Free { block, size }, 0x147320, vec![block, size, 0x12])
            }
            _ => {
                let size = OVERFLOW_BYTES + 0x10 + 0x10 * r.below(0x20);
                (Call::Allocate { size }, 0x1472c0, vec![size, 0x12])
            }
        };

        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let returned = call.run(&mut j);

        let mut lifted = before.clone();
        let after = run_this(&mut code, &mut lifted, entry, l::DISPATCH_OBJECT, &args, fpu);
        if case == 3 {
            assert_eq!(returned, None, "{why}: the model leaves a null to the guest");
            assert_eq!(after.eax, 0, "{why}: the lifted allocate answers null");
            seen[3] += 1;
            continue;
        }
        let Some(returned) = returned else { panic!("{why}: the model declined {call:?}") };
        let mut expected = before.clone();
        apply(&mut expected, j);
        if let Returned::Eax(eax) = returned {
            assert_eq!(eax, after.eax, "{why}: the block");
        }
        let (was, now) = (count(&before), count(&lifted));
        match (&call, case) {
            (Call::Allocate { .. }, _) => assert_eq!(now, was + 1, "{why}: the overflow pool took the block"),
            (Call::Free { .. }, 1) if !live.is_empty() => assert_eq!(now, was - 1, "{why}: the overflow pool took the block back"),
            _ => assert_eq!(now, was, "{why}: a miss changes no count"),
        }
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}: callee-saved");
        // `run_this` laid the return word and the arguments at and above `STACK`.
        clear_frame([&mut lifted, &mut expected], 4 * args.len() as u32);
        assert_eq!(first_difference(&lifted, &expected), None, "{why}: first different byte");
        seen[if matches!(call, Call::Free { .. }) && now == was { 2 } else { case }] += 1;
    }
    assert!(seen.iter().all(|&n| n > 16), "allocations, frees, misses, too-big: {seen:?}");
}

// ---- the memory system's init and quit -----------------------------------

/// `0x00146a20` (with the class constructor `0x0022c3e0`) and `0x00146ac0`
/// (with `0x00146de0` and the pools' `vt[+0x20]` `0x001470f0`) over garbage
/// memory: every byte outside the dead stack equals the lifted run's,
/// including a heap that failed to reserve (base 0, the constructor then
/// running at `0x15040`) and a borrowed pool. A quit that finds an
/// overflow pool (`[0x4798a0]`, not modelled) declines.
#[test]
fn mem_init_and_quit_match_lifted() {
    use sim_havok::{heap, layout as l, mem as havok_mem};
    const POOLS: u32 = 0x0030_0000;
    const BORROWED: u32 = 0x0058_0000;
    let Some((image, base)) = ram() else { return };
    let mut code = original(image);
    for f in [0x146a20, 0x22c3e0, 0x146ac0, 0x146de0, 0x1470f0] {
        code.prime(f);
    }
    let (mut quits, mut borrowed, mut declined) = (0, 0, 0);
    for seed in 0..12u64 {
        let mut r = Rng(0x146a_2000 + seed);
        let mut mem = base.clone();
        let heap_at = if seed % 4 == 3 { 0 } else { POOLS };
        // The class pool is `0x105440` bytes from the base.
        random_bytes(&mut r, &mut mem, POOLS, 0x0010_5440);
        random_bytes(&mut r, &mut mem, l::MEM_FLAG, 0x40);
        word(&mut mem, heap::BASE_GLOBAL, heap_at);
        word(&mut mem, l::BORROWED_POOL, 0);
        word(&mut mem, l::OVERFLOW_POOL, 0);
        // The return slot is live input to both calls. Quit inherits it from init.
        word(&mut mem, STACK, EXIT);

        let mut lifted = mem.clone();
        let after = run_cpu(&mut code, &mut lifted, 0x146a20, fpu(seed));
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        let mut expected = mem.clone();
        let flat = Flat(&mem);
        let mut j = Journal::new(&flat);
        havok_mem::init(&mut j).unwrap_or_else(|| panic!("seed {seed}: init declined"));
        for (a, v) in j.finish() {
            word(&mut expected, a, v);
        }
        clear_dead_stack([&mut lifted, &mut expected]);
        assert_eq!(first_difference(&lifted, &expected), None, "seed {seed}: init, first different byte");

        if heap_at == 0 {
            // No directory pool: quit would call through null.
            continue;
        }

        // Quit from the built pools: alone, or with a borrowed pool (its
        // object a directory pool with the lent byte set), or with an
        // overflow pool the model leaves to the guest.
        let mut state = expected.clone();
        match seed % 3 {
            1 => {
                word(&mut state, BORROWED, l::DIRECTORY_VTABLE);
                word(&mut state, l::BORROWED_POOL, BORROWED);
                word(&mut state, l::BORROWED_LENT, 0x5a5a_5a01);
                borrowed += 1;
            }
            2 => word(&mut state, l::OVERFLOW_POOL, BORROWED),
            _ => {}
        }
        let flat = Flat(&state);
        let mut j = Journal::new(&flat);
        let Some(()) = havok_mem::quit(&mut j) else {
            assert_eq!(seed % 3, 2, "seed {seed}: quit declined");
            declined += 1;
            continue;
        };
        let mut want = state.clone();
        for (a, v) in j.finish() {
            word(&mut want, a, v);
        }
        let mut lifted = state.clone();
        let after = run_cpu(&mut code, &mut lifted, 0x146ac0, fpu(seed));
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444));
        clear_dead_stack([&mut lifted, &mut want]);
        assert_eq!(first_difference(&lifted, &want), None, "seed {seed}: quit, first different byte");
        quits += 1;
    }
    assert!(quits > 0 && borrowed > 0 && declined > 0, "{quits} quits, {borrowed} with a borrowed pool, {declined} declined");
}
// ---- the level body `0x001c2910` (lane T8) ----------------------------------
// (docs/engine/engine/world-teardown.md, "Physics rebuild"; `engine::havok_level_body`)

use engine::havok_level_body::{self as level, Callee as LbCallee, LevelBody, LevelNext};

const LB_BASE: u32 = 0x0074_0000;
const LB_ALLOCATOR: u32 = LB_BASE;
const LB_ALLOC_TABLE: u32 = LB_BASE + 0x100;
const LB_BSP: u32 = LB_BASE + 0x200;
const LB_POOL: u32 = LB_BASE + 0x400;
const LB_POOL_DATA: u32 = LB_BASE + 0x500;
const LB_POOL_BITS: u32 = LB_BASE + 0x700;
const LB_RECORDS_HEADER: u32 = LB_BASE + 0x720;
const LB_RECORDS: u32 = LB_BASE + 0x800;
const LB_OBJECTS: u32 = LB_BASE + 0xc00;
const LB_TABLE: u32 = LB_BASE + 0x2000;
const LB_HEAP: u32 = LB_BASE + 0x4000;
/// The stubs: the allocator's two virtuals, the four hooks, the four destructors.
const LB_ALLOC: u32 = LB_BASE + 0xff00;
const LB_FREE: u32 = LB_BASE + 0xff10;
const LB_HOOKS: u32 = LB_BASE + 0xff20;
const LB_DTORS: u32 = LB_BASE + 0xff60;

/// One call as both sides log it: the registers the callee reads (stack addresses folded
/// to one value), its stack arguments and the words it will see through them.
#[derive(Debug, PartialEq, Eq)]
struct LbCall {
    callee: u8,
    target: u32,
    ecx: u32,
    eax: u32,
    esi: u32,
    args: Vec<u32>,
    seen: Vec<u32>,
}

fn lb_args(callee: LbCallee) -> u32 {
    match callee {
        LbCallee::Free | LbCallee::Strcpy => 3,
        LbCallee::Alloc | LbCallee::Hook | LbCallee::ShapeCtor => 2,
        LbCallee::Release | LbCallee::Dtor | LbCallee::BodyCtor | LbCallee::Motion | LbCallee::Accept => 1,
        LbCallee::ShapeSet | LbCallee::RecordInit => 0,
    }
}

fn lb_log(callee: LbCallee, target: u32, ecx: u32, eax: u32, esi: u32, args: &[u32], bytes: &[u8]) -> LbCall {
    let uses_ecx = matches!(callee, LbCallee::Alloc | LbCallee::Free | LbCallee::Dtor | LbCallee::ShapeCtor | LbCallee::RecordInit | LbCallee::BodyCtor);
    let uses_eax = matches!(callee, LbCallee::ShapeSet | LbCallee::Accept);
    let uses_esi = matches!(callee, LbCallee::Motion);
    let word = |at: u32| sh_norm(sh_word(bytes, at));
    let half = |at: u32| u32::from(u16::from_le_bytes([bytes[at as usize], bytes[at as usize + 1]]));
    let seen = match callee {
        // The record the body is built from: its first word, shape, array, capacity and the byte set last.
        LbCallee::BodyCtor => {
            let s = args[0];
            vec![word(s), word(s + 4), word(s + 0xc), word(s + 0x14), u32::from(bytes[(s + 0xb4) as usize])]
        }
        LbCallee::Release | LbCallee::Dtor => vec![half(args[0] + 6)],
        _ => Vec::new(),
    };
    LbCall {
        callee: callee as u8,
        target,
        ecx: if uses_ecx { sh_norm(ecx) } else { 0 },
        eax: if uses_eax { sh_norm(eax) } else { 0 },
        esi: if uses_esi { esi } else { 0 },
        args: args.iter().map(|&a| sh_norm(a)).collect(),
        seen,
    }
}

/// What the stubs answer, drawn once per case.
#[derive(Clone)]
struct LbScript {
    accept: std::collections::VecDeque<bool>,
    release: std::collections::VecDeque<bool>,
    capacity: std::collections::VecDeque<u32>,
}

fn lb_put(bytes: &mut [u8], at: u32, v: &[u8]) {
    bytes[at as usize..at as usize + v.len()].copy_from_slice(v);
}

impl LbScript {
    fn new(r: &mut Rng) -> Self {
        LbScript {
            accept: (0..64).map(|_| r.below(4) != 0).collect(),
            release: (0..16).map(|_| r.below(2) == 0).collect(),
            capacity: (0..4).map(|_| [0u32, 4, 0x8000_0004, 0xffff_ffff, 0x10][r.below(5) as usize]).collect(),
        }
    }

    /// The stub's effect on `bytes`; the value is `eax`.
    fn reply(&mut self, callee: LbCallee, ecx: u32, eax: u32, args: &[u32], bytes: &mut [u8]) -> u32 {
        match callee {
            LbCallee::Alloc => {
                let at = sh_word(bytes, LB_ALLOCATOR + 0x10);
                lb_put(bytes, LB_ALLOCATOR + 0x10, &(at + ((args[0] + 15) & !15)).to_le_bytes());
                at
            }
            LbCallee::Strcpy => {
                let (dst, src) = (args[0] as usize, args[1] as usize);
                let mut ended = false;
                for i in 0..args[2] as usize {
                    let b = if ended { 0 } else { bytes[src + i] };
                    ended |= b == 0;
                    bytes[dst + i] = b;
                }
                args[0]
            }
            LbCallee::Release => 0x5a00 | u32::from(self.release.pop_front().unwrap_or(false)),
            LbCallee::ShapeSet => {
                lb_put(bytes, eax + 6, &1u16.to_le_bytes());
                lb_put(bytes, eax, &0x0045_60f8u32.to_le_bytes());
                lb_put(bytes, eax + 8, &0u32.to_le_bytes());
                eax
            }
            LbCallee::ShapeCtor => {
                lb_put(bytes, ecx + 6, &1u16.to_le_bytes());
                lb_put(bytes, ecx + 8, &0u32.to_le_bytes());
                ecx
            }
            LbCallee::RecordInit => {
                let at = sh_word(bytes, LB_ALLOCATOR + 0x10);
                lb_put(bytes, LB_ALLOCATOR + 0x10, &(at + 0x40).to_le_bytes());
                lb_put(bytes, ecx + 0xc, &at.to_le_bytes());
                lb_put(bytes, ecx + 0x14, &self.capacity.pop_front().unwrap_or(0).to_le_bytes());
                lb_put(bytes, ecx + 0xb4, &[1]);
                ecx
            }
            LbCallee::BodyCtor => ecx,
            LbCallee::Accept => 0x7700 | u32::from(self.accept.pop_front().unwrap_or(false)),
            LbCallee::Free | LbCallee::Hook | LbCallee::Dtor | LbCallee::Motion => 0xdead_beef,
        }
    }
}

/// The pool, records, BSP header, allocator, flags and profiler of one case.
fn lb_world(r: &mut Rng, mem: &mut FlatMemory) {
    word(mem, 0x0048_0118, LB_ALLOCATOR);
    word(mem, LB_ALLOCATOR, LB_ALLOC_TABLE);
    word(mem, LB_ALLOCATOR + 0x10, LB_HEAP);
    word(mem, LB_ALLOC_TABLE + 0x10, LB_ALLOC);
    word(mem, LB_ALLOC_TABLE + 0x14, LB_FREE);
    // The destructors the drops reach: slot 0 of the collection's, the holder's, the wrapper's and the shape set's tables.
    for (k, vtable) in [0x0045_5598u32, 0x0045_5540, 0x0045_6160, 0x0045_60f8].into_iter().enumerate() {
        word(mem, vtable, LB_DTORS + 0x10 * k as u32);
    }
    word(mem, 0x004e_0348, LB_BSP);
    word(mem, LB_BSP + 0x1e4, r.below(8));
    word(mem, LB_BSP + 0x204, [0u32, 1, 3, 0xffff_fff0][r.below(4) as usize]);
    word(mem, LB_BSP + 0x208, r.u32());
    // The object pool: up to 20 entries, many qualifying.
    word(mem, 0x004e_0300, LB_POOL);
    word(mem, LB_POOL + 0x24, 12);
    word(mem, LB_POOL + 0x38, r.below(21));
    word(mem, LB_POOL + 0x44, LB_POOL_DATA);
    word(mem, LB_POOL + 0x48, LB_POOL_BITS);
    word(mem, LB_POOL_BITS, r.u32() | r.u32());
    for i in 0..20u32 {
        let entry = LB_POOL_DATA + 12 * i;
        let class = [6u8, 6, 6, 6, 5, 0, 38][r.below(7) as usize];
        let flags = if r.below(4) == 0 { 0x10 | r.below(16) as u8 } else { r.below(16) as u8 };
        let tag = [0xffffu16, 0, 1, 2][r.below(4) as usize];
        assert!(mem.load(entry, &(r.below(0x10000) as u16).to_le_bytes()));
        assert!(mem.load(entry + 2, &[flags, class]));
        assert!(mem.load(entry + 4, &tag.to_le_bytes()));
        word(mem, entry + 8, LB_OBJECTS + 0x40 * r.below(16));
    }
    for k in 0..16u32 {
        let slot = if r.below(5) == 0 { 0xffffu16 } else { r.below(8) as u16 };
        assert!(mem.load(LB_OBJECTS + 0x40 * k + 0x1a, &slot.to_le_bytes()));
    }
    word(mem, 0x004e_0350, LB_RECORDS_HEADER);
    word(mem, LB_RECORDS_HEADER + 0x54, LB_RECORDS);
    for k in 0..8u32 {
        assert!(mem.load(LB_RECORDS + 0x5c * k + 0x58, &(r.below(40) as u16).to_le_bytes()));
    }
    // The table starts as junk, so the clear is seen.
    word(mem, 0x0051_e9cc, LB_TABLE);
    mem.bytes[LB_TABLE as usize..(LB_TABLE + 0x1f40) as usize].fill(0x5a);
    assert!(mem.load(0x0047_f05a, &[(r.below(4) == 0) as u8]));
    assert!(mem.load(0x0047_f06d, &[r.below(2) as u8]));
    // The profiler: open or not, disabled or not, with or without each hook.
    assert!(mem.load(0x004f_5618, &[(r.below(4) == 0) as u8]));
    assert!(mem.load(0x004f_5619, &[r.below(2) as u8]));
    for (k, at) in [0x004f_5608u32, 0x004f_5610, 0x004f_55f8, 0x004f_5600].into_iter().enumerate() {
        word(mem, at, if r.below(2) == 0 { 0 } else { LB_HOOKS + 0x10 * k as u32 });
    }
    word(mem, 0x004f_5614, r.u32());
    word(mem, 0x004f_5604, r.u32());
}

/// Every address the lifted run stops at: the fixed callees, the table's two virtuals, the hooks and the destructors.
fn lb_stubs() -> Vec<(u32, LbCallee)> {
    let mut stubs = vec![
        (LB_ALLOC, LbCallee::Alloc),
        (LB_FREE, LbCallee::Free),
        (0x0032_03e0, LbCallee::Strcpy),
        (0x0027_9740, LbCallee::Release),
        (0x001e_ed40, LbCallee::ShapeSet),
        (0x002d_f760, LbCallee::ShapeCtor),
        (0x0031_1340, LbCallee::RecordInit),
        (0x0031_1ba0, LbCallee::BodyCtor),
        (0x001c_f2b0, LbCallee::Motion),
        (0x000d_5910, LbCallee::Accept),
    ];
    stubs.extend((0..4).map(|k| (LB_HOOKS + 0x10 * k, LbCallee::Hook)));
    stubs.extend((0..4).map(|k| (LB_DTORS + 0x10 * k, LbCallee::Dtor)));
    stubs
}

fn lb_lifted(code: &mut lifted::Original, mem: &mut FlatMemory, mut script: LbScript) -> Vec<LbCall> {
    word(mem, STACK, EXIT);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: level::ENTRY, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    let stubs = lb_stubs();
    let mut log = Vec::new();
    loop {
        let stop = |c: &Cpu| c.eip == EXIT || stubs.iter().any(|s| s.0 == c.eip);
        lifted::code::run_until(code, &mut cpu, mem, 5_000_000, stop).unwrap_or_else(|e| panic!("the lifted level body: {e}"));
        if cpu.eip == EXIT {
            return log;
        }
        let &(target, callee) = stubs.iter().find(|s| s.0 == cpu.eip).unwrap();
        let sp = cpu.gpr[4];
        let args: Vec<u32> = (0..lb_args(callee)).map(|i| sh_word(&mem.bytes, sp + 4 + 4 * i)).collect();
        let (eax, ecx, esi) = (cpu.gpr[0], cpu.gpr[1], cpu.gpr[6]);
        log.push(lb_log(callee, target, ecx, eax, esi, &args, &mem.bytes));
        cpu.gpr[0] = script.reply(callee, ecx, eax, &args, &mut mem.bytes);
        cpu.eip = sh_word(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + callee.pop();
    }
}

fn lb_model(bytes: Vec<u8>, mut script: LbScript) -> (Vec<LbCall>, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let (mut body, mut eax, mut log) = (LevelBody::new(SH_BLOCK), 0, Vec::new());
    loop {
        match body.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's level body: {f:?}")) {
            LevelNext::Done => return (log, port.bytes),
            LevelNext::Call(call) => {
                log.push(lb_log(call.callee, call.target, call.ecx, call.eax, call.esi, &call.args, &port.bytes));
                eax = script.reply(call.callee, call.ecx, call.eax, &call.args, &mut port.bytes);
            }
        }
    }
}

/// The level body on seeded worlds: the lifted `0x1c2910` (with `0x1e95d0`, `0x1e9650`,
/// `0x1edc10`, `0x1c3b70` and `0x1c3b20` running for real, the shape constructors, the
/// body's, the profiler's copy and hooks, the allocator and the destructors stubbed) and the
/// model make the same calls in the same order and leave the same RAM outside the dead stack.
#[test]
fn havok_level_body_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for entry in [level::ENTRY, 0x001c_3b70, 0x001c_3b20, 0x001e_dc10, 0x001e_95d0, 0x001e_9650] {
        code.prime(entry);
    }
    let (mut accepted, mut filled, mut freed, mut dropped, mut hooked, mut shaped) = (0, 0, 0, 0, 0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x001c_2910_0000 + seed);
        let mut mem = base.clone();
        lb_world(&mut r, &mut mem);
        let script = LbScript::new(&mut r);
        let why = format!("seed {seed}");

        let (model_log, model_bytes) = lb_model(mem.bytes.clone(), script.clone());
        let lifted_log = lb_lifted(&mut code, &mut mem, script);
        assert_eq!(model_log, lifted_log, "{why}: the calls, in order");
        assert_live_ram(&mem.bytes, &model_bytes, &why);

        let count = |callee: LbCallee| lifted_log.iter().filter(|c| c.callee == callee as u8).count();
        accepted += count(LbCallee::Accept);
        freed += count(LbCallee::Free);
        dropped += count(LbCallee::Dtor);
        hooked += count(LbCallee::Hook);
        shaped += count(LbCallee::ShapeCtor);
        filled += (0..2000u32).filter(|k| !matches!(sh_word(&mem.bytes, LB_TABLE + 4 * k), u32::MAX | 0x5a5a_5a5a)).count();
        assert_eq!(count(LbCallee::Strcpy), 1, "{why}: the section name is copied once");
    }
    assert!(accepted > 128 && filled > 128 && freed > 64, "{accepted} accepts, {filled} table entries, {freed} frees");
    assert!(dropped > 64 && hooked > 128 && shaped > 512, "{dropped} destructors, {hooked} hooks, {shaped} shape constructions");
}

// ---- the world builder `0x001c2d40` (docs/engine/engine/world-teardown.md, lane T7) ----
// (`engine::havok_world_build`)

use engine::havok_world_build::{self as wbuild, Build as WbBuild, Callee as WbCallee, Next as WbNext};

const WB_BASE: u32 = 0x0076_0000;
const WB_ALLOC_OBJECT: u32 = WB_BASE;
const WB_ALLOC_TABLE: u32 = WB_BASE + 0x40;
const WB_SCENE: u32 = WB_BASE + 0x1000;
const WB_RECORD: u32 = WB_BASE + 0x2000;
const WB_LEVEL: u32 = WB_BASE + 0x3000;
const WB_PROPS: u32 = WB_BASE + 0x3100;
const WB_REF_TABLE: u32 = WB_BASE + 0x3200;
const WB_ARRAYS: u32 = WB_BASE + 0x4000;
const WB_HEAP: u32 = WB_BASE + 0x8000;
/// The allocator's `vt[+0x10]`, its `vt[+0x14]` and a reference object's destructor: synthetic addresses the harness answers.
const WB_STUB_ALLOC: u32 = 0x0060_0fa0;
const WB_STUB_FREE: u32 = 0x0060_0fa8;
const WB_STUB_DESTROY: u32 = 0x0060_0fb0;

/// Every callee of the builder with a fixed entry.
const WB_FIXED: [WbCallee; 26] = [
    WbCallee::GroupCtor,
    WbCallee::ConfigCtor,
    WbCallee::WorldCtor,
    WbCallee::Reserve,
    WbCallee::Level,
    WbCallee::PropFind,
    WbCallee::PropSet,
    WbCallee::ListenerAttach,
    WbCallee::Stepper,
    WbCallee::Plain,
    WbCallee::Notify,
    WbCallee::GroupFlags,
    WbCallee::Register,
    WbCallee::Bind,
    WbCallee::Unref,
    WbCallee::Debug,
    WbCallee::GroupDebug,
    WbCallee::New,
    WbCallee::Head,
    WbCallee::Flag,
    WbCallee::Attach,
    WbCallee::ShapeCfg,
    WbCallee::ShapeNew,
    WbCallee::ShapeBind,
    WbCallee::ShapeAdd,
    WbCallee::Agent,
];

/// One call as the differential compares it: the callee, the target, `ecx` for a thiscall, the stack
/// arguments (a byte argument as its byte) and the bytes of the block the call is handed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WbCall {
    callee: WbCallee,
    target: u32,
    ecx: u32,
    args: Vec<u32>,
    snap: Vec<u8>,
}

fn wb_args(callee: WbCallee) -> usize {
    match callee {
        WbCallee::Reserve => 3,
        WbCallee::Unref | WbCallee::Debug | WbCallee::GroupDebug | WbCallee::New | WbCallee::Agent => 1,
        other => (other.pop() / 4) as usize,
    }
}

fn wb_this(callee: WbCallee) -> bool {
    !matches!(callee, WbCallee::Reserve | WbCallee::Unref | WbCallee::Debug | WbCallee::GroupDebug | WbCallee::New | WbCallee::Agent)
}

/// A byte argument is the byte alone: the rest of its stack word is residue.
fn wb_norm(callee: WbCallee, args: &mut [u32]) {
    match callee {
        WbCallee::Flag | WbCallee::Stepper => args[0] &= 0xff,
        WbCallee::Bind => args[1] &= 0xff,
        _ => {}
    }
}

fn wb_log(callee: WbCallee, target: u32, ecx: u32, mut args: Vec<u32>, bytes: &[u8]) -> WbCall {
    wb_norm(callee, &mut args);
    let ecx = if wb_this(callee) { ecx } else { 0 };
    let snap = match callee {
        // The config occupies the remainder of the local frame. The saved
        // EBP at STACK - 4 and the return address belong to the caller.
        WbCallee::WorldCtor => bytes[args[0] as usize..(STACK - 4) as usize].to_vec(),
        // The box's eight floats, `locals + 0x30` of the shape info at `locals + 0x10`.
        WbCallee::ShapeNew => bytes[args[0] as usize + 0x20..args[0] as usize + 0x40].to_vec(),
        _ => Vec::new(),
    };
    WbCall { callee, target, ecx, args, snap }
}

/// The harness's answers: the same on both sides, from one seed.
#[derive(Clone)]
struct WbScript {
    seed: u64,
    bump: u32,
}

impl WbScript {
    fn pick(&mut self, n: u32) -> u32 {
        let mut r = Rng(self.seed);
        let v = r.below(n);
        self.seed = r.0;
        v
    }

    fn take(&mut self, size: u32) -> u32 {
        let at = self.bump;
        self.bump += (size + 0x3f) & !0x3f;
        at
    }

    fn reply(&mut self, callee: WbCallee, ecx: u32, args: &[u32], bytes: &mut [u8]) -> u32 {
        let put = |bytes: &mut [u8], at: u32, v: u32| bytes[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
        match callee {
            WbCallee::Alloc => self.take(args[0]),
            WbCallee::GroupCtor => {
                let count = 1 + self.pick(2) as u16;
                bytes[ecx as usize + 6..ecx as usize + 8].copy_from_slice(&count.to_le_bytes());
                0
            }
            WbCallee::ConfigCtor => {
                for at in [0x68, 0x6c] {
                    let v = (1 + self.pick(100)) as f32 / 8.0;
                    put(bytes, ecx + at, v.to_bits());
                }
                0
            }
            WbCallee::WorldCtor => {
                put(bytes, ecx + 0xc4, WB_ARRAYS);
                for at in [0x48, 0x54, 0x60, 0x6c] {
                    let cap = [0, 0x1ff, 0x200, 0x400, 0x4ff, 0x500, 0x900, 0x8000_0010][self.pick(8) as usize];
                    put(bytes, WB_ARRAYS + at, cap);
                }
                ecx
            }
            WbCallee::Level => WB_LEVEL,
            WbCallee::ShapeCfg => {
                let data = self.take(0x100);
                put(bytes, ecx + 0xc, data);
                put(bytes, ecx + 0x14, [0, 0x10, 0x8000_0010][self.pick(3) as usize]);
                0
            }
            WbCallee::ShapeNew => self.take(0x100),
            WbCallee::ShapeAdd => {
                let reference = self.take(0x40);
                put(bytes, reference, WB_REF_TABLE);
                let count = 1 + self.pick(2) as u16;
                bytes[reference as usize + 6..reference as usize + 8].copy_from_slice(&count.to_le_bytes());
                reference
            }
            WbCallee::Unref => 0x4321_0000 + self.pick(2),
            WbCallee::New => {
                if self.pick(3) == 0 {
                    0
                } else {
                    self.take(8)
                }
            }
            _ => 0,
        }
    }
}

fn wb_world(r: &mut Rng, mem: &mut FlatMemory) {
    word(mem, 0x0048_0118, WB_ALLOC_OBJECT);
    word(mem, WB_ALLOC_OBJECT, WB_ALLOC_TABLE);
    word(mem, WB_ALLOC_TABLE + 0x10, WB_STUB_ALLOC);
    word(mem, WB_ALLOC_TABLE + 0x14, WB_STUB_FREE);
    word(mem, 0x004e_0348, WB_SCENE);
    for k in 0..6 {
        word(mem, WB_SCENE + 0x1ec + 4 * k, ((r.below(200) as f32) / 8.0 - 10.0).to_bits());
    }
    word(mem, 0x0051_eca8, WB_RECORD);
    for at in [0x0047_f06e, 0x0047_f06f, 0x0047_f07d] {
        assert!(mem.load(at, &[r.below(2) as u8]));
    }
    word(mem, 0x0047_f05c, ((r.below(100) as f32) / 4.0).to_bits());
    word(mem, 0x0047_f074, ((r.below(100) as f32) / 4.0).to_bits());
    word(mem, WB_LEVEL + 0x34, r.below(4));
    word(mem, WB_LEVEL + 0x30, WB_PROPS);
    for k in 0..3 {
        word(mem, WB_PROPS + 8 * k, [0x2001u32, 0x2000, 0x1000, 0x2001][r.below(4) as usize]);
        word(mem, WB_PROPS + 8 * k + 4, r.u32());
    }
    word(mem, WB_REF_TABLE, WB_STUB_DESTROY);
}

/// The lifted entry's stubs: the fixed callees, the groups' functions, the allocator's virtuals and the destructors.
fn wb_stubs(mem: &FlatMemory) -> Vec<(u32, WbCallee)> {
    let mut stubs: Vec<(u32, WbCallee)> = WB_FIXED.iter().filter(|c| wbuild::CALLEES[**c as usize].0 != 0).map(|&c| (wbuild::CALLEES[c as usize].0, c)).collect();
    stubs.extend(wbuild::GROUP_OPS.iter().filter_map(|op| if let wbuild::Op::Agent(t) = op { Some((*t, WbCallee::Agent)) } else { None }));
    // The agent table's own destructor: slot 0 of the table the builder writes.
    let table = mem.read_u32(0x0045_55ec).unwrap();
    stubs.extend([(WB_STUB_ALLOC, WbCallee::Alloc), (WB_STUB_FREE, WbCallee::Free), (WB_STUB_DESTROY, WbCallee::Destroy), (table, WbCallee::Destroy)]);
    stubs
}

fn wb_lifted(code: &mut lifted::Original, mem: &mut FlatMemory, mut script: WbScript, stubs: &[(u32, WbCallee)]) -> Vec<WbCall> {
    word(mem, STACK, EXIT);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: wbuild::ENTRY, mxcsr: 0x1f80, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    let mut log = Vec::new();
    loop {
        let stop = |c: &Cpu| c.eip == EXIT || stubs.iter().any(|s| s.0 == c.eip);
        lifted::code::run_until(code, &mut cpu, mem, 5_000_000, stop).unwrap_or_else(|e| panic!("the lifted world builder: {e}"));
        if cpu.eip == EXIT {
            return log;
        }
        let &(target, callee) = stubs.iter().find(|s| s.0 == cpu.eip).unwrap();
        let sp = cpu.gpr[4];
        let args: Vec<u32> = (0..wb_args(callee) as u32).map(|i| sh_word(&mem.bytes, sp + 4 + 4 * i)).collect();
        let ecx = cpu.gpr[1];
        log.push(wb_log(callee, target, ecx, args.clone(), &mem.bytes));
        let mut args = args;
        wb_norm(callee, &mut args);
        cpu.gpr[0] = script.reply(callee, ecx, &args, &mut mem.bytes);
        cpu.eip = sh_word(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + callee.pop();
    }
}

fn wb_model(bytes: Vec<u8>, mut script: WbScript) -> (Vec<WbCall>, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let (mut build, mut eax, mut log) = (WbBuild::new(STACK), 0, Vec::new());
    loop {
        match build.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's world builder: {f:?}")) {
            WbNext::Done => return (log, port.bytes),
            WbNext::Call(call) => {
                let ecx = call.ecx.unwrap_or(0);
                log.push(wb_log(call.callee, call.target, ecx, call.args.clone(), &port.bytes));
                let mut args = call.args;
                wb_norm(call.callee, &mut args);
                eax = script.reply(call.callee, ecx, &args, &mut port.bytes);
            }
        }
    }
}

/// The builder on seeded worlds: the lifted `0x1c2d40` (with `0x1c3a40` and `0x2784c0` running for real,
/// every constructor, the allocator's virtuals and the destructors stubbed and logged) and the model make
/// the same calls in the same order, hand them the same config and box bytes, and leave the same RAM
/// outside the dead stack.
#[test]
fn havok_world_build_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for entry in [wbuild::ENTRY, wbuild::GROUPS_ENTRY, wbuild::LISTENER_ENTRY] {
        code.prime(entry);
    }
    let stubs = wb_stubs(&base);
    let mut seen = std::collections::BTreeMap::<String, usize>::new();
    for seed in 0..256u64 {
        let mut r = Rng(0x001c_2d40_0000 + seed);
        let mut mem = base.clone();
        wb_world(&mut r, &mut mem);
        let script = WbScript { seed: 0x0027_84c0 + seed, bump: WB_HEAP };
        let why = format!("seed {seed}");

        let (model_log, model_bytes) = wb_model(mem.bytes.clone(), script.clone());
        let lifted_log = wb_lifted(&mut code, &mut mem, script, &stubs);
        assert_eq!(model_log, lifted_log, "{why}: the calls, in order");
        assert_live_ram(&mem.bytes, &model_bytes, &why);
        for call in &lifted_log {
            *seen.entry(format!("{:?}", call.callee)).or_default() += 1;
        }
    }
    for (callee, least) in [("PropFind", 16), ("Destroy", 16), ("Free", 16), ("Notify", 16), ("ListenerAttach", 16), ("Unref", 32), ("Reserve", 64), ("GroupDebug", 16), ("Debug", 16)] {
        let n = seen.get(callee).copied().unwrap_or(0);
        assert!(n >= least, "{callee} called {n} times");
    }
}

// ---- the physics rebuild `0x001c2690` (lane T3) ------------------------------
// (docs/engine/engine/world-teardown.md, "Physics rebuild `0x1c2690`"; `engine::havok_teardown::Rebuild`)

use engine::havok_teardown::{REBUILD_ENTRY, Rebuild as WorldRebuild, RebuildCallee as RwCallee, RebuildStep as RwStep};

const RW_BASE: u32 = 0x0077_0000;
const RW_ACTIVITY_A: u32 = RW_BASE + 0x100;
const RW_ACTIVITY_B: u32 = RW_BASE + 0x200;
const RW_COMPONENTS: u32 = RW_BASE + 0x300;
const RW_POOL_DATA: u32 = RW_BASE + 0x1000;
const RW_POOL_BITS: u32 = RW_BASE + 0x1c00;
const RW_OBJECT_POOL: u32 = RW_BASE + 0x2000;
const RW_OBJECT_DATA: u32 = RW_BASE + 0x2100;
const RW_OBJECTS: u32 = RW_BASE + 0x2400;
const RW_BODY: u32 = RW_BASE + 0x2800;
const RW_PROPERTIES: u32 = RW_BASE + 0x2900;
const RW_ARRAY: u32 = RW_BASE + 0x2a00;
const RW_SHAPE: u32 = RW_BASE + 0x2b00;
const RW_WORLD: u32 = RW_BASE + 0x2c00;
const RW_TIME: u32 = RW_BASE + 0x2d00;
const RW_BLOCKS: u32 = RW_BASE + 0x3000;
const RW_BORROWED: u32 = RW_BASE + 0x6000;
const RW_HEAP_DATA: u32 = RW_BASE + 0x7000;

/// The rebuild's own callees: entry, stack arguments, bytes the callee pops. (The bracket's
/// `0xbaeb0` and `0x278f00` are `BR_STUBS`; the level body, the world builder and the deactivation
/// pass are stubbed whole: their differentials are their own.)
const RW_STUBS: [(u32, u32, u32); 10] = [
    (0x002d_8780, 0, 0),
    (0x0032_02bb, 1, 0),
    (0x0027_7840, 0, 0),
    (0x001c_51c0, 0, 0),
    (0x0030_f2d0, 1, 4),
    (0x0030_bc90, 0, 0),
    (0x001c_35f0, 1, 4),
    (0x001c_2910, 0, 0),
    (0x001c_2d40, 0, 0),
    (0x001c_50c0, 0, 0),
];

/// What the stubs answer: the iterator's objects and the allocator's two blocks.
#[derive(Clone)]
struct RebuildScript {
    bracket: BracketScript,
    blocks: std::collections::VecDeque<u32>,
}

impl RebuildScript {
    fn new(r: &mut Rng) -> Self {
        let blocks = [RW_BLOCKS, RW_BLOCKS + 0x100].into_iter().map(|b| if r.below(4) == 0 { 0 } else { b }).collect();
        RebuildScript { bracket: BracketScript::new(r), blocks }
    }

    /// `eax` for `0x3202bb`.
    fn block(&mut self) -> u32 {
        self.blocks.pop_front().unwrap_or(0)
    }
}

/// What a rebuild callee reads, as both sides log it.
fn rw_log(target: u32, regs: [u32; 5], a0: u32, bytes: &[u8], mxcsr: u32) -> ShellCall {
    let [eax, ecx, _, _, edi] = regs;
    if matches!(target, 0x000b_aeb0 | 0x0027_8f00) {
        return br_log(target, regs, a0, bytes, mxcsr);
    }
    let mut call = ShellCall { target, ecx: 0, edi: 0, esi: 0, edx: 0, eax: 0, a0: 0, a1: 0, a2: 0, mxcsr };
    match target {
        0x0032_02bb | 0x001c_35f0 => call.a0 = a0,
        0x0027_7840 => call.eax = eax,
        0x001c_51c0 => call.edi = edi,
        0x0030_f2d0 => (call.ecx, call.a0) = (ecx, a0),
        0x0030_bc90 => call.ecx = ecx,
        _ => {}
    }
    call
}

/// A datum pool header at `at` over `data` and `bits`: a capacity, the valid byte and the flag
/// byte (the debug fill sometimes), a name of none, one or two characters, and garbage storage.
fn rw_pool(r: &mut Rng, mem: &mut FlatMemory, at: u32, data: u32, bits: u32) {
    let max = 1 + r.below(8);
    word(mem, at + 0x20, max);
    word(mem, at + 0x24, 16);
    assert!(mem.load(at + 0x29, &[r.below(2) as u8]));
    assert!(mem.load(at + 0x2a, &[(r.below(2) as u8) << 3]));
    word(mem, at + 0x44, data);
    word(mem, at + 0x48, bits);
    let name: [u8; 4] = [[0; 4], [b'a', 0, 0, 0], [b'o', b'b', 0, 0]][r.below(3) as usize];
    assert!(mem.load(at, &name));
    random_bytes(r, mem, data, 16 * max);
    random_bytes(r, mem, bits, 4 * max.div_ceil(32));
}

/// The world the rebuild leaves behind: a heap whose words the memory system's init writes, the
/// three pools, the object pool, the level body with its property list and listener array.
fn rw_world(r: &mut Rng, mem: &mut FlatMemory) {
    use sim_havok::{heap, layout as l};
    const POOLS: u32 = 0x0030_0000;
    random_bytes(r, mem, POOLS, 0x0010_5440);
    random_bytes(r, mem, l::MEM_FLAG, 0x40);
    // Inside the pressure loop the byte is 1 and the nested check returns at once; clear, the check
    // runs its level read, which finds no pool at 0 (a borrowed pool would make it level 3).
    let active = r.below(2);
    assert!(mem.load(0x0047_f05b, &[active as u8]));
    word(mem, heap::BASE_GLOBAL, POOLS);
    word(mem, l::OVERFLOW_POOL, 0);
    word(mem, 0x0047_9898, 0);
    word(mem, l::BORROWED_POOL, if active == 1 && r.below(2) == 0 { RW_BORROWED } else { 0 });
    assert!(mem.load(0x0051_0c58, &[r.below(2) as u8]));
    word(mem, 0x0051_0c44, RW_HEAP_DATA + r.below(16));
    word(mem, 0x0046_1df0, 0x002d_8780);
    for at in [0x0047_f04c, 0x0047_f054, 0x0051_eca8, 0x0051_ecac, 0x0050_2138, 0x0050_21c0, 0x0050_21c4, 0x0050_21c8] {
        word(mem, at, r.u32());
    }
    // The pools.
    for (k, (slot, at)) in [(0x0051_ebfc, RW_ACTIVITY_A), (0x0051_ec00, RW_ACTIVITY_B), (0x0051_e9b8, RW_COMPONENTS)].into_iter().enumerate() {
        word(mem, slot, at);
        rw_pool(r, mem, at, RW_POOL_DATA + 0x400 * k as u32, RW_POOL_BITS + 0x40 * k as u32);
    }
    // The objects the iterator hands out, each with a body handle or none.
    word(mem, 0x004e_0300, RW_OBJECT_POOL);
    word(mem, RW_OBJECT_POOL + 0x44, RW_OBJECT_DATA);
    for i in 0..4 {
        let object = RW_OBJECTS + 0x100 * i;
        word(mem, RW_OBJECT_DATA + 12 * i + 8, object);
        word(mem, object + 0xb4, if r.below(2) == 0 { u32::MAX } else { r.below(0x1000) });
    }
    // The level body: the world count around the limit of `0x1c39c0`, a property list that
    // sometimes carries the key `0x2001`, and a listener array with room.
    word(mem, 0x0047_f048, RW_BODY);
    word(mem, 0x0047_f050, [0x34c, 0x34e, 0x350, 0x351, 0x352, 0x353][r.below(6) as usize]);
    let count = [0, 1, 2, 3, u32::MAX][r.below(5) as usize];
    word(mem, RW_BODY + 0x34, count);
    word(mem, RW_BODY + 0x30, RW_PROPERTIES);
    for i in 0..3 {
        word(mem, RW_PROPERTIES + 8 * i, if r.below(3) == 0 { 0x2001 } else { 0x2000 + r.below(4) });
        word(mem, RW_PROPERTIES + 8 * i + 4, r.u32());
    }
    let listeners = r.below(4);
    word(mem, RW_BODY + 0x60, RW_ARRAY);
    word(mem, RW_BODY + 0x64, listeners);
    word(mem, RW_BODY + 0x68, (listeners + 1 + r.below(3)) | (r.below(2) << 31));
    random_bytes(r, mem, RW_ARRAY, 32);
    word(mem, RW_BODY + 0x44, RW_SHAPE);
    word(mem, RW_SHAPE + 0x40, r.below(2));
    word(mem, 0x0051_e9a4, RW_WORLD);
    word(mem, 0x0051_0c54, RW_TIME);
    word(mem, RW_TIME + 8, r.u32());
}

/// The lifted `0x1c2690`: every callee below it stubbed and logged; the pools' clears, the memory
/// system's init, the heap pool, the body's entry, the listener append, the object sweep and the
/// pressure check run lifted.
fn rw_lifted(code: &mut lifted::Original, mem: &mut FlatMemory, mut script: RebuildScript, mxcsr: u32) -> Vec<ShellCall> {
    word(mem, STACK, EXIT);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: REBUILD_ENTRY, ..Cpu::default() };
    cpu.mxcsr = mxcsr;
    cpu.x87.control = 0x027f;
    let mut log = Vec::new();
    let stubs = |eip: u32| RW_STUBS.iter().chain(BR_STUBS.iter()).find(|s| s.0 == eip).copied();
    loop {
        lifted::code::run_until(code, &mut cpu, mem, 5_000_000, |c: &Cpu| c.eip == EXIT || stubs(c.eip).is_some()).unwrap_or_else(|e| panic!("the lifted rebuild: {e}"));
        if cpu.eip == EXIT {
            return log;
        }
        let sp = cpu.gpr[4];
        let (target, count, pop) = stubs(cpu.eip).unwrap();
        let a0 = if count > 0 { sh_word(&mem.bytes, sp + 4) } else { 0 };
        let regs = [cpu.gpr[0], cpu.gpr[1], cpu.gpr[2], cpu.gpr[6], cpu.gpr[7]];
        log.push(rw_log(target, regs, a0, &mem.bytes, cpu.mxcsr));
        cpu.gpr[0] = match target {
            0x000b_aeb0 => script.bracket.next(&mut mem.bytes, a0),
            0x0032_02bb => script.block(),
            // The record's constructor hands its block back.
            0x0027_7840 => cpu.gpr[0],
            _ => 0xdead_beef,
        };
        cpu.eip = sh_word(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + pop;
    }
}

/// The model's rebuild (its callout mode: the level body, the builder and the deactivation pass are
/// calls) over a copy of the same memory, answered by the same script.
fn rw_model(bytes: Vec<u8>, mut script: RebuildScript, mxcsr: u32) -> (Vec<ShellCall>, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let (mut model, mut eax, mut log) = (WorldRebuild::with_callouts(STACK), 0, Vec::new());
    loop {
        match model.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's rebuild: {f:?}")) {
            RwStep::Done => return (log, port.bytes),
            RwStep::Call(call) => {
                let a0 = call.args.first().copied().unwrap_or(0);
                let regs = [call.eax.unwrap_or(0), call.ecx.unwrap_or(0), 0, 0, call.edi.unwrap_or(0)];
                log.push(rw_log(call.target, regs, a0, &port.bytes, mxcsr));
                eax = match call.callee {
                    RwCallee::Next => script.bracket.next(&mut port.bytes, a0),
                    RwCallee::Alloc => script.block(),
                    RwCallee::Record => call.eax.unwrap_or(0),
                    RwCallee::Evict | RwCallee::Teardown | RwCallee::Rebuild => unreachable!("the pressure check is nested or finds no pressure"),
                    _ => 0xdead_beef,
                };
            }
            other => unreachable!("the callout mode asks for no inline machine's step: {other:?}"),
        }
    }
}

/// The rebuild on seeded worlds: the lifted `0x1c2690` (its callees stubbed, the helpers lifted)
/// and the model make the same calls in the same order with the same registers, and leave the same
/// RAM outside the dead stack. The level body, the world builder and the deactivation pass are
/// stubbed whole on both sides (`havok_level_body_matches_lifted`, `havok_world_build_matches_lifted`
/// and `havok_rebuild_matches_lifted` prove them); the listener array has room, so its regrowth
/// (`havok_split_matches_lifted`) is not run.
#[test]
fn havok_world_rebuild_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    prime_pressure(&mut code);
    for entry in [REBUILD_ENTRY, 0x0014_6a20, 0x0022_c3e0, 0x0016_b7a0, 0x0032_03e0, 0x001c_39c0, 0x0030_be40, 0x001c_2a10] {
        code.prime(entry);
    }
    let (mut shrunk, mut objects, mut records, mut checked, mut pooled) = (0, 0, 0, 0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x001c_2690_0000 + seed);
        let mut mem = base.clone();
        rw_world(&mut r, &mut mem);
        let script = RebuildScript::new(&mut r);
        let mxcsr = 0x1f80;
        let why = format!("seed {seed}");
        let active = mem.bytes[0x0047_f05b as usize];
        let borrowed = sh_word(&mem.bytes, sim_havok::layout::BORROWED_POOL);

        let (model_log, model_bytes) = rw_model(mem.bytes.clone(), script.clone(), mxcsr);
        let lifted_log = rw_lifted(&mut code, &mut mem, script, mxcsr);
        assert_eq!(model_log, lifted_log, "{why}: the calls, in order");
        assert_live_ram(&mem.bytes, &model_bytes, &why);

        shrunk += lifted_log.iter().filter(|c| c.target == 0x001c_51c0).count();
        objects += lifted_log.iter().filter(|c| c.target == 0x001c_35f0).count();
        records += lifted_log.iter().filter(|c| c.target == 0x0027_7840).count();
        checked += usize::from(active == 0);
        pooled += usize::from(borrowed == 0);
    }
    assert!(shrunk > 64 && objects > 32 && records > 128 && checked > 128 && pooled > 128, "{shrunk} shrinks, {objects} objects, {records} step records, {checked} nested checks, {pooled} heap pools");
}

// ---- the pressure eviction `0x001c4040` (docs/engine/engine/world-teardown.md, lane T5) ----
// (`engine::havok_evict`)

use engine::havok_evict::{self as evict, Callee as EvCallee, Evict, Step as EvNext};

const EV_BASE: u32 = 0x007e_0000;
const EV_WORLD: u32 = EV_BASE;
const EV_ISLANDS: u32 = EV_BASE + 0x100;
const EV_ENTITIES: u32 = EV_BASE + 0x1000;
const EV_PROPS: u32 = EV_BASE + 0x2000;
const EV_COMPONENTS: u32 = EV_BASE + 0x3000;
const EV_OBJECT_POOL: u32 = EV_BASE + 0x3800;
const EV_OBJECTS: u32 = EV_BASE + 0x4000;
const EV_GLOBALS: u32 = EV_BASE + 0x5000;
const EV_TAG: u32 = EV_BASE + 0x5100;
const EV_EFFECT: u32 = EV_BASE + 0x5200;
const EV_ARRAYS: u32 = EV_BASE + 0x5300;

/// `(entry, bytes the callee pops)` of each [`EvCallee`], in its order.
const EV_STUBS: [(u32, u32); 7] = [(0x000a_7670, 0), (0x001c_3770, 8), (0x0017_65e0, 0xc), (0x001d_1260, 0), (0x001c_37f0, 0), (0x0027_8f00, 0), (0x000b_8540, 4)];

/// The eviction's inputs: the round, the last tier, `step`, `recent` and the third stack word.
type EvArgs = (u32, bool, bool, bool, u32);

/// One call as the differential compares it: the registers and stack words the callee reads.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EvCall {
    target: u32,
    eax: u32,
    ecx: u32,
    ebx: u32,
    esi: u32,
    args: Vec<u32>,
}

fn ev_log(callee: EvCallee, target: u32, regs: [u32; 4], stack: &[u32]) -> EvCall {
    let [eax, ecx, ebx, esi] = regs;
    let mut call = EvCall { target, eax: 0, ecx: 0, ebx: 0, esi: 0, args: Vec::new() };
    match callee {
        EvCallee::Exempt | EvCallee::Release => call.eax = eax,
        EvCallee::Strip | EvCallee::Delete => call.args = stack.to_vec(),
        EvCallee::Effect => (call.eax, call.ebx, call.esi, call.args) = (eax, ebx, esi, stack.to_vec()),
        EvCallee::Component => call.ecx = ecx,
        EvCallee::Overflow => {}
    }
    call
}

fn ev_callee(index: usize) -> EvCallee {
    [EvCallee::Exempt, EvCallee::Strip, EvCallee::Effect, EvCallee::Component, EvCallee::Release, EvCallee::Overflow, EvCallee::Delete][index]
}

fn ev_stack_args(callee: EvCallee) -> usize {
    match callee {
        EvCallee::Strip => 2,
        EvCallee::Effect => 3,
        EvCallee::Delete => 1,
        _ => 0,
    }
}

/// What the stubs answer: the exemption test's `al` (only `al` is read), junk in the rest.
struct EvScript(Rng);

impl EvScript {
    fn reply(&mut self, callee: EvCallee) -> u32 {
        if callee == EvCallee::Exempt {
            return (self.0.u32() & 0xffff_ff00) | self.0.below(2);
        }
        0xdead_beef
    }
}

fn ev_world(r: &mut Rng, mem: &mut FlatMemory) {
    word(mem, 0x0051_e9a4, EV_WORLD);
    // The loop that calls the eviction holds the re-entrancy byte, so the nested check returns at once.
    assert!(mem.load(0x0047_f05b, &[1]));
    // The fixed island, and three islands in each array.
    let islands = |k: u32| EV_ISLANDS + 0x100 * k;
    word(mem, EV_WORLD + 0x2c, islands(0));
    for (array, at, first) in [(EV_WORLD + 8, EV_ARRAYS, 1u32), (EV_WORLD + 0x14, EV_ARRAYS + 0x40, 4)] {
        word(mem, array, at);
        word(mem, array + 4, [0u32, 1, 2, 3][r.below(4) as usize]);
        for k in 0..3 {
            word(mem, at + 4 * k, islands(first + k));
        }
    }
    for k in 0..7u32 {
        let island = islands(k);
        word(mem, island + 0x3c, island + 0x80);
        word(mem, island + 0x40, [0u32, 1, 2, 3, 4][r.below(5) as usize]);
        for e in 0..4 {
            word(mem, island + 0x80 + 4 * e, EV_ENTITIES + 0x100 * r.below(8));
        }
    }
    // The entities: island amounts (some equal, some negative) and the property list.
    for e in 0..8u32 {
        let entity = EV_ENTITIES + 0x100 * e;
        word(mem, entity + 0x8c, (r.below(6) as i32 - 2) as u32);
        let props = EV_PROPS + 0x40 * e;
        word(mem, entity + 0x30, props);
        word(mem, entity + 0x34, [0u32, 1, 2, 3][r.below(4) as usize]);
        for k in 0..3 {
            word(mem, props + 8 * k, [0x2001u32, 0x2001, 0x2001, 0x1000, 0x2000][r.below(5) as usize]);
            word(mem, props + 8 * k + 4, if r.below(6) == 0 { u32::MAX } else { (r.below(0x100) << 16) | r.below(8) });
        }
    }
    // The components and the objects they name.
    word(mem, 0x0051_e9b8, EV_COMPONENTS);
    word(mem, EV_COMPONENTS + 0x44, EV_COMPONENTS + 0x100);
    word(mem, 0x004e_0300, EV_OBJECT_POOL);
    word(mem, EV_OBJECT_POOL + 0x44, EV_OBJECT_POOL + 0x100);
    for k in 0..8u32 {
        word(mem, EV_COMPONENTS + 0x100 + 0xa0 * k + 8, (r.below(0x100) << 16) | r.below(6));
        let slot = EV_OBJECT_POOL + 0x100 + 12 * k;
        let data = EV_OBJECTS + 0x200 * k;
        assert!(mem.load(slot + 2, &[r.below(256) as u8]));
        assert!(mem.load(slot + 3, &[[0u8, 1, 2, 5, 11, 11, 33, 43, 255][r.below(9) as usize]]));
        word(mem, slot + 8, data);
        word(mem, data + 4, (r.u32() & !(1 << 14)) | ((r.below(3) / 2) << 14));
        word(mem, data + 0xb4, if r.below(3) == 0 { u32::MAX } else { (r.below(0x100) << 16) | r.below(8) });
        word(mem, data + 0xd4, if r.below(3) == 0 { u32::MAX } else { r.u32() });
        word(mem, data + 0x13c, if r.below(2) == 0 { u32::MAX } else { r.u32() });
        assert!(mem.load(data + 0xc0, &[r.below(256) as u8]));
    }
    // The globals: the mode byte (4 keeps the datum), the tag's effect and its context word.
    word(mem, 0x004e_6948, EV_GLOBALS);
    assert!(mem.load(EV_GLOBALS + 0xc, &[[4u8, 4, 0, 1][r.below(4) as usize]]));
    word(mem, 0x004e_034c, EV_TAG);
    word(mem, EV_TAG + 0xb4, EV_EFFECT);
    word(mem, EV_EFFECT + 4, if r.below(3) == 0 { u32::MAX } else { r.u32() });
    word(mem, 0x0046_87b0, r.u32());
}

fn ev_lifted(code: &mut lifted::Original, mem: &mut FlatMemory, mut script: EvScript, args: EvArgs) -> (Vec<EvCall>, bool) {
    let (round, last, step, recent, third) = args;
    word(mem, STACK, EXIT);
    word(mem, STACK + 4, u32::from(step) | 0x5500);
    word(mem, STACK + 8, u32::from(recent) | 0x6600);
    word(mem, STACK + 12, third);
    let mut cpu = Cpu { gpr: [0x7700_0000 | u32::from(last), round, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: evict::ENTRY, mxcsr: 0x1f80, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    let mut log = Vec::new();
    loop {
        let stop = |c: &Cpu| c.eip == EXIT || EV_STUBS.iter().any(|s| s.0 == c.eip);
        lifted::code::run_until(code, &mut cpu, mem, 5_000_000, stop).unwrap_or_else(|e| panic!("the lifted eviction: {e}"));
        if cpu.eip == EXIT {
            return (log, cpu.gpr[0] & 0xff != 0);
        }
        let index = EV_STUBS.iter().position(|s| s.0 == cpu.eip).unwrap();
        let callee = ev_callee(index);
        let sp = cpu.gpr[4];
        let stack: Vec<u32> = (0..ev_stack_args(callee) as u32).map(|i| sh_word(&mem.bytes, sp + 4 + 4 * i)).collect();
        log.push(ev_log(callee, cpu.eip, [cpu.gpr[0], cpu.gpr[1], cpu.gpr[3], cpu.gpr[6]], &stack));
        cpu.gpr[0] = script.reply(callee);
        cpu.eip = sh_word(&mem.bytes, sp);
        cpu.gpr[4] = sp + 4 + EV_STUBS[index].1;
    }
}

fn ev_model(bytes: Vec<u8>, mut script: EvScript, args: EvArgs) -> (Vec<EvCall>, bool, Vec<u8>) {
    let mut port = guest_layout::FlatMemory { base: 0, bytes };
    let (mut machine, mut eax, mut log) = (Evict::new(args.0, args.1, args.2, args.3, args.4), 0, Vec::new());
    loop {
        match machine.advance(&mut port, eax).unwrap_or_else(|f| panic!("the model's eviction: {f:?}")) {
            EvNext::Done(went) => return (log, went, port.bytes),
            EvNext::Call(call) => {
                log.push(ev_log(call.callee, call.target, [call.eax.unwrap_or(0), call.ecx.unwrap_or(0), call.ebx.unwrap_or(0), call.esi.unwrap_or(0)], call.args()));
                eax = script.reply(call.callee);
            }
        }
    }
}

/// The eviction on seeded worlds: the lifted `0x1c4040` (with its candidate test `0x1c3f30` and the
/// nested pressure check running for real, its seven callees stubbed and logged) and the model make
/// the same calls in the same order, hand them the same registers and arguments, answer the same
/// `al`, and leave the same RAM outside the dead stack.
#[test]
fn havok_evict_matches_lifted() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for entry in [evict::ENTRY, evict::CANDIDATE_ENTRY, 0x0014_6bf0] {
        code.prime(entry);
    }
    let mut seen = std::collections::BTreeMap::<u32, usize>::new();
    let (mut went, mut stayed) = (0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x001c_4040_0000 + seed);
        let mut mem = base.clone();
        ev_world(&mut r, &mut mem);
        // Sometimes a `third` that names a component, as the loop's -1 never does.
        let third = if r.below(4) == 0 { (r.below(0x100) << 16) | r.below(8) } else { u32::MAX };
        let args: EvArgs = (r.below(4), r.below(2) == 1, r.below(2) == 1, r.below(2) == 1, third);
        let why = format!("seed {seed}, round {} last {} step {} recent {} third {:#x}", args.0, args.1, args.2, args.3, args.4);

        let (model_log, model_went, model_bytes) = ev_model(mem.bytes.clone(), EvScript(Rng(0x0001_c404 + seed)), args);
        let (lifted_log, lifted_went) = ev_lifted(&mut code, &mut mem, EvScript(Rng(0x0001_c404 + seed)), args);
        assert_eq!(model_log, lifted_log, "{why}: the calls, in order");
        assert_eq!(model_went, lifted_went, "{why}: al");
        assert_live_ram(&mem.bytes, &model_bytes, &why);
        for call in &lifted_log {
            *seen.entry(call.target).or_default() += 1;
        }
        if lifted_went {
            went += 1;
        } else {
            stayed += 1;
        }
    }
    assert!(went >= 32 && stayed >= 32, "{went} evictions, {stayed} without one");
    for (target, least) in [(0x000a_7670, 64), (0x001c_3770, 8), (0x0017_65e0, 16), (0x001d_1260, 16), (0x001c_37f0, 16), (0x000b_8540, 16)] {
        let n = seen.get(&target).copied().unwrap_or(0);
        assert!(n >= least, "{target:#x} called {n} times");
    }
}

// The convex agent's closest-feature path (`sim_havok::convex::process_full`,
// docs/engine/sim-havok/havok-convex.md, "The closest-feature path")
// against the lifted process call: a pair whose bound is spent runs the
// relative transform, the query, the contact, the add-point call and the
// refresh, or caches the axis, or removes the points. The manager's add
// and removal are the harness's stubs, in the lifted run and the model.

const CL_AGENT: u32 = 0x007c_0000;
const CL_A: u32 = 0x007c_1000;
const CL_B: u32 = 0x007c_1100;
const CL_MOTION_A: u32 = 0x007c_2000;
const CL_MOTION_B: u32 = 0x007c_2100;
const CL_INPUT: u32 = 0x007c_3000;
const CL_TOLERANCES: u32 = 0x007c_3100;
const CL_COLLECTOR: u32 = 0x007c_3200;
const CL_ARRAY: u32 = 0x007c_3300;
const CL_DATA: u32 = 0x007c_4000;
const CL_MANAGER: u32 = 0x007c_5000;
const CL_VTABLE: u32 = 0x007c_5100;
const CL_ARGS: [u32; 4] = [CL_A, CL_B, CL_INPUT, CL_COLLECTOR];

fn closest_code(image: &Image) -> lifted::Original {
    let mut code = query_code_all(image);
    for f in [CONVEX, 0x3029d0, 0x302c70, 0x302a10, 0x2da610, 0x302eb0] {
        code.prime(f);
    }
    code
}

/// The manager's stubs, and a collector array that always has room.
struct ClosestStub;

impl PointCalls for ClosestStub {
    fn add(&mut self, j: &mut Journal, manager: u32, args: [u32; 4], esp: u32) -> Result<u32, sim_havok::convex::Fallback> {
        StubManager.add(j, manager, args, esp)
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(), sim_havok::convex::Fallback> {
        manifold::Calls::remove(&mut ManifoldCalls, j, manager, id, esp)
    }
}

impl manifold::Calls for ClosestStub {
    fn reserve(&mut self, j: &mut Journal, a: u32, c: u32, esp: u32) -> Result<(), sim_havok::convex::Fallback> {
        manifold::Calls::reserve(&mut ManifoldCalls, j, a, c, esp)
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(), sim_havok::convex::Fallback> {
        manifold::Calls::remove(&mut ManifoldCalls, j, manager, id, esp)
    }
}

/// One pair of shapes with a spent or nearly spent bound, zero to four
/// manifold points, and the stubs.
fn closest_world(r: &mut Rng, m: &mut FlatMemory, seed: u64) {
    let ids_a = seed_arm_shape(r, m, QUERY_A, seed, seed);
    let ids_b = seed_arm_shape(r, m, QUERY_B, seed / 7, seed);
    for shape in [QUERY_A, QUERY_B] {
        word(m, shape + 0x0c, bits(r, 0.0, 0.3));
    }
    word(m, CL_A, QUERY_A);
    word(m, CL_B, QUERY_B);
    for (collidable, motion) in [(CL_A, CL_MOTION_A), (CL_B, CL_MOTION_B)] {
        word(m, collidable + convex::COLLIDABLE_MOTION, motion);
        let from: [f32; 3] = std::array::from_fn(|_| float(r, -1.0, 1.0));
        put_lanes(m, motion + convex::MOTION_FROM, [from[0], from[1], from[2], float(r, 0.0, 0.2)]);
        let to: [f32; 3] = std::array::from_fn(|i| from[i] + float(r, -0.3, 0.3));
        put_lanes(m, motion + convex::MOTION_TO, [to[0], to[1], to[2], 0.0]);
        for i in 0..4 {
            seed_vector(r, m, motion + manifold::MOTION_TRANSFORM + 16 * i);
        }
    }
    let mut pick = |ids: &[u16], most: usize| -> Vec<u16> {
        let n = 1 + r.below(ids.len().min(most) as u32) as usize;
        let start = r.below(ids.len() as u32) as usize;
        (0..n).map(|k| ids[(start + k) % ids.len()]).collect()
    };
    let cached_a = pick(&ids_a, 3);
    let cached_b = pick(&ids_b, 4 - cached_a.len());
    let mut halves = [0u16; 8];
    for (slot, id) in halves.iter_mut().zip(cached_a.iter().chain(&cached_b)) {
        *slot = *id;
    }
    for i in 0..4 {
        word(m, CL_AGENT + convex::field::FEATURES + 4 * i as u32, u32::from(halves[2 * i]) | u32::from(halves[2 * i + 1]) << 16);
    }
    let (max_a, max_b) = (2 + r.below(3), 2 + r.below(3));
    word(m, CL_AGENT + convex::field::FEATURES + 8, cached_a.len() as u32 | (cached_b.len() as u32) << 8 | max_a << 16 | max_b << 24);
    seed_vector(r, m, CL_AGENT + convex::field::AXIS);
    let bound = [0.0f32, -1.0, 0.001, 0.0][seed as usize % 4];
    word(m, CL_AGENT + convex::field::BOUND, bound.to_bits());
    word(m, CL_AGENT + convex::field::MANAGER, CL_MANAGER);
    let count = if seed % 3 == 0 { 0 } else { r.below(5) };
    word(m, CL_AGENT + convex::field::POINTS, count);
    for i in 0..5 {
        let s = CL_AGENT + convex::field::SLOTS + manifold::slot::BYTES * i;
        seed_vector(r, m, s);
        seed_vector(r, m, s + manifold::slot::POINT_B);
        word(m, s + manifold::slot::ID, 0x3f00_0000 | r.below(0x100));
        seed_vector(r, m, s + manifold::slot::NORMAL);
    }
    word(m, CL_INPUT + manifold::INPUT_KEEP, bits(r, 0.0, 3.0));
    word(m, CL_INPUT + manifold::INPUT_TOLERANCES, CL_TOLERANCES);
    word(m, CL_TOLERANCES, u32::from(seed % 2 == 0));
    word(m, CL_TOLERANCES + manifold::TOLERANCE_MATCH, bits(r, 0.0, 0.5));
    word(m, CL_TOLERANCES + manifold::TOLERANCE_DRIFT, bits(r, 0.0, 2.0));
    word(m, CL_COLLECTOR, CL_ARRAY);
    word(m, CL_ARRAY + manifold::ARRAY_DATA, CL_DATA);
    word(m, CL_ARRAY + manifold::ARRAY_SIZE, r.below(3));
    word(m, CL_ARRAY + manifold::ARRAY_CAPACITY, 64);
    random_bytes(r, m, CL_DATA, manifold::slot::BYTES * 16);
    word(m, CL_MANAGER, CL_VTABLE);
    word(m, CL_VTABLE + 4, ADD_STUB);
    word(m, CL_VTABLE + 8, REMOVE_STUB);
    word(m, ADD_LOG, 0);
    word(m, REMOVE_LOG, 0);
    word(m, ADD_NEXT, 0x5a5a_0000 | r.below(0x8000));
    word(m, MONITOR_HEAD, 0);
    word(m, MONITOR_END, 0);
    for (i, v) in std::iter::once(EXIT).chain(CL_ARGS).enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

/// Seeded pairs over every shape kind with a spent bound: the model's
/// stores and registers equal the lifted process call's outside the dead
/// stack, for each of the paths (add and refresh, axis, removal).
#[test]
fn the_closest_path_matches_the_lifted_process_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = closest_code(image);
    let fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };
    let (mut refreshed, mut cached, mut removed, mut declined) = (0, 0, 0, std::collections::BTreeMap::new());
    for seed in 0..1024u64 {
        let mut r = Rng(0x2eeb_c000 + seed);
        let mut mem = base.clone();
        closest_world(&mut r, &mut mem, seed);
        let why = format!("seed {seed}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let full = convex::Full { agent: CL_AGENT, a: CL_A, b: CL_B, input: CL_INPUT, collector: CL_COLLECTOR, esp: STACK };
        let done = match convex::process_full(&mut j, &full, fpu, &mut ClosestStub) {
            Ok(d) => d,
            Err(f) => {
                *declined.entry(format!("{f:?}")).or_insert(0) += 1;
                continue;
            }
        };
        let mut expected = before.clone();
        apply(&mut expected, j);
        let after = run_this(&mut code, &mut mem, CONVEX, CL_AGENT, &CL_ARGS, fpu);
        assert_eq!((after.eax, after.edx, after.esp), (done.eax, done.edx, STACK + 0x14), "{why}: eax, edx, ret 0x10");
        assert_eq!(after.ecx, 0, "{why}: the monitor head");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}: kept");
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - 0x1_0000) as usize..(STACK + 4 + 0x10) as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        let touched = mem.read_u32(ADD_LOG).unwrap() + mem.read_u32(REMOVE_LOG).unwrap();
        if mem.read_u32(ADD_LOG).unwrap() > 0 {
            refreshed += 1;
        } else if mem.read_u32(CL_AGENT + convex::field::AXIS) != before.read_u32(CL_AGENT + convex::field::AXIS) {
            cached += 1;
        } else if touched > 0 {
            removed += 1;
        }
    }
    assert!(refreshed > 64 && cached > 16, "{refreshed} refreshed, {cached} cached, {removed} removed, declined {declined:?}");
}

/// [`closest_world`] with the pair a level child makes: A a sphere, a box
/// or a convex vertices shape, B a polygon written as a wide structure's
/// type 7 child ([`seed_wide_polygon`], its radius the polygon radius
/// word), the agent's cached features re-seeded from their IDs. Returns
/// A's kind (`seed_arm_shape`'s). For any test that needs a convex pair on
/// a type 7 polygon.
fn type7_polygon_pair(r: &mut Rng, m: &mut FlatMemory, seed: u64) -> u64 {
    closest_world(r, m, seed);
    let kind = [3, 5, 6][(seed % 3) as usize];
    let ids_a = seed_arm_shape(r, m, QUERY_A, kind, seed);
    word(m, QUERY_A + 0x0c, bits(r, 0.0, 0.3));
    let ids_b = seed_wide_polygon(r, m, QUERY_B);
    let mut pick = |ids: &[u16], most: usize| -> Vec<u16> {
        let n = 1 + r.below(ids.len().min(most) as u32) as usize;
        let start = r.below(ids.len() as u32) as usize;
        (0..n).map(|k| ids[(start + k) % ids.len()]).collect()
    };
    let cached_a = pick(&ids_a, 3);
    let cached_b = pick(&ids_b, 4 - cached_a.len());
    let mut halves = [0u16; 8];
    for (slot, id) in halves.iter_mut().zip(cached_a.iter().chain(&cached_b)) {
        *slot = *id;
    }
    for i in 0..4 {
        word(m, CL_AGENT + convex::field::FEATURES + 4 * i as u32, u32::from(halves[2 * i]) | u32::from(halves[2 * i + 1]) << 16);
    }
    let (max_a, max_b) = (2 + r.below(3), 2 + r.below(3));
    word(m, CL_AGENT + convex::field::FEATURES + 8, cached_a.len() as u32 | (cached_b.len() as u32) << 8 | max_a << 16 | max_b << 24);
    kind
}

/// The convex agent's whole call `0x002eeb40` on a type 7 polygon, the
/// agent a level child gets against a sphere, a box or a convex shape
/// (Halo registers its polygon, type `0x18`, as an alternate of the convex
/// type 1): the model (`convex::process_full`, the arm's) against the
/// lifted call over the contact, the manifold's add and refresh and the
/// manager's add and removal (the harness's stubs on both sides, as in
/// `the_closest_path_matches_the_lifted_process_call`), every byte outside
/// the dead stack. A call that makes no manager call goes through the arm
/// itself (`convex_arm::capture`), whose prediction must match the lifted
/// answer.
#[test]
fn the_convex_agent_on_a_type_7_polygon_matches_the_lifted_process_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = closest_code(image);
    let fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };
    let (mut added, mut armed) = (std::collections::BTreeMap::new(), 0);
    let mut declined = std::collections::BTreeMap::new();
    for seed in 0..1024u64 {
        let mut r = Rng(0x7eeb_0000 + seed);
        let mut mem = base.clone();
        let kind = type7_polygon_pair(&mut r, &mut mem, seed);
        let why = format!("type 7 polygon seed {seed} (shape kind {kind})");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let full = convex::Full { agent: CL_AGENT, a: CL_A, b: CL_B, input: CL_INPUT, collector: CL_COLLECTOR, esp: STACK };
        let done = match convex::process_full(&mut j, &full, fpu, &mut ClosestStub) {
            Ok(d) => d,
            Err(f) => {
                *declined.entry(format!("{f:?}")).or_insert(0) += 1;
                continue;
            }
        };
        let mut expected = before.clone();
        apply(&mut expected, j);
        let after = run_this(&mut code, &mut mem, CONVEX, CL_AGENT, &CL_ARGS, fpu);
        let lifted = mem.clone();
        assert_eq!((after.eax, after.edx, after.esp), (done.eax, done.edx, STACK + 0x14), "{why}: eax, edx, ret 0x10");
        assert_eq!(after.ecx, 0, "{why}: the monitor head");
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi), (0x1111, 0x2222, 0x3333, 0x4444), "{why}: kept");
        for m in [&mut mem, &mut expected] {
            m.bytes[(STACK - 0x1_0000) as usize..(STACK + 4 + 0x10) as usize].fill(0);
        }
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        if lifted.read_u32(ADD_LOG).unwrap() > 0 {
            *added.entry(kind).or_insert(0) += 1;
        } else if lifted.read_u32(REMOVE_LOG).unwrap() == 0 {
            let mut cpu = runtime::CpuAbi { ecx: CL_AGENT, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
            cpu.x87.control = fpu.control;
            match convex_arm::capture(&cpu, &guest(&before)) {
                Ok(prediction) => {
                    assert!(prediction.matches(&after, &guest(&lifted)), "{why}: the arm's prediction matches the lifted answer");
                    armed += 1;
                }
                // The manifold's reserve or the manager reached through `Halo`.
                Err(ConvexDecline::Points) => *declined.entry("arm: Points".to_string()).or_insert(0) += 1,
                Err(f) => panic!("{why}: the arm declined {f:?}"),
            }
        }
    }
    assert!(added.len() == 3 && added.values().all(|&n| n > 8) && armed > 16, "points added by kind {added:?}, {armed} through the arm, declined {declined:?}");
}

/// The sphere welding agent's candidate path, the sphere-triangle agent
/// `0x2f0e70` with its closest feature `0x308d90`, is never reached from a
/// level polygon, so a type 7 key cannot meet it: the image registers it
/// for Havok types 4 (sphere) and 5 (triangle) only (`0x2f1ae8`, through
/// `0x2e5d50`), Halo registers its convex polygon (type `0x18`, every
/// level child) as an alternate of the convex type 1 (`0x1c3a40`, through
/// `0x2e5e70`), and none of Havok's own alternates (`0x2e6190`) has the
/// triangle as its parent. Read from the image's code bytes.
#[test]
fn a_level_polygon_never_meets_the_sphere_triangle_agent() {
    let Some((_, base)) = ram() else { return };
    let bytes = |a: u32, n: u32| base.bytes[a as usize..(a + n) as usize].to_vec();
    let call = |at: u32| {
        let b = bytes(at, 5);
        assert_eq!(b[0], 0xe8, "a call at {at:#x}");
        (at + 5).wrapping_add(u32::from_le_bytes([b[1], b[2], b[3], b[4]]))
    };
    // push 5; push 4 (types A 4, B 5); the function table's first word.
    assert_eq!(bytes(0x002f_1ae8, 4), [0x6a, 0x05, 0x6a, 0x04]);
    assert_eq!(bytes(0x002f_1af3, 8), [0xc7, 0x44, 0x24, 0x10, 0x70, 0x0e, 0x2f, 0x00]);
    assert_eq!(call(0x002f_1b13), 0x002e_5d50);
    // Halo: push 1; push 18h; mov ecx, esi; call: type 0x18's parent is 1.
    assert_eq!(bytes(0x001c_3a40, 6), [0x6a, 0x01, 0x6a, 0x18, 0x8b, 0xce]);
    assert_eq!(call(0x001c_3a46), 0x002e_5e70);
    // Havok's alternates: `push parent; push type; mov ecx, esi; call 0x2e5e70`.
    let mut pairs = Vec::new();
    for at in 0x002e_6195..0x002e_6219u32 {
        let b = bytes(at, 7);
        if b[0] == 0x6a && b[2] == 0x6a && b[4..7] == [0x8b, 0xce, 0xe8] && call(at + 6) == 0x002e_5e70 {
            pairs.push((b[3], b[1]));
        }
    }
    assert_eq!(pairs.len(), 12, "{pairs:x?}");
    assert!(pairs.iter().all(|&(_, parent)| parent != 5), "an alternate of the triangle: {pairs:x?}");
    assert!(pairs.contains(&(5, 1)), "the triangle is itself an alternate of the convex type: {pairs:x?}");
}

/// The manager's delayed refresh, including non-contiguous IDs, world and
/// entity listeners, the null-slot squeeze and both contact orientations.
#[test]
fn contact_process_matches_lifted() {
    use sim_havok::halo::{COMPONENTS, OBJECT_HEADERS, process};

    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for entry in [process::PROCESS, 0x318440, 0x315e00, 0x278100, 0x1cf280, 0x1cf300, 0x1d0770, 0x1cf520,
                  0x318f10, 0x318f30, 0x9bec0, 0x1cf8b0, 0x3198b0, 0x183dc0, 0x1d8ec0, 0x30bc40, 0x30bc60,
                  0x30c560, 0x30ccd0, 0x318540, 0x319b20] {
        code.prime(entry);
    }
    let (manager, world, a, b, handle) = (0x730000, 0x731000, 0x732000, 0x733000, 0x734000);
    let (array, data, ids, points, properties) = (handle + 0x40, handle + 0x100, manager + 0x200, manager + 0x300, manager + 0x600);
    let (listener, components, objects) = (world + 0x100, 0x735000, 0x736000);
    for seed in 0..24u64 {
        let mut m = base.clone();
        let mut r = Rng(0x318f_b000 + seed);
        let fpu = test_fpu(seed);
        word(&mut m, manager, 0x415074);
        word(&mut m, manager + 8, world);
        word(&mut m, manager + 12, [1, 1, 0, 2][seed as usize % 4]);
        word(&mut m, manager + 0x30, ids);
        word(&mut m, manager + 0x44, points);
        word(&mut m, manager + 0xa0, properties);
        word(&mut m, handle, array);
        word(&mut m, array, data);
        word(&mut m, array + 4, (seed as u32 / 4) % 4);
        for (slot, id) in [(0, 7), (1, 2), (2, 34)] {
            random_bytes(&mut r, &mut m, data + slot * 48, 48);
            word(&mut m, data + slot * 48 + 32, id);
            m.bytes[(ids + id) as usize] = (2 - slot) as u8;
        }
        word(&mut m, listener, 0x45a74c);
        word(&mut m, COMPONENTS, components);
        word(&mut m, components + 0x44, components + 0x100);
        word(&mut m, OBJECT_HEADERS, objects);
        word(&mut m, objects + 0x44, objects + 0x100);
        for (side, coll) in [(0, a), (1, b)] {
            let entity = coll + 0x100;
            let props = coll + 0x200;
            let comp = components + 0x100 + 0xa0 * side;
            let entry = coll + 0x300;
            word(&mut m, coll + 0x18, 1);
            word(&mut m, coll + 0x20, entity);
            word(&mut m, entity + 0x5c, [0xffff, 0xfffe][side as usize]);
            word(&mut m, entity + 0x30, props);
            word(&mut m, entity + 0x34, 2);
            word(&mut m, props, 0x2001);
            word(&mut m, props + 4, 0x10000 + side);
            word(&mut m, props + 8, 0x2002);
            word(&mut m, props + 12, side);
            word(&mut m, comp + 4, 1);
            word(&mut m, comp + 8, side);
            word(&mut m, comp + 0x70, coll + 0x400);
            word(&mut m, comp + 0x88, entry);
            word(&mut m, comp + 0x8c, 1);
            word(&mut m, entry, 7);
            word(&mut m, entry + 0x14, 0x10001 - side);
            word(&mut m, entry + 0x44, 8 | (side << 8) | ((1 - side) << 16));
            word(&mut m, coll + 0x440 + 0x60 * side, entity);
            word(&mut m, entity + 0x3c, coll + 0x500);
            word(&mut m, coll + 0x500, coll + 0x600);
            word(&mut m, coll + 0x600 + 0x18, 0x9bec0);
            word(&mut m, objects + 0x108 + side * 12, objects + 0x200 + side * 0x100);
        }
        for list in [world + 0xb4, a + 0x160, b + 0x160] {
            word(&mut m, list, list + 0x800);
            word(&mut m, list + 4, 3);
            word(&mut m, list + 0x804, listener);
        }
        // A moving type-2 body applies an impulse at the contact. Drop
        // its pending reference, then move its island to the active list.
        let sleeping = matches!(seed, 12 | 13);
        if sleeping {
            let entity = a + 0x100;
            let island = world + 0x400;
            put_lanes(&mut m, data, [0.25, 0.5, 0.75, -0.125]);
            for (at, value) in [
                (a + 0x344, 0x1_0028), (a + 0x430, 2.0f32.to_bits()), (a + 0x444, 2),
                (a + 0x52c, 1.0f32.to_bits()), (a + 0x510, 1.0f32.to_bits()),
                (a + 0x658, 0x3198b0), (a + 0x660, 0x319b20),
                (entity + 4, 2 << 16), (entity + 8, world), (entity + 0x44, island),
                (world + 0x108, world + 0x200), (world + 0x10c, 2),
                (world + 0x200, entity), (world + 0x204, b + 0x100),
                (world + 8, world + 0x220), (world + 0x10, 4),
                (world + 0x14, world + 0x240), (world + 0x18, 2),
                (world + 0x240, island), (world + 0x244, island + 0x100),
                (island + 0x30, 1), (island + 0x34, 7), (island + 0x38, 8),
                (island + 0x3c, world + 0x260), (island + 0x40, 1), (world + 0x260, entity),
            ] {
                word(&mut m, at, value);
            }
        }
        let mut expected = m.clone();
        let view = Flat(&m);
        let mut j = Journal::new(&view);
        let mut activated = false;
        if let Some(mut refresh) = process::begin(&mut j, manager, a, b, handle).unwrap() {
            match refresh.advance(&mut j, fpu, STACK - 0x14).unwrap() {
                process::Action::Done => {}
                process::Action::Activate { world: w, island } => {
                    assert_eq!((w, island), (world, world + 0x400));
                    sim_havok::commit::activate(&mut j, w, island).unwrap();
                    activated = true;
                    assert!(matches!(refresh.advance(&mut j, fpu, STACK - 0x14).unwrap(), process::Action::Done));
                }
                other => panic!("seed {seed}: {other:?}"),
            }
        }
        assert_eq!(activated, sleeping, "seed {seed}");
        apply(&mut expected, j);
        let regs = run_this(&mut code, &mut m, process::PROCESS, manager, &[a, b, 0, handle], fpu);
        assert_eq!(regs.esp, STACK + 0x14);
        clear_frame([&mut m, &mut expected], 0x10);
        assert_eq!(first_difference(&m, &expected), None, "seed {seed}");
    }
}

/// The manager's add and remove are observed independently of the sphere
/// pair. Compare the geometry, array bytes, ID changes and callback order.
#[test]
fn sphere_agent_matches_lifted() {
    use sim_havok::sphere;
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    code.prime(sphere::COLLIDE);
    for seed in 0..64u64 {
        let mut m = base.clone();
        let mut r = Rng(0x2efe_6000 + seed);
        let fpu = test_fpu(seed);
        for global in [MONITOR_HEAD, MONITOR_END, ADD_LOG, REMOVE_LOG] {
            word(&mut m, global, 0);
        }
        word(&mut m, CL_MANAGER, CL_VTABLE);
        word(&mut m, CL_VTABLE + 4, ADD_STUB);
        word(&mut m, CL_VTABLE + 8, REMOVE_STUB);
        word(&mut m, ADD_NEXT, if seed & 8 == 0 { 0xffff } else { 37 });
        word(&mut m, CL_AGENT + 8, CL_MANAGER);
        word(&mut m, CL_AGENT + 12, 0xfeed0000 | if seed & 4 == 0 { 0xffff } else { 23 });
        word(&mut m, CL_COLLECTOR, PT_SLOTS);
        word(&mut m, PT_SLOTS, PT_POINT);
        word(&mut m, PT_SLOTS + 4, 1);
        word(&mut m, PT_SLOTS + 8, 4);
        random_bytes(&mut r, &mut m, PT_POINT, 0xc0);
        word(&mut m, CL_INPUT + 8, 0);
        for (coll, motion, shape) in [(CL_A, CL_MOTION_A, QUERY_A), (CL_B, CL_MOTION_B, QUERY_B)] {
            word(&mut m, coll, shape);
            word(&mut m, coll + 8, motion);
            word(&mut m, shape + 12, 0.5f32.to_bits());
            put_lanes(&mut m, motion + 0x50, [0.0; 4]);
        }
        let centre = match seed % 4 {
            0 => [0.0; 4],
            1 => [1.0, 0.0, 0.0, 0.0],
            2 => [2.0, -1.0, 0.0, 0.0],
            _ => [float(&mut r, -0.5, 0.5), 0.1, 0.3, 1.0],
        };
        put_lanes(&mut m, CL_MOTION_A + 0x50, centre);
        let mut expected = m.clone();
        let view = Flat(&m);
        let mut j = Journal::new(&view);
        let args = convex::Full { agent: CL_AGENT, a: CL_A, b: CL_B, input: CL_INPUT, collector: CL_COLLECTOR, esp: STACK };
        match sphere::collide(&mut j, fpu, args).unwrap() {
            sphere::Action::Done => {}
            sphere::Action::Remove { id } => {
                StubManager.remove(&mut j, CL_MANAGER, id.into(), 0).unwrap();
                j.store(CL_AGENT + 12, 2, 0xffff).unwrap();
            }
            sphere::Action::Add { point } => {
                let id = StubManager.add(&mut j, CL_MANAGER, [CL_A, CL_B, CL_INPUT, point], 0).unwrap();
                sphere::added(&mut j, CL_AGENT, CL_COLLECTOR, point, id as u16).unwrap();
            }
        }
        apply(&mut expected, j);
        let regs = run_this(&mut code, &mut m, sphere::COLLIDE, CL_AGENT, &CL_ARGS, fpu);
        assert_eq!(regs.esp, STACK + 0x14);
        clear_frame([&mut m, &mut expected], 0x10);
        assert_eq!(first_difference(&m, &expected), None, "seed {seed}");
    }
}

/// From island to manager with no call answered by the harness. One child
/// wraps a sphere, one contributes nothing and one is a direct sphere. A
/// reversed list must flip both normals before the manager sees them.
#[test]
fn list_pair_pass_matches_lifted() {
    use engine::havok_passes::{PairStep, Pairs};
    use sim_havok::{halo::process, sphere};
    let Some((image, base)) = ram() else { return };
    const PASS: u32 = 0x0031_7c00;
    const LIST: u32 = 0x002e_da30;
    const REVERSE: u32 = 0x002e_df90;
    const WRAP: u32 = 0x002e_6690;
    const EMPTY: u32 = 0x002e_d7f0;
    let mut code = image.original();
    for entry in [PASS, 0x0031_7060, 0x0031_7100, LIST, REVERSE, WRAP, EMPTY, sphere::COLLIDE, process::PROCESS] {
        code.prime(entry);
    }
    let fpu = Fpu { mxcsr: shell::MXCSR_MASKS, control: shell::X87_CONTROL };
    for seed in 0..16u64 {
        let mut m = base.clone();
        let mut r = Rng(0x2eda_3000 + seed);
        let (pair, children, shapes) = (ISLAND + 0x100, CL_ARRAY, QUERY_A + 0x100);
        let (wrap, empty, first, last) = (CL_AGENT + 0x80, CL_AGENT + 0x100, CL_AGENT + 0x180, CL_AGENT + 0x200);
        let (a, b, method) = if seed & 1 == 0 { (CL_A, CL_B, LIST) } else { (CL_B, CL_A, REVERSE) };
        for (at, value) in [
            (MONITOR_HEAD, 0), (MONITOR_END, 0), (0x0048_0118, BUFFER_OBJECT),
            (BUFFER_OBJECT + 8, BUFFER), (BUFFER_OBJECT + 12, BUFFER_BYTES), (BUFFER_OBJECT + 0x14, BUFFER - 16),
            (ISLAND + 0x68, pair), (ISLAND + 0x6c, 1), (pair, a + 16), (pair + 4, b + 16), (pair + 8, CL_AGENT),
            (CL_AGENT + 8, CL_MANAGER), (CL_AGENT + 12, children), (CL_AGENT + 16, ((seed / 2) % 4) as u32),
            (children, wrap), (children + 4, empty), (children + 8, last), (wrap + 12, first),
            (first + 12, 3), (last + 12, 1), (CL_A, QUERY_A), (CL_A + 8, CL_MOTION_A),
            (CL_B, QUERY_B), (CL_B + 8, CL_MOTION_B), (QUERY_A + 12, shapes),
            (shapes, QUERY_A + 0x40), (QUERY_A + 0x4c, QUERY_A + 0x80), (shapes + 16, QUERY_A + 0xc0),
            (QUERY_A + 0x8c, 0.5f32.to_bits()), (QUERY_A + 0xcc, 0.75f32.to_bits()), (QUERY_B + 12, 0.5f32.to_bits()),
            (CL_MANAGER, CL_VTABLE), (CL_VTABLE + 12, process::PROCESS), (CL_MANAGER + 12, 2),
            (CL_MANAGER + 0x30, CL_DATA), (CL_DATA, 0x0100_0200), (CL_MANAGER + 0x44, CL_DATA + 0x100),
        ] {
            word(&mut m, at, value);
        }
        for (agent, target) in [(CL_AGENT, method), (wrap, WRAP), (empty, EMPTY), (first, sphere::COLLIDE), (last, sphere::COLLIDE)] {
            word(&mut m, agent, agent + 0x40);
            word(&mut m, agent + 0x50, target);
        }
        put_lanes(&mut m, CL_MOTION_A + 0x50, [float(&mut r, -0.3, 0.3), 0.1, 0.25, 0.0]);
        put_lanes(&mut m, CL_MOTION_B + 0x50, [0.0; 4]);
        random_bytes(&mut r, &mut m, BUFFER, 0x90);
        let mut expected = m.clone();
        let mut port = guest_layout::FlatMemory { base: 0, bytes: expected.bytes };
        let mut pass = Pairs::new(STACK - 0x300, ISLAND, CL_INPUT, false);
        assert_eq!(pass.advance(&mut port, 0).unwrap(), PairStep::Done);
        expected.bytes = port.bytes;
        let regs = run_this(&mut code, &mut m, PASS, ISLAND, &[CL_INPUT], fpu);
        assert_eq!(regs.esp, STACK + 8);
        clear_frame([&mut m, &mut expected], 4);
        assert_eq!(first_difference(&m, &expected), None, "seed {seed}");
    }
}

/// The plain pair pass over one convex pair (`0x2eeb40`, the shapes and
/// bounds of the closest-feature test) against the lifted pass. The pass
/// answers the process call itself. A call the model declines, here one
/// whose manager add or removal is the harness's stub rather than Halo's
/// commit or removal, writes nothing and becomes the agent's guest call,
/// run lifted at the stack pointer the lifted pass gives it. Memory then
/// equals the lifted pass's outside the dead stack, the manager's process
/// call included.
#[test]
fn convex_pair_pass_matches_lifted() {
    use engine::havok_passes::{PairStep, Pairs};
    use sim_havok::halo::process;
    const PASS: u32 = 0x0031_7c00;
    /// The lifted pass's esp at its agent call: its prologue's 0x60
    /// bytes, then the four arguments and the return address. The port's
    /// block sits so that its call has the same esp.
    const LEAF_ESP: u32 = STACK - 0x74;
    const AGENT_TABLE: u32 = CL_VTABLE + 0x40;
    /// The manager's ID map, all zero, and the point slots it selects.
    const IDS: u32 = 0x007d_0000;
    const SLOTS: u32 = 0x007c_8000;
    let Some((image, base)) = ram() else { return };
    let mut code = closest_code(image);
    for entry in [PASS, 0x0031_7060, 0x0031_7100, process::PROCESS] {
        code.prime(entry);
    }
    let fpu = Fpu { mxcsr: shell::MXCSR_MASKS, control: shell::X87_CONTROL };
    let pair = ISLAND + 0x100;
    let stubbed = |m: &FlatMemory| m.read_u32(ADD_LOG).unwrap() + m.read_u32(REMOVE_LOG).unwrap();
    let (mut inline, mut managed, mut other) = (0, 0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x2eeb_d000 + seed);
        let mut m = base.clone();
        closest_world(&mut r, &mut m, seed);
        if seed % 5 == 4 {
            // A bound the motions cannot spend: the separated path.
            word(&mut m, CL_AGENT + convex::field::BOUND, 8.0f32.to_bits());
        }
        m.bytes[IDS as usize..(IDS + 0x1_0000) as usize].fill(0);
        for (at, value) in [
            (0x0048_0118, BUFFER_OBJECT), (BUFFER_OBJECT + 8, BUFFER), (BUFFER_OBJECT + 12, BUFFER_BYTES), (BUFFER_OBJECT + 0x14, BUFFER - 16),
            (ISLAND + 0x68, pair), (ISLAND + 0x6c, 1), (pair, CL_A + 16), (pair + 4, CL_B + 16), (pair + 8, CL_AGENT),
            (CL_AGENT, AGENT_TABLE), (AGENT_TABLE + 0x10, CONVEX),
            (CL_VTABLE + 12, process::PROCESS), (CL_MANAGER + 12, 2), (CL_MANAGER + 0x30, IDS), (CL_MANAGER + 0x44, SLOTS),
        ] {
            word(&mut m, at, value);
        }
        let mut port = guest_layout::FlatMemory { base: m.base, bytes: m.bytes.clone() };
        let mut pass = Pairs::new(STACK - 0x60, ISLAND, CL_INPUT, false);
        let (mut eax, mut leaves, mut touched) = (0, 0, 0);
        loop {
            match pass.advance(&mut port, eax).unwrap() {
                PairStep::Done => break,
                PairStep::Call(call) => {
                    let why = format!("seed {seed}, leaf {leaves}");
                    assert_eq!((call.callee, call.target, call.ecx), (ShellCallee::AgentCollide, CONVEX, Some(CL_AGENT)), "{why}");
                    assert_eq!(&call.args[..3], &[CL_A, CL_B, CL_INPUT][..], "{why}");
                    leaves += 1;
                    let mut leaf = FlatMemory { base: port.base, bytes: std::mem::take(&mut port.bytes) };
                    for (i, v) in std::iter::once(EXIT).chain(call.args.iter().copied()).enumerate() {
                        word(&mut leaf, LEAF_ESP + 4 * i as u32, v);
                    }
                    let before = stubbed(&leaf);
                    let mut cpu = Cpu { gpr: [0, CL_AGENT, 0, 0x1111, LEAF_ESP, 0x2222, 0x3333, 0x4444], eip: CONVEX, ..Cpu::default() };
                    cpu.mxcsr = fpu.mxcsr;
                    cpu.x87.control = fpu.control;
                    run(&mut code, &mut cpu, &mut leaf);
                    assert_eq!(cpu.gpr[4], LEAF_ESP + 0x14, "{why}: ret 0x10");
                    touched += stubbed(&leaf) - before;
                    eax = cpu.gpr[0];
                    port.bytes = leaf.bytes;
                }
                step => panic!("seed {seed}: {step:?}"),
            }
        }
        let mut expected = FlatMemory { base: m.base, bytes: port.bytes };
        let regs = run_this(&mut code, &mut m, PASS, ISLAND, &[CL_INPUT], fpu);
        assert_eq!(regs.esp, STACK + 8, "seed {seed}: ret 4");
        // The dead stack, and the port's block above the lifted frame.
        for mem in [&mut m, &mut expected] {
            mem.bytes[(STACK - 0x1_0000) as usize..(STACK + 0x200) as usize].fill(0);
        }
        assert_eq!(first_difference(&m, &expected), None, "seed {seed}: {leaves} guest calls");
        match (leaves, touched) {
            (0, _) => inline += 1,
            (_, 0) => other += 1,
            _ => managed += 1,
        }
    }
    assert!(inline >= 16 && managed >= 16, "{inline} answered in the pass, {managed} declined at a stub manager, {other} declined otherwise");
}

/// The adaptive pass and every motion retime run in full. The first
/// cases drive an external leaf through the branches that depend on its
/// answers. The final cases run the sphere agent itself on every retry.
#[test]
fn adaptive_substeps_match_lifted() {
    use engine::havok_passes::{PairStep, Pairs};
    use sim_havok::{halo::process, sphere};

    const PASS: u32 = 0x0031_7950;
    const LEAF: u32 = 0x0060_0fc0;
    const PAIR: u32 = ISLAND + 0x100;
    const INPUT: u32 = WORLD + 0x140;
    const COLLIDE: u32 = WORLD + 0x300;
    const MOTIONS: [u32; 2] = [MOTION, MOTION + 0x200];
    const TABLES: [u32; 6] = [0x4143a8, 0x414428, 0x4152b0, 0x415230, 0x415130, 0x4151b0];

    fn sample(bytes: &mut [u8], handle: u32, replies: &mut Vec<[u32; 5]>, scenario: usize) {
        let array = sh_word(bytes, handle);
        assert_eq!(sh_word(bytes, array + 4), 0, "each retry starts with an empty collector");
        let log = [MOTIONS[0] + 0x7c, MOTIONS[1] + 0x7c, PAIR + 12, COLLIDE + 12, COLLIDE + 16];
        let i = replies.len();
        replies.push(log.map(|at| sh_word(bytes, at)));
        let mut put = |at: u32, v: u32| bytes[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
        // Begin with a point below tolerance. Then drive the alignment,
        // interval bisections and exits with contact, separation, a mode
        // change or persistent penetration. Include a second point so
        // the first one alone cannot decide the comparison.
        if i != 0 {
            match scenario {
                0 | 1 => {
                    put(COLLIDE + 12, 0);
                    return;
                }
                2 | 3 if i == 1 => return,
                4 if i % 2 == 0 => return,
                5 | 6 => return,
                _ => {}
            }
        }
        let touching = i != 0 && (scenario == 7 || (scenario == 2 && i >= 3));
        put(array + 4, 2);
        put(BUFFER + 12, 1f32.to_bits());
        put(BUFFER + 0x20, 0);
        put(BUFFER + 0x30 + 12, if touching { 0 } else { (-1f32).to_bits() });
        put(BUFFER + 0x30 + 0x20, 1);
    }

    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for entry in [
        PASS, 0x317060, 0x317100, 0x316460, 0x3163c0, 0x31a2b0, 0x31b700, 0x24dc50,
        0x319300, 0x1d8d60, 0x372500, 0x2db7a0, sphere::COLLIDE, process::PROCESS,
    ] {
        code.prime(entry);
    }
    for seed in 0..48usize {
        let scenario = seed % 12;
        let native_sphere = scenario >= 8;
        let mut r = Rng(0x3164_6000 + seed as u64);
        let mut m = base.clone();
        seed_world(&mut r, &mut m);
        let times = match (seed / 12 + scenario) % 3 {
            0 => [1f32, 1.0],
            1 => [0.37, 0.91],
            _ => [0.89, 0.22],
        };
        for i in 0..2 {
            let motion = MOTIONS[i];
            let entity = ENTITY + i as u32 * 0x100;
            let collidable = [CL_A, CL_B][i];
            let shape = [QUERY_A, QUERY_B][i];
            seed_motion(&mut r, &mut m, motion);
            word(&mut m, motion, TABLES[(scenario + seed / 12 + i * 2) % TABLES.len()]);
            word(&mut m, motion + 0x7c, times[i].to_bits());
            word(&mut m, entity + 0x3c, motion);
            word(&mut m, collidable, shape);
            word(&mut m, shape + 12, 64f32.to_bits());
            word(&mut m, collidable + 8, motion + 0x60);
            word(&mut m, collidable + 0x20, entity);
        }
        for (at, value) in [
            (MONITOR_HEAD, 0), (MONITOR_END, 0), (0x0048_0118, BUFFER_OBJECT),
            (BUFFER_OBJECT + 8, BUFFER), (BUFFER_OBJECT + 12, BUFFER_BYTES), (BUFFER_OBJECT + 0x14, BUFFER - 16),
            (ISLAND + 0x20, WORLD), (ISLAND + 0x68, PAIR), (ISLAND + 0x6c, 1),
            (WORLD + 0x244, (-0.05f32).to_bits()), (WORLD + 0x248, (-0.04f32).to_bits()),
            (WORLD + 0x24c, if scenario == 1 { 1f32 } else { 0.03f32 }.to_bits()), (WORLD + 0x254, COLLIDE),
            (PAIR, CL_A + 16), (PAIR + 4, CL_B + 16), (PAIR + 8, CL_AGENT), (PAIR + 12, 0),
            (CL_AGENT, CL_AGENT + 0x40), (CL_AGENT + 0x50, if native_sphere { sphere::COLLIDE } else { LEAF }),
            (CL_AGENT + 8, CL_MANAGER), (CL_AGENT + 12, 0),
            (CL_MANAGER, CL_VTABLE), (CL_VTABLE + 12, process::PROCESS), (CL_MANAGER + 12, 2),
            (CL_MANAGER + 0x30, CL_DATA), (CL_DATA, 0x100), (CL_MANAGER + 0x44, CL_DATA + 0x100),
        ] {
            word(&mut m, at, value);
        }
        random_bytes(&mut r, &mut m, BUFFER, 0x60);
        let mut expected = m.clone();
        let mut port = guest_layout::FlatMemory { base: 0, bytes: expected.bytes };
        let mut pass = Pairs::new(STACK - 0x300, ISLAND, INPUT, true);
        let (mut model_log, mut lifted_log) = (Vec::new(), Vec::new());
        loop {
            match pass.advance(&mut port, 0).unwrap() {
                PairStep::Done => break,
                PairStep::Call(call) => {
                    assert_eq!((call.target, call.ecx, &call.args[..3]), (LEAF, Some(CL_AGENT), &[CL_A, CL_B, INPUT][..]));
                    sample(&mut port.bytes, call.args[3], &mut model_log, scenario);
                }
                other => panic!("seed {seed}: unexpected {other:?}"),
            }
        }
        expected.bytes = port.bytes;

        word(&mut m, STACK, EXIT);
        word(&mut m, STACK + 4, INPUT);
        let mut cpu = Cpu { gpr: [0, ISLAND, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: PASS, ..Cpu::default() };
        cpu.mxcsr = shell::MXCSR_MASKS;
        cpu.x87.control = shell::X87_CONTROL;
        loop {
            lifted::code::run_until(&mut code, &mut cpu, &mut m, 500_000, |c| matches!(c.eip, EXIT | LEAF))
                .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            if cpu.eip == EXIT {
                break;
            }
            let sp = cpu.gpr[4];
            assert_eq!(cpu.gpr[1], CL_AGENT);
            assert_eq!([4, 8, 12].map(|off| sh_word(&m.bytes, sp + off)), [CL_A, CL_B, INPUT]);
            let handle = sh_word(&m.bytes, sp + 16);
            sample(&mut m.bytes, handle, &mut lifted_log, scenario);
            cpu.eip = sh_word(&m.bytes, sp);
            cpu.gpr[4] += 20;
        }
        assert_eq!(cpu.gpr[4], STACK + 8);
        assert_eq!(model_log, lifted_log, "seed {seed}: time samples");
        if native_sphere {
            assert!(model_log.is_empty());
            assert_eq!(sh_word(&m.bytes, PAIR + 12), (-3i32) as u32);
        } else {
            assert!(model_log.len() > 1, "seed {seed}: no substep");
        }
        clear_frame([&mut m, &mut expected], 4);
        assert_eq!(first_difference(&m, &expected), None, "seed {seed}: motion and contact writes");
    }
}
