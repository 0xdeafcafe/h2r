//! The six typed entries against the register-level bodies they replace
//! (`engine::sim_objects::{transform, bounds}`, kept as the oracle) and,
//! with `H2_XBE`, the lifted originals, from one seeded memory per case.
//!
//! Every guest callee is a stub answered the same way on all sides
//! ([`answer`]): the rigid body velocities write three words at `ecx`, the
//! component sphere writes its sphere when it answers, the rest write
//! nothing; each leaves garbage in `eax`'s upper bytes. The sides must agree
//! on the callout log (target, the registers the callee reads, its stack
//! arguments; `1c4a80`'s two on their low byte, which is all it reads),
//! on `eax` under the entry's mask and the bytes popped, and on every byte
//! of the constant pages and the synthetic objects afterwards. The
//! register-level and lifted sides also agree on all eight general
//! registers, leave EBX, EBP, ESI and EDI as entered, and leave the x87
//! stack, status and tag as entered. The stack below the return address
//! (the callees' frames) is not compared.
//!
//! Seeds reach: unparented and parented objects, a two-level parent chain,
//! parent nodes -1 to 3, matrix scales 1, not 1 and NaN, null and non-null
//! outputs, the physics component's index negative, inside and at its
//! count, the early-mover zero vector, in and out of the partition, kept
//! connected, positions inside, outside and NaN against the world bounds,
//! no replication entity, a crate with and without the component's
//! sphere, the second sphere's scale at most and above zero, definition
//! flags bit 12, a partition sphere that holds (the `false` answer) and
//! one that moved or changed radius. No seed reaches: `ba1d0` with no
//! object and `b7740` with a handle outside the array (both gaps, which
//! panic in tests); `b9dd0` with a null out and `b7430` with a forward but
//! no up (retail writes or reads through null); a callee that moves the
//! object's body or an out pointer that aliases a body field.

use super::*;
use crate::lifted_diff::{Rng, STACK, Writes, put, putf};
use engine::sim_objects::{self as objects, Table};
use guest_layout::entry::{EntryFn, testing};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use ir::interp::{Cpu, Memory};
use lifted::Code;
use lifted::code::step;
use lifted::image::Image;
use runtime::CpuAbi;
use runtime::abi::CALL;
use runtime::exec::HARNESS_EXIT;
use runtime::guest::{Guest, Permissions};

const NONE: u32 = u32::MAX;
/// The register-level side's return address (no body's site).
const CALLER: u32 = 0xdead;
const STEPS: u32 = 100_000;

/// The image constants' pages, compared whole: `[45dbc0]` to `[45e4ac]`,
/// the zero vector's pointer `[4687a4]`, the objects array and tag
/// entries `[4e0300]`, `[4e3b44]`, the physics components `[51e9b8]`.
const PAGES: [(u32, u32); 4] = [(0x0045_d000, 0x2000), (0x0046_8000, 0x1000), (0x004e_0000, 0x4000), (0x0051_e000, 0x1000)];
/// The synthetic objects, definition, components and vectors.
const SYN: u32 = 0x0062_0000;
const SYN_LEN: u32 = 0x6000;
const ARRAY: u32 = SYN;
const HEADERS: u32 = SYN + 0x100;
/// Slots 1 to 4: the object, its parent, the grandparent, a spare.
const BODIES: [u32; 4] = [SYN + 0x1000, SYN + 0x1800, SYN + 0x2000, SYN + 0x2800];
const TAGS: u32 = SYN + 0x3000;
const DEF: u32 = SYN + 0x3400;
const COMPS: u32 = SYN + 0x3800;
const COMP_DATA: u32 = SYN + 0x3900;
/// Component 1's record.
const RECORD: u32 = COMP_DATA + 0xa0;
const IN: u32 = SYN + 0x4000;
const OUT: u32 = SYN + 0x4800;
const ZERO_VEC: u32 = SYN + 0x4f00;
/// The node matrices' offset from each body.
const NODES: u32 = 0x400;

fn handle(i: usize) -> u32 {
    (0xe100 + i as u32) << 16 | (i as u32 + 1)
}

/// A callee: its stack arguments and pop, the general registers it reads
/// (`eax, ecx, edx, ebx, esp, ebp, esi, edi` order), and whether it reads
/// only its arguments' low byte.
struct Callee {
    target: u32,
    args: u32,
    pop: u32,
    reads: &'static [usize],
    low_args: bool,
}

const CALLEES: [Callee; 8] = [
    Callee { target: addr::RIGID_LINEAR, args: 0, pop: 0, reads: &[0, 1, 2], low_args: false },
    Callee { target: addr::RIGID_ANGULAR, args: 0, pop: 0, reads: &[0, 1, 2], low_args: false },
    Callee { target: addr::REPLICATION_DIRTY, args: 2, pop: 8, reads: &[], low_args: false },
    Callee { target: addr::DISCONNECT, args: 1, pop: 4, reads: &[], low_args: false },
    Callee { target: addr::CONNECT, args: 2, pop: 8, reads: &[], low_args: false },
    Callee { target: addr::NOTIFY, args: 2, pop: 8, reads: &[0], low_args: true },
    Callee { target: addr::REFRESH, args: 1, pop: 4, reads: &[], low_args: false },
    Callee { target: bounds::COMPONENT_SPHERE, args: 3, pop: 0xc, reads: &[], low_args: false },
];

fn callee(target: u32) -> &'static Callee {
    CALLEES.iter().find(|c| c.target == target).unwrap_or_else(|| panic!("an unexpected callout {target:#x}"))
}

/// What a stub does: its memory effect through `write`, and its `eax`.
fn answer(target: u32, gpr: [u32; 8], args: &[u32], sphere: bool, write: &mut dyn FnMut(u32, u32)) -> u32 {
    match target {
        addr::RIGID_LINEAR | addr::RIGID_ANGULAR => {
            let base = if target == addr::RIGID_ANGULAR { 10.0 } else { 0.0 };
            for k in 0..3 {
                write(gpr[1] + 4 * k, (base + gpr[0] as f32 * 0.5 + k as f32).to_bits());
            }
            0x01d0_0000 ^ gpr[0]
        }
        bounds::COMPONENT_SPHERE => {
            if sphere {
                for (k, v) in [1.5f32, -2.25, 3.0].iter().enumerate() {
                    write(args[1] + 4 * k as u32, v.to_bits());
                }
                write(args[2], 0.75f32.to_bits());
            }
            0xabc0_0000 | u32::from(sphere)
        }
        t => 0x5150_0000 | (t & 0xffff),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Call {
    target: u32,
    regs: Vec<u32>,
    args: Vec<u32>,
}

fn call(target: u32, gpr: [u32; 8], args: Vec<u32>) -> Call {
    let c = callee(target);
    let args = if c.low_args { args.iter().map(|a| a & 0xff).collect() } else { args };
    Call { target, regs: c.reads.iter().map(|&r| gpr[r]).collect(), args }
}

struct Case {
    name: String,
    point: u32,
    entry: fn(Cx) -> EntryFuture,
    writes: Writes,
    /// `eax, ecx, edx, ebx, esp (ignored), ebp, esi, edi`.
    gpr: [u32; 8],
    stack: Vec<u32>,
    /// `1d44f0`'s answer.
    sphere: bool,
    mask: u32,
}

struct Outcome {
    eax: u32,
    pop: u32,
    calls: Vec<Call>,
    memory: Vec<Vec<u8>>,
    /// The register-level and lifted sides' general registers at the end.
    gpr: Option<[u32; 8]>,
}

fn regions() -> impl Iterator<Item = (u32, u32)> {
    PAGES.into_iter().chain([(SYN, SYN_LEN)])
}

/// The constant pages as the image holds them (zero without one) and the
/// synthetic region zeroed: every side starts from these bytes.
fn base() -> Writes {
    let image = Image::get();
    let mut w = Writes::new();
    for (at, len) in PAGES {
        let bytes = match image {
            Some(i) => i.ram.bytes[at as usize..(at + len) as usize].to_vec(),
            None => vec![0; len as usize],
        };
        w.push((at, bytes));
    }
    w.push((SYN, vec![0; SYN_LEN as usize]));
    w
}

fn register(case: &Case, base: &Writes) -> Outcome {
    let mut g = Guest::new();
    for (at, len) in regions().chain([(STACK - 0x1800, 0x2000)]) {
        g.map_zeroed(at, len, Permissions::RW).unwrap();
    }
    for (at, b) in base.iter().chain(&case.writes) {
        g.write_bytes(*at, b, 1).unwrap();
    }
    g.set_u32(STACK, CALLER).unwrap();
    for (i, a) in case.stack.iter().enumerate() {
        g.set_u32(STACK + 4 + 4 * i as u32, *a).unwrap();
    }
    let r = case.gpr;
    let mut c = CpuAbi { esp: STACK, mxcsr: 0x1f80, ..Default::default() };
    c.x87.control = 0x027f;
    (c.eax, c.ecx, c.edx, c.ebx, c.ebp, c.esi, c.edi) = (r[0], r[1], r[2], r[3], r[5], r[6], r[7]);
    let x87 = (c.x87.st, c.x87.status, c.x87.tag);
    let table = Table::new(objects::BODIES.iter().filter(|b| b.point.base == case.point)).expect("one body");
    let mut calls = Vec::new();
    let mut out = objects::drive(&mut c, &mut g, &table, case.point).unwrap();
    while out.kind == CALL {
        assert!(calls.len() < 16, "{}: register-level: too many callouts", case.name);
        let sp = c.esp;
        let gpr = [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi];
        let k = callee(out.target_pc);
        let args: Vec<u32> = (0..k.args).map(|i| g.u32(sp + 4 + 4 * i).unwrap()).collect();
        let eax = answer(out.target_pc, gpr, &args, case.sphere, &mut |at, v| g.set_u32(at, v).unwrap());
        calls.push(call(out.target_pc, gpr, args));
        c.eax = eax;
        c.esp = sp + 4 + k.pop;
        out = objects::drive(&mut c, &mut g, &table, out.resume_pc).unwrap();
    }
    assert_eq!(out.target_pc, CALLER, "{}: register-level: returned elsewhere", case.name);
    assert_eq!((c.x87.st, c.x87.status, c.x87.tag), x87, "{}: register-level: the x87 stack", case.name);
    let memory = regions()
        .map(|(at, len)| {
            let mut v = vec![0; len as usize];
            g.read_bytes(at, &mut v, 1).unwrap();
            v
        })
        .collect();
    Outcome {
        eax: c.eax,
        pop: c.esp - STACK - 4,
        calls,
        memory,
        gpr: Some([c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi]),
    }
}

fn word(ram: &mut ir::interp::FlatMemory, at: u32) -> u32 {
    let mut b = [0; 4];
    ram.read(at, &mut b).unwrap_or_else(|e| panic!("lifted: read {at:#x}: {e:?}"));
    u32::from_le_bytes(b)
}

fn lifted(case: &Case, base: &Writes) -> Option<Outcome> {
    let image = Image::get()?;
    let mut code = image.original();
    code.prime(case.point);
    let mut ram = image.ram.clone();
    for (at, b) in base.iter().chain(&case.writes) {
        assert!(ram.load(*at, b), "{}: {at:#x} is outside the image's RAM", case.name);
    }
    assert!(ram.load(STACK, &HARNESS_EXIT.to_le_bytes()));
    for (i, a) in case.stack.iter().enumerate() {
        assert!(ram.load(STACK + 4 + 4 * i as u32, &a.to_le_bytes()));
    }
    let mut cpu = Cpu { eip: case.point, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    cpu.gpr = case.gpr;
    cpu.gpr[4] = STACK;
    let x87 = (cpu.x87.st, cpu.x87.status, cpu.x87.tag);
    let mut calls = Vec::new();
    let mut steps = 0;
    while cpu.eip != HARNESS_EXIT {
        steps += 1;
        assert!(steps < STEPS, "{}: the lifted body ran past {STEPS} steps at {:#x}", case.name, cpu.eip);
        if let Some(k) = CALLEES.iter().find(|k| k.target == cpu.eip) {
            let esp = cpu.gpr[4];
            let args: Vec<u32> = (0..k.args).map(|i| word(&mut ram, esp + 4 + 4 * i)).collect();
            let gpr = cpu.gpr;
            let eax = answer(k.target, gpr, &args, case.sphere, &mut |at, v| {
                assert!(ram.load(at, &v.to_le_bytes()), "lifted: effect at {at:#x}");
            });
            calls.push(call(k.target, gpr, args));
            cpu.eip = word(&mut ram, esp);
            cpu.gpr[4] = esp + 4 + k.pop;
            cpu.gpr[0] = eax;
            continue;
        }
        step(&mut code, &mut cpu, &mut ram).unwrap_or_else(|e| panic!("{}: the lifted body: {e}", case.name));
    }
    assert_eq!((cpu.x87.st, cpu.x87.status, cpu.x87.tag), x87, "{}: lifted: the x87 stack", case.name);
    let memory = regions()
        .map(|(at, len)| {
            let mut v = vec![0; len as usize];
            ram.read(at, &mut v).unwrap();
            v
        })
        .collect();
    Some(Outcome { eax: cpu.gpr[0], pop: cpu.gpr[4] - STACK - 4, calls, memory, gpr: Some(cpu.gpr) })
}

fn typed(case: &Case, base: &Writes) -> Outcome {
    let mut g = FakeGuest::new();
    for (at, len) in regions() {
        g.map(at, len);
    }
    g.map(STACK - 0x800, 0x1000);
    for (at, b) in base.iter().chain(&case.writes) {
        g.put(*at, b);
    }
    g.put_u32(STACK, CALLER);
    for (i, a) in case.stack.iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    let r = case.gpr;
    let regs = Regs { eax: r[0], ecx: r[1], edx: r[2], ebx: r[3], esp: STACK, ebp: r[5], esi: r[6], edi: r[7], ..Default::default() };
    let mut calls = Vec::new();
    let entry: &EntryFn = &case.entry;
    let run = testing::run(entry, g, regs, |c: &GuestCall, mem: &mut dyn GuestMemory| {
        let k = callee(c.target);
        for &i in k.reads {
            let set = [c.eax, c.ecx, c.edx, c.ebx, None, None, c.esi, c.edi][i];
            assert!(set.is_some(), "{}: the typed call to {:#x} leaves register {i} unset", case.name, c.target);
        }
        assert_eq!(c.args.len() as u32, k.args, "{}: the typed call to {:#x}: its argument count", case.name, c.target);
        let gpr = [c.eax, c.ecx, c.edx, c.ebx, None, None, c.esi, c.edi].map(|v| v.unwrap_or(0));
        let eax = answer(c.target, gpr, &c.args, case.sphere, &mut |at, v| {
            mem.write(at, &v.to_le_bytes()).unwrap_or_else(|e| panic!("typed: effect at {at:#x}: {e:?}"));
        });
        calls.push(call(c.target, gpr, c.args.clone()));
        Regs { eax, ..Default::default() }
    });
    let ret = run.result.clone().unwrap_or_else(|e| panic!("{}: the typed entry: {e}", case.name));
    let memory = regions()
        .map(|(at, len)| run.guest.bytes(at, len as usize).unwrap_or_else(|e| panic!("typed read {at:#x}: {e:?}")))
        .collect();
    Outcome { eax: ret.eax, pop: u32::from(ret.pop), calls, memory, gpr: None }
}

/// The first differing byte of each region, for the failure message.
fn differ(a: &Outcome, b: &Outcome) -> Vec<String> {
    regions()
        .zip(a.memory.iter().zip(&b.memory))
        .filter_map(|((at, _), (x, y))| {
            x.iter().zip(y).position(|(p, q)| p != q).map(|i| format!("{:#x}: {:#04x} vs {:#04x}", at + i as u32, x[i], y[i]))
        })
        .collect()
}

fn agree(case: &Case, what: &str, a: &Outcome, b: &Outcome) {
    let n = &case.name;
    assert_eq!(a.calls, b.calls, "{n}: {what}: the callouts");
    assert_eq!((a.eax & case.mask, a.pop), (b.eax & case.mask, b.pop), "{n}: {what}: eax and the bytes popped");
    assert!(differ(a, b).is_empty(), "{n}: {what}: memory differs at {:?}", differ(a, b));
}

/// Runs every side of `case`; the callout targets made, for coverage.
fn check(case: &Case) -> (u32, Vec<u32>) {
    let base = base();
    let typed = typed(case, &base);
    let old = register(case, &base);
    agree(case, "typed vs register-level", &typed, &old);
    let r = case.gpr;
    let kept = |g: [u32; 8]| (g[3], g[5], g[6], g[7]);
    assert_eq!(kept(old.gpr.unwrap()), (r[3], r[5], r[6], r[7]), "{}: register-level: EBX, EBP, ESI, EDI", case.name);
    if let Some(l) = lifted(case, &base) {
        agree(case, "typed vs lifted", &typed, &l);
        assert_eq!(l.gpr, old.gpr, "{}: lifted vs register-level: the general registers", case.name);
    }
    (typed.eax & case.mask, typed.calls.iter().map(|c| c.target).collect())
}

// ---- the seeded world ---------------------------------------------------

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

/// A float from `r` that is sometimes NaN.
fn float(r: &mut Rng) -> f32 {
    if r.next() % 16 == 0 { f32::NAN } else { r.float() }
}

/// Seeded objects, definition, component and constants: the object (slot
/// 1), unparented or with a parent (slot 2) that may have its own (slot 3).
struct World {
    w: Writes,
    /// The object's radius, when the case keeps its partition sphere.
    steady: bool,
}

fn world(r: &mut Rng) -> World {
    let mut w = Writes::new();
    // The constants.
    putf(&mut w, addr::ONE, 1.0);
    let (low, high) = [(-50.0f32, 50.0f32), (-1.0, 1.0), (0.5, 1.5)][r.next() as usize % 3];
    putf(&mut w, addr::WORLD_LOW, low);
    putf(&mut w, addr::WORLD_HIGH, high);
    putf(&mut w, bounds::ZERO, 0.0);
    let steady = r.next() % 4 == 0;
    putf(&mut w, bounds::MOVED, if steady { 1.0e30 } else { [0.0f32, 0.0625, 1.0][r.next() as usize % 3] });
    put(&mut w, addr::ZERO_VECTOR, ZERO_VEC);
    for k in 0..3 {
        putf(&mut w, ZERO_VEC + 4 * k, r.float());
    }
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x20, 8);
    put(&mut w, ARRAY + 0x44, HEADERS);
    for (i, b) in BODIES.iter().enumerate() {
        put(&mut w, HEADERS + 12 * (i as u32 + 1) + 8, *b);
    }
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + 2 * 16 + 8, DEF);
    put(&mut w, addr::COMPONENTS, COMPS);
    put(&mut w, COMPS + 0x44, COMP_DATA);
    put8(&mut w, RECORD + 0x18, [0xffu8, 0, 2, 5][r.next() as usize % 4]);
    put(&mut w, RECORD + 0x74, [0u32, 3, 5][r.next() as usize % 3]);

    // The definition.
    let radius = if steady { 0.75 } else { r.float() };
    let bit12 = if r.next() % 2 == 0 { 0x1000u16 } else { 0 };
    let flags = bit12 | (r.next() as u16 & 0xefff);
    put16(&mut w, DEF + 2, flags);
    putf(&mut w, DEF + 4, radius);
    for k in 0..3 {
        putf(&mut w, DEF + 8 + 4 * k, r.float());
        putf(&mut w, DEF + 0x24 + 4 * k, r.float());
    }
    let dynamic = if steady { [0.0, radius][r.next() as usize % 2] } else { [0.0f32, -0.0, -1.0, 0.5, r.float(), f32::NAN][r.next() as usize % 6] };
    putf(&mut w, DEF + 0x20, dynamic);

    // The bodies.
    let parents = r.next() % 3;
    for (i, &b) in BODIES.iter().enumerate() {
        for off in (0..0x12c).step_by(4) {
            putf(&mut w, b + off, r.float());
        }
        put(&mut w, b, 0xe000_0002);
        put(&mut w, b + 4, r.next() & !0x100 | if r.next() % 2 == 0 { 0x100 } else { 0 });
        let parent = match i {
            0 if parents > 0 => handle(1),
            1 if parents > 1 => handle(2),
            _ => NONE,
        };
        put(&mut w, b + 0x14, parent);
        put8(&mut w, b + 0x18, [0xffu8, 0, 1, 3][r.next() as usize % 4]);
        let scale = if steady && i == 0 { 1.0 } else { [1.0f32, 1.0, 0.5, 2.0, f32::NAN, r.float()][r.next() as usize % 6] };
        putf(&mut w, b + 0xa0, scale);
        put8(&mut w, b + 0xaa, [11u8, 11, 0, 2, 43][r.next() as usize % 5]);
        put(&mut w, b + 0xb4, if r.next() % 3 == 0 { NONE } else { 0xe200_0001 });
        put8(&mut w, b + 0xc0, (r.next() as u8) & 0x40 | 0x81);
        put8(&mut w, b + 0xc1, (r.next() % 3 == 0) as u8);
        put(&mut w, b + 0xd4, if r.next() % 3 == 0 { NONE } else { 0x00ab_0000 | i as u32 });
        put16(&mut w, b + 0x116, NODES as u16);
        // Node matrices -1 to 4: the scale, nine basis words, the
        // translation.
        for node in 0..6u32 {
            let m = b + NODES - 0x34 + 0x34 * node;
            putf(&mut w, m, [1.0f32, 1.0, 0.5, 2.0, f32::NAN, r.float()][r.next() as usize % 6]);
            for k in 1..13 {
                putf(&mut w, m + 4 * k, float(r));
            }
        }
    }
    if steady {
        // The partition sphere holds when the registered radius is the one
        // computed (scale 1 × 0.75, or the component's 0.75).
        putf(&mut w, BODIES[0] + 0x4c, radius);
    }

    // The input vectors and the outputs' old contents.
    for off in (0..0x50).step_by(4) {
        putf(&mut w, IN + off, float(r));
        putf(&mut w, OUT + off, r.float());
    }
    World { w, steady }
}

fn junk(r: &mut Rng) -> [u32; 8] {
    [r.next(), r.next(), r.next(), 0xb0b0_0003, 0, 0xb9b9_0005, 0x5151_0006, 0xd1d1_0007]
}

fn byte_flag(r: &mut Rng) -> u32 {
    (r.next() & 0xffff_ff00) | (r.next() % 2)
}

fn e_set_transform(cx: Cx) -> EntryFuture {
    Box::pin(set_transform_entry(cx))
}
fn e_set_velocity(cx: Cx) -> EntryFuture {
    Box::pin(set_velocity_entry(cx))
}
fn e_world_position(cx: Cx) -> EntryFuture {
    Box::pin(world_position_entry(cx))
}
fn e_world_basis(cx: Cx) -> EntryFuture {
    Box::pin(world_basis_entry(cx))
}
fn e_root_velocity(cx: Cx) -> EntryFuture {
    Box::pin(root_velocity_entry(cx))
}
fn e_bounds(cx: Cx) -> EntryFuture {
    Box::pin(bounds_entry(cx))
}

const SEEDS: u32 = 300;

/// Runs `SEEDS` cases of one entry; the answers and callout targets seen.
fn sweep(
    what: &str,
    point: &points::Point,
    entry: fn(Cx) -> EntryFuture,
    mask: u32,
    shape: impl Fn(&mut Rng, &mut [u32; 8]) -> Vec<u32>,
) -> (std::collections::BTreeSet<u32>, std::collections::BTreeSet<u32>, u32) {
    let mut answers = std::collections::BTreeSet::new();
    let mut targets = std::collections::BTreeSet::new();
    let mut steady = 0;
    for seed in 1..=SEEDS {
        let mut r = Rng::new(seed ^ point.base);
        let World { w, steady: s } = world(&mut r);
        let mut gpr = junk(&mut r);
        let stack = shape(&mut r, &mut gpr);
        let case = Case {
            name: format!("{what} seed {seed}"),
            point: point.base,
            entry,
            writes: w,
            gpr,
            stack,
            sphere: r.next() % 2 == 0,
            mask,
        };
        let (eax, calls) = check(&case);
        answers.insert(eax);
        targets.extend(calls);
        steady += u32::from(s && eax == 0);
    }
    (answers, targets, steady)
}

fn opt(r: &mut Rng, p: u32) -> u32 {
    if r.next() % 4 == 0 { 0 } else { p }
}

#[test]
fn world_position_matches() {
    sweep("b9dd0", &points::OBJECT_WORLD_POSITION, e_world_position, NONE, |_, g| {
        g[0] = handle(0);
        g[6] = OUT;
        vec![]
    });
}

#[test]
fn world_basis_matches() {
    sweep("b9fc0", &points::OBJECT_WORLD_BASIS, e_world_basis, 0, |r, g| {
        g[0] = handle(0);
        g[6] = opt(r, OUT);
        g[7] = opt(r, OUT + 0x10);
        vec![]
    });
}

#[test]
fn root_velocity_matches() {
    let (_, targets, _) = sweep("ba1d0", &points::OBJECT_ROOT_VELOCITY, e_root_velocity, 0, |r, g| {
        g[0] = handle(0);
        g[1] = opt(r, OUT);
        vec![opt(r, OUT + 0x10)]
    });
    for t in [addr::RIGID_LINEAR, addr::RIGID_ANGULAR] {
        assert!(targets.contains(&t), "no seed reached {t:#x}");
    }
}

#[test]
fn set_velocity_matches() {
    let (_, targets, _) = sweep("b7740", &points::OBJECT_SET_VELOCITY, e_set_velocity, 0, |r, g| {
        g[0] = handle(0);
        g[1] = opt(r, IN + 0x30);
        g[7] = opt(r, IN + 0x40);
        vec![byte_flag(r)]
    });
    assert!(targets.contains(&addr::REPLICATION_DIRTY), "no seed marked the entity dirty");
}

#[test]
fn set_transform_matches() {
    let (answers, targets, _) = sweep("b7430", &points::OBJECT_SET_TRANSFORM, e_set_transform, 0xff, |r, _| {
        let forward = opt(r, IN + 0x10);
        let up = if forward == 0 { 0 } else { IN + 0x20 };
        vec![handle(0), opt(r, IN), forward, up, r.next() % 3, byte_flag(r), byte_flag(r), r.next(), byte_flag(r)]
    });
    assert_eq!(answers.len(), 2, "both answers: {answers:?}");
    for t in transforms::SET_TRANSFORM_CALLS {
        assert!(targets.contains(t), "no seed reached {t:#x}");
    }
}

#[test]
fn bounds_match() {
    let (answers, targets, steady) = sweep("bdef0", &points::OBJECT_BOUNDS, e_bounds, 0xff, |_, _| vec![handle(0)]);
    assert_eq!(answers.len(), 2, "both answers: {answers:?}");
    assert!(steady > 0, "no seed kept its partition sphere");
    for t in bounds::GUEST_CALLS {
        assert!(targets.contains(t), "no seed reached {t:#x}");
    }
}
