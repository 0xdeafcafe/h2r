//! The instruction effects the callback ports share. Each is applied in
//! retail's order, so a faulting access sees the state the lifted body has
//! there. As in the lift: a flag an instruction leaves undefined reads as
//! zero and is not marked valid, and an operation on memory sets its flags
//! before it stores.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
pub(in crate::sim_sound) use sim_collision_bridge::glue::{add_flags, inc_flags, logic_flags, pop, push, sub_flags};
use x87::abi::{self as fp, status};

const STATUS: u32 = 0x8d5;
const CF: u32 = 1;
const OF: u32 = 0x800;

pub(in crate::sim_sound) fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let value = a & b;
    logic_flags(c, value);
    value
}

pub(in crate::sim_sound) fn or(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let value = a | b;
    logic_flags(c, value);
    value
}

/// The flags of an 8-bit logic operation with this result.
pub(in crate::sim_sound) fn logic8(c: &mut CpuAbi, v: u8) -> u8 {
    logic_flags(c, v as i8 as u32);
    v
}

/// The flags of a 16-bit logic operation with this result.
pub(in crate::sim_sound) fn logic16(c: &mut CpuAbi, v: u16) -> u16 {
    logic_flags(c, v as i16 as u32);
    v
}

pub(in crate::sim_sound) fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

pub(in crate::sim_sound) fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

pub(in crate::sim_sound) fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec` at `width` bits, which keeps CF.
pub(in crate::sim_sound) fn dec(c: &mut CpuAbi, a: u32, width: u32) -> u32 {
    let carry = c.eflags & CF;
    sub_flags(c, a, 1, width);
    c.eflags = (c.eflags & !CF) | carry;
    a.wrapping_sub(1)
}

/// A shift by a nonzero `count`: SF, ZF and PF from the sign-extended
/// result, the last bit out, OF for a 1-bit shift only and AF undefined.
fn shifted(c: &mut CpuAbi, result: u32, carry: bool, overflow: bool, count: u32) {
    logic_flags(c, result);
    c.eflags |= u32::from(carry);
    if count == 1 {
        c.eflags |= u32::from(overflow) << 11;
    } else {
        c.eflags_defined &= !OF;
    }
}

/// `shl r32`, by an immediate or CL: a zero count changes no flag.
pub(in crate::sim_sound) fn shl(c: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let value = a << count;
    let carry = (a >> (32 - count)) & 1 != 0;
    shifted(c, value, carry, (value >> 31 != 0) != carry, count);
    value
}

/// `sar r32` by an immediate from 1 to 31.
pub(in crate::sim_sound) fn sar(c: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let value = (a as i32 >> count) as u32;
    shifted(c, value, (a >> (count - 1)) & 1 != 0, false, count);
    value
}

/// `shr r32` by an immediate from 1 to 31.
pub(in crate::sim_sound) fn shr(c: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let value = a >> count;
    shifted(c, value, (a >> (count - 1)) & 1 != 0, a >> 31 != 0, count);
    value
}

/// `shl r8` by an immediate from 1 to 7.
pub(in crate::sim_sound) fn shl8(c: &mut CpuAbi, a: u8, count: u32) -> u8 {
    let value = a << count;
    let carry = (a >> (8 - count)) & 1 != 0;
    shifted(c, value as i8 as u32, carry, (value >> 7 != 0) != carry, count);
    value
}

/// `shr r8` by an immediate from 1 to 7.
pub(in crate::sim_sound) fn shr8(c: &mut CpuAbi, a: u8, count: u32) -> u8 {
    let value = a >> count;
    let carry = (a >> (count - 1)) & 1 != 0;
    shifted(c, value as i8 as u32, carry, a >> 7 != 0, count);
    value
}

/// `imul r32, r/m32`: CF and OF say the product did not fit.
pub(in crate::sim_sound) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let (value, over) = (a as i32).overflowing_mul(b as i32);
    c.eflags = (c.eflags & !STATUS) | if over { CF | OF } else { 0 };
    c.eflags_defined = (c.eflags_defined & !STATUS) | CF | OF;
    value as u32
}

/// `cmp byte [at], value`, and whether they are equal.
pub(in crate::sim_sound) fn cmp8(c: &mut CpuAbi, m: &Guest, at: u32, value: u8) -> Result<bool, GuestFault> {
    let found = m.u8(at)?;
    sub_flags(c, u32::from(found), u32::from(value), 8);
    Ok(found == value)
}

/// `or byte [at], set`.
pub(in crate::sim_sound) fn or8(c: &mut CpuAbi, m: &mut Guest, at: u32, set: u8) -> Result<(), GuestFault> {
    let value = m.u8(at)? | set;
    m.set_u8(at, value)?;
    logic8(c, value);
    Ok(())
}

/// `and byte [at], keep`.
pub(in crate::sim_sound) fn and8(c: &mut CpuAbi, m: &mut Guest, at: u32, keep: u8) -> Result<(), GuestFault> {
    let value = m.u8(at)? & keep;
    m.set_u8(at, value)?;
    logic8(c, value);
    Ok(())
}

pub(in crate::sim_sound) fn sx8(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(m.u8(at)? as i8 as u32)
}

pub(in crate::sim_sound) fn sx16(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(m.u16(at)? as i16 as u32)
}

fn low_byte(register: &mut u32, v: u8) {
    *register = (*register & !0xff) | u32::from(v);
}

/// Write the low word of a register.
pub(in crate::sim_sound) fn low16(register: &mut u32, v: u16) {
    *register = (*register & !0xffff) | u32::from(v);
}

pub(in crate::sim_sound) fn set_al(c: &mut CpuAbi, v: u8) {
    low_byte(&mut c.eax, v);
}

pub(in crate::sim_sound) fn set_bl(c: &mut CpuAbi, v: u8) {
    low_byte(&mut c.ebx, v);
}

pub(in crate::sim_sound) fn set_cl(c: &mut CpuAbi, v: u8) {
    low_byte(&mut c.ecx, v);
}

pub(in crate::sim_sound) fn set_dl(c: &mut CpuAbi, v: u8) {
    low_byte(&mut c.edx, v);
}

/// A `movss` from memory: the upper lanes clear.
pub(in crate::sim_sound) fn load_ss(c: &mut CpuAbi, register: usize, bits: u32) {
    c.xmm[register] = u128::from(bits).to_le_bytes();
}

pub(in crate::sim_sound) fn bits(c: &CpuAbi, register: usize) -> u32 {
    let x = c.xmm[register];
    u32::from_le_bytes([x[0], x[1], x[2], x[3]])
}

type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

/// A scalar SSE operation at `pc` under MXCSR. False on an unmasked
/// exception, the guest's `#XM`, with EIP at the instruction.
#[must_use]
pub(in crate::sim_sound) fn sse(c: &mut CpuAbi, pc: u32, op: Scalar, register: usize, source: u32) -> bool {
    let value = u128::from_le_bytes(c.xmm[register]);
    let Ok(result) = op(&mut c.mxcsr, value, source) else {
        c.eip = pc;
        return false;
    };
    c.xmm[register] = result.to_le_bytes();
    true
}

/// `comiss a, b` at `pc` under MXCSR. Whether `ja` is taken. `None` on
/// an unmasked exception, with EFLAGS untouched and EIP at the instruction.
pub(in crate::sim_sound) fn comiss(c: &mut CpuAbi, pc: u32, a: u32, b: u32) -> Option<bool> {
    let Ok(value) = simd::comiss(&mut c.mxcsr, a, b) else {
        c.eip = pc;
        return None;
    };
    c.eflags = (c.eflags & !STATUS) | value;
    c.eflags_defined |= STATUS;
    Some(value & 0x41 == 0)
}

/// Run `body` on the x87 state as the helpers hold it.
fn with_x87<T>(c: &mut CpuAbi, body: impl FnOnce(&mut fp::X87Abi) -> T) -> T {
    let r = &mut c.x87;
    let mut x = fp::X87Abi {
        st: r.st,
        control: r.control,
        status: r.status,
        tag: r.tag,
        opcode: r.opcode,
        instruction_pointer: r.instruction_pointer,
        data_pointer: r.data_pointer,
        instruction_selector: r.instruction_selector,
        data_selector: r.data_selector,
    };
    let result = body(&mut x);
    (r.st, r.control, r.status, r.tag, r.opcode) = (x.st, x.control, x.status, x.tag, x.opcode);
    (r.instruction_pointer, r.data_pointer) = (x.instruction_pointer, x.data_pointer);
    (r.instruction_selector, r.data_selector) = (x.instruction_selector, x.data_selector);
    result
}

/// A body's transfer for #MF at EIP: a waiting instruction found an unmasked
/// x87 exception pending.
pub(in crate::sim_sound) fn x87_pending() -> TransferAbi {
    TransferAbi::fault(1)
}

/// A body's transfer for the instruction at EIP raising an unmasked
/// overflow, underflow or precision exception, which the lift does not model.
pub(in crate::sim_sound) fn x87_unmodelled() -> TransferAbi {
    TransferAbi::stop(0)
}

/// Record the instruction at `pc` and its memory operand, with the flat
/// selectors.
fn last_x87(c: &mut CpuAbi, pc: u32, opcode: u16, operand: u32) {
    c.x87.instruction_pointer = pc;
    c.x87.opcode = opcode;
    c.x87.data_pointer = operand;
    c.x87.instruction_selector = 8;
    c.x87.data_selector = 16;
}

/// `fld dword [at]` at `pc`, with `value` read from `at`. A transfer is the
/// body's to return.
#[must_use]
pub(in crate::sim_sound) fn fld(c: &mut CpuAbi, pc: u32, opcode: u16, at: u32, value: u32) -> Option<TransferAbi> {
    if with_x87(c, |x| fp::ld_f32(x, value)) == status::MF {
        c.eip = pc;
        return Some(x87_pending());
    }
    last_x87(c, pc, opcode, at);
    None
}

/// `fistp dword [at]` at `pc`. A faulting write leaves the x87 state as it
/// was; a transfer is the body's to return.
pub(in crate::sim_sound) fn fistp(
    c: &mut CpuAbi,
    m: &mut Guest,
    pc: u32,
    opcode: u16,
    at: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    let (code, store) = with_x87(c, |x| fp::st_i32(x, 0));
    let transfer = match code {
        status::MF => Some(x87_pending()),
        status::UNMODELLED => Some(x87_unmodelled()),
        _ => None,
    };
    if transfer.is_some() {
        c.eip = pc;
        return Ok(transfer);
    }
    // A suppressed store writes nothing and keeps the stack.
    if code == status::OK {
        m.set_u32(at, store.value as u32)?;
    }
    with_x87(c, |x| {
        fp::store_commit(x, store.status, code == status::OK);
    });
    last_x87(c, pc, opcode, at);
    Ok(None)
}
