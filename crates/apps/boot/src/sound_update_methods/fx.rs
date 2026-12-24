//! Retail's integer, SSE and x87 effects, faults included.

use super::{Access, Step, Trap};
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions, OpKind};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Guest, GuestFault};

// Integer effects.

pub(super) const CF: u32 = 1;
pub(super) const PF: u32 = 4;
pub(super) const ZF: u32 = 0x40;
pub(super) const DF: u32 = 0x400;
pub(super) const OF: u32 = 0x800;
pub(super) const STATUS: u32 = 0x8d5;

pub(super) fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[esp + offset]`.
pub(super) fn stack(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(c.esp, offset))
}

pub(super) fn store(c: &CpuAbi, m: &mut Guest, offset: u32, value: u32) -> Access {
    m.set_u32(at(c.esp, offset), value)
}

pub(super) fn low8(reg: u32, byte: u8) -> u32 {
    reg & !0xff | u32::from(byte)
}

pub(super) fn low16(reg: u32, word: u16) -> u32 {
    reg & !0xffff | u32::from(word)
}

pub(super) fn sx8(byte: u8) -> u32 {
    byte as i8 as u32
}

pub(super) fn sx16(word: u16) -> u32 {
    word as i16 as u32
}

pub(super) fn logic(c: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(c, v);
    v
}

/// A byte's logic flags: those of its sign extension.
pub(super) fn logic8(c: &mut CpuAbi, v: u8) -> u8 {
    logic_flags(c, sx8(v));
    v
}

pub(super) fn zero(c: &mut CpuAbi) -> u32 {
    logic(c, 0)
}

pub(super) fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

pub(super) fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

pub(super) fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

pub(super) fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

pub(super) fn sub_esp(c: &mut CpuAbi, bytes: u32) {
    c.esp = sub(c, c.esp, bytes);
}

pub(super) fn add_esp(c: &mut CpuAbi, bytes: u32) {
    c.esp = add(c, c.esp, bytes);
}

pub(super) fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec`, which keeps CF.
pub(super) fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = (c.eflags & !CF) | carry;
    c.eflags_defined = (c.eflags_defined & !CF) | defined;
    a.wrapping_sub(1)
}

/// A shift's flags over its result's: OF is defined only for a count of one.
pub(super) fn shifted(c: &mut CpuAbi, carry: u32, overflow: u32, count: u32) {
    c.eflags = (c.eflags & !(CF | OF)) | carry;
    c.eflags_defined |= CF;
    if count == 1 {
        c.eflags |= overflow << 11;
        c.eflags_defined |= OF;
    } else {
        c.eflags_defined &= !OF;
    }
}

/// `shl`; a zero count leaves the flags.
pub(super) fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let (result, carry) = (value << count, (value >> (32 - count)) & 1);
    logic_flags(c, result);
    shifted(c, carry, (result >> 31) ^ carry, count);
    result
}

/// `shr` by a fixed count of 1 to 31.
pub(super) fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value >> count;
    logic_flags(c, result);
    shifted(c, (value >> (count - 1)) & 1, value >> 31, count);
    result
}

/// `op byte [address], operand`: a faulting store leaves the flags.
pub(super) fn byte_op(
    c: &mut CpuAbi,
    m: &mut Guest,
    address: u32,
    op: impl FnOnce(u8) -> u8,
) -> Access {
    let result = op(m.u8(address)?);
    m.set_u8(address, result)?;
    logic8(c, result);
    Ok(())
}

/// `test byte [address], mask` or `test reg8, reg8`: whether any bit is set.
pub(super) fn test8(c: &mut CpuAbi, value: u8) -> bool {
    logic8(c, value) != 0
}

pub(super) fn step(c: &CpuAbi) -> u32 {
    if c.eflags & DF != 0 {
        4_u32.wrapping_neg()
    } else {
        4
    }
}

/// `rep movsd`.
pub(super) fn copy(c: &mut CpuAbi, m: &mut Guest) -> Access {
    while c.ecx != 0 {
        let value = m.u32(c.esi)?;
        m.set_u32(c.edi, value)?;
        c.esi = at(c.esi, step(c));
        c.edi = at(c.edi, step(c));
        c.ecx -= 1;
    }
    Ok(())
}

// SSE and x87 effects.

pub(super) fn sse_value(c: &mut CpuAbi, pc: u32, op: SseOp, args: &[u128]) -> Result<u128, Trap> {
    ir::interp::sse_op(&mut c.mxcsr, op, args).map_err(|_| Trap::Event {
        pc,
        code: ShimEvent::SIMD_EXCEPTION,
        arg: 0,
    })
}

pub(super) fn low(c: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(c.xmm[register]) as u32
}

/// `op xmm, source` at `pc`.
pub(super) fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Step {
    let value = u128::from_le_bytes(c.xmm[register]);
    let result = sse_value(c, pc, op, &[value, source.into()])?;
    c.xmm[register] = result.to_le_bytes();
    Ok(())
}

/// `movss xmm, [address]`.
pub(super) fn load(c: &mut CpuAbi, m: &Guest, register: usize, address: u32) -> Access {
    c.xmm[register] = u128::from(m.u32(address)?).to_le_bytes();
    Ok(())
}

/// `movss [address], xmm`.
pub(super) fn save(c: &CpuAbi, m: &mut Guest, register: usize, address: u32) -> Access {
    m.set_u32(address, low(c, register))
}

pub(super) fn movaps(c: &mut CpuAbi, to: usize, from: usize) {
    c.xmm[to] = c.xmm[from];
}

pub(super) fn xorps(c: &mut CpuAbi, register: usize) {
    c.xmm[register] = [0; 16];
}

/// `comiss` or `ucomiss xmm, source` at `pc`.
pub(super) fn compare(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Step {
    let value = u128::from_le_bytes(c.xmm[register]);
    let flags = sse_value(c, pc, op, &[value, source.into()])? as u32;
    c.eflags = c.eflags & !STATUS | flags;
    c.eflags_defined |= STATUS;
    Ok(())
}

/// Whether `ja` is taken.
pub(super) fn above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) == 0
}

/// `op xmm, [address]`.
pub(super) fn sse_m(
    c: &mut CpuAbi,
    m: &Guest,
    pc: u32,
    op: SseOp,
    register: usize,
    address: u32,
) -> Step {
    let source = m.u32(address)?;
    sse(c, pc, op, register, source)
}

/// `lahf`, then `test ah, 0x44`: PF is clear for an ordered equal compare.
pub(super) fn unordered_or_unequal(c: &mut CpuAbi) -> bool {
    let ah = c.eflags & 0xd5 | 2;
    c.eax = c.eax & !0xff00 | ah << 8;
    test8(c, ah as u8 & 0x44);
    c.eflags & PF != 0
}

/// Signed `a <= b` after `cmp a, b`.
pub(super) fn signed_le(a: u32, b: u32) -> bool {
    a as i32 <= b as i32
}

pub(super) fn neg8(c: &mut CpuAbi, value: u8) -> u8 {
    sub_flags(c, 0, value.into(), 8);
    value.wrapping_neg()
}

/// `shr reg8, count` for a count of 1 to 7.
pub(super) fn shr8(c: &mut CpuAbi, value: u8, count: u32) -> u8 {
    let result = value >> count;
    logic8(c, result);
    shifted(
        c,
        u32::from(value >> (count - 1) & 1),
        u32::from(value >> 7),
        count,
    );
    result
}

/// `sar reg8, count` for a count of 2 to 7.
pub(super) fn sar8(c: &mut CpuAbi, value: u8, count: u32) -> u8 {
    let result = ((value as i8) >> count) as u8;
    logic8(c, result);
    shifted(c, u32::from(value >> (count - 1) & 1), 0, count);
    result
}

/// `rep cmpsd`: a fault keeps the finished iterations and the earlier flags.
pub(super) fn compare_dwords(c: &mut CpuAbi, m: &Guest) -> Access {
    let before = (c.eflags, c.eflags_defined);
    while c.ecx != 0 {
        let pair = m.u32(c.esi).and_then(|a| Ok((a, m.u32(c.edi)?)));
        let (a, b) = match pair {
            Ok(pair) => pair,
            Err(fault) => {
                (c.eflags, c.eflags_defined) = before;
                return Err(fault);
            }
        };
        c.esi = at(c.esi, step(c));
        c.edi = at(c.edi, step(c));
        c.ecx -= 1;
        cmp(c, a, b);
        if a != b {
            break;
        }
    }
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

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.0.write_bytes(addr, data, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }
}

/// The retail x87 instruction at `pc`, on the recompiler's state machine with
/// the last-instruction record generated code keeps.
pub(super) fn fpu(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Step {
    let mut bytes = [0; 8];
    m.read_bytes(pc, &mut bytes, 1)?;
    let ins = Decoder::with_ip(32, &bytes, pc.into(), DecoderOptions::NONE).decode();
    // These are all waiting instructions. Check before exec reads the
    // operand so a pending #MF takes priority over a guest page fault.
    if c.x87.status & ir::x87::SW_ES != 0 {
        return Err(Trap::Event {
            pc,
            code: ShimEvent::FP_ERROR,
            arg: c.x87.status.into(),
        });
    }
    let operand = (0..ins.op_count())
        .any(|i| ins.op_kind(i) == OpKind::Memory)
        .then(|| {
            let registers = [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi];
            let base = match ins.memory_base() {
                iced_x86::Register::None => 0,
                register => registers[register.number()],
            };
            at(base, ins.memory_displacement32())
        });
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands(m, None);
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        if let Some(fault) = io.1 {
            return Err(Trap::Memory(fault));
        }
        return Err(Trap::Event {
            pc,
            code: ShimEvent::UNMODELLED,
            arg: 0,
        });
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(operand) = operand {
        interp.x87.data_pointer = operand;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

pub(super) fn fpus(c: &mut CpuAbi, m: &mut Guest, instructions: &[u32]) -> Step {
    instructions.iter().try_for_each(|&pc| fpu(c, m, pc))
}
