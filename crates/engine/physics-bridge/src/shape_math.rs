//! The guest state for collision shape and constraint calculations, one method
//! per instruction effect. EIP is set to the retail instruction before each
//! access, SSE rounds through the guest's MXCSR and x87 runs on the guest's
//! stack.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use x87::abi::{self as fp, src_kind, status};

use crate::callback_abi::{
    GENERAL_PROTECTION, SIMD_EXCEPTION, X87_EXCEPTION, X87_UNMODELLED, add_flags, imul, inc_flags,
    logic_flags, sub_flags,
};

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const DF: u32 = 1 << 10;
const OF: u32 = 1 << 11;

/// Why a body stopped early.
pub(super) enum Trap {
    Memory(GuestFault),
    /// An exception the adapter raises once the memory borrow ends.
    Signal(TransferAbi),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

pub(super) type R<T = ()> = Result<T, Trap>;
pub(super) type Step = R<TransferAbi>;

pub(super) fn run(
    body: fn(&mut M, u32) -> Step,
    pc: u32,
    c: &mut CpuAbi,
    g: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match body(&mut M { c, g }, pc) {
        Ok(transfer) | Err(Trap::Signal(transfer)) => Ok(transfer),
        Err(Trap::Memory(fault)) => Err(fault),
    }
}

pub(super) struct M<'a> {
    pub c: &'a mut CpuAbi,
    pub g: &'a mut Guest,
}

type Packed = fn(&mut u32, u128, u128) -> Result<u128, simd::Xm>;
type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

fn lane(value: u128, index: u32) -> u32 {
    (value >> (32 * index)) as u32
}

impl M<'_> {
    fn signal(&mut self, pc: u32, transfer: TransferAbi) -> Trap {
        self.c.eip = pc;
        Trap::Signal(transfer)
    }

    // ---- memory ----

    pub fn r32(&mut self, pc: u32, at: u32) -> R<u32> {
        self.c.eip = pc;
        Ok(self.g.u32(at)?)
    }

    pub fn w32(&mut self, pc: u32, at: u32, value: u32) -> R {
        self.c.eip = pc;
        Ok(self.g.set_u32(at, value)?)
    }

    pub fn r16(&mut self, pc: u32, at: u32) -> R<u16> {
        self.c.eip = pc;
        Ok(self.g.u16(at)?)
    }

    pub fn w16(&mut self, pc: u32, at: u32, value: u16) -> R {
        self.c.eip = pc;
        Ok(self.g.set_u16(at, value)?)
    }

    pub fn r8(&mut self, pc: u32, at: u32) -> R<u8> {
        self.c.eip = pc;
        Ok(self.g.u8(at)?)
    }

    pub fn w8(&mut self, pc: u32, at: u32, value: u8) -> R {
        self.c.eip = pc;
        Ok(self.g.set_u8(at, value)?)
    }

    /// A misaligned 16-byte operand is `#GP`, raised before the access.
    fn aligned(&mut self, pc: u32, at: u32) -> R {
        if at & 0xf != 0 {
            return Err(self.signal(pc, GENERAL_PROTECTION));
        }
        Ok(())
    }

    pub fn r128(&mut self, pc: u32, at: u32) -> R<u128> {
        self.aligned(pc, at)?;
        self.c.eip = pc;
        Ok(u128::from_le_bytes(self.g.read(at)?))
    }

    pub fn w128(&mut self, pc: u32, at: u32, value: u128) -> R {
        self.aligned(pc, at)?;
        self.c.eip = pc;
        Ok(self.g.write(at, value.to_le_bytes())?)
    }

    // ---- stack and transfers ----

    /// `esp + offset`.
    pub fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
    }

    /// `[esp + offset]`.
    pub fn stack(&mut self, pc: u32, offset: u32) -> R<u32> {
        self.r32(pc, self.sp(offset))
    }

    /// `[ebp + offset]`.
    pub fn arg(&mut self, pc: u32, offset: u32) -> R<u32> {
        self.r32(pc, self.c.ebp.wrapping_add(offset))
    }

    pub fn push(&mut self, pc: u32, value: u32) -> R {
        let esp = self.sp(4u32.wrapping_neg());
        self.w32(pc, esp, value)?;
        self.c.esp = esp;
        Ok(())
    }

    pub fn pop(&mut self, pc: u32) -> R<u32> {
        let value = self.stack(pc, 0)?;
        self.c.esp = self.sp(4);
        Ok(value)
    }

    /// `push ebp; mov ebp, esp; and esp, -16`.
    pub fn frame(&mut self, pc: u32) -> R {
        self.push(pc, self.c.ebp)?;
        self.c.ebp = self.c.esp;
        self.c.esp = self.and(self.c.esp, !0xf);
        Ok(())
    }

    /// `mov esp, ebp; pop ebp; ret pops`.
    pub fn leave(&mut self, pc: u32, pops: u32) -> Step {
        self.c.esp = self.c.ebp;
        self.c.ebp = self.pop(pc + 2)?;
        self.ret(pc + 3, pops)
    }

    pub fn ret(&mut self, pc: u32, pops: u32) -> Step {
        self.c.eip = pc;
        Ok(self.g.ret(self.c, pops)?)
    }

    pub fn call(&mut self, pc: u32, target: u32, resume: u32) -> Step {
        self.c.eip = pc;
        Ok(self.g.call(self.c, target, resume)?)
    }

    /// `call dword ptr [table + slot]`.
    pub fn call_slot(&mut self, pc: u32, table: u32, slot: u32, resume: u32) -> Step {
        let target = self.r32(pc, table.wrapping_add(slot))?;
        self.call(pc, target, resume)
    }

    pub fn jump(&mut self, pc: u32, target: u32) -> Step {
        self.c.eip = pc;
        Ok(TransferAbi::jump(target))
    }

    // ---- integer ----

    pub fn add(&mut self, a: u32, b: u32) -> u32 {
        add_flags(self.c, a, b);
        a.wrapping_add(b)
    }

    pub fn sub(&mut self, a: u32, b: u32) -> u32 {
        sub_flags(self.c, a, b, 32);
        a.wrapping_sub(b)
    }

    pub fn cmp(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a, b, 32);
    }

    pub fn cmp16(&mut self, a: u16, b: u16) {
        sub_flags(self.c, a.into(), b.into(), 16);
    }

    pub fn cmp8(&mut self, a: u8, b: u8) {
        sub_flags(self.c, a.into(), b.into(), 8);
    }

    pub fn and(&mut self, a: u32, b: u32) -> u32 {
        logic_flags(self.c, a & b);
        a & b
    }

    pub fn or(&mut self, a: u32, b: u32) -> u32 {
        logic_flags(self.c, a | b);
        a | b
    }

    /// `test value, value`.
    pub fn test(&mut self, value: u32) -> bool {
        logic_flags(self.c, value);
        value != 0
    }

    pub fn test8(&mut self, value: u8) -> bool {
        logic_flags(self.c, value as i8 as u32);
        value != 0
    }

    /// The signed condition `less` after a compare or test.
    pub fn less(&self) -> bool {
        (self.c.eflags & SF != 0) != (self.c.eflags & OF != 0)
    }

    pub fn less_or_equal(&self) -> bool {
        self.c.eflags & ZF != 0 || self.less()
    }

    pub fn zero_flag(&self) -> bool {
        self.c.eflags & ZF != 0
    }

    pub fn sign_flag(&self) -> bool {
        self.c.eflags & SF != 0
    }

    pub fn parity(&self) -> bool {
        self.c.eflags & PF != 0
    }

    pub fn inc(&mut self, value: u32) -> u32 {
        inc_flags(self.c, value);
        value.wrapping_add(1)
    }

    /// `dec`, which preserves the carry and its validity.
    pub fn dec(&mut self, value: u32) -> u32 {
        let (carry, valid) = (self.c.eflags & CF, self.c.eflags_defined & CF);
        sub_flags(self.c, value, 1, 32);
        self.c.eflags = self.c.eflags & !CF | carry;
        self.c.eflags_defined = self.c.eflags_defined & !CF | valid;
        value.wrapping_sub(1)
    }

    pub fn imul(&mut self, a: u32, b: u32) -> u32 {
        imul(self.c, a, b)
    }

    /// `rep movsd`, one dword at a time so a fault leaves the registers as
    /// far as it got.
    pub fn rep_movsd(&mut self, pc: u32) -> R {
        let step = if self.c.eflags & DF != 0 {
            4u32.wrapping_neg()
        } else {
            4
        };
        while self.c.ecx != 0 {
            let value = self.r32(pc, self.c.esi)?;
            self.w32(pc, self.c.edi, value)?;
            self.c.esi = self.c.esi.wrapping_add(step);
            self.c.edi = self.c.edi.wrapping_add(step);
            self.c.ecx -= 1;
        }
        Ok(())
    }

    /// `inc word` and `dec word`: CF is preserved.
    pub fn step16(&mut self, value: u16, up: bool) -> u16 {
        let (carry, valid) = (self.c.eflags & CF, self.c.eflags_defined & CF);
        let result = if up {
            value.wrapping_add(1)
        } else {
            value.wrapping_sub(1)
        };
        let overflow = if up {
            result == 0x8000
        } else {
            value == 0x8000
        };
        let flags = u32::from((result as u8).count_ones() % 2 == 0) * PF
            | u32::from((value ^ result) & 0x10)
            | u32::from(result == 0) * ZF
            | u32::from(result >> 15 != 0) * SF
            | u32::from(overflow) * OF
            | carry;
        self.c.eflags = self.c.eflags & !(CF | PF | AF | ZF | SF | OF) | flags;
        self.c.eflags_defined = (self.c.eflags_defined | PF | AF | ZF | SF | OF) & !CF | valid;
        result
    }

    /// A shift's flags: AF is undefined, and OF is unless the count is one.
    fn shifted(&mut self, result: u32, carry: u32, overflow: u32, one: bool) {
        let value = carry * CF
            | overflow * OF
            | (result >> 31) * SF
            | u32::from(result == 0) * ZF
            | u32::from((result as u8).count_ones() % 2 == 0) * PF;
        let of = if one { OF } else { 0 };
        let written = CF | PF | ZF | SF | of;
        let undefined = AF | (OF & !of);
        self.c.eflags = self.c.eflags & !(written | undefined) | value & written;
        self.c.eflags_defined = (self.c.eflags_defined | written) & !undefined;
    }

    /// `shl value, count` with `0 < count < 32`.
    pub fn shl(&mut self, value: u32, count: u32) -> u32 {
        let result = value << count;
        let carry = value >> (32 - count) & 1;
        self.shifted(result, carry, (result >> 31) ^ carry, count == 1);
        result
    }

    /// `shr value, count` with `0 < count < 32`.
    pub fn shr(&mut self, value: u32, count: u32) -> u32 {
        let result = value >> count;
        self.shifted(result, value >> (count - 1) & 1, value >> 31, count == 1);
        result
    }

    /// `sar value, count` with `0 < count < 32`.
    pub fn sar(&mut self, value: u32, count: u32) -> u32 {
        let result = ((value as i32) >> count) as u32;
        self.shifted(result, value >> (count - 1) & 1, 0, count == 1);
        result
    }

    // ---- SSE ----

    pub fn x(&self, register: usize) -> u128 {
        u128::from_le_bytes(self.c.xmm[register])
    }

    pub fn set_x(&mut self, register: usize, value: u128) {
        self.c.xmm[register] = value.to_le_bytes();
    }

    /// `movaps register, source`.
    pub fn movaps(&mut self, register: usize, source: usize) {
        self.c.xmm[register] = self.c.xmm[source];
    }

    /// `movaps register, [at]`.
    pub fn load_ps(&mut self, pc: u32, register: usize, at: u32) -> R {
        let value = self.r128(pc, at)?;
        self.set_x(register, value);
        Ok(())
    }

    /// `movaps [at], register`.
    pub fn store_ps(&mut self, pc: u32, register: usize, at: u32) -> R {
        self.w128(pc, at, self.x(register))
    }

    /// `movss register, [at]`, which clears the upper lanes.
    pub fn load_ss(&mut self, pc: u32, register: usize, at: u32) -> R {
        let value = self.r32(pc, at)?;
        self.set_x(register, value.into());
        Ok(())
    }

    /// `movss [at], register`.
    pub fn store_ss(&mut self, pc: u32, register: usize, at: u32) -> R {
        self.w32(pc, at, lane(self.x(register), 0))
    }

    /// `shufps register, source, order`.
    pub fn shufps(&mut self, register: usize, source: usize, order: u8) {
        let (low, high) = (self.x(register), self.x(source));
        let pick = |from: u128, at: u8| u128::from(lane(from, u32::from(order >> at & 3)));
        let value = pick(low, 0) | pick(low, 2) << 32 | pick(high, 4) << 64 | pick(high, 6) << 96;
        self.set_x(register, value);
    }

    pub fn movmskps(&self, register: usize) -> u32 {
        (0..4).fold(0, |mask, i| mask | (lane(self.x(register), i) >> 31) << i)
    }

    /// A packed operation. An unmasked exception leaves the register as it
    /// was.
    pub fn packed(&mut self, pc: u32, operation: Packed, register: usize, operand: u128) -> R {
        let value = self.x(register);
        let Ok(result) = operation(&mut self.c.mxcsr, value, operand) else {
            return Err(self.signal(pc, SIMD_EXCEPTION));
        };
        self.set_x(register, result);
        Ok(())
    }

    pub fn scalar(&mut self, pc: u32, operation: Scalar, register: usize, operand: usize) -> R {
        let (value, operand) = (self.x(register), lane(self.x(operand), 0));
        let Ok(result) = operation(&mut self.c.mxcsr, value, operand) else {
            return Err(self.signal(pc, SIMD_EXCEPTION));
        };
        self.set_x(register, result);
        Ok(())
    }

    pub fn mulps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, simd::mulps, to, self.x(from))
    }

    pub fn addps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, simd::addps, to, self.x(from))
    }

    pub fn subps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, simd::subps, to, self.x(from))
    }

    pub fn addss(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.scalar(pc, simd::addss, to, from)
    }

    pub fn subss(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.scalar(pc, simd::subss, to, from)
    }

    pub fn mulss(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.scalar(pc, simd::mulss, to, from)
    }

    /// `rsqrtss to, from`, the approximation, which raises nothing.
    pub fn rsqrtss(&mut self, to: usize, from: usize) {
        let value = simd::rsqrtss(self.x(to), self.x(from) as u32);
        self.set_x(to, value);
    }

    /// `cmpltps register, source`.
    pub fn cmpltps(&mut self, pc: u32, register: usize, source: usize) -> R {
        let (a, b) = (self.x(register), self.x(source));
        let Ok(result) = simd::cmpps(&mut self.c.mxcsr, a, b, 1) else {
            return Err(self.signal(pc, SIMD_EXCEPTION));
        };
        self.set_x(register, result);
        Ok(())
    }

    // ---- x87 ----

    /// The check a waiting instruction makes before it reads its operand.
    fn wait(&mut self, pc: u32) -> R {
        if fp::wait(&self.c.x87) == status::MF {
            return Err(self.signal(pc, X87_EXCEPTION));
        }
        Ok(())
    }

    /// Record a finished instruction, its opcode and its memory operand.
    pub(crate) fn mark(&mut self, pc: u32, fop: u16, operand: Option<u32>, code: u32) -> R {
        match code & status::MASK {
            status::OK | status::SUPPRESS => {}
            status::MF => return Err(self.signal(pc, X87_EXCEPTION)),
            _ => return Err(self.signal(pc, X87_UNMODELLED)),
        }
        let x = &mut self.c.x87;
        (x.instruction_pointer, x.instruction_selector, x.opcode) = (pc, 8, fop);
        if let Some(at) = operand {
            (x.data_pointer, x.data_selector) = (at, 0x10);
        }
        Ok(())
    }

    pub(crate) fn operand(&mut self, pc: u32, at: u32) -> R<u32> {
        self.wait(pc)?;
        self.r32(pc, at)
    }

    /// `fld dword [at]`.
    pub fn fld(&mut self, pc: u32, fop: u16, at: u32) -> R {
        let bits = self.operand(pc, at)?;
        let code = fp::ld_f32(&mut self.c.x87, bits);
        self.mark(pc, fop, Some(at), code)
    }

    /// `fld st(0)`.
    pub fn fld_top(&mut self, pc: u32) -> R {
        let code = fp::ld_st(&mut self.c.x87, 0);
        self.mark(pc, 0x1c0, None, code)
    }

    /// `fmul st, st(1)`.
    pub fn fmul_next(&mut self, pc: u32) -> R {
        let code = fp::arith(&mut self.c.x87, fp::arith_op::MUL, 0, src_kind::ST, 1);
        self.mark(pc, 0x0c9, None, code)
    }

    /// `fld st(i)`.
    pub fn fld_st(&mut self, pc: u32, i: u32) -> R {
        let code = fp::ld_st(&mut self.c.x87, i);
        self.mark(pc, 0x1c0 + i as u16, None, code)
    }

    /// A register-to-register arithmetic instruction.
    pub fn freg(&mut self, pc: u32, fop: u16, operation: u32, to: u32, from: u32) -> R {
        let code = fp::arith(&mut self.c.x87, operation, to, src_kind::ST, from.into());
        self.mark(pc, fop, None, code)
    }

    /// `fchs`, `fabs` or `fsqrt`.
    pub fn funary(&mut self, pc: u32, fop: u16, operation: u32) -> R {
        let code = fp::unary(&mut self.c.x87, operation);
        self.mark(pc, fop, None, code)
    }

    /// `fadd`, `fsub`, `fmul` and their reversed forms with a dword operand.
    pub fn farith(&mut self, pc: u32, fop: u16, operation: u32, at: u32) -> R {
        let bits = self.operand(pc, at)?;
        let code = fp::arith(&mut self.c.x87, operation, 0, src_kind::F32, bits.into());
        self.mark(pc, fop, Some(at), code)
    }

    /// `fst`/`fstp dword [at]`. A faulting or suppressed write leaves the
    /// stack as it was.
    pub fn fst(&mut self, pc: u32, fop: u16, at: u32, pop: bool) -> R {
        let (code, store) = fp::st_f32(&self.c.x87, 0);
        match code {
            status::OK => {
                self.w32(pc, at, store.value)?;
                fp::store_commit(&mut self.c.x87, store.status, pop);
            }
            status::SUPPRESS => fp::store_commit(&mut self.c.x87, store.status, false),
            _ => {}
        }
        self.mark(pc, fop, Some(at), code)
    }

    /// `fstp st(0)`.
    pub fn fdrop(&mut self, pc: u32) -> R {
        let code = fp::st_st(&mut self.c.x87, 0, true);
        self.mark(pc, 0x5d8, None, code)
    }

    /// `fcomp dword [at]`.
    pub fn fcomp(&mut self, pc: u32, fop: u16, at: u32) -> R {
        let bits = self.operand(pc, at)?;
        let code = fp::cmp(&mut self.c.x87, 0, src_kind::F32, bits.into(), 1, false);
        self.mark(pc, fop, Some(at), code)
    }

    /// `fcomp st(1)`.
    pub fn fcomp_next(&mut self, pc: u32) -> R {
        let code = fp::cmp(&mut self.c.x87, 0, src_kind::ST, 1, 1, false);
        self.mark(pc, 0x0d9, None, code)
    }

    /// `fcompp`.
    pub fn fcompp(&mut self, pc: u32) -> R {
        let code = fp::cmp(&mut self.c.x87, 0, src_kind::ST, 1, 2, false);
        self.mark(pc, 0x6d9, None, code)
    }

    /// `fucompp`.
    pub fn fucompp(&mut self, pc: u32) -> R {
        let code = fp::cmp(&mut self.c.x87, 1, src_kind::ST, 1, 2, false);
        self.mark(pc, 0x2e9, None, code)
    }

    /// `fnstsw ax`.
    pub fn fnstsw(&mut self) {
        self.c.eax = self.c.eax & !0xffff | u32::from(self.c.x87.status);
    }

    /// `test ah, mask`.
    pub fn test_ah(&mut self, mask: u8) -> bool {
        self.test8((self.c.eax >> 8) as u8 & mask)
    }
}
