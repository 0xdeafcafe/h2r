//! Shared guest ABI for unit simulation and impact callbacks. The same
//! fault handling applies on entry and after a call returns.

use crate::callback_abi::{imul, pop, push};
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions, OpKind};
use ir::SseOp;
use ir::x87::{GUEST_CS, GUEST_DS, SW_ES};
use runtime::{
    CpuAbi, Event, Guest, GuestFault, TransferAbi,
    events::{GuestException, StopReason},
    guest::{Access, FaultReason},
};

pub(super) type Step = Result<TransferAbi, GuestFault>;

// A zero-width instruction fetch never faults in Guest. Use it to carry
// non-memory outcomes to finish, after the memory guard has been released.
const SIMD: FaultReason = FaultReason::InvalidOperation;
const PENDING: FaultReason = FaultReason::UnsupportedDevice;
const UNMODELLED: FaultReason = FaultReason::InvalidBuffer;

fn raise(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

pub(super) fn simd_fault(pc: u32) -> GuestFault {
    raise(pc, SIMD)
}

pub(super) fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Step) -> Step {
    let Err(fault) = &step else { return step };
    if fault.len != 0 || fault.access != Access::Execute {
        return step;
    }
    let pc = fault.addr;
    let exception = match fault.reason {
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

// Instructions.

pub(super) fn logic(cpu: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(cpu, v);
    v
}

/// The flags of an 8-bit `test`, `and` or `xor` result.
pub(super) fn logic8(cpu: &mut CpuAbi, v: u8) {
    logic_flags(cpu, v as i8 as u32);
}

pub(super) fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

pub(super) fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

pub(super) fn cmp16(cpu: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(cpu, a.into(), b.into(), 16);
}

pub(super) fn cmp8(cpu: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(cpu, a.into(), b.into(), 8);
}

/// `inc` and `dec` leave CF as it was.
fn keeping_carry(cpu: &mut CpuAbi, op: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    op(cpu);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
}

pub(super) fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

pub(super) fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

/// The flags of a 32-bit shift with result `result`: OF is defined only for a
/// count of one, AF never.
fn shifted(cpu: &mut CpuAbi, result: u32, count: u32, carry: u32, overflow: u32) -> u32 {
    logic_flags(cpu, result);
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= overflow << 11;
    } else {
        cpu.eflags_defined &= !(1 << 11);
    }
    result
}

/// `shl r, count`; a zero count leaves the flags.
pub(super) fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let (result, carry) = (a << count, (a >> (32 - count)) & 1);
    shifted(cpu, result, count, carry, (result >> 31) ^ carry)
}

/// `shr r, count`.
pub(super) fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    shifted(cpu, a >> count, count, (a >> (count - 1)) & 1, a >> 31)
}

pub(super) fn set_low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

pub(super) fn set_low_word(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

/// `xor r8, r8` on the low byte of `register`.
pub(super) fn clear_low(cpu: &mut CpuAbi, register: impl FnOnce(&mut CpuAbi) -> &mut u32) {
    set_low(register(cpu), 0);
    logic8(cpu, 0);
}

pub(super) fn word(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

pub(super) fn set_word(mem: &mut Guest, addr: u32, v: u16) -> Result<(), GuestFault> {
    mem.write(addr, v.to_le_bytes())
}

/// `[esp + offset]`.
pub(super) fn local(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.esp.wrapping_add(offset)
}

/// `add esp, bytes`.
pub(super) fn release(cpu: &mut CpuAbi, bytes: u32) {
    cpu.esp = add(cpu, cpu.esp, bytes);
}

/// `sub esp, bytes`.
pub(super) fn reserve(cpu: &mut CpuAbi, bytes: u32) {
    sub_flags(cpu, cpu.esp, bytes, 32);
    cpu.esp = cpu.esp.wrapping_sub(bytes);
}

/// `mov al, 1; ret bytes`.
pub(super) fn succeed(cpu: &mut CpuAbi, mem: &Guest, bytes: u32) -> Step {
    set_low(&mut cpu.eax, 1);
    mem.ret(cpu, bytes)
}

/// `movss xmm, m32`.
pub(super) fn load(
    cpu: &mut CpuAbi,
    mem: &Guest,
    register: usize,
    addr: u32,
) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(addr)?).to_le_bytes();
    Ok(())
}

/// `movss m32, xmm`.
pub(super) fn store(
    cpu: &CpuAbi,
    mem: &mut Guest,
    addr: u32,
    register: usize,
) -> Result<(), GuestFault> {
    let x = cpu.xmm[register];
    mem.write(addr, [x[0], x[1], x[2], x[3]])
}

/// `comiss xmm, source`, answering whether `ja` is taken.
pub(super) fn above(
    cpu: &mut CpuAbi,
    pc: u32,
    register: usize,
    source: u32,
) -> Result<bool, GuestFault> {
    let low = u128::from_le_bytes(cpu.xmm[register]) as u32;
    let args = [u128::from(low), source.into()];
    let flags = ir::interp::sse_op(&mut cpu.mxcsr, SseOp::Comiss, &args)
        .map_err(|_| simd_fault(pc))? as u32;
    cpu.eflags = cpu.eflags & !0x8d5 | flags;
    cpu.eflags_defined |= 0x8d5;
    Ok(cpu.eflags & 0x41 == 0)
}

struct Operands<'a> {
    mem: &'a mut Guest,
    pc: u32,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.mem
            .read_bytes_from(self.pc, addr, buf, 1)
            .map_err(|fault| {
                self.fault = Some(fault);
                addr
            })
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.mem
            .write_bytes_from(self.pc, addr, data, 1)
            .map_err(|fault| {
                self.fault = Some(fault);
                addr
            })
    }
}

/// The retail x87 instruction `bytes` at `pc`, its memory operand at
/// `operand`, with its last-instruction record.
pub(super) fn x87(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    bytes: &[u8],
    operand: u32,
) -> Result<(), GuestFault> {
    // All x87 instructions in these methods wait. Check ES before reading
    // memory, preserving the raiser's FIP/FOP/FDP on a deferred #MF.
    if cpu.x87.status & SW_ES != 0 {
        return Err(raise(pc, PENDING));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut state = lifted::cpu::to_interp(cpu);
    let mut io = Operands {
        mem,
        pc,
        fault: None,
    };
    // A suppressed operation commits its status, including ES, but no
    // store or pop. A failed store or unmodelled precision, overflow or
    // underflow exception commits nothing, including the instruction record.
    if recomp::x87::exec(&mut state, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or_else(|| raise(pc, UNMODELLED)));
    }
    let done = lifted::cpu::from_interp(&state);
    cpu.x87 = done.x87;
    cpu.eflags = done.eflags;
    cpu.eflags_defined = done.eflags_defined;
    cpu.x87.instruction_pointer = pc;
    cpu.x87.instruction_selector = GUEST_CS;
    cpu.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if (0..ins.op_count()).any(|i| ins.op_kind(i) == OpKind::Memory) {
        cpu.x87.data_pointer = operand;
        cpu.x87.data_selector = GUEST_DS;
    }
    Ok(())
}

// Descriptions.

/// Asks the event for a number through its virtual method `+0x1c`, then
/// formats it.
pub(super) fn describe(
    at: u32,
    entry: u32,
    format: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Step {
    match at {
        0 => {
            cpu.edx = mem.u32(local(cpu, 0xc))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.edx)?;
            for _ in 0..2 {
                cpu.edx = mem.u32(local(cpu, 0x14))?;
                push(cpu, mem, cpu.edx)?;
            }
            let method = mem.u32(cpu.eax.wrapping_add(0x1c))?;
            mem.call(cpu, method, entry + 0x16)
        }
        0x16 => {
            cpu.edi = mem.u32(local(cpu, 0x18))?;
            cpu.esi = mem.u32(local(cpu, 0x1c))?;
            reserve(cpu, 8);
            x87(cpu, mem, entry + 0x21, &[0xdd, 0x1c, 0x24], cpu.esp)?;
            push(cpu, mem, format)?;
            mem.call(cpu, 0x11_c9c0, entry + 0x2e)
        }
        _ => {
            release(cpu, 0xc);
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0x14)
        }
    }
}

/// Formats the effect's scale: looked up when the effect has one, else the
/// default.
pub(super) fn describe_creation(
    at: u32,
    entry: u32,
    format: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Step {
    match at {
        0 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(local(cpu, 8))?;
            cpu.eax = word(mem, cpu.ecx.wrapping_add(4))? as i16 as u32;
            load(cpu, mem, 0, 0x45_dbcc)?;
            cpu.eax = imul(cpu, cpu.eax, 0x4c);
            cpu.eax = add(cpu, cpu.eax, 0x4c_ef68);
            store(cpu, mem, cpu.esp, 0)?;
            load(cpu, mem, 0, cpu.eax)?;
            if !above(cpu, entry + 0x22, 0, mem.u32(0x45_dbd8)?)? {
                cpu.edx = mem.u32(local(cpu, 0xc))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                for value in [0, cpu.edx, cpu.eax, cpu.ecx, 1] {
                    push(cpu, mem, value)?;
                }
                return mem.call(cpu, 0x0a_a4d0, entry + 0x3e);
            }
        }
        0x3e => store(cpu, mem, cpu.esp, 0)?,
        _ => {
            release(cpu, 0xc);
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            return mem.ret(cpu, 0x10);
        }
    }
    x87(cpu, mem, entry + 0x43, &[0xd9, 0x04, 0x24], cpu.esp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(local(cpu, 0x18))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(local(cpu, 0x18))?;
    reserve(cpu, 8);
    x87(cpu, mem, entry + 0x53, &[0xdd, 0x1c, 0x24], cpu.esp)?;
    push(cpu, mem, format)?;
    mem.call(cpu, 0x11_c9c0, entry + 0x60)
}
