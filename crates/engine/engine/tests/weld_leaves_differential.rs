//! The weld pass's leaves (`engine::sim_physics::weld_leaves`,
//! docs/engine/sim-havok/havok-collide.md, "The weld pass") against their
//! lifted bodies, seeded.
//!
//! Each case runs the lifted function from its entry to its return and the
//! kernel from the same state. At each guest call (the memory system's
//! virtuals and the array growth, synthetic stubs here) the target, every
//! register (EFLAGS by its defined bits, the x87 state, MXCSR, XMM) and all
//! RAM but the return address slot must agree; the stub then runs on the
//! lifted side and the kernel resumes from its result. At the return
//! everything must agree, the dead stack below esp included: the push's
//! uninitialised record copies the same stale stack bytes the lifted one
//! does. Floats are seeded with zeros, NaNs, infinities and denormals,
//! under every MXCSR and x87 rounding mode. Under unmasked exceptions and
//! with pointers past guest memory the kernel must fault where the lifted
//! leaf traps, before the same transfer. Without the image the tests
//! return.
#![cfg(feature = "differential")]

use engine::sim_physics::weld_leaves::{self, Leaf};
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
/// The memory system: `[0x00480118]` points here, its vtable after it.
const SYSTEM: u32 = 0x0070_0000;
const VTABLE: u32 = 0x0070_0100;
const FREE_STUB: u32 = 0x0060_0f00;
const ALLOC_STUB: u32 = 0x0060_0f40;
const LIFO_FREE_STUB: u32 = 0x0060_0f80;
/// What the stubs log: a count, then words.
const LOG: u32 = 0x0070_1000;
const ALLOC_BLOCK: u32 = 0x0071_0000;
const GROW_BLOCK: u32 = 0x0072_0000;
const HEADER: u32 = 0x0073_0000;
const DATA: u32 = 0x0074_0000;
const QUERY: u32 = 0x0075_0000;
const CANDIDATE: u32 = 0x0075_0100;
const TOLERANCES: u32 = 0x0075_0200;
const OUT: u32 = 0x0075_0300;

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

fn code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for p in weld_leaves::POINTS {
        code.prime(p.base);
    }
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

/// A float that is sometimes special: zero of either sign, a NaN, an
/// infinity, a denormal or a small integer.
fn float(r: &mut Rng) -> u32 {
    match r.below(16) {
        0 => 0,
        1 => 0x8000_0000,
        2 => 0x7fc0_0000 | r.below(0x40_0000),
        3 => 0x7f80_0001 | r.below(0x3f_ffff),
        4 => 0x7f80_0000 | (r.below(2) << 31),
        5 => r.below(0x80_0000) | (r.below(2) << 31),
        6 => ((r.below(5) as f32) - 2.0).to_bits(),
        _ => ((r.u32() >> 8) as f32 / (1u32 << 24) as f32 * 8.0 - 4.0).to_bits(),
    }
}

fn floats(r: &mut Rng, m: &mut FlatMemory, at: u32, n: u32) {
    for i in 0..n {
        let v = float(r);
        word(m, at + 4 * i, v);
    }
}

fn noise(r: &mut Rng, m: &mut FlatMemory, at: u32, len: u32) {
    for i in (0..len).step_by(4) {
        let v = r.u32();
        word(m, at + i, v);
    }
}

/// Seeded registers: every general register but esp, the float
/// environments by seed (masked, each rounding mode, DAZ and FTZ in some).
fn cpu(r: &mut Rng, seed: u64, ecx: u32) -> CpuAbi {
    let mut c = CpuAbi {
        eax: r.u32(),
        ecx,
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

/// The memory system, the stubs' log, `fs:[0]`, the dead stack and the
/// return at `STACK` followed by `args`.
fn world(r: &mut Rng, m: &mut FlatMemory, args: &[u32]) {
    word(m, 0x0048_0118, SYSTEM);
    word(m, SYSTEM, VTABLE);
    word(m, VTABLE + 0x14, FREE_STUB);
    word(m, VTABLE + 0x24, ALLOC_STUB);
    word(m, VTABLE + 0x28, LIFO_FREE_STUB);
    word(m, SYSTEM + 8, 0x0076_0000 + 16 * r.below(0x100));
    word(m, SYSTEM + 0xc, r.below(0x4000));
    word(m, LOG, 0);
    word(m, FS, 0x007f_ff00 + 4 * r.below(16));
    noise(r, m, STACK - 0x1000, 0x1000);
    for (i, v) in std::iter::once(EXIT).chain(args.iter().copied()).enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

fn log(m: &mut FlatMemory, words: &[u32]) {
    let n = m.read_u32(LOG).unwrap();
    for (i, &v) in words.iter().enumerate() {
        word(m, LOG + 4 + 4 * (n + i as u32), v);
    }
    word(m, LOG, n + words.len() as u32);
}

/// One stub at `cpu.eip`, if it is one: its effect, its return, and
/// scratch in the registers a callee may change.
fn stub(cpu: &mut Cpu, m: &mut FlatMemory) -> bool {
    let sp = cpu.gpr[4];
    let arg = |m: &FlatMemory, n: u32| m.read_u32(sp + 4 + 4 * n).unwrap();
    let pops = match cpu.eip {
        ALLOC_STUB => {
            log(m, &[cpu.gpr[1], arg(m, 0)]);
            cpu.gpr[0] = ALLOC_BLOCK;
            4
        }
        LIFO_FREE_STUB => {
            log(m, &[cpu.gpr[1], arg(m, 0), arg(m, 1)]);
            8
        }
        FREE_STUB => {
            log(m, &[cpu.gpr[1], arg(m, 0), arg(m, 1), arg(m, 2)]);
            cpu.gpr[0] = 0x0e0e_0e0e;
            12
        }
        weld_leaves::ARRAY_GROW => {
            let array = arg(m, 0);
            let (data, count, cap) = (m.read_u32(array).unwrap(), m.read_u32(array + 4).unwrap(), m.read_u32(array + 8).unwrap());
            log(m, &[array, arg(m, 1), cap]);
            for i in (0..count * 128).step_by(4) {
                let v = m.read_u32(data + i).unwrap();
                word(m, GROW_BLOCK + i, v);
            }
            word(m, array, GROW_BLOCK);
            word(m, array + 8, (cap & 0x7fff_ffff) * 2 + 1);
            cpu.gpr[0] = GROW_BLOCK;
            0
        }
        _ => return false,
    };
    cpu.gpr[1] = 0xc1c1_c1c1;
    cpu.gpr[2] = 0xd1d1_d1d1;
    cpu.eip = m.read_u32(sp).unwrap();
    cpu.gpr[4] = sp + 4 + pops;
    true
}

/// The lifted function from `cpu.eip` to its return or a stub, or the
/// interpreter's exit (a trap, an unmapped access).
fn run(code: &mut lifted::Original, cpu: &mut Cpu, m: &mut FlatMemory) -> Result<(), String> {
    for _ in 0..2_000_000 {
        if matches!(cpu.eip, EXIT | ALLOC_STUB | LIFO_FREE_STUB | FREE_STUB | weld_leaves::ARRAY_GROW) {
            return Ok(());
        }
        lifted::code::step_original(code, cpu, m).map_err(|e| e.to_string())?;
    }
    panic!("the lifted call did not stop");
}

fn first_difference(a: &[u8], b: &[u8], skip: Option<u32>) -> Option<String> {
    a.iter().zip(b).enumerate().find(|&(i, (x, y))| x != y && skip.is_none_or(|s| (i as u32).wrapping_sub(s) >= 4)).map(|(i, _)| {
        let at = i & !3;
        let w = |m: &[u8]| u32::from_le_bytes(m[at..at + 4].try_into().unwrap());
        format!("{i:#x} (word {at:#x}: lifted {:08x}, kernel {:08x})", w(a), w(b))
    })
}

/// The leaf at `pc` from `start` on `before`, lifted and in Rust, compared
/// at every guest call and at the return. Returns the guest calls made.
fn compare(code: &mut lifted::Original, pc: u32, start: CpuAbi, before: &FlatMemory, why: &str) -> Vec<u32> {
    compare_faults(code, pc, start, before, why).unwrap_or_else(|n| panic!("{why}: both faulted before transfer {n}"))
}

/// As [`compare`], where a fault is allowed if both sides take it: the
/// kernel's fault (an unmasked float exception, an unmapped access) must
/// come where the lifted leaf's interpreter exits, before the same guest
/// call or return. `Err(n)`: both faulted before transfer `n`.
fn compare_faults(code: &mut lifted::Original, pc: u32, start: CpuAbi, before: &FlatMemory, why: &str) -> Result<Vec<u32>, usize> {
    let mut lifted = before.clone();
    let mut l = to_interp(&CpuAbi { eip: pc, ..start });
    let mut c = start;
    let mut g = guest(before);
    let mut step = weld_leaves::enter(pc, &mut c, &mut g);
    let mut calls = Vec::new();
    loop {
        let n = calls.len();
        let ran = run(code, &mut l, &mut lifted);
        let leaf = match (step, ran) {
            (Ok(leaf), Ok(())) => leaf,
            (Err(_), Err(_)) => return Err(n),
            (Err(f), Ok(())) => panic!("{why}: transfer {n}: the kernel faults ({f:?}), the lifted leaf reaches {:#x}", l.eip),
            (Ok(_), Err(e)) => panic!("{why}: transfer {n}: the lifted leaf exits ({e}), the kernel does not"),
        };
        let (target, skip) = match leaf {
            Leaf::Call { target, .. } => (target, Some(l.gpr[4])),
            Leaf::Done { target } => (target, None),
        };
        assert_eq!(l.eip, target, "{why}: transfer {n}");
        let mut port = c;
        port.eip = l.eip;
        if skip.is_some() {
            assert_eq!(c.esp, l.gpr[4].wrapping_add(4), "{why}: call esp");
            port.esp = l.gpr[4];
        }
        let regs = diff(&to_interp(&port), &l);
        assert!(regs.is_empty(), "{why}: transfer {n} registers {regs:?}");
        let at = first_difference(&lifted.bytes, &bytes(&g), skip);
        assert_eq!(at, None, "{why}: transfer {n} first different byte");
        let Leaf::Call { target, then } = leaf else { return Ok(calls) };
        calls.push(target);
        assert!(stub(&mut l, &mut lifted), "{why}: {target:#x} is no stub");
        c = from_interp(&l);
        g = guest(&lifted);
        step = weld_leaves::resume(then, &mut c, &mut g);
    }
}

/// Unmask some of the float exceptions: MXCSR's in `mode` 0 and 2, the
/// x87 control word's in 1 and 2. At least one stays unmasked in each.
fn unmask(r: &mut Rng, c: &mut CpuAbi, mode: u64) {
    if mode != 1 {
        c.mxcsr = (c.mxcsr & !0x1f80) | r.below(0x3f) << 7;
    }
    if mode != 0 {
        c.x87.control = (c.x87.control & !0x3f) | r.below(0x3f) as u16;
    }
}

#[test]
fn rotations_match_the_lifted_leaf() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..512u64 {
        let mut r = Rng(0x2da7_3000 + seed);
        let mut m = base.clone();
        let (matrix, vector, out) = (DATA + 0x100 * r.below(4), QUERY, OUT + 0x10 * r.below(4));
        floats(&mut r, &mut m, matrix, 12);
        floats(&mut r, &mut m, vector, 4);
        world(&mut r, &mut m, &[matrix, vector]);
        let start = cpu(&mut r, seed, out);
        compare(&mut code, points::HAVOK_ROTATE.base, start, &m, &format!("rotate seed {seed}"));
    }
}

#[test]
fn records_copy_as_the_lifted_leaf() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..128u64 {
        let mut r = Rng(0x2f9b_4000 + seed);
        let mut m = base.clone();
        noise(&mut r, &mut m, DATA, 0x200);
        let (dst, src) = (DATA + 0x80 * r.below(2), DATA + 0x100 + 0x80 * r.below(2));
        world(&mut r, &mut m, &[src]);
        let start = cpu(&mut r, seed, dst);
        compare(&mut code, points::HAVOK_WELD_ASSIGN.base, start, &m, &format!("assign seed {seed}"));
    }
}

/// The candidate's distance near the first bound, its normal near the
/// query's and its offset near the tolerance, so each of the three
/// exits is taken.
fn seed_test(r: &mut Rng, m: &mut FlatMemory) {
    floats(r, m, QUERY, 8);
    floats(r, m, CANDIDATE, 8);
    let bound = f32::from_bits(m.read_u32(0x0041_2f58).unwrap());
    if r.below(3) != 0 {
        word(m, CANDIDATE + 0xc, (bound * ((r.below(200) as f32) / 100.0)).to_bits());
    }
    if r.below(2) == 0 {
        for i in 0..4 {
            let v = m.read_u32(QUERY + 0x10 + 4 * i).unwrap();
            word(m, CANDIDATE + 0x10 + 4 * i, v);
        }
    }
    floats(r, m, TOLERANCES, 8);
}

#[test]
fn weld_tests_match_the_lifted_leaf() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut outcomes = [0; 2];
    for seed in 0..1024u64 {
        let mut r = Rng(0x2f97_e000 + seed);
        let mut m = base.clone();
        seed_test(&mut r, &mut m);
        world(&mut r, &mut m, &[OUT, QUERY, CANDIDATE, TOLERANCES]);
        let this = r.u32();
        let start = cpu(&mut r, seed, this);
        let why = format!("test seed {seed}");
        compare(&mut code, points::HAVOK_WELD_TEST.base, start, &m, &why);
        let mut c = start;
        let mut g = guest(&m);
        weld_leaves::enter(points::HAVOK_WELD_TEST.base, &mut c, &mut g).unwrap();
        outcomes[usize::from(g.u8(OUT).unwrap())] += 1;
    }
    assert!(outcomes.iter().all(|&n| n > 100), "{outcomes:?}");
}

/// `count` candidates at `DATA`: flags `+0x7c` mostly 1, each record's
/// floats seeded, a query and tolerances.
fn seed_candidates(r: &mut Rng, m: &mut FlatMemory, count: u32) {
    word(m, HEADER, DATA);
    word(m, HEADER + 4, count);
    for i in 0..count {
        let at = DATA + 0x80 * i;
        floats(r, m, at, 32);
        noise(r, m, at + 0x70, 0x10);
        let flag = if r.below(4) == 0 { r.below(4) as u8 } else { 1 };
        m.load(at + 0x7c, &[flag]);
        if r.below(2) == 0 {
            for k in 0..4 {
                let v = m.read_u32(QUERY + 0x10 + 4 * k).unwrap();
                word(m, at + 0x60 + 4 * k, v);
            }
        }
    }
    floats(r, m, QUERY, 8);
    floats(r, m, TOLERANCES, 8);
    word(m, TOLERANCES + 0xc, 1e9f32.to_bits());
}

#[test]
fn welds_match_the_lifted_leaf() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut removed = 0;
    for seed in 0..512u64 {
        let mut r = Rng(0x2fa0_d000 + seed);
        let mut m = base.clone();
        let count = r.below(12);
        seed_candidates(&mut r, &mut m, count);
        let from = r.below(count + 2);
        world(&mut r, &mut m, &[QUERY, HEADER, from, count, TOLERANCES]);
        let this = r.u32();
        let start = cpu(&mut r, seed, this);
        compare(&mut code, points::HAVOK_WELD.base, start, &m, &format!("weld seed {seed} from {from} of {count}"));
        let mut c = start;
        let mut g = guest(&m);
        weld_leaves::enter(points::HAVOK_WELD.base, &mut c, &mut g).unwrap();
        if c.eax < count {
            removed += 1;
        }
    }
    assert!(removed > 100, "{removed} welds removed a candidate");
}

#[test]
fn array_setups_match_the_lifted_leaf() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut allocated = 0;
    for seed in 0..256u64 {
        let mut r = Rng(0x2f9c_1000 + seed);
        let mut m = base.clone();
        let capacity = r.below(48);
        world(&mut r, &mut m, &[capacity]);
        let start = cpu(&mut r, seed, HEADER);
        let calls = compare(&mut code, points::HAVOK_WELD_ARRAY_NEW.base, start, &m, &format!("new seed {seed} capacity {capacity}"));
        allocated += usize::from(!calls.is_empty());
    }
    assert!(allocated > 30 && allocated < 226, "{allocated} of 256 allocated");
}

#[test]
fn array_releases_match_the_lifted_leaf() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut shapes = std::collections::BTreeSet::new();
    for seed in 0..256u64 {
        let mut r = Rng(0x2f9c_a000 + seed);
        let mut m = base.clone();
        let block = ALLOC_BLOCK + 0x100 * r.below(4);
        let capacity = if r.below(5) == 0 { 0 } else { r.below(48) };
        word(&mut m, HEADER, DATA);
        word(&mut m, HEADER + 4, r.below(8));
        word(&mut m, HEADER + 8, r.below(64) | (r.below(2) << 31));
        word(&mut m, HEADER + 0xc, block);
        word(&mut m, HEADER + 0x10, capacity);
        world(&mut r, &mut m, &[]);
        let owner = match r.below(3) {
            0 => 0,
            1 => block,
            _ => ALLOC_BLOCK + 0x1000,
        };
        word(&mut m, SYSTEM + 0x14, owner);
        let start = cpu(&mut r, seed, HEADER);
        let calls = compare(&mut code, points::HAVOK_WELD_ARRAY_FREE.base, start, &m, &format!("free seed {seed}"));
        shapes.insert(calls);
    }
    assert_eq!(shapes.len(), 4, "{shapes:x?}");
}

#[test]
fn pushes_match_the_lifted_leaf() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut grown = 0;
    for seed in 0..256u64 {
        let mut r = Rng(0x2f9e_8000 + seed);
        let mut m = base.clone();
        let count = r.below(6);
        noise(&mut r, &mut m, DATA, 0x80 * 8);
        word(&mut m, HEADER, DATA);
        word(&mut m, HEADER + 4, count);
        let cap = if r.below(3) == 0 { count } else { count + 1 + r.below(2) };
        word(&mut m, HEADER + 8, cap | (r.below(2) << 31));
        world(&mut r, &mut m, &[]);
        let start = cpu(&mut r, seed, HEADER);
        let calls = compare(&mut code, points::HAVOK_WELD_PUSH.base, start, &m, &format!("push seed {seed}"));
        grown += calls.len();
    }
    assert!(grown > 40, "{grown} pushes grew the array");
}

/// Unmasked float exceptions (MXCSR's, the x87's or both) over the float
/// leaves: where the lifted leaf traps, the kernel faults before the same
/// transfer; elsewhere every transfer matches.
#[test]
fn unmasked_exceptions_fault_where_the_lifted_leaves_trap() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut faulted, mut clean) = (0, 0);
    for seed in 0..768u64 {
        let mut r = Rng(0x00f9_e000 + seed);
        let mut m = base.clone();
        let (pc, args) = match seed % 3 {
            0 => {
                floats(&mut r, &mut m, DATA, 12);
                floats(&mut r, &mut m, QUERY, 4);
                (points::HAVOK_ROTATE.base, vec![DATA, QUERY])
            }
            1 => {
                seed_test(&mut r, &mut m);
                (points::HAVOK_WELD_TEST.base, vec![OUT, QUERY, CANDIDATE, TOLERANCES])
            }
            _ => {
                let count = 1 + r.below(8);
                seed_candidates(&mut r, &mut m, count);
                let from = r.below(count);
                (points::HAVOK_WELD.base, vec![QUERY, HEADER, from, count, TOLERANCES])
            }
        };
        world(&mut r, &mut m, &args);
        let ecx = if pc == points::HAVOK_ROTATE.base { OUT } else { r.u32() };
        let mut start = cpu(&mut r, seed, ecx);
        unmask(&mut r, &mut start, (seed / 3) % 3);
        let why = format!("unmasked seed {seed} at {pc:#x}, mxcsr {:#x}, control {:#x}", start.mxcsr, start.x87.control);
        match compare_faults(&mut code, pc, start, &m, &why) {
            Ok(_) => clean += 1,
            Err(_) => faulted += 1,
        }
    }
    assert!(faulted > 50 && clean > 50, "{faulted} faulted, {clean} ran clean");
}

/// The array leaves on a memory system or an array whose pointer is past
/// guest memory: the kernel faults where the lifted leaf does.
#[test]
fn unmapped_arrays_fault_where_the_lifted_leaves_do() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut faulted = 0;
    for seed in 0..192u64 {
        let mut r = Rng(0x00f9_c000 + seed);
        let mut m = base.clone();
        let count = r.below(4);
        word(&mut m, HEADER, DATA);
        word(&mut m, HEADER + 4, count);
        word(&mut m, HEADER + 8, count + r.below(2));
        word(&mut m, HEADER + 0xc, ALLOC_BLOCK);
        word(&mut m, HEADER + 0x10, 8);
        let (pc, args) = match seed % 3 {
            0 => (points::HAVOK_WELD_ARRAY_NEW.base, vec![r.below(48)]),
            1 => (points::HAVOK_WELD_ARRAY_FREE.base, vec![]),
            _ => (points::HAVOK_WELD_PUSH.base, vec![]),
        };
        world(&mut r, &mut m, &args);
        word(&mut m, SYSTEM + 0x14, ALLOC_BLOCK);
        let gone = 0x0f00_0000 + 0x100 * r.below(16);
        let mut ecx = HEADER;
        match r.below(3) {
            0 => word(&mut m, 0x0048_0118, gone),
            1 => word(&mut m, SYSTEM, gone),
            _ => ecx = gone,
        }
        let start = cpu(&mut r, seed, ecx);
        let why = format!("unmapped seed {seed} at {pc:#x}");
        faulted += usize::from(compare_faults(&mut code, pc, start, &m, &why).is_err());
    }
    assert!(faulted > 40, "{faulted} faulted");
}
