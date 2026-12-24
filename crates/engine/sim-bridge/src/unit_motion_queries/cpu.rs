//! The instruction effects these ports share. An undefined flag reads zero
//! and loses its validity bit, as the lift has it. Memory is read before a
//! register or flag changes, and a SIMD exception leaves its destination and
//! EFLAGS alone, so a fault stops with retail's state.

use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Guest, GuestFault};
pub(super) use sim_collision_bridge::glue::{add_flags, inc_flags, logic_flags, sub_flags};

pub(super) const OBJECTS: u32 = 0x004e_0300;
pub(super) const TAGS: u32 = 0x004e_3b44;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn put(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = (c.eflags & !(written | undefined)) | (value & written);
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

fn szp(r: u32, bits: u32) -> u32 {
    (u32::from(r >> (bits - 1) & 1 != 0) * SF)
        | (u32::from(r == 0) * ZF)
        | (u32::from((r as u8).count_ones() % 2 == 0) * PF)
}

/// The signed 16-bit word as a register holds it after `movsx`.
pub(super) fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

pub(super) fn sx8(v: u8) -> u32 {
    v as i8 as i32 as u32
}

/// `value` written to the low byte of `reg`.
pub(super) fn low8(reg: u32, value: u32) -> u32 {
    reg & !0xff | value & 0xff
}

pub(super) fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

pub(super) fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

pub(super) fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

/// `and`, `or`, `xor` and `test` at 32 bits.
pub(super) fn logic(c: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(c, v);
    v
}

/// The same at 8 bits.
pub(super) fn logic8(c: &mut CpuAbi, v: u32) -> u32 {
    let v = v & 0xff;
    put(c, szp(v, 8), STATUS & !AF, AF);
    v
}

/// `shr` of a `bits` wide operand by `1 < n < bits`.
pub(super) fn shr(c: &mut CpuAbi, a: u32, n: u32, bits: u32) -> u32 {
    let a = a & (u32::MAX >> (32 - bits));
    let r = a >> n;
    put(
        c,
        szp(r, bits) | (a >> (n - 1) & 1),
        CF | PF | ZF | SF,
        AF | OF,
    );
    r
}

/// `shl` of a dword by `cl` or an immediate.
pub(super) fn shl(c: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let n = count & 31;
    if n == 0 {
        return a;
    }
    let r = a << n;
    let carry = a >> (32 - n) & 1;
    let overflow = (r >> 31) ^ carry;
    if n == 1 {
        put(c, szp(r, 32) | carry | overflow * OF, STATUS & !AF, AF);
    } else {
        put(c, szp(r, 32) | carry, CF | PF | ZF | SF, AF | OF);
    }
    r
}

/// Two-operand `imul`.
pub(super) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

pub(super) fn lahf(c: &mut CpuAbi) {
    let ah = c.eflags & (CF | PF | AF | ZF | SF) | 2;
    c.eax = c.eax & !0xff00 | ah << 8;
}

/// `test ah, 44h`; true when the parity is even, as after an unequal or
/// equal-free compare (`jp`).
pub(super) fn ah_parity(c: &mut CpuAbi) -> bool {
    logic8(c, c.eax >> 8 & 0x44);
    c.eflags & PF != 0
}

/// `ja` after a compare.
pub(super) fn above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) == 0
}

pub(super) fn zero_flag(c: &CpuAbi) -> bool {
    c.eflags & ZF != 0
}

/// `jle` after a compare.
pub(super) fn less_or_equal(c: &CpuAbi) -> bool {
    zero_flag(c) || (c.eflags & SF != 0) != (c.eflags & OF != 0)
}

pub(super) fn push(c: &mut CpuAbi, m: &mut Guest, value: u32) -> Result<(), GuestFault> {
    let esp = c.esp.wrapping_sub(4);
    m.set_u32(esp, value)?;
    c.esp = esp;
    Ok(())
}

pub(super) fn pop(c: &mut CpuAbi, m: &Guest) -> Result<u32, GuestFault> {
    let value = m.u32(c.esp)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(value)
}

/// The dword at `esp + off`.
pub(super) fn local(c: &CpuAbi, m: &Guest, off: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(off))
}

pub(super) fn set_local(c: &CpuAbi, m: &mut Guest, off: u32, v: u32) -> Result<(), GuestFault> {
    m.set_u32(c.esp.wrapping_add(off), v)
}

/// The dword at `base + off`.
pub(super) fn field(m: &Guest, base: u32, off: u32) -> Result<u32, GuestFault> {
    m.u32(base.wrapping_add(off))
}

pub(super) fn set_field(m: &mut Guest, base: u32, off: u32, v: u32) -> Result<(), GuestFault> {
    m.set_u32(base.wrapping_add(off), v)
}

pub(super) fn byte(m: &Guest, base: u32, off: u32) -> Result<u8, GuestFault> {
    m.u8(base.wrapping_add(off))
}

pub(super) fn half(m: &Guest, base: u32, off: u32) -> Result<u16, GuestFault> {
    m.u16(base.wrapping_add(off))
}

/// Copies the three dwords at `[from]` to `[to]` through `via`, one register
/// per dword.
pub(super) fn copy3(
    c: &mut CpuAbi,
    m: &mut Guest,
    from: u32,
    to: u32,
    via: [fn(&mut CpuAbi) -> &mut u32; 3],
) -> Result<(), GuestFault> {
    for (i, register) in via.into_iter().enumerate() {
        let off = 4 * i as u32;
        let value = field(m, from, off)?;
        *register(c) = value;
        set_field(m, to, off, value)?;
    }
    Ok(())
}

// SSE. Lane 0 of the scalar forms keeps the upper lanes.

/// An unmasked SIMD exception is the guest's `#XM`.
fn xm(_: simd::Xm) -> GuestFault {
    GuestFault {
        addr: 0,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn get(c: &CpuAbi, r: usize) -> u128 {
    u128::from_le_bytes(c.xmm[r])
}

fn set(c: &mut CpuAbi, r: usize, v: u128) {
    c.xmm[r] = v.to_le_bytes();
}

pub(super) fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    get(c, r) as u32
}

/// `movss` from memory: the upper lanes clear.
pub(super) fn load_ss(
    c: &mut CpuAbi,
    m: &Guest,
    r: usize,
    base: u32,
    off: u32,
) -> Result<(), GuestFault> {
    let bits = field(m, base, off)?;
    set(c, r, u128::from(bits));
    Ok(())
}

pub(super) fn store_ss(
    c: &CpuAbi,
    m: &mut Guest,
    r: usize,
    base: u32,
    off: u32,
) -> Result<(), GuestFault> {
    set_field(m, base, off, low_ss(c, r))
}

pub(super) type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

pub(super) fn ss(c: &mut CpuAbi, op: Scalar, r: usize, src: u32) -> Result<(), GuestFault> {
    let a = get(c, r);
    let v = op(&mut c.mxcsr, a, src).map_err(xm)?;
    set(c, r, v);
    Ok(())
}

pub(super) type Compare = fn(&mut u32, u32, u32) -> Result<u32, simd::Xm>;

/// `comiss` or `ucomiss`: ZF, PF and CF compare; OF, SF and AF clear.
pub(super) fn compare(c: &mut CpuAbi, op: Compare, r: usize, src: u32) -> Result<(), GuestFault> {
    let a = low_ss(c, r);
    let value = op(&mut c.mxcsr, a, src).map_err(xm)?;
    put(c, value, STATUS, 0);
    Ok(())
}

pub(super) fn movaps(c: &mut CpuAbi, d: usize, s: usize) {
    c.xmm[d] = c.xmm[s];
}
