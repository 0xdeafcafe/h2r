//! The guest state the agent bodies act on, one method per instruction
//! effect. SSE rounds through the guest's MXCSR. A memory operand is read
//! first, so a faulting read leaves flags and SSE state untouched.

use std::sync::Arc;

use super::Trap;
use runtime::events::GuestException;
use runtime::{CpuAbi, Guest, Runtime, TransferAbi};
use sim_collision_bridge::glue::{add_flags, inc_flags, logic_flags, sub_flags};

pub(super) type Step = Result<TransferAbi, Trap>;
pub(super) type Fault<T = ()> = Result<T, Trap>;

const CF: u32 = 1;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;

/// The profiling stream: its write cursor and end. A record is a name, the
/// time-stamp counter's low word and a spare word.
pub(super) const CURSOR: u32 = 0x0048_0154;
pub(super) const LIMIT: u32 = 0x0048_0158;
/// Where a register of the file is, for [`M::stamp`].
pub(super) type Register = fn(&mut CpuAbi) -> &mut u32;
pub(super) const EAX: Register = |c| &mut c.eax;
pub(super) const ECX: Register = |c| &mut c.ecx;
pub(super) const EDX: Register = |c| &mut c.edx;

pub(super) struct M<'a> {
    pub c: &'a mut CpuAbi,
    pub g: &'a mut Guest,
    rt: &'a Arc<Runtime>,
    /// The instruction [`M::at`] named last.
    pc: u32,
}

impl<'a> M<'a> {
    pub fn new(c: &'a mut CpuAbi, g: &'a mut Guest, rt: &'a Arc<Runtime>) -> Self {
        M { c, g, rt, pc: 0 }
    }

    // ---- memory and stack ----

    pub fn r32(&self, a: u32) -> Fault<u32> {
        self.g.u32(a).map_err(Into::into)
    }

    pub fn r8(&self, a: u32) -> Fault<u8> {
        Ok(self.g.read::<1>(a)?[0])
    }

    pub fn w32(&mut self, a: u32, v: u32) -> Fault {
        self.g.set_u32(a, v).map_err(Into::into)
    }

    pub fn w8(&mut self, a: u32, v: u8) -> Fault {
        self.g.set_u8(a, v).map_err(Into::into)
    }

    /// `[esp+offset]`.
    pub fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
    }

    /// `[ebp+offset]`; a negative offset wraps.
    pub fn bp(&self, offset: i32) -> u32 {
        self.c.ebp.wrapping_add_signed(offset)
    }

    /// `dword ptr [esp+offset]`.
    pub fn s(&self, offset: u32) -> Fault<u32> {
        self.r32(self.sp(offset))
    }

    /// `mov [esp+offset],v`.
    pub fn set_s(&mut self, offset: u32, v: u32) -> Fault {
        self.w32(self.sp(offset), v)
    }

    /// `dword ptr [ebp+offset]`.
    pub fn arg(&self, offset: u32) -> Fault<u32> {
        self.r32(self.c.ebp.wrapping_add(offset))
    }

    pub fn push(&mut self, v: u32) -> Fault {
        let esp = self.c.esp.wrapping_sub(4);
        self.w32(esp, v)?;
        self.c.esp = esp;
        Ok(())
    }

    pub fn pop(&mut self) -> Fault<u32> {
        let v = self.r32(self.c.esp)?;
        self.c.esp = self.c.esp.wrapping_add(4);
        Ok(v)
    }

    /// `push ebp; mov ebp,esp; and esp,-16`.
    pub fn align_frame(&mut self) -> Fault {
        self.push(self.c.ebp)?;
        self.c.ebp = self.c.esp;
        self.c.esp &= !0xf;
        let esp = self.c.esp;
        logic_flags(self.c, esp);
        Ok(())
    }

    /// `mov esp,ebp; pop ebp; ret pop`.
    pub fn leave(&mut self, pop: u32) -> Step {
        self.c.esp = self.c.ebp;
        self.c.ebp = self.pop()?;
        self.ret(pop)
    }

    pub fn ret(&mut self, pop: u32) -> Step {
        self.g.ret(self.c, pop).map_err(Into::into)
    }

    pub fn call(&mut self, target: u32, resume: u32) -> Step {
        self.g.call(self.c, target, resume).map_err(Into::into)
    }

    /// `call dword ptr [a]`.
    pub fn call_at(&mut self, a: u32, resume: u32) -> Step {
        let target = self.r32(a)?;
        self.call(target, resume)
    }

    // ---- exception frames ----

    /// `push -1; push handler; mov eax,fs:[0]; push eax; mov fs:[0],esp`.
    pub fn seh(&mut self, handler: u32) -> Fault {
        self.push(u32::MAX)?;
        self.push(handler)?;
        self.c.eax = self.r32(self.c.fs_base)?;
        self.push(self.c.eax)?;
        self.w32(self.c.fs_base, self.c.esp)
    }

    /// The same record with the old head read before the handler is pushed.
    pub fn seh_late(&mut self, handler: u32) -> Fault {
        self.push(u32::MAX)?;
        self.c.eax = self.r32(self.c.fs_base)?;
        self.push(handler)?;
        self.push(self.c.eax)?;
        self.w32(self.c.fs_base, self.c.esp)
    }

    /// `mov fs:[0],ecx`.
    pub fn unlink(&mut self) -> Fault {
        self.w32(self.c.fs_base, self.c.ecx)
    }

    // ---- the profiling stream ----

    /// Write `mark` at `record`, read the time-stamp counter into EDX:EAX,
    /// and pass its low word through `slot` and `into` to the record.
    pub fn stamp(&mut self, record: u32, mark: u32, slot: u32, into: Register) -> Fault {
        self.w32(record, mark)?;
        let now = self.rt.read_tsc();
        (self.c.eax, self.c.edx) = (now as u32, (now >> 32) as u32);
        self.w32(slot, self.c.eax)?;
        let low = self.r32(slot)?;
        *into(self.c) = low;
        self.w32(record.wrapping_add(4), low)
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

    /// `cmp byte ptr [a],0`.
    pub fn cmp8(&mut self, v: u8) {
        sub_flags(self.c, u32::from(v), 0, 8);
    }

    pub fn add_esp(&mut self, n: u32) {
        self.c.esp = self.add(self.c.esp, n);
    }

    pub fn sub_esp(&mut self, n: u32) {
        self.c.esp = self.sub(self.c.esp, n);
    }

    pub fn and(&mut self, a: u32, b: u32) -> u32 {
        logic_flags(self.c, a & b);
        a & b
    }

    pub fn or(&mut self, a: u32, b: u32) -> u32 {
        logic_flags(self.c, a | b);
        a | b
    }

    pub fn xor(&mut self, a: u32, b: u32) -> u32 {
        logic_flags(self.c, a ^ b);
        a ^ b
    }

    pub fn test(&mut self, v: u32) {
        logic_flags(self.c, v);
    }

    pub fn test8(&mut self, v: u8) {
        logic_flags(self.c, v as i8 as u32);
    }

    pub fn inc(&mut self, a: u32) -> u32 {
        inc_flags(self.c, a);
        a.wrapping_add(1)
    }

    /// `dec`: the flags of a subtraction with CF preserved.
    pub fn dec(&mut self, a: u32) -> u32 {
        let carry = self.c.eflags & CF;
        let defined = self.c.eflags_defined & CF;
        sub_flags(self.c, a, 1, 32);
        self.c.eflags = self.c.eflags & !CF | carry;
        self.c.eflags_defined = self.c.eflags_defined & !CF | defined;
        a.wrapping_sub(1)
    }

    fn shifted(&mut self, value: u32, carry: bool, overflow: bool, count: u32) -> u32 {
        logic_flags(self.c, value);
        self.c.eflags = self.c.eflags & !(CF | OF) | u32::from(carry);
        self.c.eflags_defined |= CF;
        if count == 1 {
            self.c.eflags |= u32::from(overflow) << 11;
            self.c.eflags_defined |= OF;
        } else {
            // Undefined, so 0.
            self.c.eflags_defined &= !OF;
        }
        value
    }

    /// `shl a,count` for a count from 1 to 31.
    pub fn shl(&mut self, a: u32, count: u32) -> u32 {
        let value = a << count;
        let carry = a >> (32 - count) & 1 != 0;
        self.shifted(value, carry, (value >> 31 != 0) != carry, count)
    }

    pub fn shr(&mut self, a: u32, count: u32) -> u32 {
        self.shifted(a >> count, a >> (count - 1) & 1 != 0, a >> 31 != 0, count)
    }

    pub fn sar(&mut self, a: u32, count: u32) -> u32 {
        let value = ((a as i32) >> count) as u32;
        self.shifted(value, a >> (count - 1) & 1 != 0, false, count)
    }

    /// CF and OF report a product that left 32 bits; SF, ZF, AF and PF are
    /// undefined, and read 0.
    fn multiplied(&mut self, wide: i64) {
        let overflow = i64::from(wide as i32) != wide;
        self.c.eflags = self.c.eflags & !0x8d5 | if overflow { CF | OF } else { 0 };
        self.c.eflags_defined = (self.c.eflags_defined | CF | OF) & !0xd4;
    }

    /// `imul v`: the signed product into EDX:EAX.
    pub fn imul_wide(&mut self, v: u32) {
        let wide = i64::from(self.c.eax as i32) * i64::from(v as i32);
        (self.c.eax, self.c.edx) = (wide as u32, (wide >> 32) as u32);
        self.multiplied(wide);
    }

    /// `imul a,b`: the product's low word.
    pub fn imul(&mut self, a: u32, b: u32) -> u32 {
        let wide = i64::from(a as i32) * i64::from(b as i32);
        self.multiplied(wide);
        wide as u32
    }

    pub fn zf(&self) -> bool {
        self.c.eflags & ZF != 0
    }

    pub fn sf(&self) -> bool {
        self.c.eflags & SF != 0
    }

    /// Below: `jb` taken.
    pub fn below(&self) -> bool {
        self.c.eflags & CF != 0
    }

    /// Signed less: `jl` taken.
    pub fn less(&self) -> bool {
        self.sf() != (self.c.eflags & OF != 0)
    }

    pub fn less_or_equal(&self) -> bool {
        self.zf() || self.less()
    }

    // ---- SSE ----

    fn x(&self, r: usize) -> u128 {
        u128::from_le_bytes(self.c.xmm[r])
    }

    fn set_x(&mut self, r: usize, v: u128) {
        self.c.xmm[r] = v.to_le_bytes();
    }

    /// Name the instruction about to make the first 16-byte access through a
    /// pointer the caller supplies.
    pub fn at(&mut self, pc: u32) {
        self.pc = pc;
    }

    fn aligned(&self, a: u32) -> Fault {
        if a & 0xf != 0 {
            return Err(Trap::Exception(self.pc, GuestException::GeneralProtection));
        }
        Ok(())
    }

    /// `movaps xmm[r],[a]`.
    pub fn load(&mut self, r: usize, a: u32) -> Fault {
        self.aligned(a)?;
        self.c.xmm[r] = self.g.read(a)?;
        Ok(())
    }

    /// `movaps [a],xmm[r]`.
    pub fn store(&mut self, a: u32, r: usize) -> Fault {
        self.aligned(a)?;
        self.g.write(a, self.c.xmm[r]).map_err(Into::into)
    }

    /// `movss xmm[r],[a]`: the upper lanes clear.
    pub fn load_ss(&mut self, r: usize, a: u32) -> Fault {
        let v = self.r32(a)?;
        self.set_x(r, u128::from(v));
        Ok(())
    }

    pub fn mov(&mut self, to: usize, from: usize) {
        self.c.xmm[to] = self.c.xmm[from];
    }

    pub fn zero(&mut self, r: usize) {
        self.c.xmm[r] = [0; 16];
    }

    pub fn xorps(&mut self, r: usize, s: usize) {
        self.set_x(r, self.x(r) ^ self.x(s));
    }

    /// `shufps xmm[to],xmm[from],order`.
    pub fn shuf(&mut self, to: usize, from: usize, order: u32) {
        let (a, b) = (self.x(to), self.x(from));
        let pick =
            |v: u128, at: u32| (v >> (32 * (order >> (2 * at) & 3)) & 0xffff_ffff) << (32 * at);
        self.set_x(to, pick(a, 0) | pick(a, 1) | pick(b, 2) | pick(b, 3));
    }

    fn math(&mut self, pc: u32, r: usize, v: Result<u128, simd::Xm>) -> Fault {
        let v = v.map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
        self.set_x(r, v);
        Ok(())
    }

    pub fn addps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s));
        let v = simd::addps(&mut self.c.mxcsr, a, b);
        self.math(pc, r, v)
    }

    pub fn mulps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s));
        let v = simd::mulps(&mut self.c.mxcsr, a, b);
        self.math(pc, r, v)
    }

    pub fn minps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s));
        let v = simd::minps(&mut self.c.mxcsr, a, b);
        self.math(pc, r, v)
    }

    pub fn maxps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s));
        let v = simd::maxps(&mut self.c.mxcsr, a, b);
        self.math(pc, r, v)
    }
}
