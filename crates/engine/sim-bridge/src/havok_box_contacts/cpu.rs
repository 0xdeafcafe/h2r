//! The guest state the box-box bodies act on, one method per instruction
//! effect. SSE rounds through the guest's MXCSR and x87 runs on the guest's
//! stack. A memory operand is read first, so a faulting read leaves flags,
//! SSE and x87 state untouched.

use super::{GuestException, Trap};
use runtime::{CpuAbi, Guest, TransferAbi};
use sim_collision_bridge::glue::{add_flags, inc_flags, logic_flags, sub_flags};
use x87::abi::{self as fp, ARITH_POP, arith_op, src_kind, status, unary_op};

pub(super) type Step = Result<TransferAbi, Trap>;
pub(super) type Fault<T = ()> = Result<T, Trap>;

pub(super) const CF: u32 = 1;
pub(super) const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
pub(super) const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;

/// The `andps` mask that clears a lane's sign, and the sign bits to `xorps`.
pub(super) const MAGNITUDE: u32 = 0x0045_5940;
pub(super) const SIGN: u32 = 0x0041_24a0;

pub(super) struct M<'a> {
    pub c: &'a mut CpuAbi,
    pub g: &'a mut Guest,
    /// The instruction [`M::at`] named last.
    pc: u32,
}

fn lane(v: u128, i: u32) -> u128 {
    v >> (32 * i) & 0xffff_ffff
}

/// Retail instruction address and the low eleven opcode bits (FOP).
type Site = (u32, u16);

fn pending(c: &CpuAbi, pc: u32) -> Trap {
    Trap::Exception(
        pc,
        GuestException::FpError {
            status: c.x87.status,
        },
    )
}

/// The wait on a memory-source instruction precedes its load.
fn operand(c: &CpuAbi, m: &Guest, site: Site, at: u32) -> Fault<u32> {
    if c.x87.status & 0x80 != 0 {
        return Err(pending(c, site.0));
    }
    Ok(m.u32(at)?)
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

impl<'a> M<'a> {
    pub fn new(c: &'a mut CpuAbi, g: &'a mut Guest) -> Self {
        M { c, g, pc: 0 }
    }

    /// Name the instruction about to make the first 16-byte access through a
    /// pointer the caller supplies. Every other operand is a constant, an
    /// aligned stack slot or a multiple of 16 from one already accessed.
    pub fn at(&mut self, pc: u32) {
        self.pc = pc;
    }

    fn aligned(&self, a: u32) -> Fault {
        if a & 0xf != 0 {
            return Err(Trap::Exception(self.pc, GuestException::GeneralProtection));
        }
        Ok(())
    }

    // ---- memory and stack ----

    pub fn r32(&self, a: u32) -> Fault<u32> {
        self.g.u32(a).map_err(Into::into)
    }

    pub fn w32(&mut self, a: u32, v: u32) -> Fault {
        self.g.set_u32(a, v).map_err(Into::into)
    }

    pub fn r16(&self, a: u32) -> Fault<u16> {
        Ok(u16::from_le_bytes(self.g.read(a)?))
    }

    pub fn w16(&mut self, a: u32, v: u32) -> Fault {
        self.g
            .write(a, (v as u16).to_le_bytes())
            .map_err(Into::into)
    }

    pub fn r8(&self, a: u32) -> Fault<u8> {
        self.g.u8(a).map_err(Into::into)
    }

    pub fn w8(&mut self, a: u32, v: u32) -> Fault {
        self.g.set_u8(a, v as u8).map_err(Into::into)
    }

    /// `[esp+offset]`.
    pub fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
    }

    /// `[ebp+offset]`.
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

    /// `push ebp; mov ebp,esp; and esp,-16; sub esp,size`.
    pub fn frame(&mut self, size: u32) -> Fault {
        self.push(self.c.ebp)?;
        self.c.ebp = self.c.esp;
        self.c.esp = self.and(self.c.esp, !0xf);
        self.c.esp = self.sub(self.c.esp, size);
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

    /// `call dword ptr [edx+slot]`.
    pub fn call_virtual(&mut self, slot: u32, resume: u32) -> Step {
        let target = self.r32(self.c.edx.wrapping_add(slot))?;
        self.call(target, resume)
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

    pub fn cmp16(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a & 0xffff, b & 0xffff, 16);
    }

    pub fn cmp8(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a & 0xff, b & 0xff, 8);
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

    pub fn test16(&mut self, v: u32) {
        logic_flags(self.c, v as u16 as i16 as u32);
    }

    pub fn test8(&mut self, v: u32) {
        logic_flags(self.c, v as u8 as i8 as u32);
    }

    pub fn inc(&mut self, a: u32) -> u32 {
        inc_flags(self.c, a);
        a.wrapping_add(1)
    }

    /// `dec`, which preserves the carry and its validity.
    pub fn dec(&mut self, a: u32) -> u32 {
        let (carry, valid) = (self.c.eflags & CF, self.c.eflags_defined & CF);
        sub_flags(self.c, a, 1, 32);
        self.c.eflags = self.c.eflags & !CF | carry;
        self.c.eflags_defined = self.c.eflags_defined & !CF | valid;
        a.wrapping_sub(1)
    }

    /// A shift's flags; `one` is whether OF is defined.
    fn shifted(&mut self, r: u32, carry: u32, overflow: u32, one: bool) {
        let value = (carry * CF)
            | (overflow * OF)
            | (u32::from(r >> 31 != 0) * SF)
            | (u32::from(r == 0) * ZF)
            | (u32::from((r as u8).count_ones() % 2 == 0) * PF);
        let of = if one { OF } else { 0 };
        let written = CF | PF | ZF | SF | of;
        let undefined = AF | (OF & !of);
        self.c.eflags = (self.c.eflags & !(written | undefined)) | (value & written);
        self.c.eflags_defined = (self.c.eflags_defined | written) & !undefined;
    }

    pub fn shl(&mut self, a: u32, n: u32) -> u32 {
        let n = n & 31;
        if n == 0 {
            return a;
        }
        let r = a << n;
        let carry = a >> (32 - n) & 1;
        self.shifted(r, carry, (r >> 31) ^ carry, n == 1);
        r
    }

    /// `shr a,n` with `0 < n < 32`.
    pub fn shr(&mut self, a: u32, n: u32) -> u32 {
        let r = a >> n;
        self.shifted(r, a >> (n - 1) & 1, a >> 31, n == 1);
        r
    }

    /// `sar a,n` with `1 < n < 32`.
    pub fn sar(&mut self, a: u32, n: u32) -> u32 {
        let r = ((a as i32) >> n) as u32;
        self.shifted(r, a >> (n - 1) & 1, 0, false);
        r
    }

    pub fn zf(&self) -> bool {
        self.c.eflags & ZF != 0
    }

    pub fn pf(&self) -> bool {
        self.c.eflags & PF != 0
    }

    pub fn cf(&self) -> bool {
        self.c.eflags & CF != 0
    }

    /// `jl`.
    pub fn less(&self) -> bool {
        (self.c.eflags & SF != 0) != (self.c.eflags & OF != 0)
    }

    /// `jg`.
    pub fn greater(&self) -> bool {
        !self.zf() && !self.less()
    }

    /// `ja`.
    pub fn above(&self) -> bool {
        !self.zf() && !self.cf()
    }

    // ---- SSE ----

    pub fn x(&self, r: usize) -> u128 {
        u128::from_le_bytes(self.c.xmm[r])
    }

    pub fn set_x(&mut self, r: usize, v: u128) {
        self.c.xmm[r] = v.to_le_bytes();
    }

    /// A 16-byte memory operand, which must be aligned.
    pub fn m128(&self, a: u32) -> Fault<u128> {
        self.aligned(a)?;
        Ok(u128::from_le_bytes(self.g.read(a)?))
    }

    /// `movaps xmm[r],[a]`.
    pub fn load(&mut self, r: usize, a: u32) -> Fault {
        let v = self.m128(a)?;
        self.set_x(r, v);
        Ok(())
    }

    /// `movaps [a],xmm[r]`.
    pub fn store(&mut self, a: u32, r: usize) -> Fault {
        self.aligned(a)?;
        self.g.write(a, self.c.xmm[r]).map_err(Into::into)
    }

    pub fn mov(&mut self, to: usize, from: usize) {
        self.c.xmm[to] = self.c.xmm[from];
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

    /// `shufps xmm[to],src,order`.
    pub fn shuffle(&mut self, to: usize, src: u128, order: u32) {
        let a = self.x(to);
        let pick = |v: u128, at: u32| lane(v, order >> (2 * at) & 3) << (32 * at);
        self.set_x(to, pick(a, 0) | pick(a, 1) | pick(src, 2) | pick(src, 3));
    }

    pub fn shuf(&mut self, to: usize, from: usize, order: u32) {
        self.shuffle(to, self.x(from), order);
    }

    /// `movaps to,from; shufps to,from,order`.
    pub fn spread(&mut self, to: usize, from: usize, order: u32) {
        self.mov(to, from);
        self.shuf(to, from, order);
    }

    fn packed(
        &mut self,
        pc: u32,
        r: usize,
        op: fn(&mut u32, u128, u128) -> Result<u128, simd::Xm>,
        b: u128,
    ) -> Fault {
        let a = self.x(r);
        let v = op(&mut self.c.mxcsr, a, b)
            .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
        self.set_x(r, v);
        Ok(())
    }

    fn scalar(
        &mut self,
        pc: u32,
        r: usize,
        op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>,
        b: u32,
    ) -> Fault {
        let a = self.x(r);
        let v = op(&mut self.c.mxcsr, a, b)
            .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
        self.set_x(r, v);
        Ok(())
    }

    pub fn addps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        self.packed(pc, r, simd::addps, self.x(s))
    }

    pub fn subps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        self.packed(pc, r, simd::subps, self.x(s))
    }

    pub fn mulps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        self.packed(pc, r, simd::mulps, self.x(s))
    }

    pub fn addps_m(&mut self, pc: u32, r: usize, a: u32) -> Fault {
        let v = self.m128(a)?;
        self.packed(pc, r, simd::addps, v)
    }

    pub fn mulps_m(&mut self, pc: u32, r: usize, a: u32) -> Fault {
        let v = self.m128(a)?;
        self.packed(pc, r, simd::mulps, v)
    }

    pub fn addss(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        self.scalar(pc, r, simd::addss, self.x(s) as u32)
    }

    pub fn subss(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        self.scalar(pc, r, simd::subss, self.x(s) as u32)
    }

    pub fn mulss(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        self.scalar(pc, r, simd::mulss, self.x(s) as u32)
    }

    pub fn rsqrtss(&mut self, r: usize, s: usize) {
        self.set_x(r, simd::rsqrtss(self.x(r), self.x(s) as u32));
    }

    pub fn andps(&mut self, r: usize, v: u128) {
        self.set_x(r, self.x(r) & v);
    }

    pub fn orps(&mut self, r: usize, v: u128) {
        self.set_x(r, self.x(r) | v);
    }

    pub fn xorps(&mut self, r: usize, v: u128) {
        self.set_x(r, self.x(r) ^ v);
    }

    pub fn andnps(&mut self, r: usize, v: u128) {
        self.set_x(r, !self.x(r) & v);
    }

    pub fn cmpltps(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s));
        let v = simd::cmpps(&mut self.c.mxcsr, a, b, 1)
            .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
        self.set_x(r, v);
        Ok(())
    }

    pub fn movmskps(&self, r: usize) -> u32 {
        (0..4).fold(0, |m, i| m | ((lane(self.x(r), i) as u32 >> 31) << i))
    }

    /// The sum of lanes 0 to 2 of `from` into lane 0 of `b`, through `a`.
    pub fn sum3(&mut self, pc: [u32; 2], from: usize, a: usize, b: usize) -> Fault {
        self.spread(a, from, 0x55);
        self.mov(b, from);
        self.addss(pc[0], a, from)?;
        self.shuf(b, from, 0xaa);
        self.addss(pc[1], b, a)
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

    /// `fld dword ptr [a]`.
    pub fn fld(&mut self, site: Site, a: u32) -> Fault {
        let bits = operand(self.c, self.g, site, a)?;
        let code = self.x87(|x| fp::ld_f32(x, bits));
        mark(self.c, site, Some(a), code)
    }

    pub fn fld_st(&mut self, site: Site, i: u32) -> Fault {
        let code = self.x87(|x| fp::ld_st(x, i));
        mark(self.c, site, None, code)
    }

    fn arith_m(&mut self, site: Site, op: u32, a: u32) -> Fault {
        let bits = u64::from(operand(self.c, self.g, site, a)?);
        let code = self.x87(|x| fp::arith(x, op, 0, src_kind::F32, bits));
        mark(self.c, site, Some(a), code)
    }

    pub fn fadd(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::ADD, a)
    }

    pub fn fsub(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::SUB, a)
    }

    pub fn fmul(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::MUL, a)
    }

    pub fn fdiv(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::DIV, a)
    }

    pub fn fdivr(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::DIVR, a)
    }

    fn arith_st(&mut self, site: Site, op: u32, to: u32, from: u64) -> Fault {
        let code = self.x87(|x| fp::arith(x, op, to, src_kind::ST, from));
        mark(self.c, site, None, code)
    }

    /// `fadd st(0),st`.
    pub fn fdouble(&mut self, site: Site) -> Fault {
        self.arith_st(site, arith_op::ADD, 0, 0)
    }

    /// `fmul st,st(i)`.
    pub fn fmul_st(&mut self, site: Site, i: u32) -> Fault {
        self.arith_st(site, arith_op::MUL, 0, u64::from(i))
    }

    pub fn faddp(&mut self, site: Site) -> Fault {
        self.arith_st(site, arith_op::ADD | ARITH_POP, 1, 0)
    }

    pub fn fsubp(&mut self, site: Site) -> Fault {
        self.arith_st(site, arith_op::SUB | ARITH_POP, 1, 0)
    }

    fn unary(&mut self, site: Site, op: u32) -> Fault {
        let code = self.x87(|x| fp::unary(x, op));
        mark(self.c, site, None, code)
    }

    pub fn fchs(&mut self, site: Site) -> Fault {
        self.unary(site, unary_op::CHS)
    }

    pub fn fabs(&mut self, site: Site) -> Fault {
        self.unary(site, unary_op::ABS)
    }

    pub fn fsqrt(&mut self, site: Site) -> Fault {
        self.unary(site, unary_op::SQRT)
    }

    pub fn fxch(&mut self, site: Site) -> Fault {
        let code = self.x87(|x| fp::xch(x, 1));
        mark(self.c, site, None, code)
    }

    /// `fstp st(0)`.
    pub fn fdrop(&mut self, site: Site) -> Fault {
        let code = self.x87(|x| fp::st_st(x, 0, true));
        mark(self.c, site, None, code)
    }

    /// `fcom`/`fcomp dword ptr [a]`.
    pub fn fcom(&mut self, site: Site, a: u32, pops: u32) -> Fault {
        let bits = u64::from(operand(self.c, self.g, site, a)?);
        let code = self.x87(|x| fp::cmp(x, 0, src_kind::F32, bits, pops, false));
        mark(self.c, site, Some(a), code)
    }

    pub fn fcompp(&mut self, site: Site) -> Fault {
        let code = self.x87(|x| fp::cmp(x, 0, src_kind::ST, 1, 2, false));
        mark(self.c, site, None, code)
    }

    /// `fnstsw ax; test ah,mask`.
    pub fn status(&mut self, mask: u32) {
        self.c.eax = self.c.eax & !0xffff | u32::from(self.c.x87.status);
        self.test8(self.c.eax >> 8 & mask);
    }

    /// Convert ST(0), write it, then commit: a faulting write leaves the x87
    /// state untouched.
    fn store_st(&mut self, site: Site, a: u32, pop: bool) -> Fault {
        let (code, value, word) = self.x87(|x| {
            let (code, store) = fp::st_f32(x, 0);
            (code, store.value, store.status)
        });
        match code {
            status::OK => {
                self.w32(a, value)?;
                self.x87(|x| fp::store_commit(x, word, pop));
            }
            status::SUPPRESS => self.x87(|x| fp::store_commit(x, word, false)),
            _ => {}
        }
        mark(self.c, site, Some(a), code)
    }

    pub fn fst(&mut self, site: Site, a: u32) -> Fault {
        self.store_st(site, a, false)
    }

    pub fn fstp(&mut self, site: Site, a: u32) -> Fault {
        self.store_st(site, a, true)
    }
}
