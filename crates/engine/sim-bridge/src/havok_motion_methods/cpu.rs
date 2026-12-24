//! The guest state the motion bodies act on, one method per instruction
//! effect. SSE rounds through the guest's MXCSR and x87 runs on the guest's
//! stack. A memory operand is read first, so a faulting read leaves flags,
//! SSE and x87 state untouched.

use super::{GuestException, Trap};
use runtime::{CpuAbi, Guest, TransferAbi};
use sim_collision_bridge::glue::{add_flags, logic_flags, sub_flags};
use x87::abi::{self as fp, arith_op, src_kind, status, unary_op};

pub(super) type Step = Result<TransferAbi, Trap>;
pub(super) type Fault<T = ()> = Result<T, Trap>;

const PF: u32 = 1 << 2;
const ZF: u32 = 1 << 6;

/// The `andps` mask that clears a lane's sign, and the float constants.
pub(super) const MAGNITUDE: u32 = 0x0041_5120;
pub(super) const ONE_AT: u32 = 0x0045_dbc0;
pub(super) const ZERO_AT: u32 = 0x0045_dbd8;
pub(super) const ONE: u32 = 0x3f80_0000;
pub(super) const HALF: u32 = 0x3f00_0000;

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
    /// The instruction [`M::at`] named last.
    pc: u32,
}

impl<'a> M<'a> {
    pub fn new(c: &'a mut CpuAbi, g: &'a mut Guest) -> Self {
        M { c, g, pc: 0 }
    }

    // ---- memory and stack ----

    pub fn r32(&self, a: u32) -> Fault<u32> {
        self.g.u32(a).map_err(Into::into)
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

    /// `push ebp; mov ebp,esp`.
    pub fn enter(&mut self) -> Fault {
        self.push(self.c.ebp)?;
        self.c.ebp = self.c.esp;
        Ok(())
    }

    /// `and esp,-16`.
    pub fn align(&mut self) {
        self.c.esp &= !0xf;
        let esp = self.c.esp;
        logic_flags(self.c, esp);
    }

    /// `push ebp; mov ebp,esp; and esp,-16; sub esp,size`.
    pub fn frame(&mut self, size: u32) -> Fault {
        self.enter()?;
        self.align();
        let esp = self.c.esp;
        sub_flags(self.c, esp, size, 32);
        self.c.esp = self.c.esp.wrapping_sub(size);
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

    // ---- integer ----

    pub fn add(&mut self, a: u32, b: u32) -> u32 {
        add_flags(self.c, a, b);
        a.wrapping_add(b)
    }

    pub fn xor(&mut self, a: u32, b: u32) -> u32 {
        logic_flags(self.c, a ^ b);
        a ^ b
    }

    pub fn test(&mut self, v: u32) {
        logic_flags(self.c, v);
    }

    pub fn zf(&self) -> bool {
        self.c.eflags & ZF != 0
    }

    pub fn pf(&self) -> bool {
        self.c.eflags & PF != 0
    }

    // ---- SSE ----

    fn x(&self, r: usize) -> u128 {
        u128::from_le_bytes(self.c.xmm[r])
    }

    fn set_x(&mut self, r: usize, v: u128) {
        self.c.xmm[r] = v.to_le_bytes();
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

    /// `movaps xmm[r],[a]`.
    pub fn load(&mut self, r: usize, a: u32) -> Fault {
        self.aligned(a)?;
        self.c.xmm[r] = self.g.read(a)?;
        Ok(())
    }

    pub fn store(&mut self, a: u32, r: usize) -> Fault {
        self.aligned(a)?;
        self.g.write(a, self.c.xmm[r]).map_err(Into::into)
    }

    pub fn mov(&mut self, to: usize, from: usize) {
        self.c.xmm[to] = self.c.xmm[from];
    }

    pub fn zero(&mut self, r: usize) {
        self.c.xmm[r] = [0; 16];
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

    pub fn andps(&mut self, r: usize, s: usize) {
        self.set_x(r, self.x(r) & self.x(s));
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

    pub fn sqrtss(&mut self, pc: u32, r: usize, s: usize) -> Fault {
        let (a, b) = (self.x(r), self.x(s) as u32);
        let v = simd::sqrtss(&mut self.c.mxcsr, a, b);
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

    /// `fld st(0)`.
    pub fn fdup(&mut self, site: Site) -> Fault {
        let code = self.x87(|x| fp::ld_st(x, 0));
        mark(self.c, site, None, code)
    }

    fn arith_m(&mut self, site: Site, op: u32, a: u32) -> Fault {
        let bits = u64::from(self.operand(site, a)?);
        let code = self.x87(|x| fp::arith(x, op, 0, src_kind::F32, bits));
        mark(self.c, site, Some(a), code)
    }

    pub fn fadd(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::ADD, a)
    }

    pub fn fsub(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::SUB, a)
    }

    pub fn fsubr(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::SUBR, a)
    }

    pub fn fmul(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::MUL, a)
    }

    pub fn fdiv(&mut self, site: Site, a: u32) -> Fault {
        self.arith_m(site, arith_op::DIV, a)
    }

    fn arith_st1(&mut self, site: Site, op: u32) -> Fault {
        let code = self.x87(|x| fp::arith(x, op, 0, src_kind::ST, 1));
        mark(self.c, site, None, code)
    }

    /// `fmul st,st(1)`.
    pub fn fmul_st1(&mut self, site: Site) -> Fault {
        self.arith_st1(site, arith_op::MUL)
    }

    /// `fdiv st,st(1)`.
    pub fn fdiv_st1(&mut self, site: Site) -> Fault {
        self.arith_st1(site, arith_op::DIV)
    }

    pub fn fchs(&mut self, site: Site) -> Fault {
        let code = self.x87(|x| fp::unary(x, unary_op::CHS));
        mark(self.c, site, None, code)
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
        let bits = u64::from(self.operand(site, a)?);
        let code = self.x87(|x| fp::cmp(x, 0, src_kind::F32, bits, pops, false));
        mark(self.c, site, Some(a), code)
    }

    /// `fcomp st(1)`.
    pub fn fcomp_st1(&mut self, site: Site) -> Fault {
        let code = self.x87(|x| fp::cmp(x, 0, src_kind::ST, 1, 1, false));
        mark(self.c, site, None, code)
    }

    pub fn fucompp(&mut self, site: Site) -> Fault {
        let code = self.x87(|x| fp::cmp(x, 1, src_kind::ST, 1, 2, false));
        mark(self.c, site, None, code)
    }

    /// `fnstsw ax; test ah,mask`.
    pub fn status(&mut self, mask: u32) {
        self.c.eax = self.c.eax & !0xffff | u32::from(self.c.x87.status);
        let ah = (self.c.eax >> 8 & mask) as u8 as i8 as u32;
        logic_flags(self.c, ah);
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
