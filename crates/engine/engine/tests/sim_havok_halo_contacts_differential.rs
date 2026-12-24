//! A component's contact array (`sim_havok::halo::object_contacts`)
//! against the lifted original: the append `0x001d0400` with its fill
//! `0x001cf400` and the eviction through the removal `0x001d06c0`, the
//! response `0x001d87b0` with the shape offsets `0x00181db0`, the
//! animation channel `0x000355e0` and the function value `0x0013b390`,
//! and the props array's `0x001cf300`, `0x001cf280`, `0x003123a0`,
//! `0x00312530` and `0x001cf3b0`.
//!
//! The lifted code runs on the real image, so the constants and the
//! constant-vector pointers are the game's; the tables the code reads
//! (`[0x004e0300]`, `[0x0051e9cc]`, `[0x004e0340]`, `[0x004e0348]`,
//! `[0x004e3b44]`) are seeded in free RAM and the globals pointed at
//! them. Each call's registers, the bytes outside the dead stack and the
//! registers the guest keeps must equal the model's. Holds are always
//! `-1`: the activity pool's release is another module's. Without the
//! image the tests return.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory};
use lifted::Code;
use lifted::cpu::from_interp as abi_cpu;
use lifted::image::{Image, Rng};
use sim_havok::halo::object_contacts::{self as oc, AddArgs, FillArgs};
use sim_havok::halo::{Fallback, Fpu};
use sim_havok::mem::{Journal, Words};

use crate::sim_havok_differential::first_difference;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;

/// Props objects: `+0x30` data (`+0x80`), `+0x34` count, `+0x38` capacity.
const P_A: u32 = 0x0070_0000;
const P_B: u32 = 0x0070_0100;
const COMPONENT: u32 = 0x0071_0000;
const CONTACTS: u32 = 0x0072_0000;
const RESPONSES: u32 = 0x0073_0000;
/// The response records' props objects, `0x100` apart.
const P_RESPONSE: u32 = 0x0073_1000;
const SHAPE_ROOT: u32 = 0x0074_0000;
const SHAPE_TABLE: u32 = 0x0074_1000;
const SHAPE_COUNT: u32 = 8;
const ANIM_ROOT: u32 = 0x0075_0000;
const ANIM_RECORDS: u32 = 0x0075_1000;
const ANIM_MATRICES: u32 = 0x0075_2000;
const FUNC_TABLE: u32 = 0x0076_0000;
const FUNC_OWNER: u32 = 0x0076_1000;
const FUNC_STATE: u32 = 0x0076_2000;
const FUNC_CHANNELS: u32 = 0x0076_3000;
const FUNC_HALVES: u32 = 0x0076_4000;
const FUNC_ENTRIES: u32 = 0x0076_5000;
const FUNC_ELEMENTS: u32 = 0x0076_6000;
const FUNC_RECORDS: u32 = 0x0076_7000;
const BODY_TABLE: u32 = 0x0077_0000;
const HEADERS_ROOT: u32 = 0x0078_0000;
const HEADERS_DATA: u32 = 0x0078_1000;
const OUT: u32 = 0x0079_0000;
const FUNCTION: u32 = 0x0079_1000;
const OUT3: u32 = 0x0079_2000;

const NOT_OWNED: u32 = 1 << 31;

struct Flat<'a>(&'a FlatMemory);

impl Words for Flat<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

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

fn apply(m: &mut FlatMemory, j: Journal) {
    for (a, v) in j.finish() {
        word(m, a, v);
    }
}

/// The dead stack and the argument slots, which the entries use as scratch.
fn clear_frame(ms: [&mut FlatMemory; 2], args: u32) {
    for m in ms {
        m.bytes[(STACK - 0x1000) as usize..(STACK + 4 + args) as usize].fill(0);
    }
}

fn float(r: &mut Rng, lo: f32, hi: f32) -> f32 {
    lo + (r.u32() >> 8) as f32 / (1u32 << 24) as f32 * (hi - lo)
}

fn bits(r: &mut Rng, lo: f32, hi: f32) -> u32 {
    float(r, lo, hi).to_bits()
}

/// The float state of a seed: each MXCSR rounding mode, each x87
/// rounding mode at 53-bit precision.
fn fpu(seed: u64) -> Fpu {
    Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f | (((seed / 4) % 4) as u16) << 10 }
}

/// A byte store: the word's other bytes kept.
fn put_byte(m: &mut FlatMemory, a: u32, v: u8) {
    let base = a & !3;
    let shift = 8 * (a & 3);
    let old = read(m, base);
    word(m, base, (old & !(0xff << shift)) | u32::from(v) << shift);
}

/// Run the lifted code from `cpu.eip` until it returns to `EXIT`.
fn run(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

// The memory system, as the commit differential builds it: the directory
// pool and the borrowed block, the class pool, and the dispatcher.
const HEAP_DIR: u32 = 0x0020_0000;
const HEAP_CLASSES: u32 = 0x0021_5040;
const HEAP_BORROWED: u32 = 0x0040_0000;

fn directory_pool(m: &mut FlatMemory, at: u32) {
    for (off, v) in [(0, 0x4576a4), (4, 1), (8, 0), (0xc, 0), (0x10, 0), (0x14, u32::MAX), (0x18, at + 0x30), (0x1c, 0x15000), (0x20, 0)] {
        word(m, at + off, v);
    }
}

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
    word(m, l::DISPATCH_OBJECT, 0x0045_378c);
    for off in [l::POOL_LIFO_CURSOR, l::POOL_LIFO_REMAINING, l::POOL_LIFO_BLOCK, l::POOL_LIFO_PAYLOAD] {
        word(m, l::DISPATCH_OBJECT + off, 0);
    }
}

/// The lifted functions the tests run, and the allocator under the
/// arrays' growth.
fn code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [
        0x1d0400, 0x1cf400, 0x1d06c0, 0x1d87b0, 0x181db0, 0x1cf3b0, 0x3123a0, 0x312530, 0x1cf300, 0x1cf280, 0x355e0, 0x13b390, 0x2d9160, 0x2d91d0, 0x2d8db0,
        0x2d7020, 0x2d7090, 0x1472c0, 0x147320, 0x22c3e0,
    ] {
        code.prime(f);
    }
    code
}

/// One guest call: registers in `gpr` order (eax, ecx, edx, ebx, esp, ebp,
/// esi, edi), `args` on the stack above the return.
fn call(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, regs: [u32; 8], args: &[u32], fpu: Fpu) -> runtime::CpuAbi {
    for (i, v) in std::iter::once(EXIT).chain(args.iter().copied()).enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
    let mut cpu = Cpu { gpr: regs, eip, ..Cpu::default() };
    cpu.gpr[4] = STACK;
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87.control = fpu.control;
    run(code, &mut cpu, mem);
    abi_cpu(&cpu)
}

/// Registers with `eax`, `ecx` and `edx` given and the kept ones marked.
fn regs(eax: u32, ecx: u32, edx: u32) -> [u32; 8] {
    [eax, ecx, edx, 0x1111, STACK, 0x2222, 0x3333, 0x4444]
}

/// The expected `eax` and the mask of its bits that count.
type Eax = Option<(u32, u32)>;

fn exact(v: u32) -> Result<Eax, Fallback> {
    Ok(Some((v, u32::MAX)))
}

/// The model on a journal over `base`, then the lifted function on a
/// copy: eax (under its mask), the kept registers, the return and every
/// byte outside the frame must agree. `pops` is the callee's `ret n`.
/// Also the lifted memory afterwards. `None` when the model names a
/// helper it does not port.
#[allow(clippy::too_many_arguments)]
fn compare(
    code: &mut lifted::Original,
    base: &FlatMemory,
    eip: u32,
    regs: [u32; 8],
    args: &[u32],
    pops: u32,
    fpu: Fpu,
    why: &str,
    model: impl FnOnce(&mut Journal) -> Result<Eax, Fallback>,
) -> Option<(runtime::CpuAbi, FlatMemory)> {
    let view = Flat(base);
    let mut j = Journal::new(&view);
    let eax = match model(&mut j) {
        Ok(eax) => eax,
        Err(Fallback::Virtual(_)) => return None,
        Err(f) => panic!("{why}: declined {f:?}"),
    };
    let mut expected = base.clone();
    apply(&mut expected, j);
    let mut mem = base.clone();
    let after = call(code, &mut mem, eip, regs, args, fpu);
    if let Some((eax, mask)) = eax {
        assert_eq!(after.eax & mask, eax & mask, "{why}: eax");
    }
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (regs[3], regs[5], regs[6], regs[7], STACK + 4 + pops), "{why}: kept, ret");
    clear_frame([&mut mem, &mut expected], 4 * args.len() as u32);
    assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    Some((after, mem))
}

fn xmm0(cpu: &runtime::CpuAbi) -> u32 {
    u32::from_le_bytes(cpu.xmm[0][..4].try_into().unwrap())
}

fn put_pair(r: &mut Rng, m: &mut FlatMemory, at: u32, key: u32) {
    word(m, at, key);
    // `0x2002` is an index into the response table.
    word(m, at + 4, if key == 0x2002 { r.below(4) } else { r.u32() });
}

/// A props object at `at`: `n` pairs of the keys `0x2001`..`0x2004`, room
/// for `room` more (none: the capacity is the count, never owned).
fn props(r: &mut Rng, m: &mut FlatMemory, at: u32, n: u32, room: u32) {
    let data = at + 0x80;
    word(m, at + 0x30, data);
    word(m, at + 0x34, n);
    word(m, at + 0x38, if room == 0 { n | NOT_OWNED } else { n + room });
    for i in 0..n + room {
        let key = 0x2001 + r.below(4);
        put_pair(r, m, data + 8 * i, key);
    }
}

/// The tables and the component the contact code reads, in free RAM, the
/// globals pointed at them: a component of `count` contacts in room for
/// `capacity` (or exactly its count, never owned, if `grow`), whose
/// object has type `kind`.
fn world(r: &mut Rng, m: &mut FlatMemory, count: u32, capacity: u32, grow: bool, kind: u8) {
    for (a, v) in [(0x4e0300, HEADERS_ROOT), (0x51e9cc, BODY_TABLE), (0x4e0340, SHAPE_ROOT), (0x4e0348, ANIM_ROOT), (0x4e3b44, FUNC_TABLE), (0x44aed4, 5.0f32.to_bits())] {
        word(m, a, v);
    }
    word(m, HEADERS_ROOT + 0x44, HEADERS_DATA);
    word(m, HEADERS_DATA + 12 * 3, u32::from(kind) << 24 | r.below(0x100));
    for i in 0..16 {
        word(m, BODY_TABLE + 4 * i, r.u32());
    }
    // The component.
    word(m, COMPONENT + 0x88, CONTACTS);
    word(m, COMPONENT + 0x8c, count);
    word(m, COMPONENT + 0x90, if grow { count | NOT_OWNED } else { capacity });
    word(m, COMPONENT + 0x08, 0x0001_0003);
    word(m, COMPONENT + 0x04, if r.below(2) == 0 { 0x0004_0000 } else { 0 } | r.below(0x100));
    word(m, COMPONENT + 0x70, RESPONSES);
    // The contacts: garbage, then what the code reads.
    for i in 0..capacity.max(count) {
        let c = CONTACTS + 0x48 * i;
        for k in 0..0x12 {
            word(m, c + 4 * k, r.u32());
        }
        word(m, c + 0x08, u32::MAX);
        word(m, c + 0x0c, r.below(SHAPE_COUNT));
        let flags = if r.below(2) == 0 { 0x20 } else { 0 } | r.below(2) as u8;
        put_byte(m, c + 0x44, flags);
        put_byte(m, c + 0x45, if r.below(8) == 0 { 0xff } else { r.below(4) as u8 });
        word(m, c + 0x28, bits(r, -3.0, 3.0));
        word(m, c + 0x2c, bits(r, -3.0, 3.0));
        word(m, c + 0x30, bits(r, 0.0, 10.0));
    }
    // The shape table: ids with repeats.
    word(m, SHAPE_ROOT + 0x2c, SHAPE_TABLE);
    for i in 0..SHAPE_COUNT {
        word(m, SHAPE_TABLE + 8 * i, r.u32());
        word(m, SHAPE_TABLE + 8 * i + 4, r.below(5) << 16 | r.below(0x10000));
    }
    // The animated shapes: five records, three matrices.
    word(m, ANIM_ROOT + 0x10, ANIM_RECORDS);
    word(m, ANIM_ROOT + 0xb4, 3);
    word(m, ANIM_ROOT + 0xb8, ANIM_MATRICES);
    for i in 0..5 {
        let at = ANIM_RECORDS + 0x14 * i;
        for k in 0..5 {
            word(m, at + 4 * k, r.u32());
        }
        let matrix = if r.below(4) == 0 { 0xffff } else { r.below(4) };
        word(m, at + 8, matrix << 16 | r.below(0x10000));
        word(m, at + 0x10, r.below(4));
    }
    for i in 0..18 {
        word(m, ANIM_MATRICES + 4 * i, bits(r, -2.0, 2.0));
    }
    functions(r, m);
    // The response records and their props.
    for i in 0..4 {
        let at = RESPONSES + 0x60 * i;
        for k in 0..0x18 {
            word(m, at + 4 * k, r.u32());
        }
        word(m, at + 0x40, P_RESPONSE + 0x100 * i);
        let n = r.below(4);
        let room = if r.below(3) == 0 { 0 } else { 1 + r.below(3) };
        props(r, m, P_RESPONSE + 0x100 * i, n, room);
    }
}

/// The function table, one owner and its state, two channels of up to
/// three entries each, four elements, four records of the types the
/// model ports.
fn functions(r: &mut Rng, m: &mut FlatMemory) {
    for i in 0..4 {
        word(m, FUNC_TABLE + 16 * i + 8, FUNC_OWNER);
    }
    word(m, FUNC_OWNER + 0x24, FUNC_STATE);
    word(m, FUNC_STATE + 0x60, FUNC_CHANNELS);
    word(m, FUNC_STATE + 0x50, FUNC_HALVES);
    word(m, FUNC_STATE + 0x48, FUNC_ENTRIES);
    word(m, FUNC_STATE + 0x40, FUNC_ELEMENTS);
    for ch in 0..2 {
        let first: u32 = if r.below(5) == 0 { 0xffff } else { ch };
        word(m, FUNC_CHANNELS + 4 * ch, first << 16 | r.below(0x10000));
    }
    // Two headers (`count << 9 | start`), channel 0 at entry 0, 1 at 4.
    let headers = [r.below(4) << 9, r.below(4) << 9 | 4];
    word(m, FUNC_HALVES, headers[1] << 16 | headers[0]);
    for i in 0..8 {
        let kind = [4, 5, 3][r.below(3) as usize];
        word(m, FUNC_ENTRIES + 4 * i, kind << 16 | r.below(4));
    }
    for i in 0..4 {
        let at = FUNC_ELEMENTS + 0x14 * i;
        for k in 0..5 {
            word(m, at + 4 * k, r.u32());
        }
        word(m, at + 8, if r.below(4) == 0 { 0 } else { bits(r, 0.5, 2.0) });
        word(m, at + 0xc, 1);
        word(m, at + 0x10, FUNC_RECORDS + 0x100 * i);
    }
    for i in 0..4 {
        let kind = [0, 1, 4, 5, 6, 8][r.below(6) as usize];
        function_record(r, m, FUNC_RECORDS + 0x100 * i, kind);
    }
}

fn function_record(r: &mut Rng, m: &mut FlatMemory, at: u32, kind: u32) {
    for k in 0..0x40 {
        word(m, at + 4 * k, bits(r, -2.0, 2.0));
    }
    let flags = [0, 1, 0x10, 0x11, 0x20, 0x21][r.below(6) as usize];
    word(m, at, kind | flags << 8 | r.below(0x10000) << 16);
    word(m, at + 4, bits(r, -1.0, 1.0));
    word(m, at + 8, bits(r, 0.0, 3.0));
}

/// A power-of-two-free case split: `seed % n`.
fn pick(seed: u64, n: u64) -> u64 {
    seed % n
}

/// `0x001cf300`, `0x001cf280`, `0x003123a0`, `0x00312530` and
/// `0x001cf3b0` on seeded props arrays with every key present and
/// absent, growing from a full never-owned array under both pool modes.
#[test]
fn the_props_array_functions_match_the_lifted_functions() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..400u64 {
        let mut r = Rng(0x1cf3_0000 + seed);
        let mut mem = base.clone();
        heap(&mut code, &mut mem, 1 + (seed % 2) as u32);
        let n = r.below(6);
        let room = r.below(3);
        props(&mut r, &mut mem, P_A, n, room);
        let key = 0x2001 + r.below(4);
        let value = r.u32();
        let fpu = fpu(seed);
        let why = format!("seed {seed} n {n} key {key:#x}");
        let mut h = regs(0, P_A, 0);
        compare(&mut code, &mem, 0x1cf300, h, &[], 0, fpu, &why, |j| oc::property_2002(j, P_A).and_then(|v| exact(v))).unwrap();
        compare(&mut code, &mem, 0x1cf280, h, &[], 0, fpu, &why, |j| oc::property_2001(j, P_A).and_then(|v| exact(v))).unwrap();
        compare(&mut code, &mem, 0x3123a0, h, &[OUT, key], 8, fpu, &why, |j| {
            let v = oc::property_remove(j, P_A, key)?;
            j.put(OUT, v).ok_or(Fallback::Memory)?;
            Ok(None)
        })
        .unwrap();
        compare(&mut code, &mem, 0x312530, h, &[key, value], 8, fpu, &why, |j| oc::property_add(j, P_A, key, value).map(|()| None)).unwrap();
        h[6] = P_A;
        compare(&mut code, &mem, 0x1cf3b0, h, &[value], 4, fpu, &why, |j| oc::property_set_2003(j, P_A, value).map(|()| None)).unwrap();
    }
}

fn fill_args(r: &mut Rng, entry: u32) -> FillArgs {
    let handle = match r.below(5) {
        0 => u32::MAX,
        1 => 3 << 29 | r.below(8),
        2 => 4 << 29 | r.below(8),
        _ => r.u32() & !(7 << 29) | r.below(8) << 29,
    };
    FillArgs {
        entry,
        field_0: r.u32(),
        field_c: r.u32(),
        handle,
        props_a: P_A,
        props_b: P_B,
        alt_body: r.u32(),
        flags: r.u32(),
        f3c: r.u32(),
        f40: r.u32(),
        half_10: r.u32(),
        half_12: r.u32(),
    }
}

/// `0x001cf400`: the contact's fields, every handle kind, the props'
/// keys present and absent.
#[test]
fn the_entry_fill_matches_the_lifted_fill() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..400u64 {
        let mut r = Rng(0x1cf4_0000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, 2, 4, false, 0);
        let n = r.below(5);
        props(&mut r, &mut mem, P_A, n, 1);
        let n = r.below(5);
        props(&mut r, &mut mem, P_B, n, 1);
        for i in 0..8 {
            word(&mut mem, BODY_TABLE + 4 * i, r.u32());
        }
        let entry = CONTACTS + 0x48 * r.below(4);
        let a = fill_args(&mut r, entry);
        let stack = [a.handle, a.props_a, a.props_b, a.alt_body, a.flags, a.f3c, a.f40, a.half_10, a.half_12];
        let why = format!("seed {seed} {a:x?}");
        compare(&mut code, &mem, 0x1cf400, regs(a.entry, a.field_0, a.field_c), &stack, 0x24, fpu(seed), &why, |j| oc::fill_entry(j, &a).and_then(exact)).unwrap();
    }
}

fn add_args(r: &mut Rng, respond: bool) -> (AddArgs, [u32; 13]) {
    let f = fill_args(r, 0);
    let flags = (if respond { 0x20 } else { 0 }) | r.below(4);
    let a = AddArgs {
        component: COMPONENT,
        field_0: f.field_0,
        handle: f.handle,
        // The fill copies the word verbatim. Only a response uses it as
        // a shape-table index (0x1d8824..0x1d8830).
        field_c: if respond { f.field_c % SHAPE_COUNT } else { f.field_c },
        alt_body: f.alt_body,
        flags,
        props_a: P_A,
        props_b: P_B,
        f3c: f.f3c,
        f40: f.f40,
        half_10: f.half_10,
        half_12: f.half_12,
    };
    let stack = [COMPONENT, a.field_0, 0x5a5a_5a5a, a.handle, a.field_c, a.alt_body, a.flags, a.props_a, a.props_b, a.f3c, a.f40, a.half_10, a.half_12];
    (a, stack)
}

/// `0x001d0400`: appends with room, appends that grow a full never-owned
/// array, appends that evict the nearest contact at `0x1c`, the refusal
/// for another object type, an eviction with no candidate, and the
/// response a flagged new contact runs, under every rounding mode.
#[test]
fn the_append_matches_the_lifted_append() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut seen = std::collections::BTreeMap::new();
    let mut shapes = [false; SHAPE_COUNT as usize];
    for seed in 0..720u64 {
        let mut r = Rng(0x1d04_0000 + seed);
        let mut mem = base.clone();
        heap(&mut code, &mut mem, 1 + (seed % 2) as u32);
        let case = pick(seed / 2, 6);
        let (count, capacity, grow, kind) = match case {
            0 | 1 => (r.below(0x1c), 0, false, 0),
            2 => (r.below(0x1c), 0, true, 0),
            3 => (0x1c + r.below(3), 0, false, [0, 0x20, 0x40][r.below(3) as usize]),
            4 => (0x1c + r.below(3), 0, false, [1, 5, 0x1f][r.below(3) as usize]),
            _ => (0x1c + r.below(3), 0, true, 0),
        };
        let capacity = if capacity == 0 { count + 1 + r.below(3) } else { capacity };
        world(&mut r, &mut mem, count, capacity, grow, kind);
        if case == 5 {
            // Every contact is farther than the eviction's start (5.0).
            for i in 0..count {
                word(&mut mem, CONTACTS + 0x48 * i + 0x30, bits(&mut r, 5.5, 10.0));
            }
        }
        let n = r.below(4);
        props(&mut r, &mut mem, P_A, n, 1);
        let n = r.below(4);
        props(&mut r, &mut mem, P_B, n, 1);
        let respond = seed % 3 == 0;
        let (a, stack) = add_args(&mut r, respond);
        let fpu = fpu(seed);
        let why = format!("seed {seed} case {case} count {count} kind {kind:#x} {a:x?}");
        let (after, result) = compare(&mut code, &mem, 0x1d0400, regs(0, 0, 0), &stack, 0x34, fpu, &why, |j| oc::add_contact(j, fpu, &a).and_then(exact)).unwrap();
        let outcome = if after.eax == u32::MAX {
            "refused"
        } else if count >= 0x1c {
            "evicted"
        } else if grow {
            "grown"
        } else {
            "appended"
        };
        *seen.entry(outcome).or_insert(0) += 1;
        if respond && after.eax != u32::MAX {
            let entry = read(&result, COMPONENT + 0x88) + after.eax * 0x48;
            assert_eq!(read(&result, entry + 0x0c), a.field_c, "{why}: shape index");
            shapes[a.field_c as usize] = true;
            let slot = u32::from(result.bytes[(entry + 0x45) as usize]);
            let state = result.bytes[(RESPONSES + slot * 0x60 + 0x44) as usize];
            assert!(matches!(state, 1 | 2), "{why}: response state {state}");
            *seen.entry("responded").or_insert(0) += 1;
        }
    }
    assert!(shapes.into_iter().all(|seen| seen), "response shapes: {shapes:?}");
    for k in ["refused", "evicted", "grown", "appended", "responded"] {
        assert!(seen.get(k).copied().unwrap_or(0) >= 16, "{k}: {seen:?}");
    }
}

/// `0x001d06c0`: a contact removed from the middle, the end and the
/// only one, with and without the response flag.
#[test]
fn the_removal_matches_the_lifted_removal() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..400u64 {
        let mut r = Rng(0x1d06_0000 + seed);
        let mut mem = base.clone();
        heap(&mut code, &mut mem, 1 + (seed % 2) as u32);
        let count = 1 + r.below(10);
        world(&mut r, &mut mem, count, count + 2, false, 0);
        let index = r.below(count);
        let fpu = fpu(seed);
        let why = format!("seed {seed} count {count} index {index}");
        compare(&mut code, &mem, 0x1d06c0, regs(0, 0, 0), &[COMPONENT, index], 8, fpu, &why, |j| oc::remove_contact(j, fpu, COMPONENT, index).map(|()| None)).unwrap();
    }
}

/// `0x001d87b0`: the response for each index record over seeded
/// contacts: no shapes, one to three shapes (repeats dropped), shapes
/// with and without an animation, contacts that count as hits, and both
/// values of the component's bit 18.
#[test]
fn the_response_matches_the_lifted_response() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut states = [0u32; 3];
    for seed in 0..800u64 {
        let mut r = Rng(0x1d87_0000 + seed);
        let mut mem = base.clone();
        heap(&mut code, &mut mem, 1 + (seed % 2) as u32);
        let count = r.below(13);
        world(&mut r, &mut mem, count, count + 1, false, 0);
        let index = r.below(4);
        let record = RESPONSES + 0x60 * index;
        let fpu = fpu(seed);
        let why = format!("seed {seed} count {count} index {index}");
        let (_, after) = compare(&mut code, &mem, 0x1d87b0, regs(0, 0, 0), &[record, index, COMPONENT], 0xc, fpu, &why, |j| {
            oc::contact_response(j, fpu, record, index, COMPONENT).map(|()| None)
        })
        .unwrap();
        // The state byte the response left: 0 none, 1 pushing, 2 held.
        states[(read(&after, record + 0x44) & 0xff) as usize] += 1;
    }
    assert!(states.iter().all(|&n| n >= 8), "{states:?}");
}

/// `0x00181db0`: the shape's offset from its animation, every outcome:
/// no matrix, a matrix past the table, the first channel empty so the
/// second answers, neither answering.
#[test]
fn the_animated_offset_matches_the_lifted_one() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut some, mut none) = (0, 0);
    for seed in 0..600u64 {
        let mut r = Rng(0x181d_0000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, 1, 2, false, 0);
        let id = r.below(5);
        let fpu = fpu(seed);
        let why = format!("seed {seed} id {id}");
        let mut h = regs(id, 0, 0);
        h[3] = OUT3;
        let mut answered = false;
        compare(&mut code, &mem, 0x181db0, h, &[], 0, fpu, &why, |j| {
            let v = oc::animated_offset(j, fpu, id)?;
            answered = v.is_some();
            for (i, w) in v.iter().flatten().enumerate() {
                j.put(OUT3 + 4 * i as u32, *w).ok_or(Fallback::Memory)?;
            }
            Ok(Some((u32::from(answered), 0xff)))
        })
        .unwrap();
        if answered {
            some += 1;
        } else {
            none += 1;
        }
    }
    assert!(some >= 32 && none >= 32, "{some} answered, {none} not");
}

/// `0x000355e0`: the channel's two values, each channel, with the
/// function types the model ports, empty channels and entries of
/// another kind.
#[test]
fn the_function_channel_matches_the_lifted_one() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut some, mut none) = (0, 0);
    for seed in 0..600u64 {
        let mut r = Rng(0x0003_55e0 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, 1, 2, false, 0);
        let handle = r.below(4) | r.below(8) << 16;
        let channel = r.below(2);
        let fpu = fpu(seed);
        let why = format!("seed {seed} handle {handle:#x} channel {channel}");
        let mut answered = false;
        compare(&mut code, &mem, 0x355e0, regs(handle, 0, 0), &[channel, OUT, OUT + 4], 0xc, fpu, &why, |j| {
            let (ok, a, b) = oc::function_channel(j, fpu, handle, channel)?;
            answered = ok;
            j.put(OUT, a).ok_or(Fallback::Memory)?;
            j.put(OUT + 4, b).ok_or(Fallback::Memory)?;
            Ok(Some((u32::from(ok), u32::MAX)))
        })
        .unwrap();
        if answered {
            some += 1;
        } else {
            none += 1;
        }
    }
    assert!(some >= 32 && none >= 32, "{some} answered, {none} not");
}

/// `0x0013b390`: each type the model ports at inputs in and out of
/// `[0, 1]`, with and without the record's second-part bit, the early
/// outs (no record, a count of zero, a type above ten); the types it
/// does not port name their helper.
#[test]
fn the_function_value_matches_the_lifted_one() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..800u64 {
        let mut r = Rng(0x0013_b390 + seed);
        let mut mem = base.clone();
        let kind = [0, 1, 2, 3, 4, 5, 6, 7, 8, 2, 3, 7, 11, 200][pick(seed, 14) as usize];
        function_record(&mut r, &mut mem, FUNC_RECORDS, kind);
        word(&mut mem, FUNCTION, if seed % 29 == 0 { r.below(2) } else { 1 });
        word(&mut mem, FUNCTION + 4, if seed % 31 == 0 { 0 } else { FUNC_RECORDS });
        let (x, y) = (bits(&mut r, -1.0, 2.0), bits(&mut r, -1.0, 2.0));
        let fpu = fpu(seed);
        let why = format!("seed {seed} kind {kind} x {x:#x} y {y:#x}");
        let mut h = regs(0, 0, 0);
        h[7] = FUNCTION;
        let mut value = 0;
        let (after, _) = compare(&mut code, &mem, 0x13b390, h, &[x, y], 8, fpu, &why, |j| {
            value = oc::function_value(j, fpu, FUNCTION, x, y)?;
            Ok(None)
        })
        .unwrap();
        assert_eq!(xmm0(&after), value, "{why}: xmm0");
    }
}

/// A `pow` step the port refuses (a negative base with a fractional
/// exponent, the CRT's domain error) names `pow`; the types themselves
/// are compared in `sim_havok_commit_total.rs`.
#[test]
fn a_pow_the_port_refuses_names_it() {
    let Some((_, base)) = ram() else { return };
    let mut r = Rng(0x0013_b391);
    let mut mem = base.clone();
    word(&mut mem, FUNCTION, 1);
    word(&mut mem, FUNCTION + 4, FUNC_RECORDS);
    function_record(&mut r, &mut mem, FUNC_RECORDS, 9);
    word(&mut mem, FUNC_RECORDS, 9);
    word(&mut mem, FUNC_RECORDS + 0x1c, 0.5f32.to_bits());
    let view = Flat(&mem);
    let j = Journal::new(&view);
    assert_eq!(oc::function_value(&j, fpu(0), FUNCTION, (-0.5f32).to_bits(), 0), Err(Fallback::Virtual(oc::POW)));
}

/// An unmasked MXCSR declines before anything is written; so does an
/// unmapped component.
#[test]
fn calls_the_model_does_not_cover_are_declined_with_nothing_written() {
    let Some((_, base)) = ram() else { return };
    let mut r = Rng(0xdec8_0000);
    let mut mem = base.clone();
    world(&mut r, &mut mem, 0x1c, 0x1d, false, 0);
    let view = Flat(&mem);
    let unmasked = Fpu { mxcsr: 0x1f00, control: 0x027f };
    let mut j = Journal::new(&view);
    let (a, _) = add_args(&mut r, false);
    assert_eq!(oc::add_contact(&mut j, unmasked, &a), Err(Fallback::Float));
    assert_eq!(oc::contact_response(&mut j, unmasked, RESPONSES, 0, COMPONENT), Err(Fallback::Float));
    assert_eq!(oc::function_value(&j, unmasked, FUNCTION, 0, 0), Err(Fallback::Float));
    assert_eq!(j.writes().count(), 0);
    let outside = AddArgs { component: 0x00ff_fff0 + RAM as u32, ..a };
    assert_eq!(oc::add_contact(&mut j, fpu(0), &outside), Err(Fallback::Memory));
    assert_eq!(j.writes().count(), 0);
}
