//! The instruction effects the ports share. A flag an instruction leaves
//! undefined reads as zero and loses its validity bit, as the lift has it
//! (`H2_UNDEFF` in `h2gen.h`, `FlagValue::Undefined` in the interpreter).
//! Hardware promises no value there, so this is parity with the lifted body,
//! not with a particular x86 part. A flag an instruction does not write (CF
//! across `inc` and `dec`) keeps both its value and its validity.

use runtime::{CpuAbi, Guest, GuestFault};
pub(super) use sim_collision_bridge::glue::{add_flags, logic_flags, sub_flags};

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;

fn put(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = (c.eflags & !(written | undefined)) | (value & written);
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

fn result_bits(r: u32) -> u32 {
    (u32::from(r >> 31 != 0) * SF) | (u32::from(r == 0) * ZF) | (u32::from((r as u8).count_ones() % 2 == 0) * PF)
}

/// An 8-bit `and`, `or` or `test`: sign extension carries bit 7 into SF and
/// leaves ZF and PF to the low byte.
pub(super) fn logic_flags8(c: &mut CpuAbi, v: u8) {
    logic_flags(c, v as i8 as u32);
}

/// `shl a, n` with `0 < n < 32`.
pub(super) fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a << n;
    let carry = (a >> (32 - n)) & 1;
    let overflow = (r >> 31) ^ carry;
    let undefined = AF | if n == 1 { 0 } else { OF };
    put(
        c,
        result_bits(r) | carry * CF | overflow * OF,
        CF | PF | ZF | SF | if n == 1 { OF } else { 0 },
        undefined,
    );
    r
}
/// Two- and three-operand `imul`.
pub(super) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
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

type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

/// A scalar SSE operation at `pc` under MXCSR. False on an unmasked
/// exception, with EIP at the instruction.
#[must_use]
pub(super) fn sse(c: &mut CpuAbi, pc: u32, op: Scalar, register: usize, source: u32) -> bool {
    let value = u128::from_le_bytes(c.xmm[register]);
    let Ok(result) = op(&mut c.mxcsr, value, source) else {
        c.eip = pc;
        return false;
    };
    c.xmm[register] = result.to_le_bytes();
    true
}

/// `comiss` at `pc` of the low lane of `register` against `source`. Whether
/// `ja` is taken; `None` on an unmasked exception, with EFLAGS untouched.
pub(super) fn comiss(c: &mut CpuAbi, pc: u32, register: usize, source: u32) -> Option<bool> {
    let a = low_ss(c, register);
    let Ok(value) = simd::comiss(&mut c.mxcsr, a, source) else {
        c.eip = pc;
        return None;
    };
    put(c, value, CF | PF | AF | ZF | SF | OF, 0);
    Some(value & (CF | ZF) == 0)
}

/// The argument `index` of a body that has not moved ESP yet.
pub(super) fn arg(c: &CpuAbi, m: &Guest, index: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(4 + 4 * index))
}

pub(super) fn sx8(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(m.u8(at)? as i8 as u32)
}

pub(super) fn sx16(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(m.u16(at)? as i16 as u32)
}

/// A `movss` from memory: the upper lanes clear.
pub(super) fn load_ss(c: &mut CpuAbi, register: usize, bits: u32) {
    c.xmm[register] = u128::from(bits).to_le_bytes();
}

pub(super) fn low_ss(c: &CpuAbi, register: usize) -> u32 {
    let x = c.xmm[register];
    u32::from_le_bytes([x[0], x[1], x[2], x[3]])
}

/// A scalar result: the upper lanes stay.
pub(super) fn set_ss(c: &mut CpuAbi, register: usize, bits: u32) {
    c.xmm[register][..4].copy_from_slice(&bits.to_le_bytes());
}
