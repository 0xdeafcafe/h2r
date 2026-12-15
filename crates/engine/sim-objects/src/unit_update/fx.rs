//! The x87 steps the unit movement and its clamp run, over the `x87`
//! crate's model under the game thread's control word (53-bit precision,
//! round to nearest, every exception masked), and the vector normalise
//! `30bf0` built on them. A step the model does not take stops by name:
//! the typed system never answers a state it does not model.

use x87::abi::{self, X87Abi, arith_op, src_kind, unary_op};

/// The control word the game thread runs under.
const CONTROL: u16 = 0x027f;

/// A step the model refuses is a gap at its call site: the stack keeps what the
/// model left and the step goes on.
#[track_caller]
fn ok(code: u32) {
    if code & abi::status::MASK != abi::status::OK {
        let at = std::panic::Location::caller();
        logging::gap!((), "unit_update fx ({at}): the x87 model does not take this step ({code:#x})");
    }
}

/// An x87 stack.
pub(crate) struct Fx(X87Abi);

impl Fx {
    pub(crate) fn new() -> Self {
        Fx(X87Abi { control: CONTROL, ..Default::default() })
    }
    /// `fld dword`.
    pub(crate) fn fld(&mut self, v: f32) {
        ok(abi::ld_f32(&mut self.0, v.to_bits()));
    }
    /// `fild dword`.
    pub(crate) fn fild(&mut self, v: i32) {
        ok(abi::ld_int(&mut self.0, i64::from(v)));
    }
    /// `fld st(i)`.
    pub(crate) fn fld_st(&mut self, i: u32) {
        ok(abi::ld_st(&mut self.0, i));
    }
    pub(crate) fn fxch(&mut self, i: u32) {
        ok(abi::xch(&mut self.0, i));
    }
    /// `fstp st(i)`.
    pub(crate) fn fstp_st(&mut self, i: u32) {
        ok(abi::st_st(&mut self.0, i, true));
    }
    /// `fmul dword`.
    pub(crate) fn fmul(&mut self, v: f32) {
        ok(abi::arith(&mut self.0, arith_op::MUL, 0, src_kind::F32, u64::from(v.to_bits())));
    }
    /// `fsub dword`.
    pub(crate) fn fsub(&mut self, v: f32) {
        ok(abi::arith(&mut self.0, arith_op::SUB, 0, src_kind::F32, u64::from(v.to_bits())));
    }
    /// `fmul st, st(i)`.
    pub(crate) fn mul_st(&mut self, i: u32) {
        ok(abi::arith(&mut self.0, arith_op::MUL, 0, src_kind::ST, u64::from(i)));
    }
    /// `faddp st(1), st`.
    pub(crate) fn faddp(&mut self) {
        ok(abi::arith(&mut self.0, arith_op::ADD | abi::ARITH_POP, 1, src_kind::ST, 0));
    }
    /// `fadd dword`.
    pub(crate) fn fadd(&mut self, v: f32) {
        ok(abi::arith(&mut self.0, arith_op::ADD, 0, src_kind::F32, u64::from(v.to_bits())));
    }
    /// `fdiv dword`.
    pub(crate) fn fdiv(&mut self, v: f32) {
        ok(abi::arith(&mut self.0, arith_op::DIV, 0, src_kind::F32, u64::from(v.to_bits())));
    }
    /// `fadd st, st(i)`.
    pub(crate) fn add_st(&mut self, i: u32) {
        ok(abi::arith(&mut self.0, arith_op::ADD, 0, src_kind::ST, u64::from(i)));
    }
    /// `fsub st, st(i)`.
    pub(crate) fn sub_st(&mut self, i: u32) {
        ok(abi::arith(&mut self.0, arith_op::SUB, 0, src_kind::ST, u64::from(i)));
    }
    /// `fmulp st(1), st`.
    pub(crate) fn fmulp(&mut self) {
        ok(abi::arith(&mut self.0, arith_op::MUL | abi::ARITH_POP, 1, src_kind::ST, 0));
    }
    /// `fsubp st(1), st`: `st(1) - st`, popped once.
    pub(crate) fn fsubp(&mut self) {
        ok(abi::arith(&mut self.0, arith_op::SUB | abi::ARITH_POP, 1, src_kind::ST, 0));
    }
    /// `fdivp st(1), st`: `st(1) / st`, popped once.
    pub(crate) fn fdivp(&mut self) {
        ok(abi::arith(&mut self.0, arith_op::DIV | abi::ARITH_POP, 1, src_kind::ST, 0));
    }
    /// `fchs`.
    pub(crate) fn fchs(&mut self) {
        self.unary(unary_op::CHS);
    }
    /// `fld1`.
    pub(crate) fn fld1(&mut self) {
        ok(abi::ld_const(&mut self.0, 0));
    }
    /// `_CIacos` (`322bd8`) of the float `x`, left on the stack unrounded:
    /// `atan2(sqrt((1 + x) * (1 - x)), x)` for `|x| < 1`, and 0 or pi at
    /// plus or minus one. With exceptions masked, the movement code sees
    /// a quieted NaN (`327fb0`) or the domain indefinite (`322c77`).
    pub(crate) fn acos(&mut self, x: f32) {
        if x.is_nan() {
            self.fld(f32::from_bits(x.to_bits() | 0x0040_0000));
            return;
        }
        if x.abs() > 1.0 {
            self.fld(f32::from_bits(0xffc0_0000));
            return;
        }
        self.fld(x);
        if x.abs() < 1.0 {
            self.fld1();
            self.add_st(1);
            self.fld1();
            self.sub_st(2);
            self.fmulp();
            self.fsqrt();
            self.fxch(1);
            self.fpatan();
        } else {
            self.fstp_st(0);
            ok(abi::ld_const(&mut self.0, if x < 0.0 { 2 } else { 1 }));
        }
    }
    /// One unary step (`fsqrt`, `fsin`, `fpatan`, ...).
    pub(crate) fn unary(&mut self, op: u32) {
        ok(abi::unary(&mut self.0, op));
    }
    pub(crate) fn fsqrt(&mut self) {
        self.unary(unary_op::SQRT);
    }
    pub(crate) fn fsin(&mut self) {
        self.unary(unary_op::SIN);
    }
    pub(crate) fn fcos(&mut self) {
        self.unary(unary_op::COS);
    }
    pub(crate) fn fabs(&mut self) {
        self.unary(unary_op::ABS);
    }
    /// `fpatan`: `atan2(st(1), st)`, popped once.
    pub(crate) fn fpatan(&mut self) {
        self.unary(unary_op::PATAN);
    }
    /// `fstp dword`.
    pub(crate) fn fstp_f32(&mut self) -> f32 {
        let (code, store) = abi::st_f32(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, true);
        f32::from_bits(store.value)
    }
    /// `fst dword`, no pop.
    pub(crate) fn fst_f32(&mut self) -> f32 {
        let (code, store) = abi::st_f32(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, false);
        f32::from_bits(store.value)
    }
    /// `fcomip st, st(i)`: the EFLAGS bits (ZF `0x40`, PF `0x04`, CF `0x01`).
    pub(crate) fn fcomip(&mut self, i: u32) -> u32 {
        let r = abi::cmp(&mut self.0, 0, src_kind::ST, u64::from(i), 1, true);
        ok(r);
        r & 0x45
    }
    /// `_ftol2` (`322b0c`) of `st(0)`, popped: toward zero, the integer
    /// indefinite out of range.
    pub(crate) fn ftol(&mut self) -> i32 {
        let (code, store) = abi::st_i32_trunc(&self.0, 0);
        ok(code);
        abi::store_commit(&mut self.0, store.status, true);
        store.value
    }
}

/// `jbe` after an x87 compare: below, equal or unordered.
pub(crate) fn jbe(flags: u32) -> bool {
    flags & 0x41 != 0
}

/// `30bf0`: a vector made unit by its length, as the unit's clamp calls
/// it. The length is `sqrt((x*x + y*y) + z*z)` on the x87, stored as
/// binary32; a vector whose unrounded length is below `small` stays. The
/// second value is the guest's answer in `xmm0`: the length, or zero for a
/// vector that stayed.
pub(crate) fn normalise(v: [f32; 3], small: f32) -> ([f32; 3], f32) {
    let (v, xmm0, _) = normalise_framed(v, small);
    (v, xmm0)
}

/// [`normalise`], and the word its frame holds at the end: the length as
/// stored (`fst [esp]` over the pushed `ecx`), in both outcomes.
pub(crate) fn normalise_framed(v: [f32; 3], small: f32) -> ([f32; 3], f32, f32) {
    let mut x = Fx::new();
    x.fld(v[2]);
    x.fld(v[1]);
    x.fld(v[0]);
    x.fld_st(0);
    x.mul_st(1);
    x.fld_st(2);
    x.mul_st(3);
    x.faddp();
    x.fld_st(3);
    x.mul_st(4);
    x.faddp();
    x.fsqrt();
    x.fstp_st(3);
    x.fstp_st(0);
    x.fstp_st(0);
    let len = x.fst_f32();
    x.fabs();
    x.fld(small);
    let short = !jbe(x.fcomip(1));
    x.fstp_st(0);
    if short {
        return (v, 0.0, len);
    }
    let mut s = crate::sse::Sse::new();
    let inv = s.div(1.0, len);
    ([s.mul(v[0], inv), s.mul(inv, v[1]), s.mul(inv, v[2])], len, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step the model refuses is a gap that returns, not a panic.
    #[test]
    fn a_refused_step_is_a_gap_not_a_panic() {
        ok(abi::status::OK);
        for code in [abi::status::UNMODELLED, abi::status::MF, abi::status::SUPPRESS] {
            let _ = logging::gap::probe(|| ok(code));
        }
    }

    #[test]
    fn acos_domain_preserves_nan_payload_and_stack() {
        for (input, result) in [
            (0x7f80_1234, 0x7fc0_1234),
            (0xffc0_4321, 0xffc0_4321),
            (0x3f80_0001, 0xffc0_0000),
            (0xff80_0000, 0xffc0_0000),
        ] {
            let mut x = Fx::new();
            x.fld(2.0);
            x.acos(f32::from_bits(input));
            assert_eq!(x.fstp_f32().to_bits(), result);
            assert_eq!(x.fstp_f32(), 2.0);
        }
    }

    #[test]
    fn a_three_four_five_vector_is_made_unit_and_a_short_one_stays() {
        let (v, len) = normalise([3.0, 0.0, 4.0], 0.001);
        assert_eq!(len, 5.0);
        let inv = 1.0f32 / 5.0;
        assert_eq!(v, [3.0 * inv, inv * 0.0, inv * 4.0]);
        let (v, len) = normalise([1.0e-4, 0.0, 0.0], 0.001);
        assert_eq!((v, len), ([1.0e-4, 0.0, 0.0], 0.0));
    }

    #[test]
    fn the_compare_flags_say_below_for_a_smaller_top() {
        let mut x = Fx::new();
        x.fld(2.0);
        x.fld(1.0);
        assert!(jbe(x.fcomip(1)), "1 is below 2");
        x.fstp_st(0);
        x.fld(1.0);
        x.fld(2.0);
        assert!(!jbe(x.fcomip(1)), "2 is not below 1");
    }
}
