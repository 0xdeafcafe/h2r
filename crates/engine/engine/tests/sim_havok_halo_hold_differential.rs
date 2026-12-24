//! The physics activity pool's holds (`sim_havok::halo::activity_hold`)
//! against the lifted original.
//!
//! A seeded world (the component table, the activity pool, the object
//! headers, the effect lists and datums, the clock) is laid out in the
//! image's RAM at free addresses and the global header words are pointed at
//! it. Each function runs as the lifted code and as the model on a journal
//! over a copy of the same memory, under several MXCSR and x87 control
//! words; the results and every byte outside the dead stack must agree.
//!
//! The effect, contact and geometry callees (`0x00175fa0`, `0x0017b030`,
//! `0x00189650`, `0x0018a6c0`, `0x00177260`, `0x002284c0`, `0x00227af0`)
//! are not ported: both sides answer them with the same stub, which logs
//! what it was given (the pointed-to words, not the addresses) and writes
//! deterministic results through the guest's out pointers. A frame the
//! model keeps for the pointers it passes must hold what the guest's stack
//! holds, or the logs differ. Without the image the tests return.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory};
use lifted::Code as _;
use lifted::image::{Image, Rng};
use sim_havok::commit;
use sim_havok::halo::Fallback;
use sim_havok::halo::resume;
use sim_havok::halo::activity_hold::{self as hold, Calls, Frame};
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};

use crate::sim_havok_differential::first_difference;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;

// The globals the code reads.
const G_COMPONENTS: u32 = 0x0051_e9b8;
const G_ACTIVITY: u32 = 0x0051_ebfc;
const G_LISTS: u32 = 0x0051_ec00;
const G_OBJECTS: u32 = 0x004e_0300;
const G_EFFECTS: u32 = 0x004e_d28c;
const G_CLOCK: u32 = 0x0051_0c54;
const G_ORIGIN: u32 = 0x0046_87a4;
const G_FLAG: u32 = 0x0047_f07a;
const G_FACING: u32 = 0x0055_c2d0;

// The seeded world, at free addresses.
const COMP_HDR: u32 = 0x0068_0000;
const ACT_HDR: u32 = 0x0068_0100;
const OBJ_HDR: u32 = 0x0068_0200;
const LIST_HDR: u32 = 0x0068_0300;
const EFFECT_HDR: u32 = 0x0068_0400;
const CLOCK_OBJ: u32 = 0x0068_0500;
const ORIGIN_VEC: u32 = 0x0068_0600;
const REQUEST: u32 = 0x0068_0700;
const LOG_N: u32 = 0x0068_0f00;
const LOG_PTR: u32 = 0x0068_0f04;
const LOG_KINDS: u32 = 0x0068_0f10;
const COMP_DATA: u32 = 0x0068_2000;
const ACT_DATA: u32 = 0x0068_3000;
const OBJ_DATA: u32 = 0x0068_4000;
const OBJ_BODIES: u32 = 0x0068_5000;
const LIST_DATA: u32 = 0x0068_6000;
const EFFECT_DATA: u32 = 0x0068_7000;
const LINKS: u32 = 0x0069_0000;
const TABLES: u32 = 0x006a_0000;
const ROWS: u32 = 0x006c_0000;
const BODY_ROWS: u32 = 0x006d_0000;
const BODIES: u32 = 0x006e_0000;
const SHAPES: u32 = 0x006f_0000;
const LOG: u32 = 0x0070_0000;

const COMPS: u32 = 4;
const ENTRIES: u32 = 4;
const OBJECTS: u32 = 6;

struct Flat<'a>(&'a FlatMemory);

impl Words for Flat<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn half(m: &mut FlatMemory, a: u32, v: u16) {
    let base = a & !3;
    let shift = 8 * (a & 2);
    let old = m.read_u32(base).unwrap();
    word(m, base, old & !(0xffff << shift) | u32::from(v) << shift);
}

fn byte(m: &mut FlatMemory, a: u32, v: u8) {
    let base = a & !3;
    let shift = 8 * (a & 3);
    let old = m.read_u32(base).unwrap();
    word(m, base, old & !(0xff << shift) | u32::from(v) << shift);
}

fn ram() -> Option<(&'static Image, FlatMemory)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    Some((image, ram))
}

/// Every lifted function the entries reach, compiled before the run.
fn code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [
        0x2277b0, 0x227990, 0x0dc3a0, 0x229430, 0x2294a0, 0x22a060, 0x22a0e0, 0x188dd0, 0x1d09d0, 0x18a720, 0x1d5460, 0x2274f0, 0x227640, 0x227600,
        0x2276d0,
    ] {
        code.prime(f);
    }
    code
}

fn float(r: &mut Rng, lo: f32, hi: f32) -> f32 {
    lo + (r.u32() >> 8) as f32 / (1u32 << 24) as f32 * (hi - lo)
}

fn bits(r: &mut Rng, lo: f32, hi: f32) -> u32 {
    float(r, lo, hi).to_bits()
}

fn pick<T: Copy>(r: &mut Rng, of: &[T]) -> T {
    of[r.below(of.len() as u32) as usize]
}

/// Run each directed case under all combinations of SSE and x87 rounding.
const FPU_MODES: u64 = 4 * 4;

/// One rounding mode of each unit, every exception masked.
fn fpu(seed: u64) -> Fpu {
    Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f | (((seed / 4) % 4) as u16) << 10 }
}

fn apply(m: &mut FlatMemory, j: Journal) {
    for (a, v) in j.finish() {
        word(m, a, v);
    }
}

/// The dead stack and the argument slots.
fn clear_frame(ms: [&mut FlatMemory; 2]) {
    for m in ms {
        m.bytes[(STACK - 0x2000) as usize..(STACK + 0x40) as usize].fill(0);
    }
}

// ---- the stubs both sides answer the unported callees with ---------------

/// The guest's memory as a stub sees it: the lifted run's, or the model's
/// journal and frame.
trait Bus {
    fn rd(&self, a: u32) -> u32;
    fn wr(&mut self, a: u32, v: u32);
}

impl Bus for FlatMemory {
    fn rd(&self, a: u32) -> u32 {
        self.read_u32(a).unwrap()
    }
    fn wr(&mut self, a: u32, v: u32) {
        word(self, a, v);
    }
}

struct Model<'a, 'b> {
    j: &'a mut Journal<'b>,
    f: &'a mut Frame,
}

impl Bus for Model<'_, '_> {
    fn rd(&self, a: u32) -> u32 {
        self.f.read(self.j, a).unwrap_or_else(|e| panic!("stub read {a:#x}: {e:?}"))
    }
    fn wr(&mut self, a: u32, v: u32) {
        self.f.write(self.j, a, v).unwrap_or_else(|e| panic!("stub write {a:#x}: {e:?}"));
    }
}

fn mix(n: u32, k: u32) -> u32 {
    let x = n.wrapping_mul(0x9e37_79b1) ^ k.wrapping_mul(0x85eb_ca6b) ^ 0x1234_5678;
    (x ^ x >> 15).wrapping_mul(0x2c1b_3c6d) ^ x >> 12
}

/// An effect handle the stubs make: -1 or one of the six seeded datums.
fn some_handle(n: u32, k: u32) -> u32 {
    let m = mix(n, k);
    if m % 3 == 0 { u32::MAX } else { m / 3 % 6 }
}

fn some_float(n: u32, k: u32) -> u32 {
    (f32::from_bits(0x3f80_0000) * ((mix(n, k) >> 8) as f32 / (1u32 << 24) as f32 * 4.0 - 2.0)).to_bits()
}

/// Appends a log entry of `kind`; returns its number.
fn log(bus: &mut dyn Bus, kind: u32, words: &[u32]) -> u32 {
    let n = bus.rd(LOG_N);
    let at = bus.rd(LOG_PTR);
    bus.wr(at, kind);
    for (i, w) in words.iter().enumerate() {
        bus.wr(at + 4 + 4 * i as u32, *w);
    }
    bus.wr(LOG_PTR, at + 4 + 4 * words.len() as u32);
    bus.wr(LOG_N, n + 1);
    let k = bus.rd(LOG_KINDS + 4 * kind);
    bus.wr(LOG_KINDS + 4 * kind, k + 1);
    n
}

fn reads(bus: &dyn Bus, at: u32, n: u32) -> Vec<u32> {
    (0..n).map(|i| bus.rd(at + 4 * i)).collect()
}

/// `0x00175fa0`: the request without its pointer, the block it points to.
fn stub_spawn(bus: &mut dyn Bus, request: u32) -> u32 {
    let mut w = Vec::new();
    for i in 0..24 {
        if i != 7 {
            w.push(bus.rd(request + 4 * i));
        }
    }
    let block = bus.rd(request + 0x1c);
    w.extend(reads(bus, block, 7));
    let n = log(bus, 1, &w);
    if mix(n, 99) % 5 == 0 { u32::MAX } else { 0x4400_0000 | n }
}

/// `0x0017b030`.
fn stub_update(bus: &mut dyn Bus, effect: u32, vector: u32, level: u32, args: [u32; 3]) -> bool {
    let mut w = vec![effect, level, args[0]];
    w.extend(reads(bus, vector, 3));
    w.extend(reads(bus, args[1] + 4, 6));
    w.push(bus.rd(args[2]));
    let n = log(bus, 2, &w);
    mix(n, effect) & 1 != 0
}

/// `0x00189650`.
fn stub_attach(bus: &mut dyn Bus, block: u32, record: u32) {
    let mut w = reads(bus, block, 9);
    w.extend(reads(bus, record, 4));
    log(bus, 3, &w);
}

/// `0x0018a6c0`.
fn stub_adopt(bus: &mut dyn Bus, handle: u32, owner: u32) -> u32 {
    let n = log(bus, 4, &[handle, owner]);
    0x7700_0000 | mix(n, 7) % 6
}

/// `0x00177260`.
fn stub_destroy(bus: &mut dyn Bus, handle: u32, arg: u32) {
    log(bus, 5, &[handle, arg]);
}

/// `0x002284c0`: the out pointers it is given get handles.
fn stub_contact(bus: &mut dyn Bus, entry: u32, a: [u32; 10]) {
    let mut w = vec![entry, a[1] & 0xffff, a[2] & 0xffff, a[3]];
    w.extend(reads(bus, a[0], 3));
    let n = log(bus, 6, &w);
    for (k, out) in a[4..].iter().enumerate() {
        if *out != 0 {
            bus.wr(*out, some_handle(n, k as u32));
        }
    }
}

/// `0x00227af0`: floats through its six out pointers.
fn stub_geometry(bus: &mut dyn Bus, out_a: u32, out_b: u32, a: [u32; 8]) {
    let n = log(bus, 7, &[a[0], a[1], a[2], a[7]]);
    let mut k = 0;
    for (at, count) in [(out_a, 3), (out_b, 3), (a[3], 3), (a[4], 3), (a[5], 1), (a[6], 1)] {
        for i in 0..count {
            bus.wr(at + 4 * i, some_float(n, k));
            k += 1;
        }
    }
}

struct Stubs;

impl Calls for Stubs {
    fn destroy_effect(&mut self, j: &mut Journal, _: Fpu, handle: u32, arg: u32) -> Result<(), Fallback> {
        stub_destroy(&mut Model { j, f: &mut Frame::new() }, handle, arg);
        Ok(())
    }

    fn adopt_effect(&mut self, j: &mut Journal, _: Fpu, handle: u32, owner: u32) -> Result<u32, Fallback> {
        Ok(stub_adopt(&mut Model { j, f: &mut Frame::new() }, handle, owner))
    }

    fn spawn_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, request: u32) -> Result<u32, Fallback> {
        Ok(stub_spawn(&mut Model { j, f }, request))
    }

    fn attach_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, block: u32, record: u32) -> Result<(), Fallback> {
        stub_attach(&mut Model { j, f }, block, record);
        Ok(())
    }

    fn update_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, effect: u32, vector: u32, level: u32, args: [u32; 3]) -> Result<bool, Fallback> {
        Ok(stub_update(&mut Model { j, f }, effect, vector, level, args))
    }

    fn contact_effects(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, entry: u32, args: [u32; 10]) -> Result<(), Fallback> {
        stub_contact(&mut Model { j, f }, entry, args);
        Ok(())
    }

    fn contact_geometry(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, out_a: u32, out_b: u32, args: [u32; 8]) -> Result<(), Fallback> {
        stub_geometry(&mut Model { j, f }, out_a, out_b, args);
        Ok(())
    }
}

std::thread_local! {
    /// While set, each stub call [`run`] answers as (callee, `esp`, return
    /// address).
    static SITES: std::cell::RefCell<Option<Vec<(u32, u32, u32)>>> = const { std::cell::RefCell::new(None) };
}

/// The callees the stubs answer.
const STUBBED: [u32; 7] = [0x0017_5fa0, 0x0017_b030, 0x0018_9650, 0x0018_a6c0, 0x0017_7260, 0x0022_84c0, 0x0022_7af0];

/// Run the lifted code from `cpu.eip` until it returns to `EXIT`, the
/// unported callees answered by the stubs.
fn run(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        let sp = cpu.gpr[4];
        if STUBBED.contains(&cpu.eip) {
            let ret = mem.read_u32(sp).unwrap();
            SITES.with(|s| {
                if let Some(v) = s.borrow_mut().as_mut() {
                    v.push((cpu.eip, sp, ret));
                }
            });
        }
        let arg = |mem: &FlatMemory, i: u32| mem.read_u32(sp + 4 + 4 * i).unwrap();
        let ret = |cpu: &mut Cpu, mem: &FlatMemory, pop: u32| {
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 4 + pop;
        };
        match cpu.eip {
            0x0017_5fa0 => {
                let request = arg(mem, 0);
                cpu.gpr[0] = stub_spawn(mem, request);
                ret(cpu, mem, 4);
            }
            0x0017_b030 => {
                let args = [arg(mem, 0), arg(mem, 1), arg(mem, 2)];
                let alive = stub_update(mem, cpu.gpr[1], cpu.gpr[0], cpu.xmm[0] as u32, args);
                cpu.gpr[0] = u32::from(alive);
                ret(cpu, mem, 12);
            }
            0x0018_9650 => {
                let record = arg(mem, 0);
                stub_attach(mem, cpu.gpr[0], record);
                ret(cpu, mem, 4);
            }
            0x0018_a6c0 => {
                let owner = arg(mem, 0);
                // Both hold call sites copy eax to esi. The callee
                // overwrites eax immediately and takes its handle in esi.
                assert_eq!(cpu.gpr[0], cpu.gpr[6], "adopt effect handle");
                cpu.gpr[0] = stub_adopt(mem, cpu.gpr[6], owner);
                ret(cpu, mem, 4);
            }
            0x0017_7260 => {
                let flag = arg(mem, 0);
                stub_destroy(mem, cpu.gpr[7], flag);
                ret(cpu, mem, 4);
            }
            0x0022_84c0 => {
                let a: [u32; 10] = std::array::from_fn(|i| arg(mem, i as u32));
                stub_contact(mem, cpu.gpr[1], a);
                ret(cpu, mem, 40);
            }
            0x0022_7af0 => {
                let a: [u32; 8] = std::array::from_fn(|i| arg(mem, i as u32));
                stub_geometry(mem, cpu.gpr[0], cpu.gpr[7], a);
                ret(cpu, mem, 32);
            }
            _ => {
                lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
            }
        }
    }
    panic!("the lifted entry did not return");
}

/// The registers a call is entered with (the rest are the harness's:
/// `ebx` 0x1111 unless given, `ebp` 0x2222).
#[derive(Clone, Copy, Default)]
struct Regs {
    ebx: u32,
    eax: u32,
    ecx: u32,
    edx: u32,
    esi: u32,
    edi: u32,
    xmm0: u32,
}

/// Run `eip` with `args` on the stack under `fpu`; `pop` is the bytes of
/// arguments the callee pops. Returns the registers.
fn call(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, r: Regs, args: &[u32], pop: u32, fpu: Fpu) -> Cpu {
    for (i, v) in std::iter::once(EXIT).chain(args.iter().copied()).enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
    let ebx = if r.ebx == 0 { 0x1111 } else { r.ebx };
    let mut cpu = Cpu { gpr: [r.eax, r.ecx, r.edx, ebx, STACK, 0x2222, r.esi, r.edi], eip, ..Cpu::default() };
    cpu.xmm[0] = u128::from(r.xmm0);
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87.control = fpu.control;
    run(code, &mut cpu, mem);
    assert_eq!(cpu.gpr[4], STACK + 4 + pop, "{eip:#x}: the callee pops its arguments");
    assert_eq!((cpu.gpr[3], cpu.gpr[5]), (ebx, 0x2222), "{eip:#x}: ebx and ebp are kept");
    cpu
}

// ---- the seeded world ------------------------------------------------------

fn header(m: &mut FlatMemory, global: u32, hdr: u32, data: u32) {
    word(m, global, hdr);
    word(m, hdr + 0x44, data);
}

/// Components with links, rows and body tables; entries; the object
/// headers; effect lists and datums; the clock and the constants the code
/// reads. Every pointer points at seeded memory.
fn world(r: &mut Rng, m: &mut FlatMemory) {
    header(m, G_COMPONENTS, COMP_HDR, COMP_DATA);
    header(m, G_ACTIVITY, ACT_HDR, ACT_DATA);
    header(m, G_OBJECTS, OBJ_HDR, OBJ_DATA);
    header(m, G_LISTS, LIST_HDR, LIST_DATA);
    header(m, G_EFFECTS, EFFECT_HDR, EFFECT_DATA);
    word(m, G_CLOCK, CLOCK_OBJ);
    half(m, CLOCK_OBJ + 2, pick(r, &[30, 60]));
    word(m, CLOCK_OBJ + 4, bits(r, 0.05, 0.6));
    word(m, CLOCK_OBJ + 8, 1000);
    word(m, G_ORIGIN, ORIGIN_VEC);
    for i in 0..3 {
        word(m, ORIGIN_VEC + 4 * i, bits(r, -2.0, 2.0));
    }
    byte(m, G_FLAG, pick(r, &[1, 1, 1, 0]));
    word(m, G_FACING, bits(r, -0.5, 0.5));
    for i in 0..OBJECTS {
        let at = OBJ_DATA + 12 * i;
        word(m, at, r.u32());
        byte(m, at + 3, pick(r, &[0, 0, 1, 3, 32]));
        word(m, at + 8, OBJ_BODIES + 0x100 * i);
        word(m, OBJ_BODIES + 0x100 * i + 0x28, r.u32());
        word(m, OBJ_BODIES + 0x100 * i + 0x2c, r.u32());
    }
    for i in 0..8 {
        word(m, EFFECT_DATA + 0x18 * i + 4, pick(r, &[0, 0x10, 0x2, 0x100]));
    }
    for i in 0..COMPS {
        let c = COMP_DATA + 0xa0 * i;
        let flag = if r.below(2) == 0 { 0x800 } else { 0 };
        word(m, c + 4, flag | r.below(0x100));
        word(m, c + 8, r.below(OBJECTS));
        byte(m, c + 0x18, pick(r, &[0xff, 0, 1, 2, 3]));
        word(m, c + 0x74, r.below(4));
        // The links: halves, then a table of keyed pairs each.
        let links = LINKS + 0x100 * i;
        let n_links = r.below(4);
        word(m, c + 0x7c, links);
        word(m, c + 0x80, n_links);
        for k in 0..n_links {
            let block = TABLES + 0x200 * (i * 4 + k);
            half(m, links + 12 * k, r.below(3) as u16);
            half(m, links + 12 * k + 2, r.below(3) as u16);
            word(m, links + 12 * k + 8, block);
            word(m, block + 0xc, block + 0x40);
            word(m, block + 0x10, block + 0x80);
            for (table, pairs) in [(block + 0x40, block + 0x100), (block + 0x80, block + 0x140)] {
                word(m, table + 0x30, pairs);
                word(m, table + 0x34, r.below(4));
                for p in 0..3 {
                    word(m, pairs + 8 * p, pick(r, &[0x2001, 0x2002, 0x2002, 0x1000]));
                    word(m, pairs + 8 * p + 4, pick(r, &[u32::MAX, 0, 1, 2, 3, 4, 5]));
                }
            }
        }
        // The rows (0x48 bytes).
        let rows = ROWS + 0x100 * i;
        word(m, c + 0x88, rows);
        word(m, c + 0x8c, r.below(4));
        for k in 0..3 {
            let row = rows + 0x48 * k;
            word(m, row + 8, r.below(ENTRIES));
            word(m, row + 0x14, pick(r, &[u32::MAX, 3]));
            byte(m, row + 0x45, pick(r, &[0, 1, 2, 4, 0xff]));
            byte(m, row + 0x46, pick(r, &[0, 1, 2, 3, 0xff]));
        }
        // The body table: rows -1 to 5 (0x60 bytes), each a body and a shape.
        let table = BODY_ROWS + 0x800 * i + 0x60;
        word(m, c + 0x70, table);
        for j in 0..7 {
            let row = BODY_ROWS + 0x800 * i + 0x60 * j;
            let n = i * 8 + j;
            word(m, row + 0x40, BODIES + 0x80 * n);
            byte(m, BODIES + 0x80 * n + 0x40, pick(r, &[0, 0, 1]));
            word(m, BODIES + 0x80 * n + 0x3c, SHAPES + 0x40 * n);
            for f in 0..3 {
                word(m, SHAPES + 0x40 * n + 0x40 + 4 * f, bits(r, -2.0, 2.0));
            }
        }
    }
    // The effect lists: handles of the entries.
    for row in 0..3 {
        let at = LIST_DATA + 0x40 * row;
        half(m, at + 2, r.below(5) as u16);
        for k in 0..16 {
            word(m, at + 4 + 4 * k, r.below(ENTRIES) | r.below(2) << 16);
        }
    }
    let lo = pick(r, &[0.0, 0.2]);
    for i in 0..ENTRIES {
        let e = ACT_DATA + 0xa0 * i;
        half(m, e + 8, pick(r, &[1, 1, 1, 2, 0]));
        byte(m, e + 0x0c, pick(r, &[1, 2, 3, 2, 3, 0, 4]));
        byte(m, e + 0x0d, pick(r, &[0xff, 0xff, 1, 0]));
        byte(m, e + 0x0e, pick(r, &[0, 1]));
        byte(m, e + 0x10, pick(r, &[1, 1, 0]));
        byte(m, e + 0x11, pick(r, &[0, 1, 1]));
        word(m, e + 0x14, bits(r, -0.5, 2.0));
        word(m, e + 0x18, bits(r, lo - 0.5, 2.0));
        byte(m, e + 0x1c, pick(r, &[0, 2, 3, 4, 5, 0x7f]));
        byte(m, e + 0x1d, pick(r, &[0xff, 0, 1, 2, 3, 3, 4]));
        for off in [0x1e, 0x1f, 0x20] {
            byte(m, e + off, pick(r, &[0, 1, 2, 3, 0x7e, 0x7f, 0xf0]));
        }
        word(m, e + 0x24, r.below(COMPS));
        word(m, e + 0x28, pick(r, &[u32::MAX, 0, 1, 2, 3]));
        half(m, e + 0x2c, r.below(3) as u16);
        half(m, e + 0x2e, r.below(3) as u16);
        for off in [0x30, 0x34, 0x38, 0x3c] {
            word(m, e + off, pick(r, &[u32::MAX, u32::MAX, 0, 1, 2, 3, 4, 5]));
        }
        for off in [0x48, 0x4c] {
            word(m, e + off, bits(r, -0.5, 1.5));
        }
        for off in (0x50..0x74).step_by(4) {
            word(m, e + off, bits(r, -2.0, 2.0));
        }
        byte(m, e + 0x91, pick(r, &[0, 1, 2, 3, 5]));
        word(m, e + 0x94, if r.below(3) == 0 { u32::MAX } else { 1000 - r.below(14) });
        word(m, e + 0x98, bits(r, 0.0, 2.0));
        half(m, e + 0x9c, pick(r, &[0xffff, 0xffff, 1]));
        half(m, e + 0x9e, r.below(3) as u16);
    }
    word(m, LOG_PTR, LOG);
    word(m, LOG_N, 0);
}

fn entry(r: &mut Rng) -> u32 {
    ACT_DATA + 0xa0 * r.below(ENTRIES)
}

/// A request block for `0x002274f0`: the handle `+4`, the component
/// `+0x10`, the numbers the entry is matched on, a position and a normal.
fn request(r: &mut Rng, m: &mut FlatMemory) {
    word(m, REQUEST + 4, r.below(COMPS));
    word(m, REQUEST + 0x10, pick(r, &[u32::MAX, 0, 1, 2, 3]));
    half(m, REQUEST + 0x0c, r.below(3) as u16);
    half(m, REQUEST + 0x18, r.below(3) as u16);
    word(m, REQUEST + 0x34, pick(r, &[0, 0, 1]));
    byte(m, REQUEST + 0x38, pick(r, &[0, 0, 1]));
    half(m, REQUEST + 0x3a, pick(r, &[0xffff, 1, 0]));
    for off in [0x1c, 0x20, 0x24] {
        word(m, REQUEST + off, bits(r, -2.0, 2.0));
    }
    for off in [0x28, 0x2c, 0x30] {
        word(m, REQUEST + off, bits(r, -1.0, 1.0));
    }
    // Make a match likely: the entry the request is made against.
    let e = ACT_DATA + 0xa0 * r.below(ENTRIES);
    if r.below(2) == 0 {
        let (comp, other, pair, key) = (m.read_u32(e + 0x24).unwrap(), m.read_u32(e + 0x28).unwrap(), m.read_u32(e + 0x2c).unwrap(), m.read_u32(e + 0x9c).unwrap());
        word(m, REQUEST + 4, comp);
        word(m, REQUEST + 0x10, other);
        half(m, REQUEST + 0x0c, pair as u16);
        half(m, REQUEST + 0x18, (pair >> 16) as u16);
        word(m, REQUEST + 0x34, 0);
        byte(m, REQUEST + 0x38, 0);
        half(m, REQUEST + 0x3a, key as u16);
    }
}

/// Run the model, then the lifted function; compare memory outside the
/// dead stack. `model` answers with the registers to compare.
fn compare<T: PartialEq + std::fmt::Debug>(
    why: &str,
    mem: &FlatMemory,
    model: impl FnOnce(&mut Journal) -> Result<T, Fallback>,
    lifted: impl FnOnce(&mut FlatMemory) -> T,
) -> T {
    let before = mem.clone();
    let view = Flat(&before);
    let mut j = Journal::new(&view);
    let answer = model(&mut j).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
    let mut expected = before.clone();
    apply(&mut expected, j);
    let mut real = before;
    let got = lifted(&mut real);
    assert_eq!(got, answer, "{why}: the answer");
    clear_frame([&mut real, &mut expected]);
    assert_eq!(first_difference(&real, &expected), None, "{why}: first different byte");
    answer
}

// ---- 0x00227990 ------------------------------------------------------------

/// The pair of slot numbers: through a matching link (the last match
/// wins), the byte `+0x0d` paths, and the row scan.
#[test]
fn the_slot_pair_matches_the_lifted_pair() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut shapes = std::collections::BTreeSet::new();
    for seed in 0..800u64 {
        let mut r = Rng(0x2279_9000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem);
        let e = entry(&mut r);
        let handle = r.below(ENTRIES);
        let why = format!("seed {seed}");
        let (b, a) = compare(
            &why,
            &mem,
            |j| hold::pair_slots(j, e, handle),
            |m| {
                let (out3, out4) = (STACK + 0x20, STACK + 0x24);
                word(m, out3, 0xdead_0003);
                word(m, out4, 0xdead_0004);
                call(&mut code, m, 0x227990, Regs::default(), &[e, handle, out3, out4], 16, fpu(0));
                (m.read_u32(out3).unwrap(), m.read_u32(out4).unwrap())
            },
        );
        shapes.insert((b == u32::MAX, a == u32::MAX, b == 0 || a == 0));
    }
    assert!(shapes.len() >= 4, "{shapes:?}");
}

// ---- 0x00229430 ------------------------------------------------------------

/// The level raised: both its guards, the window (the clock's rate times a
/// scale, rounded by the x87) and the held peak.
#[test]
fn the_level_raise_matches_the_lifted_raise() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut raised, mut kept) = (0, 0);
    for seed in 0..800u64 {
        let mut r = Rng(0x2294_3000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem);
        let e = entry(&mut r);
        let level = bits(&mut r, -0.5, 2.0);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let before = mem.read_u32(e + 0x18).unwrap();
        compare(
            &why,
            &mem,
            |j| hold::raise_level(j, fpu, e, level),
            |m| {
                call(&mut code, m, 0x229430, Regs { ecx: e, xmm0: level, ..Regs::default() }, &[], 0, fpu);
            },
        );
        let mut probe = mem.clone();
        let base = probe.clone();
        let view = Flat(&base);
        let mut j = Journal::new(&view);
        hold::raise_level(&mut j, fpu, e, level).unwrap();
        apply(&mut probe, j);
        if probe.read_u32(e + 0x18).unwrap() == before { kept += 1 } else { raised += 1 }
    }
    assert!(raised > 50 && kept > 50, "{raised} raised, {kept} kept");
}

// ---- 0x00188dd0 ------------------------------------------------------------

/// The packed colour: components inside, below and above the clamp.
#[test]
fn the_packed_colour_matches_the_lifted_colour() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..600u64 {
        let mut r = Rng(0x188d_d000 + seed);
        let mut mem = base.clone();
        let at = 0x0068_0800;
        let span = pick(&mut r, &[0.5, 1.0, 2.5]);
        for i in 0..3 {
            word(&mut mem, at + 4 * i, bits(&mut r, -span, span));
        }
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        compare(
            &why,
            &mem,
            |j| hold::pack_colour(j, fpu, at),
            |m| call(&mut code, m, 0x188dd0, Regs { eax: at, ..Regs::default() }, &[], 0, fpu).gpr[0],
        );
    }
}

// ---- 0x002276d0, 0x002274f0, 0x001d5460 ---------------------------------------

/// Put a matching hold second in the list. The first has the opposite
/// flag. Exercise both branches of 0x227640 with the pair reversed.
fn matching_list(m: &mut FlatMemory, flagged: bool) -> u32 {
    let e = ACT_DATA + 0xa0;
    half(m, LIST_DATA + 2, 2);
    word(m, LIST_DATA + 4, 0x10000);
    word(m, LIST_DATA + 8, 0x10001);
    byte(m, ACT_DATA + 0x0e, u8::from(!flagged));
    byte(m, e + 0x0e, u8::from(flagged));
    byte(m, REQUEST + 0x38, u8::from(flagged));
    word(m, e + 0x2c, 0x0002_0001);
    half(m, REQUEST + 0x0c, 2);
    half(m, REQUEST + 0x18, 1);
    word(m, COMP_DATA + 4, 0x800);
    word(m, COMP_DATA + 0xa0 + 4, 0x800);
    word(m, REQUEST + 4, 0);
    word(m, REQUEST + 0x10, 1);
    word(m, e + 0x24, 1);
    word(m, e + 0x28, 0);
    byte(m, e + 0x0d, 0xff);
    word(m, REQUEST + 0x34, if flagged { 0 } else { u32::MAX });
    half(m, e + 0x9c, 0xffff);
    half(m, REQUEST + 0x3a, 0xffff);
    // Coincident points, or one unit apart with agreeing normals.
    for i in 0..3 {
        word(m, e + 0x68 + 4 * i, 0);
        word(m, REQUEST + 0x1c + 4 * i, if flagged && i == 0 { 1f32.to_bits() } else { 0 });
        let normal = if i == 0 { 1f32.to_bits() } else { 0 };
        word(m, e + 0x5c + 4 * i, normal);
        word(m, REQUEST + 0x28 + 4 * i, normal);
    }
    e
}

/// The flag test on two component handles, the entry match with its
/// distance and facing tests, and the list search.
#[test]
fn the_flag_match_and_list_search_match_the_lifted_ones() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut flagged, mut matched, mut found) = (0, 0, 0);
    const RANDOM: u64 = 800;
    for seed in 0..RANDOM + 2 * FPU_MODES {
        let mut r = Rng(0x2276_d000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem);
        request(&mut r, &mut mem);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let (a, b) = (pick(&mut r, &[u32::MAX, 0, 1, 2, 3]), pick(&mut r, &[u32::MAX, 0, 1, 2, 3]));
        let both = compare(
            &why,
            &mem,
            |j| hold::both_flagged(j, a, b),
            |m| call(&mut code, m, 0x2276d0, Regs { eax: a, ..Regs::default() }, &[b], 4, fpu).gpr[0] == 1,
        );
        flagged += usize::from(both);
        let (e, flag, list_handle) = if seed < RANDOM {
            (entry(&mut r), pick(&mut r, &[0u8, 1, 1]), pick(&mut r, &[u32::MAX, 0, 1, 2]))
        } else {
            (matching_list(&mut mem, seed >= RANDOM + FPU_MODES), 1, 0)
        };
        let hit = compare(
            &why,
            &mem,
            |j| hold::hold_matches(j, fpu, REQUEST, e, flag),
            |m| call(&mut code, m, 0x2274f0, Regs { ebx: e, esi: REQUEST, ..Regs::default() }, &[u32::from(flag)], 4, fpu).gpr[0] as u8 != 0,
        );
        matched += usize::from(hit);
        let object = OBJ_BODIES;
        word(&mut mem, object + 0x20, list_handle);
        let list = compare(
            &why,
            &mem,
            |j| hold::first_hold(j, fpu, object, REQUEST, flag),
            |m| call(&mut code, m, 0x1d5460, Regs { eax: object, ecx: REQUEST, ..Regs::default() }, &[u32::from(flag)], 4, fpu).gpr[0],
        );
        found += usize::from(list != u32::MAX);
        if seed >= RANDOM {
            assert_eq!((hit, list), (true, 0x10001), "{why}: second hold with its salt");
        }
    }
    assert!(flagged > 50 && matched > 20 && found > 20, "{flagged} flagged, {matched} matched, {found} found");
}

// ---- 0x0022a060, 0x0018a720, 0x0022a0e0, 0x001d09d0 ----------------------------

/// The effect release with its destroy stub, the flag set and clear, the
/// any-effects test and the body point.
#[test]
fn the_effect_helpers_match_the_lifted_ones() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..600u64 {
        let mut r = Rng(0x22a0_6000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem);
        let e = entry(&mut r);
        let why = format!("seed {seed}");
        let (clear, destroy) = (r.below(2) == 1, pick(&mut r, &[0u8, 1, 1]));
        compare(
            &why,
            &mem,
            |j| hold::release_effects(j, fpu(0), &mut Stubs, e, clear, destroy),
            |m| {
                // `ebx` is clobbered by the callee, so the harness's check
                // does not apply: run it by hand.
                for (i, v) in [EXIT, u32::from(destroy)].into_iter().enumerate() {
                    word(m, STACK + 4 * i as u32, v);
                }
                let mut cpu = Cpu { gpr: [u32::from(clear), 0, 0, 0x1111, STACK, 0x2222, e, 0x4444], eip: 0x22a060, ..Cpu::default() };
                cpu.mxcsr = 0x1f80;
                cpu.x87.control = 0x027f;
                run(&mut code, &mut cpu, m);
                assert_eq!((cpu.gpr[4], cpu.gpr[6], cpu.gpr[7]), (STACK + 8, e, 0x4444), "pops its argument, keeps esi and edi");
            },
        );
        let handle = pick(&mut r, &[0, 1, 2, 3, 4, 5, 0x7700_0003]);
        let on = pick(&mut r, &[0u8, 1, 2]);
        compare(
            &why,
            &mem,
            |j| hold::set_effect_flag(j, handle, on),
            |m| {
                call(&mut code, m, 0x18a720, Regs { eax: handle, ..Regs::default() }, &[u32::from(on)], 4, fpu(0));
            },
        );
        compare(
            &why,
            &mem,
            |j| hold::has_effects(j, e),
            |m| call(&mut code, m, 0x22a0e0, Regs { eax: e, ..Regs::default() }, &[], 0, fpu(0)).gpr[0] & 0xff == 1,
        );
        let (comp, index) = (COMP_DATA + 0xa0 * r.below(COMPS), pick(&mut r, &[u32::MAX, 0, 1, 2, 3, 4, 5]));
        let out = 0x0068_0900;
        compare(
            &why,
            &mem,
            |j| hold::body_point(j, comp, index),
            |m| {
                call(&mut code, m, 0x1d09d0, Regs { eax: index, ecx: out, edx: comp, ..Regs::default() }, &[], 0, fpu(0));
                let point = [m.read_u32(out).unwrap(), m.read_u32(out + 4).unwrap(), m.read_u32(out + 8).unwrap()];
                for i in 0..3 {
                    word(m, out + 4 * i, 0);
                }
                point
            },
        );
    }
}

// ---- 0x002277b0 (and so 0x002294a0, 0x00229430, 0x00227990) ----------------------

/// Keep the random releases, then exercise adoption for kinds 2 and 3.
fn release_entry(r: &mut Rng, m: &mut FlatMemory, seed: u64, random: u64) -> (u32, u32) {
    if seed < random {
        // Most entries are a last release of a letting-go hold.
        let e = entry(r);
        if r.below(4) != 0 {
            half(m, e + 8, 1);
            byte(m, e + 0x10, 1);
        }
        return (e, r.below(ENTRIES));
    }

    // Last release of an aged hold with no effects yet. A low +0x1c keeps
    // the raised level on the follow path (0x229955). With no old effects
    // to reuse, the two contact handles go through 0x229be7 and 0x229c0d.
    let handle = r.below(ENTRIES);
    let e = ACT_DATA + 0xa0 * handle;
    let kind = if seed < random + FPU_MODES { 2 } else { 3 };
    byte(m, G_FLAG, 1);
    half(m, e + 8, 1);
    byte(m, e + 0x10, 1);
    byte(m, e + 0x0c, kind);
    byte(m, e + 0x0d, 0xff);
    byte(m, e + 0x1c, 0);
    byte(m, e + 0x1d, 0xff);
    byte(m, e + 0x1e, 0x7e);
    byte(m, e + 0x91, 3);
    half(m, e + 0x9c, 0xffff);
    for off in [0x30, 0x34, 0x38, 0x3c] {
        word(m, e + off, u32::MAX);
    }
    (e, handle)
}

/// The hold's release: the count, then for a last release of a letting-go
/// hold the update, creating effects (through `0x002284c0`, `0x00189650`,
/// `0x00175fa0`) or following the kind (`0x0018a6c0`, `0x0018a720`,
/// `0x0022a060`) and placing them (`0x00227af0`, `0x0017b030`); the stubs'
/// logs and every byte of memory equal the lifted run's.
#[test]
fn the_hold_release_matches_the_lifted_release() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut kinds = [0u32; 8];
    let mut updated = 0;
    const RANDOM: u64 = 2000;
    for seed in 0..RANDOM + 2 * FPU_MODES {
        let mut r = Rng(0x2277_b000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem);
        let (e, handle) = release_entry(&mut r, &mut mem, seed, RANDOM);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let last = mem.read_u32(e + 8).unwrap() & 0xffff == 1 && mem.read_u32(e + 0x10).unwrap() & 0xff == 1;
        compare(
            &why,
            &mem,
            |j| hold::release_hold(j, fpu, &mut Stubs, e, handle),
            |m| {
                let cpu = call(&mut code, m, 0x2277b0, Regs { eax: e, esi: handle, edi: 0x4444, ..Regs::default() }, &[], 0, fpu);
                assert_eq!((cpu.gpr[6], cpu.gpr[7]), (handle, 0x4444), "esi and edi are kept");
            },
        );
        // The lifted run's log kinds, for the tally (`compare` shows the
        // bytes equal): rerun on a copy.
        let mut copy = mem.clone();
        call(&mut code, &mut copy, 0x2277b0, Regs { eax: e, esi: handle, edi: 0x4444, ..Regs::default() }, &[], 0, fpu);
        if seed >= RANDOM {
            assert_eq!(copy.read_u32(LOG_KINDS + 4 * 4), Some(2), "{why}: both effects adopted");
        }
        updated += usize::from(last);
        for (k, n) in kinds.iter_mut().enumerate() {
            *n += copy.read_u32(LOG_KINDS + 4 * k as u32).unwrap();
        }
    }
    // 1 spawn, 2 update, 3 attach, 4 adopt, 5 destroy, 6 contact, 7 geometry.
    assert!(kinds[1..].iter().all(|&n| n > 20), "every call out was reached: {kinds:?}");
    assert!(updated > 200, "{updated} updated");
}

/// The hold's release entered at retail's stack ([`hold::release_hold_at`])
/// with every call out a guest call ([`resume::resumable`]): the model
/// stops at each, the test runs the stubbed callee in the interpreter
/// from the entry the model gives (its registers, its `esp`, the return
/// address and arguments it stored), and the model replays past it. The
/// calls are the lifted run's (callee, `esp` and return address, in
/// order), and the stubs' logs and every byte of memory equal it.
#[test]
fn the_hold_release_resumed_across_guest_calls_matches_the_lifted_release() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut stops, mut resumed) = (0, 0);
    const RANDOM: u64 = 1200;
    for seed in 0..RANDOM + 2 * FPU_MODES {
        let mut r = Rng(0x2277_c000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem);
        let (e, handle) = release_entry(&mut r, &mut mem, seed, RANDOM);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        // The model, each guest call run in the interpreter.
        let mut model = mem.clone();
        let mut state = commit::Resume::default();
        let mut sites = Vec::new();
        loop {
            let before = model.clone();
            let view = Flat(&before);
            let mut j = Journal::new(&view);
            let step = resume::resumable(&mut j, &mut state, |j, calls| hold::release_hold_at(j, fpu, calls, e, handle, STACK))
                .unwrap_or_else(|f| panic!("{why}: declined {f:?} after {} calls", sites.len()));
            apply(&mut model, j);
            let Some(c) = step else { break };
            assert_eq!(model.read_u32(c.esp), Some(c.ret), "{why}: the return address is stored");
            sites.push((c.target, c.esp, c.ret));
            word(&mut model, c.esp, EXIT);
            let mut cpu = Cpu { gpr: [c.eax, c.ecx, c.edx, c.ebx, c.esp, 0x2222, c.esi, c.edi], eip: c.target, ..Cpu::default() };
            cpu.xmm[0] = u128::from(c.xmm0);
            cpu.mxcsr = fpu.mxcsr;
            cpu.x87.control = fpu.control;
            run(&mut code, &mut cpu, &mut model);
            assert_eq!(cpu.gpr[4], c.esp + 4 + c.pop, "{why}: {:#x} pops its arguments", c.target);
            word(&mut model, c.esp, c.ret);
            state.answers.push(cpu.gpr[0]);
        }
        // The lifted release whole.
        let mut real = mem.clone();
        SITES.with(|s| *s.borrow_mut() = Some(Vec::new()));
        call(&mut code, &mut real, 0x2277b0, Regs { eax: e, esi: handle, edi: 0x4444, ..Regs::default() }, &[], 0, fpu);
        let expected = SITES.with(|s| s.borrow_mut().take()).unwrap();
        assert_eq!(sites, expected, "{why}: the guest calls");
        if seed >= RANDOM {
            let returns: Vec<_> = sites.iter().filter(|s| s.0 == 0x0018_a6c0).map(|s| s.2).collect();
            assert_eq!(returns, [0x0022_9bec, 0x0022_9c12], "{why}: both adoption sites");
        }
        clear_frame([&mut real, &mut model]);
        assert_eq!(first_difference(&real, &model), None, "{why}: first different byte");
        stops += sites.len();
        resumed += usize::from(sites.len() > 1);
    }
    assert!(stops > 400 && resumed > 100, "{stops} guest calls, {resumed} releases resumed more than once");
}
