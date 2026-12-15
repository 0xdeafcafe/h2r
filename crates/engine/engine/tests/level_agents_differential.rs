//! The level-mesh collision agents (`engine::havok_level_agents`,
//! docs/engine/sim-havok/havok-level-agents.md) against the lifted
//! originals: the child-list update `0x2e96a0`, the BV-tree agent
//! `0x2ea410`, the three reversed agents `0x2eb990`, `0x2faa60`,
//! `0x2fb910`, and the sphere welding agent `0x2fb150`.
//!
//! Seeded worlds are laid out in the image's RAM. Every virtual the
//! functions reach (the shapes', the tree's query, the filter, the
//! dispatcher's create, the child agents', the memory system's and the
//! contact manager's) is a stub address in a vtable in guest memory, and
//! the closest-feature query `0x308d90`, the welding agent `0x2fa2f0` and
//! (for the reversed agents) the direct process calls are answered at
//! their own addresses: both sides call the same things and get the same
//! answers, which depend only on the arguments' values and the memory they
//! point at (a stack pointer's address differs, its contents do not). The
//! lifted side runs every other callee (the relative transform, the sort,
//! the LIFO arrays, the regrowth, `0x2e90f0`, `0x2f0f70`) as retail does.
//!
//! Compared: each stub's calls in order (stack addresses masked, the
//! words they point at included), eax, esp and the callee-saved
//! registers, MXCSR, the x87 control, status and tag words, and every
//! byte of RAM outside the dead stack below the entry. The x87 data
//! registers are not compared: what the balanced `fld`/`fstp` pairs leave
//! in empty slots is unobservable without `fsave`. The timer stream runs
//! open in some seeds, the interpreter's `rdtsc` and the entries' counter
//! counting from the same value. Without the image the tests return.
#![cfg(feature = "differential")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use engine::havok_level_agents::{children, reversed, sphere_weld, tree};
use guest_layout::entry::{self, Cx, EntryFuture, Mem, Regs, Step};
use guest_layout::memory::{FlatMemory as Guest, GuestMemory};
use ir::interp::{Cpu, FlatMemory};
use lifted::Code;
use lifted::image::{Image, Rng};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
/// Below the entry: the frames, dead at the return.
const DEAD: u32 = STACK - 0x2_0000;
const EXIT: u32 = 0xffff_fffc;
const TSC: u64 = 0x0000_0012_3456_7000;

// The stubs, one per behaviour, 16 bytes apart.
const STUBS: u32 = 0x0060_0000;
const S_TYPE: u32 = STUBS;
const S_AABB: u32 = STUBS + 0x10;
const S_QUERY: u32 = STUBS + 0x20;
const S_CHILD_SHAPE: u32 = STUBS + 0x30;
const S_FILTER: u32 = STUBS + 0x40;
const S_CREATE: u32 = STUBS + 0x50;
const S_PROCESS: u32 = STUBS + 0x60;
const S_DESTROY: u32 = STUBS + 0x70;
const S_ALLOC: u32 = STUBS + 0x80;
const S_FREE: u32 = STUBS + 0x90;
const S_LIFO_ALLOC: u32 = STUBS + 0xa0;
const S_LIFO_FREE: u32 = STUBS + 0xb0;
const S_ADD: u32 = STUBS + 0xc0;
const S_REMOVE: u32 = STUBS + 0xd0;
/// Answered at their own addresses.
const CLOSEST: u32 = sphere_weld::CLOSEST;
const WELD: u32 = reversed::WELD;

// The vtables.
const SHAPE_VT: u32 = 0x0060_0200;
const AGENT_VT: u32 = 0x0060_0280;
const FILTER_VT: u32 = 0x0060_02c0;
const MEM_VT: u32 = 0x0060_0300;
const MANAGER_VT: u32 = 0x0060_0380;
// The objects.
const MEM_OBJ: u32 = 0x0060_0400;
const MANAGER: u32 = 0x0060_0440;
const FILTER: u32 = 0x0060_0460;
const ARENA_NEXT: u32 = 0x0060_0480;
const ID_NEXT: u32 = 0x0060_0484;
const FS: u32 = 0x0060_0500;
const DISPATCHER: u32 = 0x0060_1000;
const A: u32 = 0x0060_3000;
const B: u32 = 0x0060_3040;
const MOTION_A: u32 = 0x0060_3100;
const MOTION_B: u32 = 0x0060_3200;
const SHAPE_A: u32 = 0x0060_3300;
const TREE: u32 = 0x0060_3340;
const CONTAINER: u32 = 0x0060_3380;
const CHILD_SHAPES: u32 = 0x0060_3400;
const AGENT: u32 = 0x0060_4000;
const CHILDREN: u32 = 0x0060_4100;
const CHILD_AGENTS: u32 = 0x0060_5000;
const INPUT: u32 = 0x0060_6000;
const LIMITS: u32 = 0x0060_6100;
const COLLECTOR: u32 = 0x0060_6200;
const POINTS: u32 = 0x0060_6210;
const AABB_SRC: u32 = 0x0060_6300;
const QUERY_COUNT: u32 = 0x0060_63fc;
const QUERY_KEYS: u32 = 0x0060_6400;
const POINT_DATA: u32 = 0x0060_7000;
const STREAM: u32 = 0x0060_8000;
const LIFO: u32 = 0x0062_0000;
const ARENA: u32 = 0x0064_0000;

const MEMORY: u32 = 0x0048_0118;
const CACHE_ON: u32 = 0x0046_1f08;
const LINEAR: u32 = 0x0048_0398;
const STREAM_HEAD: u32 = 0x0048_0154;
const STREAM_END: u32 = 0x0048_0158;
const EMPTY_AGENT: u32 = children::EMPTY_AGENT;
const SPHERE_POLYGON: u32 = sphere_weld::SPHERE_TRIANGLE_CREATE;
const NOT_OWNED: u32 = 0x8000_0000;
const NO_ID: u32 = 0xffff;
/// A child shape's type a sphere-against-polygon agent serves, and one it
/// does not.
const POLYGON: u32 = 3;
const OTHER: u32 = 5;
const SPHERE: u32 = 1;

/// One stub's call: the stub, `ecx` (0 for a cdecl callee), the arguments
/// with stack addresses masked, the words the call reads, and `eax`.
#[derive(Debug, PartialEq, Eq)]
struct Call {
    stub: u32,
    ecx: u32,
    args: Vec<u32>,
    read: Vec<u32>,
    eax: u32,
}

fn masked(v: u32) -> u32 {
    if (DEAD..STACK).contains(&v) { 0x57ac_0000 } else { v }
}

/// The stub at `at`: its argument count and whether it pops them (thiscall
/// and stdcall; cdecl leaves them). `None` for an address the lifted side
/// runs.
fn stub(at: u32, direct: Option<u32>) -> Option<(usize, bool)> {
    Some(match at {
        S_TYPE | S_DESTROY => (0, true),
        S_AABB => (3, true),
        S_QUERY | S_CHILD_SHAPE | S_ALLOC | S_LIFO_FREE => (2, true),
        S_FILTER => (6, true),
        S_CREATE => (4, false),
        S_PROCESS | S_ADD => (4, true),
        S_FREE => (3, true),
        S_LIFO_ALLOC | S_REMOVE => (1, true),
        CLOSEST => (4, false),
        WELD => (4, true),
        _ if Some(at) == direct => (4, true),
        _ => return None,
    })
}

fn words(m: &dyn GuestMemory, at: u32, n: u32) -> Vec<u32> {
    (0..n).map(|i| m.u32(at.wrapping_add(4 * i)).unwrap_or(0xbad0_bad0)).collect()
}

fn arena(m: &mut dyn GuestMemory, bytes: u32) -> u32 {
    let p = m.u32(ARENA_NEXT).unwrap();
    m.set_u32(ARENA_NEXT, p.wrapping_add((bytes.wrapping_add(15)) & !15)).unwrap();
    p
}

fn f(v: u32) -> f32 {
    f32::from_bits(v)
}

/// Appends `n` points to the collector `{[collector]: {data, count, cap}}`,
/// each `0x30` bytes, their normals from `seed` (room is laid out).
fn append_points(m: &mut dyn GuestMemory, collector: u32, n: u32, seed: u32) {
    let array = m.u32(collector).unwrap();
    for i in 0..n {
        let count = m.u32(array + 4).unwrap();
        let p = m.u32(array).unwrap() + 0x30 * count;
        for k in 0..12 {
            let w = seed.wrapping_mul(0x9e37_79b9).wrapping_add(i * 31 + k);
            let v = (((w >> 8) & 0xffff) as f32 / 4096.0 - 8.0).to_bits();
            m.set_u32(p + 4 * k, v).unwrap();
        }
        m.set_u32(array + 4, count + 1).unwrap();
    }
}

/// Answers the stub at `at` called with `ecx` and `args`, as both sides
/// see it.
fn service(m: &mut dyn GuestMemory, at: u32, ecx: u32, args: &[u32], log: &mut Vec<Call>) -> u32 {
    let mut read = Vec::new();
    let eax = match at {
        S_TYPE => m.u32(ecx + 4).unwrap(),
        S_AABB => {
            // The relative transform and the widened tolerance are logged;
            // the AABB is the seed's.
            read = words(m, args[0], 16);
            for k in 0..8 {
                let v = m.u32(AABB_SRC + 4 * k).unwrap();
                m.set_u32(args[2] + 4 * k, v).unwrap();
            }
            0
        }
        S_QUERY => {
            read = words(m, args[0], 8);
            let q = args[1];
            let n = m.u32(QUERY_COUNT).unwrap();
            for i in 0..n {
                let key = m.u32(QUERY_KEYS + 4 * i).unwrap();
                let (count, cap) = (m.u32(q + 4).unwrap(), m.u32(q + 8).unwrap());
                if count == cap & !NOT_OWNED {
                    let grown = ((cap & !NOT_OWNED) * 2).max(count + 1);
                    let block = arena(m, grown * 4);
                    let old = m.u32(q).unwrap();
                    for k in 0..count {
                        let w = m.u32(old + 4 * k).unwrap();
                        m.set_u32(block + 4 * k, w).unwrap();
                    }
                    m.set_u32(q, block).unwrap();
                    m.set_u32(q + 8, grown).unwrap();
                }
                let data = m.u32(q).unwrap();
                m.set_u32(data + 4 * count, key).unwrap();
                m.set_u32(q + 4, count + 1).unwrap();
            }
            0
        }
        S_CHILD_SHAPE => {
            m.set_u32(args[1], args[0]).unwrap();
            CHILD_SHAPES + 0x40 * (args[0] % 16)
        }
        S_FILTER => {
            read = words(m, args[3], 4);
            let keep = args[5].wrapping_mul(2_654_435_761) >> 30 != 0;
            m.set_u8(args[0], u8::from(keep)).unwrap();
            args[0]
        }
        S_CREATE => {
            read = words(m, args[1], 4);
            let agent = arena(m, 0x40);
            m.set_u32(agent, AGENT_VT).unwrap();
            m.set_u32(agent + 0xc, NO_ID).unwrap();
            agent
        }
        S_PROCESS => {
            read = words(m, args[1], 4);
            append_points(m, args[3], 1, args[1].wrapping_add(ecx));
            0
        }
        S_DESTROY => 0,
        S_ALLOC => arena(m, args[0]),
        S_FREE => args[1].wrapping_mul(3) ^ args[0],
        S_LIFO_ALLOC => arena(m, args[0]),
        S_LIFO_FREE => args[0] ^ args[1],
        S_ADD => {
            read = words(m, args[1], 4);
            read.extend(words(m, args[3], 8));
            let id = m.u32(ID_NEXT).unwrap();
            m.set_u32(ID_NEXT, id + 1).unwrap();
            if id % 4 == 3 { NO_ID } else { id & 0xffff }
        }
        S_REMOVE => 0,
        CLOSEST => {
            read = words(m, args[0], 4);
            read.extend(words(m, args[1], 12));
            let w = read[4] ^ read[9];
            let normal = [0.0f32, (w & 0xff) as f32 / 512.0, 1.0, 0.0];
            for (k, v) in normal.into_iter().enumerate() {
                m.set_u32(args[3] + 4 * k as u32, v.to_bits()).unwrap();
            }
            m.set_u32(args[3] + 0x10, (((w >> 8) & 0xff) as f32 / 160.0).to_bits()).unwrap();
            (w >> 16) & 1
        }
        _ => {
            // The welding agent and the reversed agents' direct calls.
            append_points(m, args[3], 1 + args[0] % 3, args[1] ^ ecx);
            args[2] ^ 0x5a5a
        }
    };
    let cdecl = matches!(at, S_CREATE | CLOSEST);
    log.push(Call { stub: at, ecx: if cdecl { 0 } else { masked(ecx) }, args: args.iter().map(|&a| masked(a)).collect(), read, eax });
    eax
}

/// The guest memory of `bytes`, for [`service`] on the lifted side.
fn as_guest(mem: &mut FlatMemory, f: impl FnOnce(&mut dyn GuestMemory) -> u32) -> u32 {
    let mut g = Guest { base: mem.base, bytes: std::mem::take(&mut mem.bytes) };
    let r = f(&mut g);
    mem.bytes = g.bytes;
    r
}

/// The lifted original from `cpu.eip` to its return, every stub answered.
fn run_lifted(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory, direct: Option<u32>, log: &mut Vec<Call>) {
    for _ in 0..20_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        if let Some((n, pops)) = stub(cpu.eip, direct) {
            let sp = cpu.gpr[4];
            let args: Vec<u32> = (0..n as u32).map(|i| mem.read_u32(sp + 4 + 4 * i).unwrap()).collect();
            let (at, ecx) = (cpu.eip, cpu.gpr[1]);
            cpu.gpr[0] = as_guest(mem, |m| service(m, at, ecx, &args, log));
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 4 + if pops { 4 * n as u32 } else { 0 };
            continue;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

/// The native side's memory, with the guest's counter.
struct Native {
    mem: Arc<Mutex<Guest>>,
    tsc: AtomicU64,
}

impl Mem for Native {
    fn with(&self, f: &mut dyn FnMut(&mut dyn GuestMemory)) {
        self.mem.with(f)
    }
    fn tsc(&self) -> Option<u64> {
        Some(self.tsc.fetch_add(1, Ordering::SeqCst))
    }
}

/// The float state the comparison reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fp {
    mxcsr: u32,
    control: u16,
    status: u16,
    tag: u16,
}

/// What a side ends with.
#[derive(Debug)]
struct End {
    eax: u32,
    esp: u32,
    saved: [u32; 4],
    fp: Fp,
    log: Vec<Call>,
    ram: Vec<u8>,
}

/// One case: the entry, `ecx`, the four arguments, the stubbed direct
/// callee and the float state at entry.
struct Case {
    point: u32,
    native: fn(Cx) -> EntryFuture,
    ecx: u32,
    args: [u32; 4],
    direct: Option<u32>,
    fp: Fp,
}

const SAVED: [u32; 4] = [0x1111_0001, 0x2222_0002, 0x3333_0003, 0x4444_0004];

fn lifted_side(code: &mut lifted::Original, base: &FlatMemory, c: &Case) -> End {
    let mut mem = base.clone();
    for (i, v) in [EXIT].into_iter().chain(c.args).enumerate() {
        assert!(mem.load(STACK + 4 * i as u32, &v.to_le_bytes()));
    }
    let [ebx, ebp, esi, edi] = SAVED;
    let mut cpu = Cpu { gpr: [0, c.ecx, 0, ebx, STACK, ebp, esi, edi], eip: c.point, fs_base: FS, ..Cpu::default() };
    cpu.mxcsr = c.fp.mxcsr;
    cpu.x87.control = c.fp.control;
    cpu.x87.status = c.fp.status;
    cpu.tsc = TSC;
    let mut log = Vec::new();
    run_lifted(code, &mut cpu, &mut mem, c.direct, &mut log);
    let fp = Fp { mxcsr: cpu.mxcsr, control: cpu.x87.control, status: cpu.x87.status, tag: cpu.x87.tag };
    End { eax: cpu.gpr[0], esp: cpu.gpr[4], saved: [cpu.gpr[3], cpu.gpr[5], cpu.gpr[6], cpu.gpr[7]], fp, log, ram: mem.bytes }
}

fn native_side(base: &FlatMemory, c: &Case, tag: u16) -> End {
    let mut g = Guest { base: base.base, bytes: base.bytes.clone() };
    for (i, v) in [EXIT].into_iter().chain(c.args).enumerate() {
        g.set_u32(STACK + 4 * i as u32, v).unwrap();
    }
    let mem = Arc::new(Mutex::new(g));
    let [ebx, ebp, esi, edi] = SAVED;
    let regs = Regs { ecx: c.ecx, ebx, ebp, esi, edi, esp: STACK, ..Default::default() };
    let cx = Cx::with_mxcsr(Native { mem: Arc::clone(&mem), tsc: AtomicU64::new(TSC) }, regs, c.fp.mxcsr);
    let (mut mxcsr, mut status) = (c.fp.mxcsr, c.fp.status);
    let mut log = Vec::new();
    let mut body = (c.native)(cx.clone());
    let ret = loop {
        match entry::poll(&mut body, &cx) {
            Step::Done(r) => break r.unwrap_or_else(|e| panic!("{:#x}: {e:?}", c.point)),
            Step::Call(call) => {
                if let Some((and, or)) = call.mxcsr {
                    mxcsr = (mxcsr & and) | or;
                }
                if let Some((and, or)) = call.x87_status {
                    status = (status & and) | or;
                }
                let (n, _) = stub(call.target, c.direct).unwrap_or_else(|| panic!("{:#x}: an unstubbed call to {:#x}", c.point, call.target));
                assert_eq!(call.args.len(), n, "{:#x} to {:#x}: the argument count", c.point, call.target);
                let eax = service(&mut *mem.lock().unwrap(), call.target, call.ecx.unwrap_or(0), &call.args, &mut log);
                entry::resume(&cx, Regs { eax, ..Default::default() });
            }
        }
    };
    if let Some((and, or)) = ret.mxcsr {
        mxcsr = (mxcsr & and) | or;
    }
    if let Some((and, or)) = ret.x87_status {
        status = (status & and) | or;
    }
    drop(body);
    drop(cx);
    let ram = Arc::try_unwrap(mem).ok().expect("the entry holds no memory").into_inner().unwrap().bytes;
    let fp = Fp { mxcsr, control: c.fp.control, status, tag };
    End { eax: ret.eax, esp: STACK + 4 + u32::from(ret.pop), saved: SAVED, fp, log, ram }
}

/// Runs `c` both ways and compares the ends.
fn compare(code: &mut lifted::Original, base: &FlatMemory, c: &Case, what: &str) {
    let lifted = lifted_side(code, base, c);
    let native = native_side(base, c, lifted.fp.tag);
    let at = c.point;
    assert_eq!(native.log.len(), lifted.log.len(), "{what} {at:#x}: the number of stub calls\n lifted {:#x?}\n native {:#x?}", lifted.log, native.log);
    for (i, (l, n)) in lifted.log.iter().zip(&native.log).enumerate() {
        assert_eq!(n, l, "{what} {at:#x}: stub call {i}");
    }
    assert_eq!(native.eax, lifted.eax, "{what} {at:#x}: eax");
    assert_eq!(native.esp, lifted.esp, "{what} {at:#x}: esp");
    assert_eq!(lifted.saved, SAVED, "{what} {at:#x}: the lifted callee-saved registers");
    assert_eq!(native.saved, lifted.saved, "{what} {at:#x}: callee-saved registers");
    assert_eq!(lifted.fp.tag, 0xffff, "{what} {at:#x}: the lifted x87 stack is left empty");
    assert_eq!(native.fp, lifted.fp, "{what} {at:#x}: MXCSR and x87 (control, status, tag)");
    let dead = DEAD as usize..STACK as usize;
    let first = (0..lifted.ram.len())
        .find(|&i| !dead.contains(&i) && lifted.ram[i] != native.ram[i])
        .map(|i| (i, lifted.ram[i], native.ram[i]));
    assert_eq!(first, None, "{what} {at:#x}: the first different byte (address, lifted, native)");
}

fn put(m: &mut FlatMemory, at: u32, v: u32) {
    assert!(m.load(at, &v.to_le_bytes()), "{at:#x} is not RAM");
}

fn putf(m: &mut FlatMemory, at: u32, v: f32) {
    put(m, at, v.to_bits());
}

/// A small float, sometimes zero, sometimes negative.
fn small(r: &mut Rng) -> f32 {
    ((r.u32() % 4001) as f32 - 2000.0) / 512.0
}

/// The float state at entry: the step's MXCSR (every exception masked)
/// with a seeded rounding mode and stale flags, the game's x87 control
/// word, a seeded status word (condition codes and stale flags, the stack
/// empty).
fn entry_fp(r: &mut Rng) -> Fp {
    let rounding = (r.u32() % 4) << 13;
    let stale = r.u32() & 0x3f & if r.u32() % 2 == 0 { 0 } else { u32::MAX };
    let status = (r.u32() as u16) & (0x4000 | 0x0400 | 0x0200 | 0x0100 | 0x3f);
    Fp { mxcsr: 0x1f80 | rounding | stale, control: 0x027f, status, tag: 0xffff }
}

/// The world every case starts from: the stubs, vtables, objects, bodies,
/// shapes, input and collector; the agent's children and the query's keys
/// are the case's.
fn world(base: &FlatMemory, r: &mut Rng, polygon_agent: bool) -> FlatMemory {
    let mut m = base.clone();
    for i in 0..0x10 {
        put(&mut m, STUBS + 0x10 * i, 0xcccc_cccc);
    }
    for (vt, slot, stub) in [
        (SHAPE_VT, 0x14, S_TYPE),
        (SHAPE_VT, 0x18, S_AABB),
        (SHAPE_VT, 0x30, S_QUERY),
        (SHAPE_VT, 0x34, S_CHILD_SHAPE),
        (AGENT_VT, 0x10, S_PROCESS),
        (AGENT_VT, 0x14, S_DESTROY),
        (FILTER_VT, 0, S_FILTER),
        (MEM_VT, 0x10, S_ALLOC),
        (MEM_VT, 0x14, S_FREE),
        (MEM_VT, 0x24, S_LIFO_ALLOC),
        (MEM_VT, 0x28, S_LIFO_FREE),
        (MANAGER_VT, 4, S_ADD),
        (MANAGER_VT, 8, S_REMOVE),
    ] {
        put(&mut m, vt + slot, stub);
    }
    put(&mut m, MEMORY, MEM_OBJ);
    put(&mut m, MEM_OBJ, MEM_VT);
    put(&mut m, MEM_OBJ + 8, LIFO);
    put(&mut m, MEM_OBJ + 0xc, if r.u32() % 4 == 0 { 0x40 } else { 0x1_0000 });
    put(&mut m, MEM_OBJ + 0x14, if r.u32() % 3 == 0 { 0 } else { LIFO + 0x10 });
    put(&mut m, MANAGER, MANAGER_VT);
    put(&mut m, FILTER, FILTER_VT);
    put(&mut m, ARENA_NEXT, ARENA);
    put(&mut m, ID_NEXT, r.u32() % 8);
    put(&mut m, FS, 0x0060_0510);
    // The dispatcher: polygons against a sphere go to the
    // sphere-against-polygon agent, everything else to the stub.
    for i in 0..(32 * 32) {
        put(&mut m, DISPATCHER + 0x18c + 4 * i, S_CREATE);
    }
    // Only where no child is made: the update would call it.
    if polygon_agent {
        put(&mut m, DISPATCHER + 0x18c + 4 * ((SPHERE << 5) + POLYGON), SPHERE_POLYGON);
    }
    // The shared empty agent's destroy is a stub as well.
    put(&mut m, EMPTY_AGENT, AGENT_VT);
    // The bodies: A a sphere, B the tree, each with a seeded transform.
    put(&mut m, A, SHAPE_A);
    put(&mut m, A + 4, 0);
    put(&mut m, A + 8, MOTION_A);
    put(&mut m, B, TREE);
    put(&mut m, B + 4, 0x77);
    put(&mut m, B + 8, MOTION_B);
    for motion in [MOTION_A, MOTION_B] {
        // A rotation about z by a seeded angle, then a seeded translation.
        let (s, c) = (small(r) / 4.0).sin_cos();
        for (k, v) in [c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, small(r), small(r), small(r), 1.0].into_iter().enumerate() {
            putf(&mut m, motion + 0x20 + 4 * k as u32, v);
        }
    }
    put(&mut m, SHAPE_A, SHAPE_VT);
    put(&mut m, SHAPE_A + 4, SPHERE);
    putf(&mut m, SHAPE_A + 0xc, (r.u32() % 64) as f32 / 64.0 + 0.1);
    put(&mut m, TREE, SHAPE_VT);
    put(&mut m, TREE + 4, 9);
    put(&mut m, TREE + 0xc, CONTAINER);
    put(&mut m, CONTAINER, SHAPE_VT);
    // The sphere welding agent's wrapped tree is the container: its own
    // container is itself.
    put(&mut m, CONTAINER + 0xc, CONTAINER);
    for i in 0..16 {
        let s = CHILD_SHAPES + 0x40 * i;
        put(&mut m, s, SHAPE_VT);
        put(&mut m, s + 4, if r.u32() % 3 == 0 { OTHER } else { POLYGON });
        putf(&mut m, s + 0xc, (r.u32() % 16) as f32 / 64.0);
        for k in 0..12 {
            putf(&mut m, s + 0x10 + 4 * k, small(r));
        }
    }
    put(&mut m, INPUT, DISPATCHER);
    put(&mut m, INPUT + 4, FILTER);
    putf(&mut m, INPUT + 8, (r.u32() % 32) as f32 / 64.0);
    put(&mut m, INPUT + 0xc, LIMITS);
    putf(&mut m, LIMITS + 0xc, small(r).abs() / 4.0);
    put(&mut m, COLLECTOR, POINTS);
    put(&mut m, POINTS, POINT_DATA);
    put(&mut m, POINTS + 4, r.u32() % 3);
    put(&mut m, POINTS + 8, if r.u32() % 3 == 0 { 4 } else { 64 });
    for k in 0..8 {
        let v = small(r);
        putf(&mut m, AABB_SRC + 4 * k, if k < 4 { v - 1.0 } else { v + 1.0 });
    }
    // The timer stream: closed, or open for a few records.
    let open = r.u32() % 3 == 0;
    put(&mut m, STREAM_HEAD, STREAM);
    put(&mut m, STREAM_END, if open { STREAM + 12 * (r.u32() % 4) } else { STREAM });
    m.bytes[CACHE_ON as usize] = 0;
    m.bytes[LINEAR as usize] = u8::from(r.u32() % 2 == 0);
    m
}

/// The agent's children: `n` with ascending keys (some the empty agent),
/// the capacity owned or not, room exactly or more.
fn agent_children(m: &mut FlatMemory, r: &mut Rng, n: u32) -> Vec<u32> {
    let mut keys = Vec::new();
    let mut key = r.u32() % 4;
    for i in 0..n {
        keys.push(key);
        put(m, CHILDREN + 12 * i, key);
        put(m, CHILDREN + 12 * i + 4, r.u32());
        let agent = CHILD_AGENTS + 0x40 * i;
        put(m, agent, AGENT_VT);
        put(m, agent + 0xc, if r.u32() % 2 == 0 { NO_ID } else { r.u32() % 100 });
        put(m, CHILDREN + 12 * i + 8, if r.u32() % 5 == 0 { EMPTY_AGENT } else { agent });
        key += 1 + r.u32() % 5;
    }
    put(m, AGENT + 8, MANAGER);
    put(m, AGENT + 0xc, CHILDREN);
    put(m, AGENT + 0x10, n);
    let cap = n + r.u32() % 2;
    put(m, AGENT + 0x14, if r.u32() % 3 == 0 { cap | NOT_OWNED } else { cap });
    keys
}

/// The query's keys: some of `existing`, some new, shuffled; `many` past
/// the 128 inline keys.
fn query_keys(m: &mut FlatMemory, r: &mut Rng, existing: &[u32], new: bool, many: bool) {
    let mut keys: Vec<u32> = existing.iter().copied().filter(|_| r.u32() % 4 != 0).collect();
    if new {
        let extra = if many { 130 + r.u32() % 40 } else { r.u32() % 6 };
        let mut k = 1000;
        for _ in 0..extra {
            k += 1 + r.u32() % 3;
            keys.push(k);
        }
    }
    // Without new keys they stay in order, so the linear walk inserts
    // none either.
    if new {
        for i in (1..keys.len()).rev() {
            let j = r.u32() as usize % (i + 1);
            keys.swap(i, j);
        }
    }
    put(m, QUERY_COUNT, keys.len() as u32);
    for (i, k) in keys.iter().enumerate() {
        put(m, QUERY_KEYS + 4 * i as u32, *k);
    }
}

/// The agent's cached AABB: the stub's, so the cache test passes, or off
/// by more than the tolerance.
fn cache(m: &mut FlatMemory, r: &mut Rng, hit: bool) {
    m.bytes[CACHE_ON as usize] = 1;
    for k in 0..8 {
        let v = m.read_u32(AABB_SRC + 4 * k).unwrap();
        let v = if hit { v } else { (f(v) + 3.0).to_bits() };
        put(m, AGENT + 0x20 + 4 * k, v);
    }
    let _ = r;
}

fn image() -> Option<(&'static Image, FlatMemory, lifted::Original)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    let mut code = image.original();
    for f in [children::UPDATE, tree::PROCESS, sphere_weld::PROCESS, reversed::TREE_REVERSED, reversed::WELD_REVERSED, reversed::SPHERE_WELD_REVERSED] {
        code.prime(f);
    }
    Some((image, ram, code))
}

fn children_entry(cx: Cx) -> EntryFuture {
    children::entry(cx)
}

#[test]
fn the_child_list_update_matches_lifted() {
    let Some((_, base, mut code)) = image() else { return };
    for seed in 0..96u64 {
        let mut r = Rng(0x2e96_a000 + seed);
        let mut m = world(&base, &mut r, false);
        let n = r.u32() % 7;
        let existing = agent_children(&mut m, &mut r, n);
        // Past 128 keys every eighth seed; the linear walk's reserve when
        // the capacity is exactly the count and a key is inserted.
        query_keys(&mut m, &mut r, &existing, true, seed % 8 == 7);
        match seed % 4 {
            0 => cache(&mut m, &mut r, true),
            1 => cache(&mut m, &mut r, false),
            _ => {}
        }
        let create = if seed % 5 == 4 { S_CREATE } else { children::CREATE };
        let fp = entry_fp(&mut r);
        let c = Case { point: children::UPDATE, native: children_entry, ecx: AGENT, args: [A, B, INPUT, create], direct: None, fp };
        compare(&mut code, &m, &c, &format!("seed {seed}"));
    }
}

#[test]
fn the_bv_tree_agent_matches_lifted() {
    let Some((_, base, mut code)) = image() else { return };
    for seed in 0..64u64 {
        let mut r = Rng(0x2ea4_1000 + seed);
        let mut m = world(&base, &mut r, false);
        let n = r.u32() % 6;
        let existing = agent_children(&mut m, &mut r, n);
        query_keys(&mut m, &mut r, &existing, true, false);
        if seed % 3 == 0 {
            cache(&mut m, &mut r, true);
        }
        let fp = entry_fp(&mut r);
        let c = Case { point: tree::PROCESS, native: tree::entry, ecx: AGENT, args: [A, B, INPUT, COLLECTOR], direct: None, fp };
        compare(&mut code, &m, &c, &format!("seed {seed}"));
    }
}

#[test]
fn the_reversed_agents_match_lifted() {
    let Some((_, base, mut code)) = image() else { return };
    let wrappers: [(u32, fn(Cx) -> EntryFuture, u32); 3] = [
        (reversed::TREE_REVERSED, reversed::tree_entry, reversed::TREE),
        (reversed::WELD_REVERSED, reversed::weld_entry, reversed::WELD),
        (reversed::SPHERE_WELD_REVERSED, reversed::sphere_weld_entry, reversed::SPHERE_WELD),
    ];
    for seed in 0..48u64 {
        let mut r = Rng(0x2eb9_9000 + seed);
        let m = world(&base, &mut r, false);
        let (point, native, direct) = wrappers[seed as usize % 3];
        let fp = entry_fp(&mut r);
        let c = Case { point, native, ecx: AGENT, args: [A, B, INPUT, COLLECTOR], direct: Some(direct), fp };
        compare(&mut code, &m, &c, &format!("seed {seed}"));
    }
}

#[test]
fn the_sphere_welding_agent_matches_lifted() {
    let Some((_, base, mut code)) = image() else { return };
    for seed in 0..96u64 {
        let mut r = Rng(0x2fb1_5000 + seed);
        let mut m = world(&base, &mut r, true);
        let n = r.u32() % 9;
        let existing = agent_children(&mut m, &mut r, n);
        // No key the agent lacks: the dispatcher's sphere-against-polygon
        // function is compared, never called.
        query_keys(&mut m, &mut r, &existing, false, false);
        if seed % 2 == 0 {
            cache(&mut m, &mut r, true);
        }
        let fp = entry_fp(&mut r);
        let c = Case { point: sphere_weld::PROCESS, native: sphere_weld::entry, ecx: AGENT, args: [A, B, INPUT, COLLECTOR], direct: None, fp };
        compare(&mut code, &m, &c, &format!("seed {seed}"));
    }
}
