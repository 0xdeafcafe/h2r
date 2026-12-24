//! The instruction effects these ports share. As in the lift, a flag an
//! instruction leaves undefined reads as zero and is not marked valid.

use runtime::{CpuAbi, Guest, GuestFault};
pub(super) use sim_collision_bridge::glue::{add_flags, logic_flags, sub_flags};

const STATUS: u32 = 0x8d5;
const CF: u32 = 1;

/// An 8-bit `and`, `or` or `test`.
pub(super) fn logic8(c: &mut CpuAbi, v: u8) {
    logic_flags(c, v as i8 as u32);
}

/// `dec`, which keeps CF.
pub(super) fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let carry = c.eflags & CF;
    sub_flags(c, a, 1, 32);
    c.eflags = (c.eflags & !CF) | carry;
    a.wrapping_sub(1)
}

/// `shl a, n` with `1 < n < 32`: AF and OF are undefined.
pub(super) fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a << n;
    logic_flags(c, r);
    c.eflags |= (a >> (32 - n)) & CF;
    c.eflags_defined &= !(1 << 11);
    r
}

/// `comiss` at `pc`, of the low lane of `register` against `source`: ZF, PF and
/// CF compare; OF, SF and AF clear. An unmasked exception leaves EFLAGS
/// untouched and EIP at the instruction.
pub(super) fn comiss(c: &mut CpuAbi, pc: u32, register: usize, source: u32) -> Option<u32> {
    let a = low(c, register);
    let Ok(value) = simd::comiss(&mut c.mxcsr, a, source) else {
        c.eip = pc;
        return None;
    };
    c.eflags = (c.eflags & !STATUS) | value;
    c.eflags_defined |= STATUS;
    Some(value)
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

pub(super) fn sx8(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(m.u8(at)? as i8 as u32)
}

pub(super) fn sx16(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(m.u16(at)? as i16 as u32)
}

pub(super) fn set_al(c: &mut CpuAbi, v: u8) {
    c.eax = (c.eax & !0xff) | u32::from(v);
}

pub(super) fn set_cl(c: &mut CpuAbi, v: u8) {
    c.ecx = (c.ecx & !0xff) | u32::from(v);
}

pub(super) fn set_dl(c: &mut CpuAbi, v: u8) {
    c.edx = (c.edx & !0xff) | u32::from(v);
}

/// A `movss` from memory: the upper lanes clear.
pub(super) fn load_ss(c: &mut CpuAbi, register: usize, bits: u32) {
    c.xmm[register] = u128::from(bits).to_le_bytes();
}

pub(super) fn low(c: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(c.xmm[register]) as u32
}

/// A scalar SSE instruction at `pc`, with retail's MXCSR flags. The upper
/// lanes stay. False on an unmasked exception, with EIP at the instruction.
#[must_use]
pub(super) fn scalar(
    c: &mut CpuAbi,
    pc: u32,
    op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>,
    register: usize,
    source: u32,
) -> bool {
    let value = u128::from_le_bytes(c.xmm[register]);
    let Ok(result) = op(&mut c.mxcsr, value, source) else {
        c.eip = pc;
        return false;
    };
    c.xmm[register] = result.to_le_bytes();
    true
}
