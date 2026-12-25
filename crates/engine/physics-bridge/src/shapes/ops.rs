//! The SSE and x87 operations the shape bodies need beyond the convex ones.

use x87::abi::{self as fp, src_kind};

use crate::shape_math::{M, R};

fn compare_le(mxcsr: &mut u32, a: u128, b: u128) -> Result<u128, simd::Xm> {
    simd::cmpps(mxcsr, a, b, 2)
}

impl M<'_> {
    // ---- SSE ----

    pub(super) fn mulps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, simd::mulps, to, self.x(from))
    }

    pub(super) fn addps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, simd::addps, to, self.x(from))
    }

    pub(super) fn subps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, simd::subps, to, self.x(from))
    }

    pub(super) fn minps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, simd::minps, to, self.x(from))
    }

    pub(super) fn maxps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, simd::maxps, to, self.x(from))
    }

    pub(super) fn addss(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.scalar(pc, simd::addss, to, from)
    }

    pub(super) fn subss(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.scalar(pc, simd::subss, to, from)
    }

    pub(super) fn mulss(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.scalar(pc, simd::mulss, to, from)
    }

    pub(super) fn sqrtss(&mut self, pc: u32, register: usize) -> R {
        self.scalar(pc, simd::sqrtss, register, register)
    }

    /// `rsqrtss to, from`, the approximation, which raises nothing.
    pub(super) fn rsqrtss(&mut self, to: usize, from: usize) {
        let value = simd::rsqrtss(self.x(to), self.x(from) as u32);
        self.set_x(to, value);
    }

    /// `cmpleps to, from`.
    pub(super) fn cmpleps(&mut self, pc: u32, to: usize, from: usize) -> R {
        self.packed(pc, compare_le, to, self.x(from))
    }

    pub(super) fn xorps(&mut self, to: usize, operand: u128) {
        self.set_x(to, self.x(to) ^ operand);
    }

    pub(super) fn andps(&mut self, to: usize, operand: u128) {
        self.set_x(to, self.x(to) & operand);
    }

    /// Broadcast lane 0 of a register.
    pub(super) fn splat(&mut self, register: usize) {
        self.shufps(register, register, 0);
    }

    /// `movaps to, from; shufps to, from, order`.
    pub(super) fn pick(&mut self, to: usize, from: usize, order: u8) {
        self.movaps(to, from);
        self.shufps(to, from, order);
    }

    /// Sum lanes 0 to 2 of `from` into lane 0 of `second`, through `first`.
    /// `second` may be `from` itself.
    pub(super) fn dot(&mut self, pc: [u32; 2], from: usize, first: usize, second: usize) -> R {
        self.pick(first, from, 0x55);
        self.addss(pc[0], first, from)?;
        self.movaps(second, from);
        self.shufps(second, from, 0xaa);
        self.addss(pc[1], second, first)
    }

    /// `mov dword [at], value; movss register, [at]`.
    pub(super) fn constant_ss(&mut self, pc: [u32; 2], register: usize, at: u32, value: f32) -> R {
        self.w32(pc[0], at, value.to_bits())?;
        self.load_ss(pc[1], register, at)
    }

    // ---- x87 ----

    /// `fld dword [at]` of a constant in the image, `D9 05`.
    pub(super) fn fld_abs(&mut self, pc: u32, at: u32) -> R {
        self.fld(pc, 0x105, at)
    }

    /// `fld st(i)`.
    pub(super) fn fld_st(&mut self, pc: u32, i: u32) -> R {
        let code = fp::ld_st(&mut self.c.x87, i);
        self.mark(pc, 0x1c0 + i as u16, None, code)
    }

    /// A register-to-register arithmetic instruction.
    pub(super) fn freg(&mut self, pc: u32, fop: u16, operation: u32, to: u32, from: u32) -> R {
        let code = fp::arith(&mut self.c.x87, operation, to, src_kind::ST, from.into());
        self.mark(pc, fop, None, code)
    }

    /// `fchs`, `fabs` or `fsqrt`.
    pub(super) fn funary(&mut self, pc: u32, fop: u16, operation: u32) -> R {
        let code = fp::unary(&mut self.c.x87, operation);
        self.mark(pc, fop, None, code)
    }

    /// `fxch st(1)`.
    pub(super) fn fxch(&mut self, pc: u32) -> R {
        let code = fp::xch(&mut self.c.x87, 1);
        self.mark(pc, 0x1c9, None, code)
    }

    /// `fstp st(i)`.
    pub(super) fn fstp_st(&mut self, pc: u32, i: u32) -> R {
        let code = fp::st_st(&mut self.c.x87, i, true);
        self.mark(pc, 0x5d8 + i as u16, None, code)
    }

    /// `fcom dword [at]`, which keeps the stack.
    pub(super) fn fcom(&mut self, pc: u32, fop: u16, at: u32) -> R {
        let bits = self.operand(pc, at)?;
        let code = fp::cmp(&mut self.c.x87, 0, src_kind::F32, bits.into(), 0, false);
        self.mark(pc, fop, Some(at), code)
    }

    /// `fcompp`.
    pub(super) fn fcompp(&mut self, pc: u32) -> R {
        let code = fp::cmp(&mut self.c.x87, 0, src_kind::ST, 1, 2, false);
        self.mark(pc, 0x6d9, None, code)
    }

    /// `fucompp`.
    pub(super) fn fucompp(&mut self, pc: u32) -> R {
        let code = fp::cmp(&mut self.c.x87, 1, src_kind::ST, 1, 2, false);
        self.mark(pc, 0x2e9, None, code)
    }

    /// `fnstsw ax; test ah, mask`, whose parity the jump then takes.
    pub(super) fn status_parity(&mut self, mask: u8) -> bool {
        self.fnstsw();
        self.test_ah(mask);
        self.parity()
    }

    /// `fnstsw ax; test ah, mask`: whether any masked bit is set.
    pub(super) fn status_any(&mut self, mask: u8) -> bool {
        self.fnstsw();
        self.test_ah(mask)
    }
}
