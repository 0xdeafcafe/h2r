//! The x87 steps of `f6d10`, one retail instruction per call, on the `x87`
//! model under the game's control word (53-bit precision, every exception
//! masked): retail's operand order and register stack, so the products and
//! sums keep their extra bits until an `fstp dword` rounds them. A step the
//! model does not take answers [`Refused`], which the import turns into a
//! logged gap and `al` 0.

use x87::abi::{self, ARITH_POP, X87Abi, arith_op, src_kind, unary_op};

/// The x87 control word the game thread runs under.
pub const CONTROL_WORD: u16 = 0x027f;

/// A step the x87 model does not take: the instruction and the model's
/// return code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused {
    pub step: &'static str,
    pub code: u32,
}

/// What an x87 step answers.
pub type Step<T> = Result<T, Refused>;

/// The x87 stack of one import.
pub(super) struct X(X87Abi);

impl X {
    pub(super) fn new() -> Self {
        X(X87Abi { control: CONTROL_WORD, ..X87Abi::default() })
    }

    fn ok(step: &'static str, code: u32) -> Step<u32> {
        if code & abi::status::MASK != abi::status::OK {
            return Err(Refused { step, code });
        }
        Ok(code)
    }

    /// `fld dword`.
    pub(super) fn fld(&mut self, v: f32) -> Step<()> {
        Self::ok("fld dword", abi::ld_f32(&mut self.0, v.to_bits())).map(drop)
    }

    /// The 80-bit register a callee left in `st(0)`, pushed as it holds it.
    pub(super) fn fld_f80(&mut self, v: [u8; 10]) -> Step<()> {
        Self::ok("the callee's st(0)", abi::ld_f80(&mut self.0, v)).map(drop)
    }

    /// `fld st(i)`.
    pub(super) fn fld_st(&mut self, i: u32) -> Step<()> {
        Self::ok("fld st", abi::ld_st(&mut self.0, i)).map(drop)
    }

    /// `fadd`/`fsub`/`fmul dword` (`op` an [`arith_op`]).
    pub(super) fn fop(&mut self, op: u32, v: f32) -> Step<()> {
        Self::ok("arithmetic on a dword", abi::arith(&mut self.0, op, 0, src_kind::F32, u64::from(v.to_bits()))).map(drop)
    }

    /// `fmul dword`.
    pub(super) fn fmul(&mut self, v: f32) -> Step<()> {
        self.fop(arith_op::MUL, v)
    }

    /// `faddp`/`fsubp st(1), st`: `st(1) = st(1) op st(0)`, popped.
    pub(super) fn fopp(&mut self, op: u32) -> Step<()> {
        Self::ok("arithmetic and pop", abi::arith(&mut self.0, op | ARITH_POP, 1, src_kind::ST, 0)).map(drop)
    }

    /// `faddp st(1), st`.
    pub(super) fn faddp(&mut self) -> Step<()> {
        self.fopp(arith_op::ADD)
    }

    /// `fsubp st(1), st`: `st(1) - st(0)`, popped.
    pub(super) fn fsubp(&mut self) -> Step<()> {
        self.fopp(arith_op::SUB)
    }

    /// `fdiv st, st(i)`.
    pub(super) fn fdiv_st(&mut self, i: u32) -> Step<()> {
        Self::ok("fdiv st", abi::arith(&mut self.0, arith_op::DIV, 0, src_kind::ST, u64::from(i))).map(drop)
    }

    /// `fabs`.
    pub(super) fn fabs(&mut self) -> Step<()> {
        Self::ok("fabs", abi::unary(&mut self.0, unary_op::ABS)).map(drop)
    }

    /// `fxch st(i)`.
    pub(super) fn fxch(&mut self, i: u32) -> Step<()> {
        Self::ok("fxch", abi::xch(&mut self.0, i)).map(drop)
    }

    /// `fstp st(0)`.
    pub(super) fn fpop(&mut self) -> Step<()> {
        Self::ok("fstp st", abi::st_st(&mut self.0, 0, true)).map(drop)
    }

    /// `fcomip st, st(1)`, then whether `ja` is taken (`CF` and `ZF`
    /// clear: `st(0)` above `st(1)`, ordered).
    pub(super) fn fcomip(&mut self) -> Step<bool> {
        let f = Self::ok("fcomip", abi::cmp(&mut self.0, 0, src_kind::ST, 1, 1, true))?;
        Ok(f & (abi::EFL_CF | abi::EFL_ZF) == 0)
    }

    /// `fstp dword` (`pop`) or `fst dword`: the binary32 stored.
    fn store(&mut self, pop: bool) -> Step<f32> {
        let (code, st) = abi::st_f32(&self.0, 0);
        Self::ok("fst dword", code)?;
        abi::store_commit(&mut self.0, st.status, pop);
        Ok(f32::from_bits(st.value))
    }

    /// `fstp dword`.
    pub(super) fn fstp(&mut self) -> Step<f32> {
        self.store(true)
    }

    /// `fst dword`.
    pub(super) fn fst(&mut self) -> Step<f32> {
        self.store(false)
    }
}
