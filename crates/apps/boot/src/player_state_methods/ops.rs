//! Operands, flags, string, SSE and x87 instructions as retail runs them.

use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use runtime::{
    CpuAbi, Event, Guest, TransferAbi,
    events::{GuestException, StopReason},
    guest::{Access, FaultReason},
};
use runtime::{ExecCtx, GuestFault};

use super::{Fault, Step};
pub(super) use crate::callback_abi::{imul, pop, push};

pub(super) const CF: u32 = 1;
pub(super) const ZF: u32 = 0x40;
const OF: u32 = 0x800;
const STATUS: u32 = 0x8d5;
const DF: u32 = 0x400;

pub(super) fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[base + offset]`.
pub(super) fn get(m: &Guest, base: u32, offset: u32) -> Fault<u32> {
    m.u32(at(base, offset))
}

pub(super) fn get16(m: &Guest, base: u32, offset: u32) -> Fault<u16> {
    m.read(at(base, offset)).map(u16::from_le_bytes)
}

pub(super) fn get8(m: &Guest, base: u32, offset: u32) -> Fault<u8> {
    m.u8(at(base, offset))
}

pub(super) fn put(m: &mut Guest, base: u32, offset: u32, value: u32) -> Fault {
    m.set_u32(at(base, offset), value)
}

/// `mov word [base + offset], r16`.
pub(super) fn put16(m: &mut Guest, base: u32, offset: u32, value: u32) -> Fault {
    m.write(at(base, offset), (value as u16).to_le_bytes())
}

/// `mov byte [base + offset], r8`.
pub(super) fn put8(m: &mut Guest, base: u32, offset: u32, value: u32) -> Fault {
    m.set_u8(at(base, offset), value as u8)
}

/// `movsx r32, byte`.
pub(super) fn sx8(value: u8) -> u32 {
    value as i8 as u32
}

/// `movsx r32, word`.
pub(super) fn sx16(value: u16) -> u32 {
    value as i16 as u32
}

pub(super) fn low8(reg: &mut u32, value: u32) {
    *reg = *reg & !0xff | value & 0xff;
}

pub(super) fn low16(reg: &mut u32, value: u32) {
    *reg = *reg & !0xffff | value & 0xffff;
}

/// `and`, `or`, `xor`, `test`: the flags of `value`.
pub(super) fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

pub(super) fn test8(c: &mut CpuAbi, value: u32) {
    logic_flags(c, sx8(value as u8));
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

pub(super) fn cmp16(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a & 0xffff, b & 0xffff, 16);
}

pub(super) fn cmp8(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a & 0xff, b & 0xff, 8);
}

pub(super) fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(c, value);
    value.wrapping_add(1)
}

/// `dec word [address]`: CF stands, and the flags follow the store.
pub(super) fn dec_word(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Fault {
    let value = get16(m, address, 0)?;
    put16(m, address, 0, value.wrapping_sub(1).into())?;
    let carry = (c.eflags & CF, c.eflags_defined & CF);
    cmp16(c, value.into(), 1);
    c.eflags = c.eflags & !CF | carry.0;
    c.eflags_defined = c.eflags_defined & !CF | carry.1;
    Ok(())
}

/// `shl value, count` for a count of one to thirty-one; OF is defined for one
/// bit only. A zero count keeps the flags.
pub(super) fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = logic(c, value << count);
    let carry = value >> (32 - count) & 1;
    c.eflags |= carry;
    if count == 1 {
        c.eflags |= (result >> 31 ^ carry) << 11;
    } else {
        c.eflags_defined &= !OF;
    }
    result
}

/// `shr` or `sar` by more than one bit; `result` is the shifted value.
fn shifted_right(c: &mut CpuAbi, value: u32, result: u32, count: u32) -> u32 {
    logic(c, result);
    c.eflags |= value >> (count - 1) & 1;
    c.eflags_defined &= !OF;
    result
}

pub(super) fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted_right(c, value, value >> count, count)
}

pub(super) fn sar(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted_right(c, value, (value as i32 >> count) as u32, count)
}

/// Pushes `words` in order, then calls `target`.
pub(super) fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

fn stride(c: &CpuAbi, width: u32) -> u32 {
    if c.eflags & DF == 0 {
        width
    } else {
        width.wrapping_neg()
    }
}

/// `rep movsd`.
pub(super) fn movs(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let step = stride(c, 4);
    while c.ecx != 0 {
        let word = m.u32(c.esi)?;
        m.set_u32(c.edi, word)?;
        c.esi = at(c.esi, step);
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    Ok(())
}

/// `rep stosd`.
pub(super) fn stos(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let step = stride(c, 4);
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    Ok(())
}

/// `repe cmpsw`; answers whether the last words compared equal.
pub(super) fn cmps_words(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
    let step = stride(c, 2);
    while c.ecx != 0 {
        let a = get16(m, c.esi, 0)?;
        let b = get16(m, c.edi, 0)?;
        cmp16(c, a.into(), b.into());
        c.esi = at(c.esi, step);
        c.edi = at(c.edi, step);
        c.ecx -= 1;
        if a != b {
            break;
        }
    }
    Ok(c.eflags & ZF != 0)
}

/// The data array walk: from the slot in `index` to the next one in use.
/// `size`, `words`, `bit` and `mask` are the registers the routine gives the
/// array's size, its in-use words, the bit's scratch and the bit's mask.
pub(super) struct Walk {
    pub index: fn(&mut CpuAbi) -> &mut u32,
    pub size: fn(&mut CpuAbi) -> &mut u32,
    pub words: fn(&mut CpuAbi) -> &mut u32,
    pub mask: fn(&mut CpuAbi) -> &mut u32,
}

impl Walk {
    /// Runs from the bounds test; `ecx` is the bit and word scratch.
    pub fn next(&self, c: &mut CpuAbi, m: &Guest, array: u32) -> Fault<bool> {
        let size = get(m, array, 0x38)?;
        *(self.size)(c) = size;
        let index = *(self.index)(c);
        cmp(c, index, size);
        if index as i32 >= size as i32 {
            return Ok(false);
        }
        let words = get(m, array, 0x48)?;
        *(self.words)(c) = words;
        loop {
            let index = *(self.index)(c);
            c.ecx = logic(c, index & 0x1f);
            let mask = shl(c, 1, c.ecx);
            *(self.mask)(c) = mask;
            c.ecx = sar(c, index, 5);
            let word = m.u32(at(words, c.ecx.wrapping_mul(4)))?;
            if logic(c, word & mask) != 0 {
                return Ok(true);
            }
            let index = inc(c, index);
            *(self.index)(c) = index;
            cmp(c, index, size);
            if index as i32 >= size as i32 {
                return Ok(false);
            }
        }
    }
}

// SSE and x87. What an instruction raises other than a memory fault travels
// as a zero-length fetch at it, which no memory access makes, until `finish`
// reports it.

/// `#XM`: an unmasked SSE exception.
const SIMD: FaultReason = FaultReason::InvalidOperation;
/// `#MF`: a waiting x87 instruction with an unmasked exception pending.
const PENDING: FaultReason = FaultReason::UnsupportedDevice;
/// An unmasked x87 overflow, underflow or precision case, not modelled.
const UNMODELLED: FaultReason = FaultReason::InvalidBuffer;

fn raise(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

/// Turns what an instruction raised into the guest's exception or stop, with
/// `eip` at it. Memory faults pass through. Call with no memory guard held.
pub(super) fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Step) -> Step {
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
            status: cpu.x87.status,
        },
        UNMODELLED => {
            cpu.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
        _ => return step,
    };
    cpu.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

pub(super) fn low(c: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(c.xmm[register]) as u32
}

/// `movss xmm, m32`, which clears the upper bits.
pub(super) fn load_ss(c: &mut CpuAbi, m: &Guest, register: usize, address: u32) -> Fault {
    c.xmm[register] = u128::from(m.u32(address)?).to_le_bytes();
    Ok(())
}

/// `movss m32, xmm`.
pub(super) fn store_ss(c: &CpuAbi, m: &mut Guest, register: usize, address: u32) -> Fault {
    m.set_u32(address, low(c, register))
}

/// A scalar `op` at `pc` on an XMM register and a dword source.
pub(super) fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Fault {
    let destination = u128::from_le_bytes(c.xmm[register]);
    let result = ir::interp::sse_op(&mut c.mxcsr, op, &[destination, source.into()])
        .map_err(|_| raise(pc, SIMD))?;
    c.xmm[register] = result.to_le_bytes();
    Ok(())
}

/// `comiss a, b` at `pc`.
pub(super) fn comiss(c: &mut CpuAbi, pc: u32, a: u32, b: u32) -> Fault {
    let set = ir::interp::sse_op(&mut c.mxcsr, SseOp::Comiss, &[a.into(), b.into()])
        .map_err(|_| raise(pc, SIMD))? as u32;
    c.eflags = c.eflags & !STATUS | set;
    c.eflags_defined |= STATUS;
    Ok(())
}

struct Operands<'a>(&'a mut Guest, Option<GuestFault>);

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.0.read_bytes(addr, buf, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }

    // The stores here are dwords.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.0.write(addr, bytes).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }
}

/// One x87 instruction at `pc`, with its memory operand's address.
pub(super) fn x87(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: &[u8], operand: u32) -> Fault {
    // A pending unmasked exception (ES) faults before the operand is read.
    if c.x87.status & 0x80 != 0 {
        return Err(raise(pc, PENDING));
    }
    let instruction = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands(m, None);
    if recomp::x87::exec(&mut interp, &mut io, &instruction).is_err() {
        return Err(io.1.unwrap_or(raise(pc, UNMODELLED)));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = ir::x87::GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    interp.x87.data_pointer = operand;
    interp.x87.data_selector = ir::x87::GUEST_DS;
    c.x87 = lifted::cpu::from_interp(&interp).x87;
    Ok(())
}
