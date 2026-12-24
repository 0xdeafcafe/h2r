//! The instruction effects these ports share. An undefined flag reads zero
//! and loses its validity bit, as the lift has it. Memory is read before a
//! register or flag changes, a store converts before it writes and commits
//! after, and an exception leaves its destination alone, so a fault stops
//! with retail's state.

use runtime::events::{GuestException, StopReason};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Event, ExecCtx, Guest, GuestFault, TransferAbi};
pub(super) use sim_collision_bridge::glue::{add_flags, logic_flags, sub_flags};
use x87::abi::{self as fp, ARITH_POP, arith_op, src_kind, status, unary_op};

pub(super) const OBJECTS: u32 = 0x004e_0300;
pub(super) const TAGS: u32 = 0x004e_3b44;
pub(super) const GAME_TIME: u32 = 0x0051_0c54;

pub(super) type Fault<T = ()> = Result<T, GuestFault>;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const DF: u32 = 1 << 10;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

/// FCS and FDS of a guest x87 instruction (`ir::x87`).
const GUEST_CS: u16 = 0x0008;
const GUEST_DS: u16 = 0x0010;

fn put(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = (c.eflags & !(written | undefined)) | (value & written);
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

fn szp(r: u32, bits: u32) -> u32 {
    (u32::from(r >> (bits - 1) & 1 != 0) * SF)
        | (u32::from(r == 0) * ZF)
        | (u32::from((r as u8).count_ones() % 2 == 0) * PF)
}

pub(super) fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

pub(super) fn low8(reg: u32, value: u32) -> u32 {
    reg & !0xff | value & 0xff
}

pub(super) fn low16(reg: u32, value: u32) -> u32 {
    reg & !0xffff | value & 0xffff
}

pub(super) fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

pub(super) fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

/// `dec`, which preserves the carry and its validity.
pub(super) fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, valid) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | valid;
    a.wrapping_sub(1)
}

pub(super) fn cmp(c: &mut CpuAbi, a: u32, b: u32, bits: u32) {
    sub_flags(c, a, b, bits);
}

/// An 8-bit `add`.
pub(super) fn add8(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let (a, b) = (a & 0xff, b & 0xff);
    let r = (a + b) & 0xff;
    let flags = szp(r, 8)
        | u32::from(a + b > 0xff) * CF
        | (a ^ b ^ r) & AF
        | (!(a ^ b) & (a ^ r) & 0x80) << 4;
    put(c, flags, STATUS, 0);
    r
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

/// `shr` of a `bits` wide operand by `0 < n < bits`; only a count of one
/// defines OF.
pub(super) fn shr(c: &mut CpuAbi, a: u32, n: u32, bits: u32) -> u32 {
    let a = a & (u32::MAX >> (32 - bits));
    let r = a >> n;
    let one = if n == 1 { OF } else { 0 };
    let overflow = a >> (bits - 1) & 1;
    put(
        c,
        szp(r, bits) | (a >> (n - 1) & 1) | overflow * OF,
        CF | PF | ZF | SF | one,
        AF | (OF & !one),
    );
    r
}

/// `shl` of a dword by `1 < n < 32`.
pub(super) fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a << n;
    put(
        c,
        szp(r, 32) | (a >> (32 - n) & 1),
        CF | PF | ZF | SF,
        AF | OF,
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

pub(super) fn zero_flag(c: &CpuAbi) -> bool {
    c.eflags & ZF != 0
}

/// `ja` after a compare.
pub(super) fn above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) == 0
}

/// `jle` after a compare.
pub(super) fn less_or_equal(c: &CpuAbi) -> bool {
    zero_flag(c) || (c.eflags & SF != 0) != (c.eflags & OF != 0)
}

/// `jge` after a `test`.
pub(super) fn not_negative(c: &CpuAbi) -> bool {
    c.eflags & SF == 0
}

pub(super) fn push(c: &mut CpuAbi, m: &mut Guest, value: u32) -> Fault {
    let esp = c.esp.wrapping_sub(4);
    m.set_u32(esp, value)?;
    c.esp = esp;
    Ok(())
}

pub(super) fn pop(c: &mut CpuAbi, m: &Guest) -> Fault<u32> {
    let value = m.u32(c.esp)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(value)
}

pub(super) fn field(m: &Guest, base: u32, off: u32) -> Fault<u32> {
    m.u32(base.wrapping_add(off))
}

pub(super) fn set_field(m: &mut Guest, base: u32, off: u32, v: u32) -> Fault {
    m.set_u32(base.wrapping_add(off), v)
}

pub(super) fn byte(m: &Guest, base: u32, off: u32) -> Fault<u32> {
    Ok(u32::from(m.u8(base.wrapping_add(off))?))
}

pub(super) fn half(m: &Guest, base: u32, off: u32) -> Fault<u16> {
    m.u16(base.wrapping_add(off))
}

pub(super) fn set_local(c: &CpuAbi, m: &mut Guest, off: u32, v: u32) -> Fault {
    set_field(m, c.esp, off, v)
}

/// `rep stosd`: `ecx` copies of `eax` at `edi`, a fault leaving the count
/// and the pointer where it stopped.
pub(super) fn rep_stosd(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let step = if c.eflags & DF == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(step);
        c.ecx -= 1;
    }
    Ok(())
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
pub(super) fn finish(c: &mut CpuAbi, ctx: &mut ExecCtx, step: super::Exit) -> super::Exit {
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

// ---- SSE ----

pub(super) fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

/// `movss` from memory: the upper lanes clear.
pub(super) fn load_ss(c: &mut CpuAbi, m: &Guest, r: usize, base: u32, off: u32) -> Fault {
    let bits = field(m, base, off)?;
    c.xmm[r] = u128::from(bits).to_le_bytes();
    Ok(())
}

pub(super) fn store_ss(c: &CpuAbi, m: &mut Guest, r: usize, base: u32, off: u32) -> Fault {
    set_field(m, base, off, low_ss(c, r))
}

pub(super) type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

/// A scalar operation, or `cvtsi2ss`; the upper lanes stay.
pub(super) fn ss(c: &mut CpuAbi, op: Scalar, r: usize, source: u32, pc: u32) -> Fault {
    let value =
        op(&mut c.mxcsr, u128::from_le_bytes(c.xmm[r]), source).map_err(|_| raise(pc, SIMD))?;
    c.xmm[r] = value.to_le_bytes();
    Ok(())
}

// ---- x87 ----

/// A retail x87 instruction, as the last-instruction pointers record it:
/// its address and FOP.
#[derive(Clone, Copy)]
pub(super) struct At {
    pc: u32,
    fop: u16,
}

/// The instruction at `pc` starting with `opcode` and `modrm`.
pub(super) const fn at(pc: u32, opcode: u8, modrm: u8) -> At {
    At {
        pc,
        fop: (opcode as u16 & 7) << 8 | modrm as u16,
    }
}

/// What every non-control instruction ends with: FIP, FCS and FOP, and FDP
/// and FDS for a memory operand.
fn mark(c: &mut CpuAbi, at: At, operand: Option<u32>) {
    let x = &mut c.x87;
    x.instruction_pointer = at.pc;
    x.instruction_selector = GUEST_CS;
    x.opcode = at.fop;
    if let Some(address) = operand {
        x.data_pointer = address;
        x.data_selector = GUEST_DS;
    }
}

/// A pending unmasked exception faults before a memory operand is read.
fn wait(c: &CpuAbi, at: At) -> Fault {
    // ES, the error summary.
    if c.x87.status & 0x80 == 0 {
        Ok(())
    } else {
        Err(raise(at.pc, PENDING))
    }
}

/// The dword operand of a waiting instruction, and its address.
fn operand(c: &CpuAbi, m: &Guest, base: u32, off: u32, at: At) -> Fault<(u32, u32)> {
    wait(c, at)?;
    let address = base.wrapping_add(off);
    Ok((m.u32(address)?, address))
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

fn done(code: u32, at: At) -> Fault {
    if code == status::OK {
        Ok(())
    } else {
        Err(refused(code, at.pc))
    }
}

/// `fld dword ptr`.
pub(super) fn fld(c: &mut CpuAbi, m: &Guest, base: u32, off: u32, at: At) -> Fault {
    let (bits, address) = operand(c, m, base, off, at)?;
    done(x87(c, |x| fp::ld_f32(x, bits)), at)?;
    mark(c, at, Some(address));
    Ok(())
}

/// `fild dword ptr`.
pub(super) fn fild(c: &mut CpuAbi, m: &Guest, base: u32, off: u32, at: At) -> Fault {
    let (value, address) = operand(c, m, base, off, at)?;
    done(x87(c, |x| fp::ld_int(x, i64::from(value as i32))), at)?;
    mark(c, at, Some(address));
    Ok(())
}

fn arith(c: &mut CpuAbi, op: u32, to: u32, kind: u32, source: u32, at: At) -> Fault {
    done(
        x87(c, |x| fp::arith(x, op, to, kind, u64::from(source))),
        at,
    )
}

/// An arithmetic instruction on two stack registers.
fn arith_st(c: &mut CpuAbi, op: u32, to: u32, i: u32, at: At) -> Fault {
    arith(c, op, to, src_kind::ST, i, at)?;
    mark(c, at, None);
    Ok(())
}

/// One on `st(0)` and a dword of memory.
fn arith_m(c: &mut CpuAbi, m: &Guest, op: u32, base: u32, off: u32, at: At) -> Fault {
    let (bits, address) = operand(c, m, base, off, at)?;
    arith(c, op, 0, src_kind::F32, bits, at)?;
    mark(c, at, Some(address));
    Ok(())
}

/// `fadd dword ptr`.
pub(super) fn fadd_m(c: &mut CpuAbi, m: &Guest, base: u32, off: u32, at: At) -> Fault {
    arith_m(c, m, arith_op::ADD, base, off, at)
}

/// `fmul dword ptr`.
pub(super) fn fmul_m(c: &mut CpuAbi, m: &Guest, base: u32, off: u32, at: At) -> Fault {
    arith_m(c, m, arith_op::MUL, base, off, at)
}

/// `fadd st, st(i)`.
pub(super) fn fadd_st(c: &mut CpuAbi, i: u32, at: At) -> Fault {
    arith_st(c, arith_op::ADD, 0, i, at)
}

/// `fsub st, st(i)`.
pub(super) fn fsub_st(c: &mut CpuAbi, i: u32, at: At) -> Fault {
    arith_st(c, arith_op::SUB, 0, i, at)
}

/// `fmulp st(1), st`.
pub(super) fn fmulp(c: &mut CpuAbi, at: At) -> Fault {
    arith_st(c, arith_op::MUL | ARITH_POP, 1, 0, at)
}

pub(super) fn fchs(c: &mut CpuAbi, at: At) -> Fault {
    done(x87(c, |x| fp::unary(x, unary_op::CHS)), at)?;
    mark(c, at, None);
    Ok(())
}

pub(super) fn fpatan(c: &mut CpuAbi, at: At) -> Fault {
    done(x87(c, |x| fp::unary(x, unary_op::PATAN)), at)?;
    mark(c, at, None);
    Ok(())
}

/// `fstp st(0)`.
pub(super) fn fdrop(c: &mut CpuAbi, at: At) -> Fault {
    done(x87(c, |x| fp::st_st(x, 0, true)), at)?;
    mark(c, at, None);
    Ok(())
}

/// `fcomip st, st(1)`. A compare an unmasked exception suppresses keeps ZF,
/// PF and CF and goes on.
pub(super) fn fcomip(c: &mut CpuAbi, at: At) -> Fault {
    let result = x87(c, |x| fp::cmp(x, 0, src_kind::ST, 1, 1, true));
    let flags = match result & status::MASK {
        status::OK => result,
        status::SUPPRESS => c.eflags & (ZF | PF | CF),
        _ => return Err(refused(result, at.pc)),
    };
    put(c, flags, STATUS, 0);
    mark(c, at, None);
    Ok(())
}

/// Convert ST(0), write it, then commit and pop: a faulting write leaves the
/// x87 state untouched.
fn store(c: &mut CpuAbi, m: &mut Guest, address: u32, integer: bool, at: At) -> Fault {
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
            m.set_u32(address, value)?;
            x87(c, |x| fp::store_commit(x, word, true));
        }
        status::SUPPRESS => x87(c, |x| fp::store_commit(x, word, false)),
        _ => return Err(refused(code, at.pc)),
    }
    mark(c, at, Some(address));
    Ok(())
}

/// `fstp dword ptr`.
pub(super) fn fstp(c: &mut CpuAbi, m: &mut Guest, base: u32, off: u32, at: At) -> Fault {
    store(c, m, base.wrapping_add(off), false, at)
}

/// `fistp dword ptr`.
pub(super) fn fistp(c: &mut CpuAbi, m: &mut Guest, base: u32, off: u32, at: At) -> Fault {
    store(c, m, base.wrapping_add(off), true, at)
}

/// `movss [esp+from],xmm; fld [esp+from]; fistp [esp+to]`: retail's rounding
/// of a float in `xmm r` to a whole number.
pub(super) fn round_through(
    c: &mut CpuAbi,
    m: &mut Guest,
    r: usize,
    from: u32,
    to: u32,
    [load, store]: [At; 2],
) -> Fault {
    store_ss(c, m, r, c.esp, from)?;
    fld(c, m, c.esp, from, load)?;
    fistp(c, m, c.esp, to, store)
}
