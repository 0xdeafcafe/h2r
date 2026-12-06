//! A stack x87 over the `x87` crate's model under the game thread's control word
//! (53-bit precision, round to nearest, every exception masked), for a port that
//! transcribes a function's x87 instructions one for one: the operand order, the
//! stack depth and each rounding are the instruction's. A step the model does not
//! take stops by name, as `sim-objects/src/unit_update/fx.rs` does.
//!
//! `fp.rs` (`sim_core::det::X87`, a value at a time) stays the home of the
//! straight-line arithmetic; this stack form is for `fxch`, `fscale`, `f2xm1`,
//! `fpatan` and the sequences that leave values on the stack across a branch.

use x87::abi::{self, X87Abi, arith_op, src_kind, unary_op};

/// The control word the game thread runs under (`fp::CONTROL`).
const CONTROL: u16 = 0x027f;

fn ok(code: u32) {
    assert!(
        code & abi::status::MASK == abi::status::OK,
        "sim-ai: the x87 model does not take this step ({code:#x})"
    );
}

/// The condition bits `fnstsw ax` leaves of a compare, as `test ah, <mask>` reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cc(pub u32);

impl Cc {
    /// C0 (`ah` bit 0): st(0) is below the operand, or unordered.
    pub fn c0(self) -> bool {
        self.0 & 0x0100 != 0
    }
    /// C2 (`ah` bit 2): unordered.
    pub fn c2(self) -> bool {
        self.0 & 0x0400 != 0
    }
    /// C3 (`ah` bit 6): st(0) equals the operand, or unordered.
    pub fn c3(self) -> bool {
        self.0 & 0x4000 != 0
    }
    /// `test ah, 5` is nonzero: below or unordered (what `jp`/`jb` family branches on after `sahf`
    /// is `above`'s complement; use [`Cc::above`], [`Cc::below`] and friends).
    pub fn below(self) -> bool {
        self.c0() && !self.c2()
    }
    /// st(0) is above the operand (`test ah, 0x41` is zero).
    pub fn above(self) -> bool {
        !self.c0() && !self.c3()
    }
    /// st(0) equals the operand and the compare is ordered (`ah & 0x44 == 0x40`).
    pub fn equal(self) -> bool {
        self.c3() && !self.c2()
    }
    /// Unordered.
    pub fn unordered(self) -> bool {
        self.c2()
    }
}

/// An x87 stack.
pub struct Fx(X87Abi);

impl Default for Fx {
    fn default() -> Self {
        Self::new()
    }
}

impl Fx {
    pub fn new() -> Self {
        Fx(X87Abi { control: CONTROL, ..Default::default() })
    }

    // ---- loads ----
    /// `fld dword`.
    pub fn fld(&mut self, v: f32) {
        ok(abi::ld_f32(&mut self.0, v.to_bits()));
    }
    /// `fld dword` of a bit pattern.
    pub fn fld_bits(&mut self, bits: u32) {
        ok(abi::ld_f32(&mut self.0, bits));
    }
    /// `fld qword`.
    pub fn fld64(&mut self, v: f64) {
        ok(abi::ld_f64(&mut self.0, v.to_bits()));
    }
    /// `fild`.
    pub fn fild(&mut self, v: i32) {
        ok(abi::ld_int(&mut self.0, i64::from(v)));
    }
    /// `fld st(i)`.
    pub fn fld_st(&mut self, i: u32) {
        ok(abi::ld_st(&mut self.0, i));
    }
    /// `fld1`.
    pub fn fld1(&mut self) {
        ok(abi::ld_const(&mut self.0, 0));
    }
    /// `fldz`.
    pub fn fldz(&mut self) {
        ok(abi::ld_const(&mut self.0, 1));
    }
    /// `fldpi`.
    pub fn fldpi(&mut self) {
        ok(abi::ld_const(&mut self.0, 2));
    }
    /// `fldl2e`.
    pub fn fldl2e(&mut self) {
        ok(abi::ld_const(&mut self.0, 3));
    }
    /// `fxch st(i)`.
    pub fn fxch(&mut self, i: u32) {
        ok(abi::xch(&mut self.0, i));
    }
    /// `fstp st(i)`.
    pub fn fstp_st(&mut self, i: u32) {
        ok(abi::st_st(&mut self.0, i, true));
    }
    /// `fst st(i)`.
    pub fn fst_st(&mut self, i: u32) {
        ok(abi::st_st(&mut self.0, i, false));
    }

    // ---- arithmetic, memory operand ----
    fn mem(&mut self, op: u32, v: f32) {
        ok(abi::arith(&mut self.0, op, 0, src_kind::F32, u64::from(v.to_bits())));
    }
    /// `fadd dword`.
    pub fn fadd(&mut self, v: f32) {
        self.mem(arith_op::ADD, v);
    }
    /// `fsub dword`.
    pub fn fsub(&mut self, v: f32) {
        self.mem(arith_op::SUB, v);
    }
    /// `fsubr dword`.
    pub fn fsubr(&mut self, v: f32) {
        self.mem(arith_op::SUBR, v);
    }
    /// `fmul dword`.
    pub fn fmul(&mut self, v: f32) {
        self.mem(arith_op::MUL, v);
    }
    /// `fdiv dword`.
    pub fn fdiv(&mut self, v: f32) {
        self.mem(arith_op::DIV, v);
    }
    /// `fdivr dword`.
    pub fn fdivr(&mut self, v: f32) {
        self.mem(arith_op::DIVR, v);
    }
    /// `fmul qword`.
    pub fn fmul64(&mut self, v: f64) {
        ok(abi::arith(&mut self.0, arith_op::MUL, 0, src_kind::F64, v.to_bits()));
    }
    /// `fadd qword`.
    pub fn fadd64(&mut self, v: f64) {
        ok(abi::arith(&mut self.0, arith_op::ADD, 0, src_kind::F64, v.to_bits()));
    }
    /// `fsub qword`.
    pub fn fsub64(&mut self, v: f64) {
        ok(abi::arith(&mut self.0, arith_op::SUB, 0, src_kind::F64, v.to_bits()));
    }
    /// `fdiv qword`.
    pub fn fdiv64(&mut self, v: f64) {
        ok(abi::arith(&mut self.0, arith_op::DIV, 0, src_kind::F64, v.to_bits()));
    }
    /// `fmul dword` of an integer (`fimul`).
    pub fn fimul(&mut self, v: i32) {
        ok(abi::arith(&mut self.0, arith_op::MUL, 0, src_kind::I32, v as u32 as u64));
    }
    /// `fadd` of a 16-bit integer (`fiadd word`).
    pub fn fiadd16(&mut self, v: i16) {
        ok(abi::arith(&mut self.0, arith_op::ADD, 0, src_kind::I16, v as u16 as u64));
    }
    /// `fmul` of a 16-bit integer (`fimul word`).
    pub fn fimul16(&mut self, v: i16) {
        ok(abi::arith(&mut self.0, arith_op::MUL, 0, src_kind::I16, v as u16 as u64));
    }

    // ---- arithmetic, register operand ----
    fn st(&mut self, op: u32, dst: u32, src: u32, pop: bool) {
        let op = if pop { op | abi::ARITH_POP } else { op };
        ok(abi::arith(&mut self.0, op, dst, src_kind::ST, u64::from(src)));
    }
    /// `fadd st, st(i)`.
    pub fn add_st(&mut self, i: u32) {
        self.st(arith_op::ADD, 0, i, false);
    }
    /// `fsub st, st(i)`.
    pub fn sub_st(&mut self, i: u32) {
        self.st(arith_op::SUB, 0, i, false);
    }
    /// `fmul st, st(i)`.
    pub fn mul_st(&mut self, i: u32) {
        self.st(arith_op::MUL, 0, i, false);
    }
    /// `fdiv st, st(i)`.
    pub fn div_st(&mut self, i: u32) {
        self.st(arith_op::DIV, 0, i, false);
    }
    /// `fadd st(i), st`.
    pub fn add_to(&mut self, i: u32) {
        self.st(arith_op::ADD, i, 0, false);
    }
    /// `fmul st(i), st`.
    pub fn mul_to(&mut self, i: u32) {
        self.st(arith_op::MUL, i, 0, false);
    }
    /// `fsub st(i), st`: `st(i) - st`.
    pub fn sub_to(&mut self, i: u32) {
        self.st(arith_op::SUB, i, 0, false);
    }
    /// `faddp st(i), st`.
    pub fn faddp(&mut self, i: u32) {
        self.st(arith_op::ADD, i, 0, true);
    }
    /// `fmulp st(i), st`.
    pub fn fmulp(&mut self, i: u32) {
        self.st(arith_op::MUL, i, 0, true);
    }
    /// `fsubp st(i), st`: `st(i) - st`, popped once. (The assembler's `fsubp` is the
    /// reverse for AT&T syntax; this is the Intel `fsubp st(i), st` the disassembler prints.)
    pub fn fsubp(&mut self, i: u32) {
        self.st(arith_op::SUB, i, 0, true);
    }
    /// `fsubrp st(i), st`: `st - st(i)` into st(i), popped once.
    pub fn fsubrp(&mut self, i: u32) {
        self.st(arith_op::SUBR, i, 0, true);
    }
    /// `fdivp st(i), st`: `st(i) / st`, popped once.
    pub fn fdivp(&mut self, i: u32) {
        self.st(arith_op::DIV, i, 0, true);
    }
    /// `fdivrp st(i), st`: `st / st(i)` into st(i), popped once.
    pub fn fdivrp(&mut self, i: u32) {
        self.st(arith_op::DIVR, i, 0, true);
    }

    // ---- unary ----
    fn unary(&mut self, op: u32) {
        ok(abi::unary(&mut self.0, op));
    }
    /// `fsqrt`.
    pub fn fsqrt(&mut self) {
        self.unary(unary_op::SQRT);
    }
    /// `fabs`.
    pub fn fabs(&mut self) {
        self.unary(unary_op::ABS);
    }
    /// `fchs`.
    pub fn fchs(&mut self) {
        self.unary(unary_op::CHS);
    }
    /// `frndint`.
    pub fn frndint(&mut self) {
        self.unary(unary_op::RNDINT);
    }
    /// `fsin`.
    pub fn fsin(&mut self) {
        self.unary(unary_op::SIN);
    }
    /// `fcos`.
    pub fn fcos(&mut self) {
        self.unary(unary_op::COS);
    }
    /// `fpatan`: `atan2(st(1), st)`, popped once.
    pub fn fpatan(&mut self) {
        self.unary(unary_op::PATAN);
    }
    /// `f2xm1`: `2^st - 1`.
    pub fn f2xm1(&mut self) {
        self.unary(unary_op::X2M1);
    }
    /// `fscale`: `st * 2^trunc(st(1))`.
    pub fn fscale(&mut self) {
        self.unary(unary_op::SCALE);
    }
    /// `fyl2x`: `st(1) * log2(st)`, popped once.
    pub fn fyl2x(&mut self) {
        self.unary(unary_op::YL2X);
    }

    // ---- compare ----
    /// `fcomip st, st(i)` as the flags: ZF, PF, CF (`0x40`, `0x04`, `0x01`).
    pub fn fcomip(&mut self, i: u32) -> u32 {
        let r = abi::cmp(&mut self.0, 0, src_kind::ST, u64::from(i), 1, true);
        ok(r);
        r & 0x45
    }
    /// `fcomi st, st(i)` (no pop) as the flags.
    pub fn fcomi(&mut self, i: u32) -> u32 {
        let r = abi::cmp(&mut self.0, 0, src_kind::ST, u64::from(i), 0, true);
        ok(r);
        r & 0x45
    }
    /// `fucomip st, st(i)` as the flags.
    pub fn fucomip(&mut self, i: u32) -> u32 {
        let r = abi::cmp(&mut self.0, 1, src_kind::ST, u64::from(i), 1, true);
        ok(r);
        r & 0x45
    }
    /// `fcom dword` then `fnstsw ax`: the status condition bits.
    pub fn fcom(&mut self, v: f32) -> Cc {
        let r = abi::cmp(&mut self.0, 0, src_kind::F32, u64::from(v.to_bits()), 0, false);
        ok(r);
        Cc(r & 0x4500)
    }
    /// `fcomp dword` then `fnstsw ax`.
    pub fn fcomp(&mut self, v: f32) -> Cc {
        let r = abi::cmp(&mut self.0, 0, src_kind::F32, u64::from(v.to_bits()), 1, false);
        ok(r);
        Cc(r & 0x4500)
    }
    /// `fcom st(i)` then `fnstsw ax`.
    pub fn fcom_st(&mut self, i: u32) -> Cc {
        let r = abi::cmp(&mut self.0, 0, src_kind::ST, u64::from(i), 0, false);
        ok(r);
        Cc(r & 0x4500)
    }
    /// `fcomp st(i)` then `fnstsw ax`.
    pub fn fcomp_st(&mut self, i: u32) -> Cc {
        let r = abi::cmp(&mut self.0, 0, src_kind::ST, u64::from(i), 1, false);
        ok(r);
        Cc(r & 0x4500)
    }
    /// `fcompp` then `fnstsw ax` (compares st(0) with st(1), pops both).
    pub fn fcompp(&mut self) -> Cc {
        let r = abi::cmp(&mut self.0, 0, src_kind::ST, 1, 2, false);
        ok(r);
        Cc(r & 0x4500)
    }
    /// `ftst` then `fnstsw ax`: st(0) against zero.
    pub fn ftst(&mut self) -> Cc {
        self.fldz();
        let r = abi::cmp(&mut self.0, 0, src_kind::ST, 1, 0, false);
        ok(r);
        self.fstp_st(0);
        Cc(r & 0x4500)
    }

    // ---- stores ----
    /// `fstp dword`.
    pub fn fstp(&mut self) -> f32 {
        let (code, store) = abi::st_f32(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, true);
        f32::from_bits(store.value)
    }
    /// `fst dword`.
    pub fn fst(&mut self) -> f32 {
        let (code, store) = abi::st_f32(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, false);
        f32::from_bits(store.value)
    }
    /// `fst qword`.
    pub fn fst64(&mut self) -> f64 {
        let (code, store) = abi::st_f64(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, false);
        f64::from_bits(store.value)
    }
    /// `fstp qword`.
    pub fn fstp64(&mut self) -> f64 {
        let (code, store) = abi::st_f64(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, true);
        f64::from_bits(store.value)
    }
    /// `fistp dword` under the control word's rounding (nearest even).
    pub fn fistp(&mut self) -> i32 {
        let (code, store) = abi::st_i32(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, true);
        store.value
    }
    /// `fistp word`.
    pub fn fistp16(&mut self) -> i16 {
        let (code, store) = abi::st_i16(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, true);
        store.value
    }
    /// `_ftol2` (`322b0c`) of st(0), popped: toward zero, the indefinite out of range.
    pub fn ftol(&mut self) -> i32 {
        let (code, store) = abi::st_i32_trunc(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, true);
        store.value
    }
    /// `0x327f84`: 2 to the st(0), as the CRT's `pow` computes it: `frndint`, `2^(x - rnd)` by `f2xm1`, `fscale` by the rounded part.
    fn two_to(&mut self) {
        self.fld_st(0);
        self.frndint();
        self.st(arith_op::SUBR, 1, 0, false);
        self.fxch(1);
        self.fchs();
        self.f2xm1();
        self.fld1();
        self.faddp(1);
        self.fscale();
        self.fstp_st(1);
    }
    /// `_CIpow` (`0x372d48`): st(1) the base, st(0) the exponent; both are popped and the power is pushed. The
    /// port takes the paths of the CRT that a finite, non-negative base and a finite, non-negative exponent
    /// reach: a zero base (1 for a zero exponent, else +0), and `fyl2x` then `0x327f84` otherwise, with a result
    /// whose double is normal (no range check fires). Any other operand is a named stop, as is a result the
    /// range check `0x32806d` would scale: neither is given a substitute.
    pub fn pow(&mut self) {
        self.fxch(1);
        let base = self.fst64();
        self.fxch(1);
        let exponent = self.fst64();
        self.fxch(1);
        assert!(
            base.is_finite() && exponent.is_finite() && base.is_sign_positive() && exponent.is_sign_positive(),
            "sim-ai: pow 372d48 on base {base} exponent {exponent}: the CRT's error paths are not modelled"
        );
        if base == 0.0 {
            self.pop();
            self.pop();
            if exponent == 0.0 {
                self.fld1();
            } else {
                self.fldz();
            }
            return;
        }
        self.fyl2x();
        self.two_to();
        let result = self.fst64();
        assert!(
            result.is_normal(),
            "sim-ai: pow 372d48 of {base} to {exponent} leaves {result}: the CRT's range check is not modelled"
        );
    }
    /// `fstp st(0)`: drop the top.
    pub fn pop(&mut self) {
        self.fstp_st(0);
    }
}

/// `jbe` after `fcomi`/`fcomip`: below, equal or unordered (`CF` or `ZF`).
pub fn jbe(flags: u32) -> bool {
    flags & 0x41 != 0
}
/// `ja`: above (neither `CF` nor `ZF`).
pub fn ja(flags: u32) -> bool {
    flags & 0x41 == 0
}
/// `jb`: `CF` (below or unordered).
pub fn jb(flags: u32) -> bool {
    flags & 0x01 != 0
}
/// `jae`: no `CF`.
pub fn jae(flags: u32) -> bool {
    flags & 0x01 == 0
}
/// `je`: `ZF`.
pub fn je(flags: u32) -> bool {
    flags & 0x40 != 0
}
/// `jne`: no `ZF`.
pub fn jne(flags: u32) -> bool {
    flags & 0x40 == 0
}
/// `jp`: `PF` (unordered).
pub fn jp(flags: u32) -> bool {
    flags & 0x04 != 0
}
