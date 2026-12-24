//! The guest state the shape agent bodies act on, one method per instruction
//! effect. SSE rounds through the guest's MXCSR and x87 runs on the guest's
//! stack. A memory operand is read first, so a faulting read leaves flags,
//! SSE and x87 state untouched.

use std::sync::Arc;

use super::Trap;
use runtime::events::GuestException;
use runtime::{CpuAbi, Guest, Runtime, TransferAbi};
use sim_collision_bridge::glue::{add_flags, inc_flags, logic_flags, sub_flags};
use x87::abi::{self as fp, arith_op, src_kind, status};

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
pub(super) const EDX: Register = |c| &mut c.edx;

/// Retail instruction address and the low eleven opcode bits (FOP).
pub(super) type Site = (u32, u16);

fn pending(c: &CpuAbi, pc: u32) -> Trap {
    Trap::Exception(
        pc,
        GuestException::FpError {
            status: c.x87.status,
        },
    )
}

/// A suppressed operation still records its instruction. Register operands
/// leave the last data pointer intact.
fn mark(c: &mut CpuAbi, (pc, opcode): Site, at: Option<u32>, code: u32) -> Fault {
    match code & status::MASK {
        status::OK | status::SUPPRESS => {}
        status::MF => return Err(pending(c, pc)),
        _ => return Err(Trap::Unmodelled(pc)),
    }
    let x = &mut c.x87;
    (x.instruction_pointer, x.instruction_selector, x.opcode) = (pc, 8, opcode);
    if let Some(at) = at {
        (x.data_pointer, x.data_selector) = (at, 0x10);
    }
    Ok(())
}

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

    pub fn r16(&self, a: u32) -> Fault<u16> {
        Ok(u16::from_le_bytes(self.g.read::<2>(a)?))
    }

    pub fn r8(&self, a: u32) -> Fault<u8> {
        Ok(self.g.read::<1>(a)?[0])
    }

    pub fn w32(&mut self, a: u32, v: u32) -> Fault {
        self.g.set_u32(a, v).map_err(Into::into)
    }

    pub fn w16(&mut self, a: u32, v: u16) -> Fault {
        self.g.write(a, v.to_le_bytes()).map_err(Into::into)
    }

    pub fn w8(&mut self, a: u32, v: u8) -> Fault {
        self.g.set_u8(a, v).map_err(Into::into)
    }

    /// `[esp+offset]`.
    pub fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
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

    /// A 16-bit `cmp`.
    pub fn cmp16(&mut self, a: u16, b: u16) {
        sub_flags(self.c, u32::from(a), u32::from(b), 16);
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

    /// `shl a,count` for a count from 2 to 31: OF is undefined and reads 0.
    pub fn shl(&mut self, a: u32, count: u32) -> u32 {
        let value = a << count;
        let carry = a >> (32 - count) & 1;
        logic_flags(self.c, value);
        self.c.eflags = self.c.eflags & !(CF | OF) | carry;
        self.c.eflags_defined = (self.c.eflags_defined | CF) & !OF;
        value
    }

    /// `imul a,b`: the product's low word. CF and OF report a product that
    /// left 32 bits; SF, ZF, AF and PF are undefined, and read 0.
    pub fn imul(&mut self, a: u32, b: u32) -> u32 {
        let wide = i64::from(a as i32) * i64::from(b as i32);
        let overflow = i64::from(wide as i32) != wide;
        self.c.eflags = self.c.eflags & !0x8d5 | if overflow { CF | OF } else { 0 };
        self.c.eflags_defined = (self.c.eflags_defined | CF | OF) & !0xd4;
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

    pub fn store_ss(&mut self, a: u32, r: usize) -> Fault {
        self.w32(a, self.x(r) as u32)
    }

    pub fn mov(&mut self, to: usize, from: usize) {
        self.c.xmm[to] = self.c.xmm[from];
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

    /// `movaps to,from; shufps to,from,order`.
    pub fn spread(&mut self, to: usize, from: usize, order: u32) {
        self.mov(to, from);
        self.shuf(to, from, order);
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

    pub fn subps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s));
        let v = simd::subps(&mut self.c.mxcsr, a, b);
        self.math(pc, r, v)
    }

    pub fn mulps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s));
        let v = simd::mulps(&mut self.c.mxcsr, a, b);
        self.math(pc, r, v)
    }

    pub fn addss(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s) as u32);
        let v = simd::addss(&mut self.c.mxcsr, a, b);
        self.math(pc, r, v)
    }

    // ---- x87 ----

    fn x87<T>(&mut self, body: impl FnOnce(&mut fp::X87Abi) -> T) -> T {
        let r = &mut self.c.x87;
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

    /// The wait on a memory-source instruction precedes its load.
    fn operand(&self, site: Site, a: u32) -> Fault<u32> {
        if self.c.x87.status & 0x80 != 0 {
            return Err(pending(self.c, site.0));
        }
        self.r32(a)
    }

    /// `fld dword ptr [a]`.
    pub fn fld(&mut self, site: Site, a: u32) -> Fault {
        let bits = self.operand(site, a)?;
        let code = self.x87(|x| fp::ld_f32(x, bits));
        mark(self.c, site, Some(a), code)
    }

    fn arith(&mut self, site: Site, op: u32, a: u32) -> Fault {
        let bits = u64::from(self.operand(site, a)?);
        let code = self.x87(|x| fp::arith(x, op, 0, src_kind::F32, bits));
        mark(self.c, site, Some(a), code)
    }

    pub fn fadd(&mut self, site: Site, a: u32) -> Fault {
        self.arith(site, arith_op::ADD, a)
    }

    pub fn fsub(&mut self, site: Site, a: u32) -> Fault {
        self.arith(site, arith_op::SUB, a)
    }

    pub fn fmul(&mut self, site: Site, a: u32) -> Fault {
        self.arith(site, arith_op::MUL, a)
    }

    /// `fstp st(0)`.
    pub fn fdrop(&mut self, site: Site) -> Fault {
        let code = self.x87(|x| fp::st_st(x, 0, true));
        mark(self.c, site, None, code)
    }

    /// `fstp dword ptr [a]`: a faulting write leaves the x87 state untouched.
    pub fn fstp(&mut self, site: Site, a: u32) -> Fault {
        let (code, value, word) = self.x87(|x| {
            let (code, store) = fp::st_f32(x, 0);
            (code, store.value, store.status)
        });
        match code {
            status::OK => {
                self.w32(a, value)?;
                self.x87(|x| fp::store_commit(x, word, true));
            }
            status::SUPPRESS => self.x87(|x| fp::store_commit(x, word, false)),
            _ => {}
        }
        mark(self.c, site, Some(a), code)
    }
}
