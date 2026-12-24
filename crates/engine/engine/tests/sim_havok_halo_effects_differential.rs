//! The contact response numbers (`sim_havok::halo::contact_effects`) and
//! the datum allocator (`sim_havok::halo::datum`) against the lifted
//! original.
//!
//! Each case seeds the image's RAM (global header words pointing at tables
//! in free RAM), runs the model on a journal, applies it to a copy, runs
//! the lifted function on the original, and compares `eax` where the
//! function returns one, the registers it keeps, `esp` and every byte
//! outside the dead stack, under several MXCSR and x87 control words. The
//! contact object's two virtuals are answered by stubs on both sides.
//! At a wake callback the standalone journal declines, so compare through
//! the call, including its receiver and argument. Without the image the tests return.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory};
use lifted::Code as _;
use lifted::image::{Image, Rng};
use sim_havok::halo::contact_effects::{self as fx, ObjectCalls};
use sim_havok::halo::{self, Fallback, datum};
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};

use crate::sim_havok_differential::first_difference;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
/// The contact object's `vt[+0x18]` and `vt[+0x14]`, answered `ret 4` with
/// the words at `STUB_RECORD` and `STUB_DEPTH` in `eax`.
const RECORD_STUB: u32 = 0x0060_0f00;
const DEPTH_STUB: u32 = 0x0060_0f40;
const STUB_RECORD: u32 = 0x0060_0ff0;
const STUB_DEPTH: u32 = 0x0060_0ff4;
const ACTIVATE_STUB: u32 = 0x0060_0f80;
const DESTROY_STUB: u32 = 0x0060_0fc0;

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

fn code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [
        0x1cf520, 0x1cf8b0, 0x183dc0, 0x1d8ec0, 0x30bc40, 0x30bc60, 0x30c560, 0x279740, 0x30ccd0, 0x318540,
        0x319b20, 0x31ae70, 0x3198b0, 0x24dc50, 0x2055f0, 0x205680, 0x16b840, 0x16ba40,
    ] {
        code.prime(f);
    }
    code
}

/// The float state of a seed: each MXCSR rounding mode (DAZ on some), each
/// x87 rounding mode, and the three precisions, every exception masked.
fn fpu(seed: u64) -> Fpu {
    let pc = [0x0000u16, 0x0200, 0x0300][((seed / 16) % 3) as usize];
    Fpu {
        mxcsr: 0x1f80 | ((seed % 4) as u32) << 13 | if seed % 5 == 0 { 0x40 } else { 0 },
        control: 0x007f | pc | (((seed / 4) % 4) as u16) << 10,
    }
}

fn float(r: &mut Rng, lo: f32, hi: f32) -> f32 {
    lo + (r.u32() >> 8) as f32 / (1u32 << 24) as f32 * (hi - lo)
}

/// A float's bits: usually ordinary in `lo..hi`, sometimes a special.
fn value(r: &mut Rng, lo: f32, hi: f32) -> u32 {
    if r.below(12) != 0 {
        return float(r, lo, hi).to_bits();
    }
    [0, 0x8000_0000, 0x7f80_0000, 0xff80_0000, 0x7fc0_0000, 0x7f80_0001, 1, 0x8000_0001, 0x7149_f2ca, 0x3f80_0000][r.below(10) as usize]
}

fn put_value_vector(r: &mut Rng, m: &mut FlatMemory, at: u32, lo: f32, hi: f32) {
    for k in 0..4 {
        let v = value(r, lo, hi);
        word(m, at + 4 * k, v);
    }
}

fn random_bytes(r: &mut Rng, m: &mut FlatMemory, at: u32, len: u32) {
    for i in 0..len {
        m.bytes[(at + i) as usize] = r.u32() as u8;
    }
}

/// Run the lifted original from `eip` with `regs` (eax, ecx, edx, esi, edi)
/// and `args` on the stack until it returns to `EXIT`.
fn run(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, regs: [u32; 5], args: &[u32], fpu: Fpu) -> Cpu {
    run_until(code, mem, eip, regs, args, fpu, EXIT)
}

fn run_until(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, regs: [u32; 5], args: &[u32], fpu: Fpu, stop: u32) -> Cpu {
    for (i, v) in std::iter::once(EXIT).chain(args.iter().copied()).enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
    let mut cpu = Cpu { gpr: [regs[0], regs[1], regs[2], 0x1111, STACK, 0x2222, regs[3], regs[4]], eip, ..Cpu::default() };
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87.control = fpu.control;
    for _ in 0..2_000_000 {
        if matches!(cpu.eip, EXIT | ACTIVATE_STUB | DESTROY_STUB) {
            assert_eq!(cpu.eip, stop, "entry {eip:#x}: unexpected return or callback");
            return cpu;
        }
        if cpu.eip == RECORD_STUB || cpu.eip == DEPTH_STUB {
            let sp = cpu.gpr[4];
            cpu.gpr[0] = read(mem, if cpu.eip == RECORD_STUB { STUB_RECORD } else { STUB_DEPTH });
            cpu.eip = read(mem, sp);
            cpu.gpr[4] = sp + 8;
            continue;
        }
        lifted::code::step(code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

/// Both memories with the dead stack and the argument slots cleared.
fn clear_frame(ms: [&mut FlatMemory; 2], args: u32) {
    for m in ms {
        m.bytes[(STACK - 0x1000) as usize..(STACK + 4 + 4 * args) as usize].fill(0);
    }
}

fn apply(m: &mut FlatMemory, j: Journal) {
    for (a, v) in j.finish() {
        word(m, a, v);
    }
}

/// After a lifted run: the kept registers and the stack pointer.
fn kept(cpu: &Cpu, regs: [u32; 5], args: u32, why: &str) {
    assert_eq!((cpu.gpr[3], cpu.gpr[5], cpu.gpr[6], cpu.gpr[7]), (0x1111, 0x2222, regs[3], regs[4]), "{why}: ebx, ebp, esi, edi kept");
    assert_eq!(cpu.gpr[4], STACK + 4 + 4 * args, "{why}: esp");
}

/// A binary32 widened to the x87's 80 bits (`fld dword`), as the ten bytes
/// a register holds: significand then sign and exponent.
fn widen(b: u32) -> [u8; 10] {
    let sign = ((b >> 31) as u16) << 15;
    let exponent = ((b >> 23) & 0xff) as i32;
    let mantissa = u64::from(b & 0x7f_ffff);
    let (se, sig) = if exponent == 0xff {
        (0x7fff, 1u64 << 63 | mantissa << 40)
    } else if exponent == 0 {
        if mantissa == 0 {
            (0, 0)
        } else {
            let top = 63 - mantissa.leading_zeros() as i32;
            ((top - 149 + 16383) as u16, mantissa << (63 - top))
        }
    } else {
        ((exponent - 127 + 16383) as u16, 1u64 << 63 | mantissa << 40)
    };
    let mut out = [0u8; 10];
    out[..8].copy_from_slice(&sig.to_le_bytes());
    out[8..].copy_from_slice(&(se | sign).to_le_bytes());
    out
}

// ---- datum_new and datum_delete ---------------------------------------------

const ARRAY: u32 = 0x0062_0000;
const ARRAY_DATA: u32 = 0x0062_1000;
const ARRAY_BITMAP: u32 = 0x0062_8000;

/// An array of 1 to 40 elements of 2 to 32 bytes (odd sizes, data at any
/// alignment) with a random bitmap, salts, scan start, high-water mark and
/// counters; one in five is full; one in three has the debug fill flag.
fn seed_array(r: &mut Rng, m: &mut FlatMemory, seed: u64) -> u32 {
    let cap = 1 + r.below(40);
    let size = [2u32, 3, 4, 5, 6, 7, 8, 12, 15, 16, 32][r.below(11) as usize];
    let data = ARRAY_DATA + r.below(4);
    random_bytes(r, m, ARRAY, 0x4c);
    random_bytes(r, m, ARRAY_DATA, size * cap + 16);
    random_bytes(r, m, ARRAY_BITMAP, 16);
    let full = seed % 5 == 0;
    let high = if full { cap } else { r.below(cap + 1) };
    let scan: u32 = if full { r.below(cap + 1) } else { [0xffff_ffff, r.below(high + 2), r.below(high + 1)][r.below(3) as usize] };
    word(m, ARRAY + 0x20, cap);
    word(m, ARRAY + 0x24, size);
    m.bytes[(ARRAY + 0x2a) as usize] = (r.u32() as u8 & !8) | if r.below(3) == 0 { 8 } else { 0 };
    word(m, ARRAY + 0x34, scan);
    word(m, ARRAY + 0x38, high);
    word(m, ARRAY + 0x3c, r.below(cap + 1));
    let salt = [0x8000u32, 0xfffe, 0xffff, 0x8001 + r.below(0x7ff0)][r.below(4) as usize];
    word(m, ARRAY + 0x40, salt | (r.u32() & 0xffff_0000));
    word(m, ARRAY + 0x44, data);
    word(m, ARRAY + 0x48, ARRAY_BITMAP);
    for k in 0..4 {
        let bits = if full { u32::MAX } else { r.u32() };
        word(m, ARRAY_BITMAP + 4 * k, bits);
    }
    for slot in 0..cap {
        let at = (data + size * slot) as usize;
        let salt = if r.below(3) == 0 { 0 } else { r.u32() as u16 | 1 };
        m.bytes[at] = salt as u8;
        m.bytes[at + 1] = (salt >> 8) as u8;
    }
    cap
}

#[test]
fn datum_new_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut handed, mut full) = (0, 0);
    for seed in 0..1500u64 {
        let mut r = Rng(0x16b8_4000 + seed);
        let mut mem = base.clone();
        seed_array(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        let why = format!("seed {seed}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let handle = datum::new(&mut j, ARRAY).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let regs = [0, 0x5555, ARRAY, 0x3333, 0x4444];
        let after = run(&mut code, &mut mem, 0x16b840, regs, &[], fpu);
        assert_eq!(after.gpr[0], handle, "{why}: eax");
        assert_eq!(after.gpr[2], ARRAY, "{why}: edx survives");
        kept(&after, regs, 0, &why);
        clear_frame([&mut mem, &mut expected], 0);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        if handle == datum::NONE {
            full += 1;
        } else {
            handed += 1;
        }
    }
    assert!(handed > 500 && full > 50, "{handed} handles, {full} refusals");
}

#[test]
fn datum_delete_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut walked, mut plain) = (0, 0);
    for seed in 0..1500u64 {
        let mut r = Rng(0x16ba_4000 + seed);
        let mut mem = base.clone();
        let cap = seed_array(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        let high = read(&mem, ARRAY + 0x38);
        let slot = if high > 0 && high <= cap && r.below(2) == 0 { high - 1 } else { r.below(cap) };
        let handle = slot | (r.u32() & 0xffff_0000);
        let why = format!("seed {seed} handle {handle:#x}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let count = datum::delete_count(&mut j, ARRAY, handle).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let regs = [handle, 0x5555, ARRAY, 0x3333, 0x4444];
        let after = run(&mut code, &mut mem, 0x16ba40, regs, &[], fpu);
        assert_eq!(after.gpr[0], count, "{why}: eax");
        assert_eq!(after.gpr[2], ARRAY, "{why}: edx survives");
        kept(&after, regs, 0, &why);
        clear_frame([&mut mem, &mut expected], 0);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        if read(&before, ARRAY + 0x38) != read(&expected, ARRAY + 0x38) {
            walked += 1;
        } else {
            plain += 1;
        }
    }
    assert!(walked > 100 && plain > 100, "{walked} walks, {plain} plain");
}

// ---- 0x002055f0, 0x00205680 -------------------------------------------------

const RECORD_SRC: u32 = 0x0063_0000;
const RECORD_DEST: u32 = 0x0063_1000;
const RECORD_VEC: u32 = 0x0063_2000;
const RECORD_TAIL: u32 = 0x0063_3000;

#[test]
fn the_record_writer_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..400u64 {
        let mut r = Rng(0x2055_f000 + seed);
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, RECORD_SRC, 16);
        random_bytes(&mut r, &mut mem, RECORD_DEST, 0x48);
        random_bytes(&mut r, &mut mem, RECORD_VEC, 16);
        random_bytes(&mut r, &mut mem, RECORD_TAIL, 8);
        let tail = if seed % 3 == 0 { 0 } else { RECORD_TAIL };
        let a = [r.u32(), r.u32(), r.u32(), r.u32(), r.u32(), r.u32(), RECORD_VEC, r.u32(), tail];
        let flag = r.u32();
        let fpu = fpu(seed);
        let why = format!("seed {seed}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        fx::write_contact_record(&mut j, RECORD_SRC, RECORD_DEST, flag as u8, a).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let regs = [RECORD_DEST, RECORD_SRC, flag, 0x3333, 0x4444];
        let after = run(&mut code, &mut mem, 0x2055f0, regs, &a, fpu);
        kept(&after, regs, 9, &why);
        clear_frame([&mut mem, &mut expected], 9);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
}

const LIST_HEADER: u32 = 0x0064_0000;
const LIST_DATA: u32 = 0x0064_1000;
const LIST_BITMAP: u32 = 0x0064_8000;
const LIST_OBJECT: u32 = 0x0064_9000;

#[test]
fn the_list_append_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut fresh, mut held) = (0, 0);
    for seed in 0..600u64 {
        let mut r = Rng(0x2056_8000 + seed);
        let mut mem = base.clone();
        random_bytes(&mut r, &mut mem, LIST_HEADER, 0x4c);
        random_bytes(&mut r, &mut mem, LIST_DATA, 0x40 * 8);
        random_bytes(&mut r, &mut mem, LIST_BITMAP, 16);
        random_bytes(&mut r, &mut mem, LIST_OBJECT, 0x40);
        word(&mut mem, 0x0051_ec00, LIST_HEADER);
        word(&mut mem, LIST_HEADER + 0x20, 1 + r.below(6));
        word(&mut mem, LIST_HEADER + 0x24, 0x40);
        mem.bytes[(LIST_HEADER + 0x2a) as usize] = 0;
        word(&mut mem, LIST_HEADER + 0x34, 0);
        word(&mut mem, LIST_HEADER + 0x38, r.below(3));
        word(&mut mem, LIST_HEADER + 0x3c, r.below(3));
        word(&mut mem, LIST_HEADER + 0x40, 0x8000 + r.below(0x100));
        word(&mut mem, LIST_HEADER + 0x44, LIST_DATA);
        word(&mut mem, LIST_HEADER + 0x48, LIST_BITMAP);
        word(&mut mem, LIST_BITMAP, r.u32() & 3);
        if seed % 2 == 0 {
            word(&mut mem, LIST_OBJECT + 0x20, 0xffff_ffff);
            fresh += 1;
        } else {
            // A held list: an element with a count of 0 to 14 (or a negative one).
            let slot = r.below(6);
            word(&mut mem, LIST_OBJECT + 0x20, 0x8000_0000 | slot);
            let count = if r.below(8) == 0 { 0xfff0 | r.below(8) } else { r.below(15) };
            let at = LIST_DATA + slot * 0x40 + 2;
            mem.bytes[at as usize] = count as u8;
            mem.bytes[at as usize + 1] = (count >> 8) as u8;
            held += 1;
        }
        let value = r.u32();
        let fpu = fpu(seed);
        let why = format!("seed {seed}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let result = fx::append_handle(&mut j, LIST_OBJECT, value);
        let Ok(()) = result else {
            // A negative count addresses before the element: the guest
            // writes there too, so only an unmapped word is declined.
            assert_eq!(result, Err(Fallback::Memory), "{why}");
            continue;
        };
        let mut expected = before.clone();
        apply(&mut expected, j);
        let regs = [LIST_OBJECT, 0x5555, 0x6666, 0x3333, 0x4444];
        let after = run(&mut code, &mut mem, 0x205680, regs, &[value], fpu);
        kept(&after, regs, 1, &why);
        clear_frame([&mut mem, &mut expected], 1);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    assert!(fresh > 200 && held > 200);
}

// ---- the contact response ---------------------------------------------------

const OBJECT: u32 = 0x0065_0000;
const OBJECT_VTABLE: u32 = 0x0065_0100;
const ENTRY: u32 = 0x0065_1000;
const RECORD: u32 = 0x0065_2000;
const DEPTH: u32 = 0x0065_3000;
const COMPONENT_HEADER: u32 = 0x0065_4000;
const COMPONENT_DATA: u32 = 0x0065_5000;
const BODIES: u32 = 0x0065_6400;
const BODY: u32 = 0x0065_7000;
const BODY_RECORD: u32 = 0x0065_7800;
const MOTION: u32 = 0x0065_8000;
const WORLD: u32 = 0x0065_9000;
const WORLD_LIST: u32 = 0x0065_9400;
const ACTIVE: u32 = 0x0065_9500;
const INACTIVE: u32 = 0x0065_9600;
const OTHER_ISLAND: u32 = 0x0065_9700;
const ISLAND_BODIES: u32 = 0x0065_9800;
const LISTENERS: u32 = 0x0065_9900;
const LISTENER: u32 = 0x0065_9a00;
const LISTENER_VTABLE: u32 = 0x0065_9b00;
const BODY_VTABLE: u32 = 0x0065_9c00;
const OBJECT_HEADER: u32 = 0x0065_a000;
const OBJECT_DATA: u32 = 0x0065_b000;
const GAME_OBJECT: u32 = 0x0065_c000;
const TAG_TABLE: u32 = 0x0065_d000;
const TAG_DEFINITION: u32 = 0x0065_e000;
const CLOCK: u32 = 0x0065_f000;
const COMPONENT_HANDLE: u32 = 3;
const OWNER: u32 = 2;
const TAG: u32 = 1;

/// The motion classes with the three `vt[+0x60]` targets (and so the
/// types: simple, fixed and full).
const MOTION_VTABLES: [u32; 5] = [0x0041_43a8, 0x0041_4428, 0x0041_5130, 0x0041_51b0, 0x0041_5230];

struct Stub;

impl ObjectCalls for Stub {
    fn record(&mut self, j: &mut Journal, _: u32, _: u32) -> Result<u32, Fallback> {
        j.get(STUB_RECORD).ok_or(Fallback::Memory)
    }

    fn depth(&mut self, j: &mut Journal, _: u32, _: u32) -> Result<u32, Fallback> {
        j.get(STUB_DEPTH).ok_or(Fallback::Memory)
    }
}

/// How a seed's body is woken, which fixes what the model may answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wake {
    /// The body's record byte is set: no wake.
    Active,
    /// Inactive and the world does not hold it, its slot `-1`.
    Quiet,
    /// Dropping the world's reference leaves the body alive.
    Held,
    /// Activation reaches the world's listener.
    Activation,
    /// With no listeners the island wakes and the impulse runs.
    ActivationNoListener,
    /// Dropping the last reference calls the destructor.
    LastRef,
}

fn wake_for_seed(seed: u64) -> Wake {
    match seed % 20 {
        0 => Wake::Quiet,
        1 => Wake::Held,
        2 => Wake::Activation,
        _ => Wake::Active,
    }
}

/// 0x30ccd0 appends to the active array, fills the inactive hole with
/// the tail and updates its index before 0x318540 walks the listeners.
fn seed_activation(m: &mut FlatMemory, slot: u32, listener: bool) {
    word(m, WORLD + 8, ACTIVE);
    word(m, WORLD + 0xc, 0);
    word(m, WORLD + 0x10, 1);
    word(m, WORLD + 0x14, INACTIVE);
    word(m, WORLD + 0x18, 2);
    word(m, WORLD + 0x1c, 2);
    word(m, INACTIVE + 4 * slot, BODY_RECORD);
    word(m, INACTIVE + 4 * (1 - slot), OTHER_ISLAND);
    word(m, OTHER_ISLAND + 0x24, 1 - slot);
    word(m, BODY_RECORD + 0x24, slot);
    word(m, BODY_RECORD + 0x3c, ISLAND_BODIES);
    word(m, BODY_RECORD + 0x40, 1);
    word(m, ISLAND_BODIES, BODY);
    word(m, BODY + 0x74, 0);
    word(m, WORLD + 0x78, LISTENERS);
    word(m, WORLD + 0x7c, u32::from(listener));
    word(m, LISTENERS, LISTENER);
    word(m, LISTENER, LISTENER_VTABLE);
    word(m, LISTENER_VTABLE + 4, ACTIVATE_STUB);
}

/// One body's world: the component, its bodies, the motion class, the
/// object, its tag and the clock; the contact entry, its record and the
/// depth record. The wake path fixes the references and island lists.
fn seed_world(r: &mut Rng, m: &mut FlatMemory, wake: Wake) -> (u32, u32) {
    for (at, len) in [(ENTRY, 0x48), (RECORD, 0x40), (DEPTH, 0x20), (COMPONENT_DATA, 0x300), (BODIES - 0x60, 0x400), (BODY, 0x80), (BODY_RECORD, 0x40), (MOTION, 0x100)] {
        random_bytes(r, m, at, len);
    }
    word(m, STUB_RECORD, RECORD);
    word(m, STUB_DEPTH, DEPTH);
    word(m, OBJECT, OBJECT_VTABLE);
    word(m, OBJECT_VTABLE + 0x14, DEPTH_STUB);
    word(m, OBJECT_VTABLE + 0x18, RECORD_STUB);
    // The entry.
    m.bytes[ENTRY as usize] = r.u32() as u8;
    m.bytes[ENTRY as usize + 1] = r.u32() as u8;
    let flags = (r.u32() as u8 & !0x28) | if r.below(2) == 0 { 8 } else { 0 } | if r.below(4) != 0 { 0x20 } else { 0 };
    m.bytes[(ENTRY + 0x44) as usize] = flags;
    m.bytes[(ENTRY + 0x45) as usize] = [0u8, 1, 2, 0xff, 1][r.below(5) as usize];
    word(m, ENTRY + 0x3c, value(r, 0.0, 2.0));
    // The record is the point: 16-aligned, finite coordinates.
    for k in 0..4 {
        let v = float(r, -3.0, 3.0).to_bits();
        word(m, RECORD + 4 * k, v);
    }
    word(m, DEPTH, match r.below(8) {
        0 => 0,
        1 => 0x8000_0000,
        2 => 0x7f80_0000,
        3 => 0x7fc0_0000,
        4 => float(r, -1.0, 0.0).to_bits(),
        _ => float(r, 0.0, 1.0).to_bits(),
    });
    // The component.
    word(m, COMPONENT_HEADER + 0x44, COMPONENT_DATA);
    word(m, halo::COMPONENTS, COMPONENT_HEADER);
    let c = COMPONENT_DATA + COMPONENT_HANDLE * 0xa0;
    word(m, c + 4, r.u32());
    word(m, c + 8, OWNER);
    let tick = 1000 + r.below(1000);
    word(m, c + 0x10, tick - r.below(90) + if r.below(8) == 0 { 90 } else { 0 });
    word(m, c + 0x70, BODIES);
    // The bodies: entries -1 to 2 each with the body, a type byte, a velocity.
    for k in 0..4u32 {
        let e = BODIES - 0x60 + 0x60 * k;
        word(m, e + 0x40, BODY);
        m.bytes[(e + 0x44) as usize] = if r.below(5) == 0 { r.u32() as u8 } else { 2 };
        for off in [0x30, 0x34, 0x38] {
            let v = if r.below(3) == 0 { float(r, -0.01, 0.01).to_bits() } else { value(r, -40.0, 40.0) };
            word(m, e + off, v);
        }
    }
    // The body, its record, world and motion.
    word(m, BODY + 0x3c, MOTION);
    word(m, BODY + 8, WORLD);
    word(m, BODY + 0x44, BODY_RECORD);
    word(m, BODY, BODY_VTABLE);
    word(m, BODY_VTABLE, DESTROY_STUB);
    let refs = if wake == Wake::Held { 2u16 } else { 1 };
    m.bytes[(BODY + 6) as usize..(BODY + 8) as usize].copy_from_slice(&refs.to_le_bytes());
    let flag = if wake == Wake::Active { r.u32() as u8 | 1 } else { 0 };
    m.bytes[(BODY_RECORD + 0x29) as usize] = flag;
    if matches!(wake, Wake::Activation | Wake::ActivationNoListener) {
        seed_activation(m, r.below(2), wake == Wake::Activation);
    } else {
        word(m, BODY_RECORD + 0x24, u32::MAX);
    }
    word(m, WORLD + 0x108, WORLD_LIST);
    let count = 1 + r.below(3);
    word(m, WORLD + 0x10c, count);
    for k in 0..count {
        word(m, WORLD_LIST + 4 * k, 0x0066_0000 + 0x100 * k);
    }
    if matches!(wake, Wake::Held | Wake::LastRef) {
        word(m, WORLD_LIST + 4 * r.below(count), BODY);
    }
    word(m, MOTION, MOTION_VTABLES[r.below(5) as usize]);
    for (off, lo, hi) in [(0x10, 0.0, 2.0), (0x2c, 0.0, 4.0)] {
        let v = value(r, lo, hi);
        word(m, MOTION + off, if off == 0x2c && r.below(6) == 0 { 0 } else { v });
    }
    for off in [0x40, 0x50, 0x70, 0x80, 0x90, 0xa0, 0xe0] {
        put_value_vector(r, m, MOTION + off, -2.0, 2.0);
    }
    // The object, its header, tag and the clock.
    word(m, halo::OBJECT_HEADERS, OBJECT_HEADER);
    word(m, OBJECT_HEADER + 0x44, OBJECT_DATA);
    let h = OBJECT_DATA + 12 * OWNER;
    m.bytes[(h + 3) as usize] = if r.below(3) == 0 { 0 } else { 1 };
    word(m, h + 8, GAME_OBJECT);
    random_bytes(r, m, GAME_OBJECT, 0x300);
    word(m, GAME_OBJECT, TAG);
    word(m, GAME_OBJECT + 0x248, if r.below(2) == 0 { 0xffff_ffff } else { r.u32() });
    word(m, 0x004e_3b44, TAG_TABLE);
    word(m, TAG_TABLE + 16 * TAG + 8, TAG_DEFINITION);
    random_bytes(r, m, TAG_DEFINITION, 0x200);
    word(m, halo::CLOCK, CLOCK);
    word(m, CLOCK + 2, [30u32, 60, 0, 30, 0xffff][r.below(5) as usize]);
    word(m, CLOCK + 8, tick);
    (r.below(2), r.below(3))
}

fn check_callback(cpu: &Cpu, mem: &FlatMemory, why: &str) {
    let (this, ret, arg) = match cpu.eip {
        ACTIVATE_STUB => (LISTENER, 0x0031_8562, BODY_RECORD),
        DESTROY_STUB => (BODY, 0x0030_c5f6, 1),
        other => panic!("{why}: unexpected callback {other:#x}"),
    };
    let sp = cpu.gpr[4];
    assert_eq!((cpu.gpr[1], read(mem, sp), read(mem, sp + 4)), (this, ret, arg), "{why}: callback");
}

fn drive(code: &mut lifted::Original, base: &FlatMemory, seed: u64, force_activation: bool) -> Option<(FlatMemory, FlatMemory)> {
    let mut r = Rng(0x1cf5_2000 + seed);
    let mut mem = base.clone();
    let wake = if force_activation { Wake::Activation } else { wake_for_seed(seed) };
    let (arg1, index) = seed_world(&mut r, &mut mem, wake);
    let arg0 = u32::from(!force_activation && seed % 7 == 0);
    if force_activation {
        // Pass 0x1cf6f3..0x1cf7af using the entry's selected body.
        mem.bytes[(ENTRY + 0x44) as usize] |= 0x20;
        mem.bytes[(ENTRY + 0x45) as usize] = index as u8;
        let body = BODIES + 0x60 * index;
        mem.bytes[(body + 0x44) as usize] = 2;
        let flags = COMPONENT_DATA + COMPONENT_HANDLE * 0xa0 + 4;
        let allowed = read(&mem, flags) & !(1 << 18);
        word(&mut mem, flags, allowed);
        for (off, speed) in [(0x30, 30.0f32), (0x34, -12.0), (0x38, 4.0)] {
            word(&mut mem, body + off, speed.to_bits());
        }
    }
    let fpu = fpu(seed);
    let why = format!("seed {seed} {fpu:x?}");
    let before = mem.clone();
    let view = Flat(&before);
    let mut j = Journal::new(&view);
    let result = fx::contact_response(&mut j, fpu, &mut Stub, ENTRY, OBJECT, arg0 as u8, arg1 as u8, COMPONENT_HANDLE, index);
    let regs = [OBJECT, ENTRY, 0x5555, 0x3333, 0x4444];
    let args = [arg0, arg1, COMPONENT_HANDLE, index];
    let stop = match result {
        Ok(()) if !force_activation => EXIT,
        Err(Fallback::Virtual(0x0030_ccd0)) if wake == Wake::Activation => ACTIVATE_STUB,
        other => panic!("{why}: {wake:?} returned {other:?}"),
    };
    let mut expected = before.clone();
    apply(&mut expected, j);
    let after = run_until(code, &mut mem, 0x1cf520, regs, &args, fpu, stop);
    if stop == EXIT {
        kept(&after, regs, 4, &why);
    } else {
        check_callback(&after, &mem, &why);
    }
    clear_frame([&mut mem, &mut expected], 4);
    assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    (stop == EXIT).then_some((mem, before))
}

#[test]
fn the_contact_response_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut compared, mut declined, mut marked, mut pushed) = (0, 0, 0, 0);
    // Keep the random corpus and exercise the listener once for each
    // combination of the two rounding modes and x87 precision.
    const RANDOM_WORLDS: u64 = 2500;
    for seed in 0..RANDOM_WORLDS + 4 * 4 * 3 {
        match drive(&mut code, &base, seed, seed >= RANDOM_WORLDS) {
            None => declined += 1,
            Some((after, before)) => {
                compared += 1;
                let object = GAME_OBJECT + 0xc1;
                if after.bytes[object as usize] != before.bytes[object as usize] {
                    marked += 1;
                }
                let motion = MOTION + 0x40;
                if after.bytes[motion as usize..motion as usize + 16] != before.bytes[motion as usize..motion as usize + 16] {
                    pushed += 1;
                }
            }
        }
    }
    assert!(compared > 2000 && declined > 50, "{compared} compared, {declined} declined");
    assert!(marked > 50, "{marked} marked");
    assert!(pushed > 10, "{pushed} impulses");
}

// ---- the callees one at a time ----------------------------------------------

#[test]
fn the_response_scale_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut special, mut plain) = (0, 0);
    for seed in 0..600u64 {
        let mut r = Rng(0x1cf8_b000 + seed);
        let mut mem = base.clone();
        seed_world(&mut r, &mut mem, wake_for_seed(seed));
        let fpu = fpu(seed);
        let why = format!("seed {seed}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        fx::response_scale(&mut j, DEPTH, ENTRY, COMPONENT_HANDLE).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let regs = [COMPONENT_HANDLE, 0x5555, 0x6666, DEPTH, ENTRY];
        let after = run(&mut code, &mut mem, 0x1cf8b0, regs, &[], fpu);
        kept(&after, regs, 0, &why);
        clear_frame([&mut mem, &mut expected], 0);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        if read(&expected, DEPTH + 8) == 0 && read(&before, DEPTH + 8) != 0 {
            special += 1;
        } else {
            plain += 1;
        }
    }
    assert!(special > 20 && plain > 20, "{special} held, {plain} plain");
}

#[test]
fn the_inverse_mass_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..600u64 {
        let mut r = Rng(0x183d_c000 + seed);
        let mut mem = base.clone();
        seed_world(&mut r, &mut mem, wake_for_seed(seed));
        let fpu = fpu(seed);
        let why = format!("seed {seed}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let bits = fx::inverse_mass(&mut j, fpu, BODY).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        assert_eq!(j.writes().count(), 0, "{why}: writes nothing");
        let regs = [0, BODY, 0x6666, 0x3333, 0x4444];
        let after = run(&mut code, &mut mem, 0x183dc0, regs, &[], fpu);
        kept(&after, regs, 0, &why);
        let top = usize::from((after.x87.status >> 11) & 7);
        assert_eq!(after.x87.st[top], widen(bits), "{why}: st0 {bits:#x}");
    }
}

/// `vt[+0x60]` of each class, called directly: the velocity and spin.
#[test]
fn the_motion_impulse_matches_each_lifted_class() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..900u64 {
        let mut r = Rng(0x319b_2000 + seed);
        let mut mem = base.clone();
        seed_world(&mut r, &mut mem, wake_for_seed(seed));
        put_value_vector(&mut r, &mut mem, DEPTH, -5.0, 5.0);
        let fpu = fpu(seed);
        let why = format!("seed {seed} class {:#x}", read(&mem, MOTION));
        let target = read(&mem, read(&mem, MOTION) + 0x60);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        fx::motion_impulse(&mut j, fpu, MOTION, DEPTH, RECORD).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        let mut expected = before.clone();
        apply(&mut expected, j);
        let regs = [0, MOTION, 0x6666, 0x3333, 0x4444];
        let after = run(&mut code, &mut mem, target, regs, &[DEPTH, RECORD], fpu);
        kept(&after, regs, 2, &why);
        clear_frame([&mut mem, &mut expected], 2);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
}

/// `0x001d8ec0` through the motion impulse, or to the exact callback
/// when the world drops the last reference or notifies a listener.
#[test]
fn the_applied_impulse_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let mut ran = [0u32; 6];
    let mut swaps = 0;
    let mut held_impulses = 0;
    let original = (0..1200u64).map(|seed| (seed, wake_for_seed(seed)));
    let extra = (1200..1248).flat_map(|seed| [(seed, Wake::ActivationNoListener), (seed, Wake::LastRef)]);
    for (seed, wake) in original.chain(extra) {
        let mut r = Rng(0x1d8e_c000 + seed);
        let mut mem = base.clone();
        seed_world(&mut r, &mut mem, wake);
        put_value_vector(&mut r, &mut mem, DEPTH, -5.0, 5.0);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {wake:?}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let result = fx::apply_impulse(&mut j, fpu, BODY, DEPTH, RECORD);
        let stop = match (wake, result) {
            (Wake::Activation, Err(Fallback::Virtual(0x0030_ccd0))) => ACTIVATE_STUB,
            (Wake::LastRef, Err(Fallback::Virtual(DESTROY_STUB))) => DESTROY_STUB,
            (Wake::Active | Wake::Quiet | Wake::Held | Wake::ActivationNoListener, Ok(())) => EXIT,
            (_, other) => panic!("{why}: {other:?}"),
        };
        let mut expected = before.clone();
        apply(&mut expected, j);
        let regs = [0, 0x5555, 0x6666, BODY, 0x4444];
        let after = run_until(&mut code, &mut mem, 0x1d8ec0, regs, &[DEPTH, RECORD], fpu, stop);
        if stop == EXIT {
            kept(&after, regs, 2, &why);
        } else {
            check_callback(&after, &mem, &why);
        }
        clear_frame([&mut mem, &mut expected], 2);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        if wake == Wake::Held {
            let last = read(&before, WORLD + 0x10c) - 1;
            let slot = (0..=last).find(|&i| read(&before, WORLD_LIST + 4 * i) == BODY).unwrap();
            assert_eq!(read(&mem, WORLD + 0x10c), last, "{why}: list count");
            assert_eq!(read(&mem, WORLD_LIST + 4 * slot), read(&before, WORLD_LIST + 4 * last), "{why}: swapped slot");
            assert_eq!(read(&mem, BODY + 4) >> 16, 1, "{why}: remaining references");
            swaps += u32::from(slot != last);
            let velocity = (MOTION + 0x40) as usize..(MOTION + 0x60) as usize;
            held_impulses += u32::from(mem.bytes[velocity.clone()] != before.bytes[velocity]);
        }
        ran[wake as usize] += 1;
    }
    assert!(swaps > 0 && held_impulses > 0, "{swaps} swaps, {held_impulses} held impulses");
    assert!(ran.iter().all(|&n| n > 10), "{ran:?}");
}
