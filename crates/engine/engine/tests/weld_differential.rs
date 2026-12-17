//! The welding agents' process call `0x002fa2f0` (`engine::sim_physics::weld`,
//! docs/engine/sim-havok/havok-collide.md, "The weld pass") against its
//! lifted body, seeded.
//!
//! The lifted call runs from its entry with its leaves (`0x002f9c10`,
//! `0x002f9e80`, `0x002fa0d0`, `0x002da730`, `0x002f9ca0`, `0x00301a40`)
//! lifted too, and the port from the same state. At each of the port's
//! guest calls the lifted run must reach the same target at the same esp
//! with every register (EFLAGS by its defined bits, the x87 state, MXCSR,
//! XMM) and all RAM but the return address slot equal; the callee then
//! runs on the lifted side (the leaves lifted, everything else a stub
//! below) and the port resumes from its result. At the return everything
//! must agree, the dead stack included.
//!
//! The stubs: the child list update `0x002e96a0`, the container's shape
//! call, both type calls, the dispatcher's accept byte (seeded per call),
//! the child's process call, its closest-feature call (a seeded accept
//! byte and record), the add-point call, the manifold refresh, the memory
//! system's virtuals and the array growth. Seeds vary the child count
//! (with empty agents among them), the accept pattern, the candidates'
//! floats (zeros, NaNs, infinities, denormals), the existing points per
//! child, the LIFO's room, the monitor stream and every rounding mode.
//! More than four candidates grow the inline array, so its owned buffer
//! is freed at the end. Under unmasked exceptions and with pointers past
//! guest memory the port must fault where the lifted call traps, before
//! the same transfer. Without the image the tests return.
#![cfg(feature = "differential")]

use engine::sim_physics::weld::{Next, Weld};
use guest_layout::points;
use ir::interp::{Cpu, FlatMemory};
use lifted::Code;
use lifted::cpu::{diff, from_interp, to_interp};
use lifted::image::{Image, Rng};
use runtime::{CpuAbi, Guest, guest::Permissions};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
const FS: u32 = 0x007f_8000;
const SYSTEM: u32 = 0x0070_0000;
const VTABLE: u32 = 0x0070_0100;
const LOG: u32 = 0x0070_1000;
const ALLOC_BLOCK: u32 = 0x0071_0000;
const GROW_BLOCK: u32 = 0x0072_0000;
const LIFO: u32 = 0x0076_0000;

const FREE_STUB: u32 = 0x0060_0f00;
const ALLOC_STUB: u32 = 0x0060_0f40;
const LIFO_FREE_STUB: u32 = 0x0060_0f80;
const SHAPE_STUB: u32 = 0x0060_0e00;
const TYPE_STUB: u32 = 0x0060_0e10;
const ACCEPT_STUB: u32 = 0x0060_0e20;
const REJECT_STUB: u32 = 0x0060_0e30;
const QUERY_STUB: u32 = 0x0060_0e40;
const CHILD_LIST: u32 = 0x002e_96a0;
const ADD_POINT: u32 = 0x0030_2c70;
const REFRESH: u32 = 0x0030_2eb0;
const ARRAY_GROW: u32 = 0x002d_91d0;
const STUBS: [u32; 12] = [
    FREE_STUB, ALLOC_STUB, LIFO_FREE_STUB, SHAPE_STUB, TYPE_STUB, ACCEPT_STUB, REJECT_STUB, QUERY_STUB, CHILD_LIST,
    ADD_POINT, REFRESH, ARRAY_GROW,
];

const AGENT: u32 = 0x0073_0000;
const CHILDREN: u32 = 0x0073_0100;
const CHILD_AGENTS: u32 = 0x0073_1000;
const CHILD_VTABLE: u32 = 0x0073_f000;
const A: u32 = 0x0074_0000;
const A_OBJECT: u32 = 0x0074_0100;
const TYPE_VTABLE: u32 = 0x0074_0200;
const B: u32 = 0x0074_1000;
const B_OBJECT: u32 = 0x0074_1100;
const INNER: u32 = 0x0074_1200;
const CONTAINER: u32 = 0x0074_1300;
const CONTAINER_VTABLE: u32 = 0x0074_1400;
const MOTION: u32 = 0x0074_2000;
const SHAPE: u32 = 0x0074_3000;
const INPUT: u32 = 0x0074_4000;
const TOLERANCES: u32 = 0x0074_4100;
const OUT: u32 = 0x0074_4200;
const ACCEPT_BYTES: u32 = 0x0074_4300;
/// The accept pattern (a bit per dispatch, then per closest call) and the
/// stubs' generator state.
const PATTERN: u32 = 0x0074_4400;
const STATE: u32 = 0x0074_4408;
const MONITOR: u32 = 0x0075_0000;
const EMPTY_AGENT: u32 = 0x0048_05a4;

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn read(m: &FlatMemory, a: u32) -> u32 {
    m.read_u32(a).unwrap()
}

fn ram() -> Option<(&'static Image, FlatMemory)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    Some((image, ram))
}

fn code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    code.prime(points::HAVOK_WELD_CONTACTS.base);
    // Discovery gives the shared contact tail its own entry.
    code.prime(0x002f_a64e);
    for p in engine::sim_physics::weld_leaves::POINTS {
        code.prime(p.base);
    }
    code.prime(0x0030_1a40);
    code
}

fn guest(m: &FlatMemory) -> Guest {
    let mut g = Guest::new();
    g.map_zeroed(0, RAM as u32, Permissions::RW).unwrap();
    g.write_bytes(0, &m.bytes, 1).unwrap();
    g
}

fn bytes(g: &Guest) -> Vec<u8> {
    g.physical_ram()[g.mappings()[0].physical_start as usize..][..RAM].to_vec()
}

fn float(r: &mut Rng) -> u32 {
    match r.below(16) {
        0 => 0,
        1 => 0x8000_0000,
        2 => 0x7fc0_0000 | r.below(0x40_0000),
        3 => 0x7f80_0000 | (r.below(2) << 31),
        4 => r.below(0x80_0000),
        5 => ((r.below(5) as f32) - 2.0).to_bits(),
        _ => ((r.u32() >> 8) as f32 / (1u32 << 24) as f32 * 4.0 - 2.0).to_bits(),
    }
}

fn floats(r: &mut Rng, m: &mut FlatMemory, at: u32, n: u32) {
    for i in 0..n {
        let v = float(r);
        word(m, at + 4 * i, v);
    }
}

/// The stubs' generator: xorshift over the word at `STATE`.
fn draw(m: &mut FlatMemory) -> u32 {
    let mut x = read(m, STATE);
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    word(m, STATE, x);
    x
}

fn log(m: &mut FlatMemory, words: &[u32]) {
    let n = read(m, LOG);
    for (i, &v) in words.iter().enumerate() {
        word(m, LOG + 4 + 4 * (n + i as u32), v);
    }
    word(m, LOG, n + words.len() as u32);
}

/// The next bit of the accept pattern.
fn bit(m: &mut FlatMemory) -> u32 {
    let n = read(m, PATTERN + 4);
    word(m, PATTERN + 4, n + 1);
    (read(m, PATTERN) >> (n % 32)) & 1
}

/// One stub at `cpu.eip`, if it is one: its effect, its return, and
/// scratch in the caller-saved registers.
fn stub(cpu: &mut Cpu, m: &mut FlatMemory) -> bool {
    if !STUBS.contains(&cpu.eip) {
        return false;
    }
    let sp = cpu.gpr[4];
    let arg = |m: &FlatMemory, n: u32| read(m, sp + 4 + 4 * n);
    let mut eax = draw(m);
    let pops = match cpu.eip {
        ALLOC_STUB => {
            log(m, &[cpu.gpr[1], arg(m, 0)]);
            eax = ALLOC_BLOCK;
            4
        }
        LIFO_FREE_STUB => {
            log(m, &[cpu.gpr[1], arg(m, 0), arg(m, 1)]);
            8
        }
        FREE_STUB => {
            log(m, &[cpu.gpr[1], arg(m, 0), arg(m, 1), arg(m, 2)]);
            12
        }
        ARRAY_GROW => {
            let array = arg(m, 0);
            let (data, count, cap) = (read(m, array), read(m, array + 4), read(m, array + 8));
            log(m, &[array, arg(m, 1), cap]);
            for i in (0..count * 128).step_by(4) {
                let v = read(m, data + i);
                word(m, GROW_BLOCK + i, v);
            }
            word(m, array, GROW_BLOCK);
            word(m, array + 8, (cap & 0x7fff_ffff) * 2 + 1);
            0
        }
        CHILD_LIST => {
            log(m, &[cpu.gpr[1], arg(m, 0), arg(m, 1), arg(m, 2), arg(m, 3)]);
            16
        }
        SHAPE_STUB => {
            log(m, &[cpu.gpr[1], arg(m, 0), arg(m, 1)]);
            eax = SHAPE;
            8
        }
        TYPE_STUB => {
            eax = 3 + (cpu.gpr[1] & 1);
            0
        }
        ACCEPT_STUB => {
            log(m, &[arg(m, 0), arg(m, 1), arg(m, 2), arg(m, 3)]);
            eax = ACCEPT_BYTES + bit(m);
            0
        }
        REJECT_STUB => {
            log(m, &[cpu.gpr[1], arg(m, 0), arg(m, 1), arg(m, 2), arg(m, 3)]);
            16
        }
        QUERY_STUB => {
            let (flag, record) = (arg(m, 0), arg(m, 4));
            log(m, &[cpu.gpr[1], flag, arg(m, 1), arg(m, 2), arg(m, 3), record]);
            let accepted = bit(m) as u8 | u8::from(draw(m) % 4 == 0);
            m.load(flag, &[accepted]);
            for i in 0..20 {
                let v = draw(m);
                let f = if v % 5 == 0 { v } else { ((v >> 8) as f32 / (1u32 << 24) as f32 * 4.0 - 1.0).to_bits() };
                word(m, record + 4 * i, f);
            }
            20
        }
        ADD_POINT | REFRESH => {
            let args: Vec<u32> = (0..8).map(|n| arg(m, n)).collect();
            log(m, &args);
            0
        }
        _ => unreachable!(),
    };
    cpu.gpr[0] = eax;
    cpu.gpr[1] = 0xc1c1_c1c1;
    cpu.gpr[2] = 0xd1d1_d1d1;
    cpu.eip = read(m, sp);
    cpu.gpr[4] = sp + 4 + pops;
    true
}

/// The lifted run until `stop`, stubs answered on the way, or the
/// interpreter's exit (a trap, an unmapped access).
fn run(code: &mut lifted::Original, cpu: &mut Cpu, m: &mut FlatMemory, stop: impl Fn(&Cpu) -> bool, why: &str) -> Result<(), String> {
    for _ in 0..4_000_000 {
        if stop(cpu) {
            return Ok(());
        }
        if stub(cpu, m) {
            continue;
        }
        lifted::code::step_original(code, cpu, m).map_err(|e| format!("{why}: {e}"))?;
    }
    panic!("{why}: the lifted call did not stop");
}

fn first_difference(a: &[u8], b: &[u8], skip: Option<u32>) -> Option<String> {
    a.iter().zip(b).enumerate().find(|&(i, (x, y))| x != y && skip.is_none_or(|s| (i as u32).wrapping_sub(s) >= 4)).map(|(i, _)| {
        let at = i & !3;
        let w = |m: &[u8]| u32::from_le_bytes(m[at..at + 4].try_into().unwrap());
        format!("{i:#x} (word {at:#x}: lifted {:08x}, port {:08x})", w(a), w(b))
    })
}

/// A seeded welding agent and the pass's arguments; the registers.
fn world(r: &mut Rng, m: &mut FlatMemory, seed: u64) -> CpuAbi {
    // The memory system and its LIFO.
    word(m, 0x0048_0118, SYSTEM);
    word(m, SYSTEM, VTABLE);
    word(m, VTABLE + 0x14, FREE_STUB);
    word(m, VTABLE + 0x24, ALLOC_STUB);
    word(m, VTABLE + 0x28, LIFO_FREE_STUB);
    word(m, SYSTEM + 8, LIFO + 16 * r.below(0x10));
    word(m, SYSTEM + 0xc, if r.below(4) == 0 { r.below(0x400) } else { 0x8000 });
    let owner = [0, LIFO, ALLOC_BLOCK][r.below(3) as usize];
    word(m, SYSTEM + 0x14, owner);
    word(m, LOG, 0);
    word(m, FS, 0x007f_ff00);
    for i in (0..0x2000).step_by(4) {
        let v = r.u32();
        word(m, STACK - 0x2000 + i, v);
    }
    // The monitor stream, on in one seed of four.
    let on = seed % 4 == 3;
    word(m, 0x0048_0154, MONITOR);
    word(m, 0x0048_0158, if on { MONITOR + 0x100 } else { MONITOR });
    // The agent's children: a key, the child agent (empty in some).
    let children = r.below(8);
    word(m, AGENT + 8, r.u32());
    word(m, AGENT + 0xc, CHILDREN);
    word(m, AGENT + 0x10, children);
    for i in 0..children {
        let child = CHILD_AGENTS + 0x200 * i;
        word(m, CHILDREN + 12 * i, r.u32());
        word(m, CHILDREN + 12 * i + 4, r.u32());
        word(m, CHILDREN + 12 * i + 8, if r.below(6) == 0 { EMPTY_AGENT } else { child });
        word(m, child, CHILD_VTABLE);
        m.load(child + 0x15, &[r.below(4) as u8]);
        let points = if r.below(3) == 0 { 0 } else { r.below(3) };
        word(m, child + 0x18, points);
        floats(r, m, child + 0x40, 12 * 3);
    }
    word(m, CHILD_VTABLE + 0x10, REJECT_STUB);
    word(m, CHILD_VTABLE + 0x20, QUERY_STUB);
    // A and its type; B, its shapes' container and its transform.
    word(m, A, A_OBJECT);
    word(m, A_OBJECT, TYPE_VTABLE);
    word(m, TYPE_VTABLE + 0x14, TYPE_STUB);
    word(m, B, B_OBJECT);
    word(m, B + 4, r.u32());
    word(m, B + 8, MOTION);
    word(m, B_OBJECT + 0xc, INNER);
    word(m, INNER + 0xc, CONTAINER);
    word(m, CONTAINER, CONTAINER_VTABLE);
    word(m, CONTAINER_VTABLE + 0x34, SHAPE_STUB);
    floats(r, m, MOTION + 0x20, 12);
    word(m, SHAPE, TYPE_VTABLE);
    word(m, INPUT, r.u32());
    word(m, INPUT + 0xc, TOLERANCES);
    floats(r, m, TOLERANCES, 8);
    word(m, TOLERANCES + 0xc, (r.below(100) as f32 / 50.0).to_bits());
    word(m, TOLERANCES + 0x10, (r.below(100) as f32 / 50.0 - 1.0).to_bits());
    m.load(ACCEPT_BYTES, &[0, 1]);
    word(m, 0x0046_1f0c, ACCEPT_STUB);
    let pattern = r.u32();
    word(m, PATTERN, pattern);
    word(m, PATTERN + 4, 0);
    word(m, STATE, r.u32() | 1);
    for (i, v) in [EXIT, A, B, INPUT, OUT].into_iter().enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
    let mut c = CpuAbi {
        eax: r.u32(),
        ecx: AGENT,
        edx: r.u32(),
        ebx: r.u32(),
        esp: STACK,
        ebp: r.u32(),
        esi: r.u32(),
        edi: r.u32(),
        fs_base: FS,
        mxcsr: 0x1f80 | ((seed % 4) as u32) << 13 | if seed % 5 == 0 { 0x8040 } else { 0 },
        ..CpuAbi::default()
    };
    c.x87.control = 0x027f | (((seed / 4) % 4) as u16) << 10;
    c
}

/// The pass from `start` on `before`, lifted and ported, compared at every
/// guest call and at the return. Returns the guest calls' targets.
fn compare(code: &mut lifted::Original, start: CpuAbi, before: &FlatMemory, why: &str) -> Vec<u32> {
    compare_faults(code, start, before, why).unwrap_or_else(|n| panic!("{why}: both faulted before transfer {n}"))
}

/// As [`compare`], where a fault is allowed if both sides take it: the
/// port's fault (an unmasked float exception, an unmapped access) must come
/// where the lifted call's interpreter exits, before the same guest call or
/// return. `Err(n)`: both faulted before transfer `n`.
fn compare_faults(code: &mut lifted::Original, start: CpuAbi, before: &FlatMemory, why: &str) -> Result<Vec<u32>, usize> {
    let entry = points::HAVOK_WELD_CONTACTS.base;
    let mut lifted = before.clone();
    let mut l = to_interp(&CpuAbi { eip: entry, ..start });
    let mut c = start;
    let mut g = guest(before);
    let (mut weld, mut next) = match Weld::begin(&mut c, &mut g, l.tsc) {
        Ok(begun) => begun,
        Err(f) => return faulted(code, &mut l, &mut lifted, 0, &format!("{f:?}"), why),
    };
    let mut calls = Vec::new();
    loop {
        let n = calls.len();
        let (target, skip) = match next {
            Next::Call { target } => {
                let esp = c.esp.wrapping_sub(4);
                let ran = run(code, &mut l, &mut lifted, |l| l.eip == target && l.gpr[4] == esp, why);
                ran.unwrap_or_else(|e| panic!("transfer {n}: the lifted call exits ({e}), the port does not"));
                (target, Some(esp))
            }
            Next::Done { target } => {
                let ran = run(code, &mut l, &mut lifted, |l| l.eip == EXIT, why);
                ran.unwrap_or_else(|e| panic!("transfer {n}: the lifted call exits ({e}), the port does not"));
                (target, None)
            }
        };
        assert_eq!(l.eip, target, "{why}: transfer {n}");
        let mut port = c;
        port.eip = l.eip;
        if let Some(esp) = skip {
            port.esp = esp;
        }
        let regs = diff(&to_interp(&port), &l);
        assert!(regs.is_empty(), "{why}: transfer {n} to {target:#x}: registers {regs:?}");
        let at = first_difference(&lifted.bytes, &bytes(&g), skip);
        assert_eq!(at, None, "{why}: transfer {n} to {target:#x}: first different byte");
        let Some(esp) = skip else { return Ok(calls) };
        calls.push(target);
        let back = read(&lifted, esp);
        run(code, &mut l, &mut lifted, |l| l.eip == back && l.gpr[4] > esp, why).unwrap_or_else(|e| panic!("{e}: in {target:#x}"));
        c = from_interp(&l);
        g = guest(&lifted);
        next = match weld.resume(&mut c, &mut g, l.tsc) {
            Ok(next) => next,
            Err(f) => return faulted(code, &mut l, &mut lifted, calls.len(), &format!("{f:?}"), why),
        };
    }
}

/// The port faulted before transfer `n`: the lifted call must exit before
/// it reaches any guest call the port makes or its return.
fn faulted(code: &mut lifted::Original, l: &mut Cpu, lifted: &mut FlatMemory, n: usize, fault: &str, why: &str) -> Result<Vec<u32>, usize> {
    let stop = |l: &Cpu| l.eip == EXIT || STUBS.contains(&l.eip) || engine::sim_physics::weld::GUEST_CALLS.contains(&l.eip);
    match run(code, l, lifted, stop, why) {
        Err(_) => Err(n),
        Ok(()) => panic!("{why}: the port faults ({fault}) before transfer {n}; the lifted call reaches {:#x}", l.eip),
    }
}

/// Seeded passes: every guest call and the return as the lifted call's,
/// over passes that skip empty agents, reject and accept children, weld,
/// grow the candidate array and free its buffer, and append monitor
/// records.
#[test]
fn weld_passes_match_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut added, mut grown, mut refreshed) = (0, 0, 0);
    for seed in 0..256u64 {
        let mut r = Rng(0x2fa2_f000 + seed);
        let mut m = base.clone();
        let start = world(&mut r, &mut m, seed);
        let calls = compare(&mut code, start, &m, &format!("weld seed {seed}"));
        added += calls.iter().filter(|&&t| t == ADD_POINT).count();
        refreshed += calls.iter().filter(|&&t| t == REFRESH).count();
        grown += usize::from(calls.contains(&FREE_STUB));
    }
    assert!(added > 50 && refreshed > 150 && grown > 10, "{added} adds, {refreshed} refreshes, {grown} owned buffers");
}

/// Unmasked float exceptions (MXCSR's, the x87's or both): where the lifted
/// call traps, the port faults before the same transfer; elsewhere every
/// transfer matches.
#[test]
fn unmasked_exceptions_fault_where_the_lifted_call_traps() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut faulted, mut clean) = (0, 0);
    for seed in 0..256u64 {
        let mut r = Rng(0x00fa_2f00 + seed);
        let mut m = base.clone();
        let mut start = world(&mut r, &mut m, seed);
        let mode = seed % 3;
        if mode != 1 {
            start.mxcsr = (start.mxcsr & !0x1f80) | r.below(0x3f) << 7;
        }
        if mode != 0 {
            start.x87.control = (start.x87.control & !0x3f) | r.below(0x3f) as u16;
        }
        let why = format!("unmasked weld seed {seed}, mxcsr {:#x}, control {:#x}", start.mxcsr, start.x87.control);
        match compare_faults(&mut code, start, &m, &why) {
            Ok(_) => clean += 1,
            Err(_) => faulted += 1,
        }
    }
    assert!(faulted > 16 && clean > 16, "{faulted} faulted, {clean} ran clean");
}

/// The monitor stream off, with room for the entry's record only, for
/// both, and with its head past its end: every record and head as the
/// lifted call's.
#[test]
fn monitor_records_match_as_the_stream_fills() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..160u64 {
        let mut r = Rng(0x0154_0000 + seed);
        let mut m = base.clone();
        let start = world(&mut r, &mut m, seed);
        let (head, end) = match seed % 5 {
            0 => (MONITOR, MONITOR),
            1 => (MONITOR, MONITOR + 0xc),
            2 => (MONITOR, MONITOR + 0x18),
            3 => (MONITOR + 4, MONITOR + 0xc),
            _ => (MONITOR + 0x100, MONITOR),
        };
        word(&mut m, 0x0048_0154, head);
        word(&mut m, 0x0048_0158, end);
        compare(&mut code, start, &m, &format!("monitor seed {seed}, head {head:#x}, end {end:#x}"));
    }
}

/// A pointer the pass reads (the agent's children, a child agent, the
/// tolerances, B's motion, A's object) past guest memory: the port faults
/// where the lifted call does.
#[test]
fn unmapped_pointers_fault_where_the_lifted_call_does() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut faulted = 0;
    for seed in 0..160u64 {
        let mut r = Rng(0x00fa_3000 + seed);
        let mut m = base.clone();
        let start = world(&mut r, &mut m, seed);
        let gone = 0x0f00_0000 + 0x100 * r.below(16);
        let at = match seed % 5 {
            0 => AGENT + 0xc,
            1 => CHILDREN + 8,
            2 => INPUT + 0xc,
            3 => B + 8,
            _ => A,
        };
        word(&mut m, at, gone);
        let why = format!("unmapped weld seed {seed} at {at:#x}");
        faulted += usize::from(compare_faults(&mut code, start, &m, &why).is_err());
    }
    assert!(faulted > 20, "{faulted} faulted");
}

/// The lifted pass from `start` on `before` to its return, stubs answered;
/// the memory it leaves.
fn lifted_end(code: &mut lifted::Original, start: CpuAbi, before: &FlatMemory, why: &str) -> FlatMemory {
    let mut m = before.clone();
    let mut l = to_interp(&CpuAbi { eip: points::HAVOK_WELD_CONTACTS.base, ..start });
    run(code, &mut l, &mut m, |l| l.eip == EXIT, why).unwrap_or_else(|e| panic!("{why}: {e}"));
    m
}

/// A level child keyed type 7 (a wide structure's collidable,
/// docs/engine/wide-geometry.md, "Physics keys") and the same child keyed
/// the retail way (type 1, a structure surface), child `i` keyed `i`
/// either way: the port matches the lifted pass at every transfer for
/// both, the two make the same guest calls, and their end states differ
/// only in words that are the child's key, type 7 in one and type 1 in the
/// other. The pass reads a key only to hand it on, and the child's shape
/// only through its virtuals.
#[test]
fn a_type_7_child_welds_as_the_same_child_keyed_the_retail_way() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut compared, mut keys_seen) = (0, 0);
    for seed in 0..192u64 {
        let mut r = Rng(0x2fa2_7000 + seed);
        let mut m = base.clone();
        let start = world(&mut r, &mut m, seed);
        let children = read(&m, AGENT + 0x10);
        if children == 0 {
            continue;
        }
        let keyed = |kind: u32| {
            let mut k = m.clone();
            for i in 0..children {
                word(&mut k, CHILDREN + 12 * i, kind << 29 | i);
            }
            k
        };
        let (wide, retail) = (keyed(7), keyed(1));
        let why = format!("type 7 weld seed {seed}");
        let calls_wide = compare(&mut code, start, &wide, &why);
        let calls_retail = compare(&mut code, start, &retail, &format!("retail-keyed weld seed {seed}"));
        assert_eq!(calls_wide, calls_retail, "{why}: the same guest calls");
        let (end_wide, end_retail) = (lifted_end(&mut code, start, &wide, &why), lifted_end(&mut code, start, &retail, &why));
        for at in (0..RAM as u32).step_by(4) {
            let (a, b) = (read(&end_wide, at), read(&end_retail, at));
            if a != b {
                let key = |w: u32, kind: u32| w >> 29 == kind && w & 0x1fff_ffff < children;
                assert!(key(a, 7) && key(b, 1) && a & 0x1fff_ffff == b & 0x1fff_ffff, "{why}: word {at:#x}: {a:#010x} keyed type 7, {b:#010x} the retail way");
                keys_seen += 1;
            }
        }
        compared += 1;
    }
    assert!(compared > 128 && keys_seen > 0, "{compared} passes compared, {keys_seen} key words");
}
