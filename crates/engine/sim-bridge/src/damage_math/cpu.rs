//! The instruction effects the damage and projectile ports share. A flag an instruction leaves
//! undefined reads as zero and loses its validity bit, as the lift has it. A
//! memory operand is read by the caller first, so a faulting read leaves the
//! flags and the SSE state untouched.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use runtime::{Event, ExecCtx, events::GuestException};
pub(crate) use sim_collision_bridge::glue::{
    add_flags, inc_flags, logic_flags, pop, push, sub_flags,
};

#[derive(Debug)]
pub(crate) enum Trap {
    Memory(GuestFault),
    Simd(u32),
    Pending(u32),
    Unmodelled(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

/// Publish arithmetic faults after dropping the guest memory guard.
pub(crate) fn finish(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    step: Step,
) -> Result<TransferAbi, GuestFault> {
    let (pc, exception) = match step {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Simd(pc)) => (pc, GuestException::SimdException),
        Err(Trap::Pending(pc)) => (
            pc,
            GuestException::FpError {
                status: cpu.x87.status,
            },
        ),
        Err(Trap::Unmodelled(pc)) => {
            cpu.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: runtime::events::StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
    };
    cpu.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

pub(crate) type Step = Result<TransferAbi, Trap>;
pub(crate) type Fault<T = ()> = Result<T, Trap>;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
pub(crate) const DF: u32 = 1 << 10;
pub(crate) const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

pub(crate) fn put(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = (c.eflags & !(written | undefined)) | (value & written);
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

fn result_bits(r: u32) -> u32 {
    (u32::from(r >> 31 != 0) * SF)
        | (u32::from(r == 0) * ZF)
        | (u32::from((r as u8).count_ones() % 2 == 0) * PF)
}

// ---- integer ----

pub(crate) fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

pub(crate) fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

pub(crate) fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

pub(crate) fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

pub(crate) fn cmp16(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 16);
}

pub(crate) fn cmp8(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 8);
}

pub(crate) fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

pub(crate) fn or(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a | b);
    a | b
}

/// `xor r, r`.
pub(crate) fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

pub(crate) fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

/// An 8-bit `test`, `and` or `or` result: sign extension carries bit 7 into
/// SF and leaves ZF and PF alone.
pub(crate) fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

pub(crate) fn test16(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u16 as i16 as u32);
}

pub(crate) fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec` at `width` bits: CF preserved.
pub(crate) fn dec(c: &mut CpuAbi, a: u32, width: u32) -> u32 {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, width);
    c.eflags = (c.eflags & !CF) | carry;
    c.eflags_defined = (c.eflags_defined & !CF) | defined;
    a.wrapping_sub(1)
}

pub(crate) fn neg(c: &mut CpuAbi, a: u32) -> u32 {
    sub(c, 0, a)
}

/// `sbb r, r`.
pub(crate) fn sbb_self(c: &mut CpuAbi) -> u32 {
    let borrow = c.eflags & CF != 0;
    let value = if borrow { CF | PF | AF | SF } else { PF | ZF };
    put(c, value, STATUS, 0);
    0u32.wrapping_sub(u32::from(borrow))
}

/// `shl a, n`; a masked count of zero writes no flag.
pub(crate) fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let n = n & 31;
    if n == 0 {
        return a;
    }
    let r = a << n;
    let carry = (a >> (32 - n)) & 1;
    let overflow = (r >> 31) ^ carry;
    let one = if n == 1 { OF } else { 0 };
    put(
        c,
        result_bits(r) | carry * CF | overflow * OF,
        CF | PF | ZF | SF | one,
        AF | (OF & !one),
    );
    r
}

/// `sar a, n` with `1 < n < 32`.
pub(crate) fn sar(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = ((a as i32) >> n) as u32;
    let carry = (a >> (n - 1)) & 1;
    put(c, result_bits(r) | carry * CF, CF | PF | ZF | SF, AF | OF);
    r
}

/// Two- and three-operand `imul`.
pub(crate) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

/// `lahf`, returning AH.
pub(crate) fn lahf(c: &mut CpuAbi) -> u32 {
    let ah = (c.eflags & (CF | PF | AF | ZF | SF)) | 2;
    c.eax = c.eax & !0xff00 | ah << 8;
    ah
}

// ---- conditions ----

/// `je`.
pub(crate) fn equal(c: &CpuAbi) -> bool {
    c.eflags & ZF != 0
}

/// `jb`.
pub(crate) fn below(c: &CpuAbi) -> bool {
    c.eflags & CF != 0
}

/// `ja`.
pub(crate) fn above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) == 0
}

/// `js`.
pub(crate) fn sign(c: &CpuAbi) -> bool {
    c.eflags & SF != 0
}

/// `jl`.
pub(crate) fn less(c: &CpuAbi) -> bool {
    (c.eflags & SF != 0) != (c.eflags & OF != 0)
}

/// `jle`.
pub(crate) fn less_or_equal(c: &CpuAbi) -> bool {
    equal(c) || less(c)
}

/// `jp`.
pub(crate) fn parity(c: &CpuAbi) -> bool {
    c.eflags & PF != 0
}

// ---- registers and memory ----

pub(crate) fn set_low8(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

pub(crate) fn set_low16(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

/// `movsx r32, r8`.
pub(crate) fn sx8(value: u32) -> u32 {
    value as u8 as i8 as u32
}

/// `movsx r32, r16`.
pub(crate) fn sx16(value: u32) -> u32 {
    value as u16 as i16 as u32
}

pub(crate) fn byte(g: &Guest, addr: u32) -> Fault<u32> {
    g.u8(addr).map(u32::from).map_err(Into::into)
}

pub(crate) fn half(g: &Guest, addr: u32) -> Fault<u32> {
    Ok(u32::from(u16::from_le_bytes(g.read(addr)?)))
}

pub(crate) fn set_byte(g: &mut Guest, addr: u32, value: u32) -> Fault {
    g.set_u8(addr, value as u8).map_err(Into::into)
}

pub(crate) fn set_half(g: &mut Guest, addr: u32, value: u32) -> Fault {
    g.write(addr, (value as u16).to_le_bytes())
        .map_err(Into::into)
}

/// The next dword address of a string instruction, as DF has it.
pub(crate) fn step(c: &CpuAbi, address: u32) -> u32 {
    if c.eflags & DF == 0 {
        address.wrapping_add(4)
    } else {
        address.wrapping_sub(4)
    }
}

/// `rep stosd`, leaving `ecx` and `edi` where a fault stopped it.
pub(crate) fn fill(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    while c.ecx != 0 {
        g.set_u32(c.edi, c.eax)?;
        c.edi = step(c, c.edi);
        c.ecx -= 1;
    }
    Ok(())
}

// ---- SSE ----

pub(crate) fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

/// `movss` from memory: the upper lanes clear.
pub(crate) fn load_ss(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    c.xmm[r] = u128::from(g.u32(addr)?).to_le_bytes();
    Ok(())
}

pub(crate) fn store_ss(c: &CpuAbi, g: &mut Guest, r: usize, addr: u32) -> Fault {
    g.set_u32(addr, low_ss(c, r)).map_err(Into::into)
}

pub(crate) fn movaps(c: &mut CpuAbi, to: usize, from: usize) {
    c.xmm[to] = c.xmm[from];
}

/// `xorps r, r`.
pub(crate) fn clear(c: &mut CpuAbi, r: usize) {
    c.xmm[r] = [0; 16];
}

type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

fn scalar(c: &mut CpuAbi, pc: u32, op: Scalar, r: usize, source: u32) -> Fault {
    let value =
        op(&mut c.mxcsr, u128::from_le_bytes(c.xmm[r]), source).map_err(|_| Trap::Simd(pc))?;
    c.xmm[r] = value.to_le_bytes();
    Ok(())
}

pub(crate) fn addss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    scalar(c, pc, simd::addss, r, source)
}

pub(crate) fn subss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    scalar(c, pc, simd::subss, r, source)
}

pub(crate) fn mulss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    scalar(c, pc, simd::mulss, r, source)
}

pub(crate) fn divss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    scalar(c, pc, simd::divss, r, source)
}

pub(crate) fn comiss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    let value = low_ss(c, r);
    let bits = simd::comiss(&mut c.mxcsr, value, source).map_err(|_| Trap::Simd(pc))?;
    put(c, bits, STATUS, 0);
    Ok(())
}

pub(crate) fn ucomiss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    let value = low_ss(c, r);
    let bits = simd::ucomiss(&mut c.mxcsr, value, source).map_err(|_| Trap::Simd(pc))?;
    put(c, bits, STATUS, 0);
    Ok(())
}

/// A scalar op between two registers' low lanes.
pub(crate) fn between(
    c: &mut CpuAbi,
    pc: u32,
    op: fn(&mut CpuAbi, u32, usize, u32) -> Fault,
    to: usize,
    from: usize,
) -> Fault {
    let source = low_ss(c, from);
    op(c, pc, to, source)
}
