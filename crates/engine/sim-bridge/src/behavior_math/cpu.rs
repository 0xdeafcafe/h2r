//! The instruction effects the ports here and in `ai_clump_math` share, each
//! as the lift does it:
//!
//! - A memory operand is read by the caller first, so a faulting read leaves
//!   the flags and the SSE state untouched. A memory destination's flags are
//!   set before its store.
//! - An undefined flag reads as zero and loses its validity bit.
//! - A faulting SSE or x87 instruction stops with EIP at itself. An x87
//!   instruction with a memory operand takes a pending `#MF` before the read,
//!   and records itself (FIP, FOP, FDP) only when it completes.

use runtime::events::{GuestException, StopReason};
use runtime::{CpuAbi, ExecCtx, Guest, GuestFault, TransferAbi};
pub(crate) use sim_collision_bridge::glue::logic_flags;
use sim_collision_bridge::glue::{add_flags, inc_flags, sub_flags};
use x87::abi::{self as fp, ARITH_POP, arith_op, src_kind, status, unary_op};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Memory(GuestFault),
    Simd,
    X87Pending,
    Unmodelled,
}

impl From<GuestFault> for Stop {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

pub(crate) type Step = Result<TransferAbi, Stop>;
pub(crate) type Fault<T = ()> = Result<T, Stop>;

/// What the runtime is handed for a body's step, recording a floating-point
/// stop.
pub(crate) fn finish(
    cpu: &CpuAbi,
    ctx: &mut ExecCtx,
    step: Step,
) -> Result<TransferAbi, GuestFault> {
    let exception = match step {
        Ok(transfer) => return Ok(transfer),
        Err(Stop::Memory(fault)) => return Err(fault),
        Err(Stop::Simd) => Some(GuestException::SimdException),
        Err(Stop::X87Pending) => Some(GuestException::FpError {
            status: cpu.x87.status,
        }),
        Err(Stop::Unmodelled) => None,
    };
    let pc = cpu.eip;
    let backtrace = ctx.backtrace(pc);
    Ok(match exception {
        Some(exception) => TransferAbi::fault(ctx.emit(runtime::Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace,
        })),
        None => TransferAbi::stop(ctx.emit(runtime::Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason: StopReason::Unmodelled,
            backtrace,
        })),
    })
}

pub(crate) fn call(c: &mut CpuAbi, g: &mut Guest, target: u32, resume: u32) -> Step {
    Ok(g.call(c, target, resume)?)
}

pub(crate) fn ret(c: &mut CpuAbi, g: &Guest, cleanup: u32) -> Step {
    Ok(g.ret(c, cleanup)?)
}

/// A walk that calls nothing hands back to dispatch after this many trips.
pub(crate) fn yields(trips: &mut u32) -> bool {
    *trips += 1;
    *trips > 0x1_0000
}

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

// ---- integer ----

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

pub(crate) fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, u32::from(a), u32::from(b), 16);
}

pub(crate) fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, u32::from(a), u32::from(b), 8);
}

pub(crate) fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

pub(crate) fn or(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a | b);
    a | b
}

/// `xor r, r`, whatever its width.
pub(crate) fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

pub(crate) fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

pub(crate) fn test8(c: &mut CpuAbi, v: u8) {
    logic_flags(c, v as i8 as u32);
}

pub(crate) fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// The flags of a 16-bit `inc` or `dec`, which preserve CF and its validity.
fn step16(c: &mut CpuAbi, before: u16, after: u16, overflow: u16) {
    let (carry, valid) = (c.eflags & CF, c.eflags_defined & CF);
    logic_flags(c, after as i16 as u32);
    let adjust = u32::from(before ^ 1 ^ after) & AF;
    c.eflags = c.eflags & !CF | carry | adjust | if after == overflow { OF } else { 0 };
    c.eflags_defined = c.eflags_defined & !CF | valid | AF;
}

/// `inc word [addr]`.
pub(crate) fn inc_word(c: &mut CpuAbi, g: &mut Guest, addr: u32) -> Fault {
    let before = g.u16(addr)?;
    let after = before.wrapping_add(1);
    step16(c, before, after, 0x8000);
    Ok(g.set_u16(addr, after)?)
}

/// `dec word [addr]`.
pub(crate) fn dec_word(c: &mut CpuAbi, g: &mut Guest, addr: u32) -> Fault {
    let before = g.u16(addr)?;
    let after = before.wrapping_sub(1);
    step16(c, before, after, 0x7fff);
    Ok(g.set_u16(addr, after)?)
}

/// `shl a, 1`.
pub(crate) fn shl1(c: &mut CpuAbi, a: u32) -> u32 {
    let r = a << 1;
    let carry = a >> 31;
    put(
        c,
        result_bits(r) | carry * CF | ((r >> 31) ^ carry) * OF,
        CF | PF | ZF | SF | OF,
        AF,
    );
    r
}

/// The flags of a shift by `1 < n < 32`.
fn shifted(c: &mut CpuAbi, r: u32, carry: u32) -> u32 {
    put(c, result_bits(r) | carry * CF, CF | PF | ZF | SF, AF | OF);
    r
}

pub(crate) fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    shifted(c, a << n, a >> (32 - n) & 1)
}

pub(crate) fn shr(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    shifted(c, a >> n, a >> (n - 1) & 1)
}

pub(crate) fn sar(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    shifted(c, (a as i32 >> n) as u32, a >> (n - 1) & 1)
}

/// Two- and three-operand `imul`.
pub(crate) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

// ---- conditions ----

fn flag(c: &CpuAbi, bit: u32) -> bool {
    c.eflags & bit != 0
}

/// `je`/`jz`.
pub(crate) fn equal(c: &CpuAbi) -> bool {
    flag(c, ZF)
}

/// `jb`.
pub(crate) fn below(c: &CpuAbi) -> bool {
    flag(c, CF)
}

/// `jbe`.
pub(crate) fn below_or_equal(c: &CpuAbi) -> bool {
    flag(c, CF) || flag(c, ZF)
}

/// `ja`.
pub(crate) fn above(c: &CpuAbi) -> bool {
    !below_or_equal(c)
}

/// `js`.
pub(crate) fn negative(c: &CpuAbi) -> bool {
    flag(c, SF)
}

/// `jl`.
pub(crate) fn less(c: &CpuAbi) -> bool {
    flag(c, SF) != flag(c, OF)
}

/// `jle`.
pub(crate) fn less_or_equal(c: &CpuAbi) -> bool {
    flag(c, ZF) || less(c)
}

// ---- stack, memory and registers ----

pub(crate) fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

pub(crate) fn push(c: &mut CpuAbi, g: &mut Guest, value: u32) -> Fault {
    let esp = c.esp.wrapping_sub(4);
    g.set_u32(esp, value)?;
    c.esp = esp;
    Ok(())
}

pub(crate) fn pop(c: &mut CpuAbi, g: &Guest) -> Fault<u32> {
    let value = g.u32(c.esp)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(value)
}

pub(crate) fn set_u8(g: &mut Guest, addr: u32, value: u32) -> Fault {
    Ok(g.write(addr, [value as u8])?)
}

pub(crate) fn set_u16(g: &mut Guest, addr: u32, value: u32) -> Fault {
    Ok(g.write(addr, (value as u16).to_le_bytes())?)
}

/// Write the low byte of a register.
pub(crate) fn set_low8(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

/// Write the low word of a register.
pub(crate) fn set_low16(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

/// `movsx r32, r16`.
pub(crate) fn sx16(value: u16) -> u32 {
    value as i16 as u32
}

// ---- SSE ----

pub(crate) fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

/// `movss` from memory: the upper lanes clear.
pub(crate) fn load_ss(c: &mut CpuAbi, r: usize, bits: u32) {
    c.xmm[r] = u128::from(bits).to_le_bytes();
}

pub(crate) fn store_ss(c: &CpuAbi, g: &mut Guest, r: usize, addr: u32) -> Fault {
    Ok(g.set_u32(addr, low_ss(c, r))?)
}

type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

/// The unmasked SIMD exception of the instruction at `pc`.
fn simd_stop(c: &mut CpuAbi, pc: u32) -> Stop {
    c.eip = pc;
    Stop::Simd
}

fn scalar(c: &mut CpuAbi, pc: u32, op: Scalar, r: usize, source: u32) -> Fault {
    let value = u128::from_le_bytes(c.xmm[r]);
    let value = op(&mut c.mxcsr, value, source).map_err(|_| simd_stop(c, pc))?;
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

pub(crate) fn cvtsi2ss(c: &mut CpuAbi, pc: u32, r: usize, value: u32) -> Fault {
    scalar(c, pc, simd::cvtsi2ss, r, value)
}

pub(crate) fn comiss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    let a = low_ss(c, r);
    let bits = simd::comiss(&mut c.mxcsr, a, source).map_err(|_| simd_stop(c, pc))?;
    put(c, bits, STATUS, 0);
    Ok(())
}

// ---- x87 ----
//
// Each takes the instruction's address and FOP.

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

/// A pending or unmodelled exception stops at `pc`; a suppressed result does
/// not.
fn check(c: &mut CpuAbi, pc: u32, code: u32) -> Fault {
    let stop = match code & status::MASK {
        status::MF => Stop::X87Pending,
        status::UNMODELLED => Stop::Unmodelled,
        _ => return Ok(()),
    };
    c.eip = pc;
    Err(stop)
}

/// The `#MF` check that comes before a memory operand's read (status ES).
fn wait(c: &mut CpuAbi, pc: u32) -> Fault {
    let pending = if c.x87.status & 0x80 != 0 {
        status::MF
    } else {
        status::OK
    };
    check(c, pc, pending)
}

/// Record a completed instruction and its operand, with the flat selectors.
fn mark(c: &mut CpuAbi, pc: u32, fop: u16, operand: Option<u32>) {
    c.x87.instruction_pointer = pc;
    c.x87.instruction_selector = 8;
    c.x87.opcode = fop;
    if let Some(address) = operand {
        c.x87.data_pointer = address;
        c.x87.data_selector = 16;
    }
}

/// An instruction on registers only.
fn run(c: &mut CpuAbi, pc: u32, fop: u16, body: impl FnOnce(&mut fp::X87Abi) -> u32) -> Fault {
    let code = with_x87(c, body);
    check(c, pc, code)?;
    mark(c, pc, fop, None);
    Ok(())
}

/// An instruction reading the dword at `addr`.
fn read(
    c: &mut CpuAbi,
    g: &Guest,
    (pc, fop): (u32, u16),
    addr: u32,
    body: impl FnOnce(&mut fp::X87Abi, u32) -> u32,
) -> Fault {
    wait(c, pc)?;
    let bits = g.u32(addr)?;
    let code = with_x87(c, |x| body(x, bits));
    check(c, pc, code)?;
    mark(c, pc, fop, Some(addr));
    Ok(())
}

pub(crate) fn fld32(c: &mut CpuAbi, g: &Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    read(c, g, (pc, fop), addr, fp::ld_f32)
}

pub(crate) fn fld64(c: &mut CpuAbi, g: &Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    wait(c, pc)?;
    let low = u64::from(g.u32(addr)?);
    let bits = low | u64::from(g.u32(at(addr, 4))?) << 32;
    let code = with_x87(c, |x| fp::ld_f64(x, bits));
    check(c, pc, code)?;
    mark(c, pc, fop, Some(addr));
    Ok(())
}

pub(crate) fn fild32(c: &mut CpuAbi, g: &Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    read(c, g, (pc, fop), addr, |x, bits| {
        fp::ld_int(x, i64::from(bits as i32))
    })
}

fn arith_m(c: &mut CpuAbi, g: &Guest, at: (u32, u16), addr: u32, op: u32, kind: u32) -> Fault {
    read(c, g, at, addr, |x, bits| {
        fp::arith(x, op, 0, kind, bits.into())
    })
}

pub(crate) fn fadd32(c: &mut CpuAbi, g: &Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    arith_m(c, g, (pc, fop), addr, arith_op::ADD, src_kind::F32)
}

pub(crate) fn fmul32(c: &mut CpuAbi, g: &Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    arith_m(c, g, (pc, fop), addr, arith_op::MUL, src_kind::F32)
}

pub(crate) fn fimul32(c: &mut CpuAbi, g: &Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    arith_m(c, g, (pc, fop), addr, arith_op::MUL, src_kind::I32)
}

/// `fld st(i)`.
pub(crate) fn fld_st(c: &mut CpuAbi, pc: u32, fop: u16, i: u32) -> Fault {
    run(c, pc, fop, |x| fp::ld_st(x, i))
}

/// `fadd st(0), st`.
pub(crate) fn fdouble(c: &mut CpuAbi, pc: u32, fop: u16) -> Fault {
    run(c, pc, fop, |x| {
        fp::arith(x, arith_op::ADD, 0, src_kind::ST, 0)
    })
}

/// `fmul st, st(i)`.
pub(crate) fn fmul_st(c: &mut CpuAbi, pc: u32, fop: u16, i: u64) -> Fault {
    run(c, pc, fop, |x| {
        fp::arith(x, arith_op::MUL, 0, src_kind::ST, i)
    })
}

/// `faddp st(1), st`.
pub(crate) fn faddp(c: &mut CpuAbi, pc: u32, fop: u16) -> Fault {
    run(c, pc, fop, |x| {
        fp::arith(x, arith_op::ADD | ARITH_POP, 1, src_kind::ST, 0)
    })
}

pub(crate) fn fsqrt(c: &mut CpuAbi, pc: u32, fop: u16) -> Fault {
    run(c, pc, fop, |x| fp::unary(x, unary_op::SQRT))
}

pub(crate) fn fabs(c: &mut CpuAbi, pc: u32, fop: u16) -> Fault {
    run(c, pc, fop, |x| fp::unary(x, unary_op::ABS))
}

/// `fstp st(i)`.
pub(crate) fn fstp_st(c: &mut CpuAbi, pc: u32, fop: u16, i: u32) -> Fault {
    run(c, pc, fop, |x| fp::st_st(x, i, true))
}

/// `fxch st(1)`.
pub(crate) fn fxch(c: &mut CpuAbi, pc: u32, fop: u16) -> Fault {
    run(c, pc, fop, |x| fp::xch(x, 1))
}

/// `fcomip st, st(1)`. A suppressed compare leaves ZF, PF and CF; OF, SF and
/// AF clear either way, and all six are defined.
pub(crate) fn fcomip(c: &mut CpuAbi, pc: u32, fop: u16) -> Fault {
    let bits = with_x87(c, |x| fp::cmp(x, 0, src_kind::ST, 1, 1, true));
    check(c, pc, bits)?;
    let compared = if bits & status::MASK == status::SUPPRESS {
        0
    } else {
        ZF | PF | CF
    };
    put(c, bits, compared | OF | SF | AF, 0);
    c.eflags_defined |= STATUS;
    mark(c, pc, fop, None);
    Ok(())
}

/// Convert ST(0) and write it, then commit. A suppressed store writes nothing
/// and keeps the stack; a faulting write leaves the x87 state untouched.
fn store(
    c: &mut CpuAbi,
    g: &mut Guest,
    (pc, fop): (u32, u16),
    addr: u32,
    pop: bool,
    convert: impl FnOnce(&fp::X87Abi) -> (u32, u32, u16),
) -> Fault {
    let (code, value, word) = with_x87(c, |x| convert(x));
    check(c, pc, code)?;
    let write = code & status::MASK != status::SUPPRESS;
    if write {
        g.set_u32(addr, value)?;
    }
    with_x87(c, |x| fp::store_commit(x, word, pop && write));
    mark(c, pc, fop, Some(addr));
    Ok(())
}

fn to_f32(x: &fp::X87Abi) -> (u32, u32, u16) {
    let (code, out) = fp::st_f32(x, 0);
    (code, out.value, out.status)
}

pub(crate) fn fst32(c: &mut CpuAbi, g: &mut Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    store(c, g, (pc, fop), addr, false, to_f32)
}

pub(crate) fn fstp32(c: &mut CpuAbi, g: &mut Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    store(c, g, (pc, fop), addr, true, to_f32)
}

pub(crate) fn fistp32(c: &mut CpuAbi, g: &mut Guest, pc: u32, fop: u16, addr: u32) -> Fault {
    store(c, g, (pc, fop), addr, true, |x| {
        let (code, out) = fp::st_i32(x, 0);
        (code, out.value as u32, out.status)
    })
}
