//! The instruction effects the ports share. A flag an instruction leaves
//! undefined reads as zero and loses its validity bit, as the lift has it. A
//! memory operand is read by the caller first, so a faulting read leaves the
//! flags and the SSE and x87 state untouched.

use runtime::events::{GuestException, StopReason};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use sim_collision_bridge::glue::{add_flags, logic_flags, sub_flags};
use x87::abi::{self as fp, ARITH_POP, arith_op, src_kind, status, unary_op};

pub(super) type Step = Result<TransferAbi, GuestFault>;
pub(super) type Fault<T = ()> = Result<T, GuestFault>;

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

fn result_bits(r: u32) -> u32 {
    (u32::from(r >> 31 != 0) * SF)
        | (u32::from(r == 0) * ZF)
        | (u32::from((r as u8).count_ones() % 2 == 0) * PF)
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

pub(super) fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, u32::from(a), u32::from(b), 16);
}

pub(super) fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, u32::from(a), u32::from(b), 8);
}

pub(super) fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

pub(super) fn or(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a | b);
    a | b
}

/// `xor r, r`.
pub(super) fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

pub(super) fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

/// Sign extension carries bit 15 into SF and leaves ZF and PF alone.
pub(super) fn test8(c: &mut CpuAbi, v: u8) {
    logic_flags(c, v as i8 as u32);
}

/// `dec`, which preserves the carry and its validity.
pub(super) fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, valid) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | valid;
    a.wrapping_sub(1)
}

/// `shl a, n`; a masked count of zero writes no flag.
pub(super) fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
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

/// Two- and three-operand `imul`.
pub(super) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

fn flag(c: &CpuAbi, bit: u32) -> bool {
    c.eflags & bit != 0
}

/// `je`/`jz`.
pub(super) fn equal(c: &CpuAbi) -> bool {
    flag(c, ZF)
}

/// `jb`.
pub(super) fn below(c: &CpuAbi) -> bool {
    flag(c, CF)
}

/// `ja`.
pub(super) fn above(c: &CpuAbi) -> bool {
    !flag(c, CF) && !flag(c, ZF)
}

/// `jl`.
pub(super) fn less(c: &CpuAbi) -> bool {
    flag(c, SF) != flag(c, OF)
}

/// `jle`.
pub(super) fn less_or_equal(c: &CpuAbi) -> bool {
    flag(c, ZF) || less(c)
}

pub(super) fn push(c: &mut CpuAbi, g: &mut Guest, value: u32) -> Fault {
    let esp = c.esp.wrapping_sub(4);
    g.set_u32(esp, value)?;
    c.esp = esp;
    Ok(())
}

pub(super) fn pop(c: &mut CpuAbi, g: &Guest) -> Fault<u32> {
    let value = g.u32(c.esp)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(value)
}

pub(super) fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

pub(super) fn set_u16(g: &mut Guest, addr: u32, value: u32) -> Fault {
    g.write(addr, (value as u16).to_le_bytes())
}

/// Write the low byte of a register.
pub(super) fn set_low8(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

/// Write the low word of a register.
pub(super) fn set_low16(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

/// `movsx r32, r16`.
pub(super) fn sx16(value: u32) -> u32 {
    value as i16 as u32
}

// What an instruction raises other than a memory fault. The bodies return
// only `GuestFault`, so it travels as a zero-length fetch at the instruction,
// which no memory access makes, until [`finish`] reports it.

/// `#XM`: an unmasked SSE exception.
const SIMD: FaultReason = FaultReason::InvalidOperation;
/// `#MF`: a waiting x87 instruction with an unmasked exception pending.
const PENDING: FaultReason = FaultReason::UnsupportedDevice;
/// An unmasked x87 overflow, underflow or precision case, not modelled.
const UNMODELLED: FaultReason = FaultReason::InvalidBuffer;

pub(super) fn raise(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

/// Turn what an instruction raised into the guest's exception or stop, with
/// `eip` at it. Memory faults pass through. Call with no memory guard held.
pub(super) fn finish(c: &mut CpuAbi, ctx: &mut ExecCtx, step: Step) -> Step {
    let Err(fault) = &step else {
        return step;
    };
    if fault.len != 0 || fault.access != Access::Execute {
        return step;
    }
    let (pc, reason) = (fault.addr, fault.reason);
    let exception = match reason {
        SIMD => GuestException::SimdException,
        PENDING => GuestException::FpError {
            status: c.x87.status,
        },
        UNMODELLED => {
            c.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
        _ => return step,
    };
    c.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

pub(super) fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

/// `movss` from memory: the upper lanes clear.
pub(super) fn load_ss(c: &mut CpuAbi, r: usize, bits: u32) {
    c.xmm[r] = u128::from(bits).to_le_bytes();
}

pub(super) fn movaps(c: &mut CpuAbi, to: usize, from: usize) {
    c.xmm[to] = c.xmm[from];
}

/// `xorps r, r`.
pub(super) fn clear(c: &mut CpuAbi, r: usize) {
    c.xmm[r] = [0; 16];
}

type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

fn scalar(c: &mut CpuAbi, op: Scalar, pc: u32, r: usize, source: u32) -> Fault {
    let value =
        op(&mut c.mxcsr, u128::from_le_bytes(c.xmm[r]), source).map_err(|_| raise(pc, SIMD))?;
    c.xmm[r] = value.to_le_bytes();
    Ok(())
}

pub(super) fn addss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    scalar(c, simd::addss, pc, r, source)
}

pub(super) fn subss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    scalar(c, simd::subss, pc, r, source)
}

pub(super) fn mulss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    scalar(c, simd::mulss, pc, r, source)
}

pub(super) fn cvtsi2ss(c: &mut CpuAbi, pc: u32, r: usize, value: u32) -> Fault {
    scalar(c, simd::cvtsi2ss, pc, r, value)
}

pub(super) fn comiss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    let value = low_ss(c, r);
    let bits = simd::comiss(&mut c.mxcsr, value, source).map_err(|_| raise(pc, SIMD))?;
    put(c, bits, STATUS, 0);
    Ok(())
}

/// Run `body` on the x87 state as the helpers hold it.
fn x87<T>(c: &mut CpuAbi, body: impl FnOnce(&mut fp::X87Abi) -> T) -> T {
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

/// What the helper status `code` of the instruction at `pc` raises.
fn refused(code: u32, pc: u32) -> GuestFault {
    let reason = if code & status::MASK == status::MF {
        PENDING
    } else {
        UNMODELLED
    };
    raise(pc, reason)
}

fn done(code: u32, pc: u32) -> Fault {
    if code == status::OK {
        Ok(())
    } else {
        Err(refused(code, pc))
    }
}

/// The dword operand of a waiting instruction: a pending unmasked exception
/// faults before it is read.
fn operand(c: &CpuAbi, g: &Guest, (pc, _): Site, addr: u32) -> Fault<u32> {
    // ES, the error summary.
    if c.x87.status & 0x80 != 0 {
        return Err(raise(pc, PENDING));
    }
    g.u32(addr)
}

/// An x87 instruction's address and first two bytes, which FIP and FOP record.
pub(super) type Site = (u32, u16);

const GUEST_CS: u16 = 0x08;
const GUEST_DS: u16 = 0x10;

/// What the lift records once a non-control x87 instruction completes: FIP,
/// FCS and FOP, and FDP and FDS for a memory operand.
fn mark(c: &mut CpuAbi, (pc, code): Site, operand: Option<u32>) {
    c.x87.instruction_pointer = pc;
    c.x87.instruction_selector = GUEST_CS;
    c.x87.opcode = code & 0x7ff;
    if let Some(address) = operand {
        c.x87.data_pointer = address;
        c.x87.data_selector = GUEST_DS;
    }
}

/// Run one instruction's helper and record it if it completed.
fn step(
    c: &mut CpuAbi,
    site: Site,
    operand: Option<u32>,
    body: impl FnOnce(&mut fp::X87Abi) -> u32,
) -> Fault {
    done(x87(c, body), site.0)?;
    mark(c, site, operand);
    Ok(())
}

fn arith(
    c: &mut CpuAbi,
    site: Site,
    operand: Option<u32>,
    op: u32,
    to: u32,
    kind: u32,
    source: u64,
) -> Fault {
    step(c, site, operand, |x| fp::arith(x, op, to, kind, source))
}

/// `fld dword`.
pub(super) fn fld32(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    let bits = operand(c, g, site, addr)?;
    step(c, site, Some(addr), |x| fp::ld_f32(x, bits))
}

/// `fadd`, `fsub` or `fdiv st, m32`.
fn memory32(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32, op: u32) -> Fault {
    let bits = operand(c, g, site, addr)?;
    arith(c, site, Some(addr), op, 0, src_kind::F32, u64::from(bits))
}

pub(super) fn fadd32(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    memory32(c, g, site, addr, arith_op::ADD)
}

pub(super) fn fsub32(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    memory32(c, g, site, addr, arith_op::SUB)
}

pub(super) fn fdiv32(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    memory32(c, g, site, addr, arith_op::DIV)
}

/// `fld st(i)`.
pub(super) fn fld_st(c: &mut CpuAbi, site: Site, i: u32) -> Fault {
    step(c, site, None, |x| fp::ld_st(x, i))
}

/// The distance over two deltas in ST(1) and ST(0): the eight instructions
/// from `pc`, `fld st(1); fmulp st(2); fld st(0); fmul st(1); faddp st(2);
/// fxch; fsqrt; fstp st(1)`.
pub(super) fn hypot(c: &mut CpuAbi, pc: u32) -> Fault {
    fld_st(c, (pc, 0xd9c1), 1)?;
    let product = arith_op::MUL | ARITH_POP;
    arith(c, (pc + 2, 0xdeca), None, product, 2, src_kind::ST, 0)?;
    fld_st(c, (pc + 4, 0xd9c0), 0)?;
    arith(c, (pc + 6, 0xd8c9), None, arith_op::MUL, 0, src_kind::ST, 1)?;
    let sum = arith_op::ADD | ARITH_POP;
    arith(c, (pc + 8, 0xdec2), None, sum, 2, src_kind::ST, 0)?;
    step(c, (pc + 10, 0xd9c9), None, |x| fp::xch(x, 1))?;
    step(c, (pc + 12, 0xd9fa), None, |x| fp::unary(x, unary_op::SQRT))?;
    fstp_st(c, (pc + 14, 0xddd9), 1)
}

pub(super) fn fstp_st(c: &mut CpuAbi, site: Site, i: u32) -> Fault {
    step(c, site, None, |x| fp::st_st(x, i, true))
}

pub(super) fn fpatan(c: &mut CpuAbi, site: Site) -> Fault {
    step(c, site, None, |x| fp::unary(x, unary_op::PATAN))
}

pub(super) fn fcos(c: &mut CpuAbi, site: Site) -> Fault {
    step(c, site, None, |x| fp::unary(x, unary_op::COS))
}

pub(super) fn fsin(c: &mut CpuAbi, site: Site) -> Fault {
    step(c, site, None, |x| fp::unary(x, unary_op::SIN))
}

/// `fcompi st, st(1)`. A compare an unmasked exception suppresses keeps ZF,
/// PF and CF and goes on.
pub(super) fn fcompi(c: &mut CpuAbi, site: Site) -> Fault {
    let result = x87(c, |x| fp::cmp(x, 0, src_kind::ST, 1, 1, true));
    let flags = match result & status::MASK {
        status::OK => result,
        status::SUPPRESS => c.eflags & (ZF | PF | CF),
        _ => return Err(refused(result, site.0)),
    };
    put(c, flags, STATUS, 0);
    mark(c, site, None);
    Ok(())
}

/// Convert ST(0), write it, then commit: a faulting write leaves the x87
/// state untouched.
fn store(c: &mut CpuAbi, g: &mut Guest, site: Site, addr: u32, integer: bool, pop: bool) -> Fault {
    let (code, value, word) = x87(c, |x| {
        if integer {
            let (code, store) = fp::st_i32(x, 0);
            (code, store.value as u32, store.status)
        } else {
            let (code, store) = fp::st_f32(x, 0);
            (code, store.value, store.status)
        }
    });
    match code {
        status::OK => {
            g.set_u32(addr, value)?;
            x87(c, |x| fp::store_commit(x, word, pop));
        }
        status::SUPPRESS => x87(c, |x| fp::store_commit(x, word, false)),
        _ => return Err(refused(code, site.0)),
    }
    mark(c, site, Some(addr));
    Ok(())
}

pub(super) fn fst32(c: &mut CpuAbi, g: &mut Guest, site: Site, addr: u32) -> Fault {
    store(c, g, site, addr, false, false)
}

pub(super) fn fstp32(c: &mut CpuAbi, g: &mut Guest, site: Site, addr: u32) -> Fault {
    store(c, g, site, addr, false, true)
}

pub(super) fn fistp32(c: &mut CpuAbi, g: &mut Guest, site: Site, addr: u32) -> Fault {
    store(c, g, site, addr, true, true)
}

/// `inc`, which preserves the carry.
pub(super) fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    sim_collision_bridge::glue::inc_flags(c, a);
    a.wrapping_add(1)
}

/// `movsx r32, r8`.
pub(super) fn sx8(value: u8) -> u32 {
    value as i8 as u32
}

pub(super) fn read8(g: &Guest, addr: u32) -> Fault<u8> {
    Ok(g.read::<1>(addr)?[0])
}

/// A memory-destination AND or OR commits flags only after the store succeeds.
pub(super) fn update_byte(
    c: &mut CpuAbi,
    g: &mut Guest,
    addr: u32,
    op: impl FnOnce(u8) -> u8,
) -> Fault {
    let value = op(read8(g, addr)?);
    g.write(addr, [value])?;
    test8(c, value);
    Ok(())
}

pub(super) fn dec_dword(c: &mut CpuAbi, g: &mut Guest, addr: u32) -> Fault {
    let value = g.u32(addr)?;
    g.set_u32(addr, value.wrapping_sub(1))?;
    dec(c, value);
    Ok(())
}

pub(super) fn read16(g: &Guest, addr: u32) -> Fault<u16> {
    Ok(u16::from_le_bytes(g.read(addr)?))
}

/// `movss` to memory.
pub(super) fn store_ss(c: &CpuAbi, g: &mut Guest, addr: u32, r: usize) -> Fault {
    g.set_u32(addr, low_ss(c, r))
}

/// `add esp, locals; ret popped`.
pub(super) fn leave(c: &mut CpuAbi, g: &mut Guest, locals: u32, popped: u32) -> Step {
    c.esp = add(c, c.esp, locals);
    g.ret(c, popped)
}
