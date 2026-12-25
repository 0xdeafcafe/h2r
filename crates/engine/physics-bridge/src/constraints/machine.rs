//! The guest state these bodies act on, one method per instruction effect.
//! EIP is set to the retail instruction before anything that can fault. SSE
//! rounds through the guest's MXCSR and x87 runs on the guest's stack.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use x87::abi::{self as fp, src_kind, status};

use crate::callback_abi::{
    GENERAL_PROTECTION, SIMD_EXCEPTION, X87_EXCEPTION, X87_UNMODELLED, add_flags, dec, imul,
    inc_flags, logic_flags, sub_flags,
};

const CF: u32 = 1;
const PF: u32 = 1 << 2;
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
        self.c.eip = pc;
        Ok(())
    }

    // ---- stack and transfers ----

    /// `esp + offset`.
    pub fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
    }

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

    /// `mov esp, ebp; pop ebp; ret pops`, the first at `pc`.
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

    pub fn dec(&mut self, value: u32) -> u32 {
        dec(self.c, value)
    }

    pub fn equal(&self) -> bool {
        self.c.eflags & ZF != 0
    }

    pub fn negative(&self) -> bool {
        self.c.eflags & SF != 0
    }

    pub fn less(&self) -> bool {
        self.negative() != (self.c.eflags & OF != 0)
    }

    pub fn parity(&self) -> bool {
        self.c.eflags & PF != 0
    }

    pub fn inc(&mut self, value: u32) -> u32 {
        inc_flags(self.c, value);
        value.wrapping_add(1)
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
        // SF, ZF and PF of the word; the auxiliary and overflow bits follow.
        sub_flags(self.c, result.into(), 0, 16);
        let overflow = if up {
            result == 0x8000
        } else {
            value == 0x8000
        };
        self.c.eflags |= u32::from((value ^ result) & 0x10) | if overflow { OF } else { 0 } | carry;
        self.c.eflags_defined = self.c.eflags_defined & !CF | valid;
        result
    }

    /// `shl value, count` with `1 < count < 32`: OF and AF are undefined.
    pub fn shl(&mut self, value: u32, count: u32) -> u32 {
        let result = value << count;
        logic_flags(self.c, result);
        self.c.eflags |= value >> (32 - count) & 1;
        self.c.eflags_defined &= !OF;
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
        self.aligned(pc, at)?;
        self.c.xmm[register] = self.g.read(at)?;
        Ok(())
    }

    /// `movaps [at], register`.
    pub fn store_ps(&mut self, pc: u32, register: usize, at: u32) -> R {
        self.aligned(pc, at)?;
        let value = self.c.xmm[register];
        Ok(self.g.write(at, value)?)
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

    /// A packed operation. An unmasked exception leaves the register as it
    /// was.
    pub fn packed(&mut self, pc: u32, operation: Packed, register: usize, source: usize) -> R {
        let (value, operand) = (self.x(register), self.x(source));
        let Ok(result) = operation(&mut self.c.mxcsr, value, operand) else {
            return Err(self.signal(pc, SIMD_EXCEPTION));
        };
        self.set_x(register, result);
        Ok(())
    }

    pub fn scalar(&mut self, pc: u32, operation: Scalar, register: usize, source: usize) -> R {
        let (value, operand) = (self.x(register), lane(self.x(source), 0));
        let Ok(result) = operation(&mut self.c.mxcsr, value, operand) else {
            return Err(self.signal(pc, SIMD_EXCEPTION));
        };
        self.set_x(register, result);
        Ok(())
    }

    /// `rsqrtss register, source`, which raises nothing.
    pub fn rsqrtss(&mut self, register: usize, source: usize) {
        let value = simd::rsqrtss(self.x(register), lane(self.x(source), 0));
        self.set_x(register, value);
    }

    // ---- x87 ----

    /// The check a waiting instruction makes before it reads its operand.
    fn operand(&mut self, pc: u32, at: u32) -> R<u32> {
        if fp::wait(&self.c.x87) == status::MF {
            return Err(self.signal(pc, X87_EXCEPTION));
        }
        self.r32(pc, at)
    }

    /// Record a finished instruction, its opcode and its memory operand.
    fn mark(&mut self, pc: u32, fop: u16, operand: Option<u32>, code: u32) -> R {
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

    /// `fld dword [at]`.
    pub fn fld(&mut self, pc: u32, fop: u16, at: u32) -> R {
        let bits = self.operand(pc, at)?;
        let code = fp::ld_f32(&mut self.c.x87, bits);
        self.mark(pc, fop, Some(at), code)
    }

    /// `fld st(i)`.
    pub fn fld_st(&mut self, pc: u32, i: u16) -> R {
        let code = fp::ld_st(&mut self.c.x87, i.into());
        self.mark(pc, 0x1c0 + i, None, code)
    }

    /// `fmul st, st(i)`.
    pub fn fmul_st(&mut self, pc: u32, i: u16) -> R {
        let code = fp::arith(
            &mut self.c.x87,
            fp::arith_op::MUL,
            0,
            src_kind::ST,
            i.into(),
        );
        self.mark(pc, 0x0c8 + i, None, code)
    }

    /// An arithmetic instruction with a dword operand.
    pub fn farith(&mut self, pc: u32, fop: u16, operation: u32, at: u32) -> R {
        let bits = self.operand(pc, at)?;
        let code = fp::arith(&mut self.c.x87, operation, 0, src_kind::F32, bits.into());
        self.mark(pc, fop, Some(at), code)
    }

    /// `fabs` and `fsqrt`.
    pub fn funary(&mut self, pc: u32, fop: u16, operation: u32) -> R {
        let code = fp::unary(&mut self.c.x87, operation);
        self.mark(pc, fop, None, code)
    }

    /// `fstp dword [at]`. A faulting or suppressed write leaves the stack as
    /// it was.
    pub fn fstp(&mut self, pc: u32, fop: u16, at: u32) -> R {
        let (code, store) = fp::st_f32(&self.c.x87, 0);
        match code {
            status::OK => {
                self.w32(pc, at, store.value)?;
                fp::store_commit(&mut self.c.x87, store.status, true);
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

    /// `fcompp`, and `fucompp` when `quiet`.
    pub fn fcompp(&mut self, pc: u32, quiet: bool) -> R {
        let (kind, fop) = if quiet { (1, 0x2e9) } else { (0, 0x6d9) };
        let code = fp::cmp(&mut self.c.x87, kind, src_kind::ST, 1, 2, false);
        self.mark(pc, fop, None, code)
    }

    /// `fnstsw ax; test ah, mask`.
    pub fn fnstsw_test(&mut self, mask: u8) {
        self.c.eax = self.c.eax & !0xffff | u32::from(self.c.x87.status);
        self.test8((self.c.eax >> 8) as u8 & mask);
    }
}
