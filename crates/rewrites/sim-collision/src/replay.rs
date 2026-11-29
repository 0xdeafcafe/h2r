//! Helpers the register-level collision ports share: the branch tests of a
//! `comiss`, the byte `test`, and the x87 instruction helpers of the
//! lifter's runtime (`x87::abi`) over the guest's x87 state, so a replayed
//! sequence leaves the same stack, tags, status word and registers.
use crate::glue::logic_flags;
use runtime::CpuAbi;
use sim_core::det;
use std::cmp::Ordering;
use x87::abi::{self as fp, ARITH_POP, X87Abi};

pub use x87::abi::{arith_op, src_kind, unary_op};
pub const POP: u32 = ARITH_POP;

/// `jb` after `comiss a, b`: below, or unordered.
pub fn below(o: Option<Ordering>) -> bool {
    !matches!(o, Some(Ordering::Greater | Ordering::Equal))
}

/// `jbe`: below, equal or unordered.
pub fn below_equal(o: Option<Ordering>) -> bool {
    o != Some(Ordering::Greater)
}

/// `ja`: strictly above, ordered.
pub fn above(o: Option<Ordering>) -> bool {
    o == Some(Ordering::Greater)
}

/// `jae`: above or equal, ordered.
pub fn above_equal(o: Option<Ordering>) -> bool {
    matches!(o, Some(Ordering::Greater | Ordering::Equal))
}

/// The flags `test r8, r8` leaves: SF, ZF and PF of the byte.
pub fn test8(c: &mut CpuAbi, v: u8) {
    logic_flags(c, u32::from(v) * 0x0100_0001);
}

/// The guest's x87 state, with one method per instruction the ports
/// replay. A sequence that the model cannot finish (an unmasked exception)
/// is a named gap.
pub struct Fpu(pub(crate) X87Abi);

impl Fpu {
    /// The x87 as the sequence needs it: exceptions masked, round to
    /// nearest, `free` registers empty below TOP.
    pub fn new(c: &CpuAbi, who: &str, free: u32) -> Self {
        let x = &c.x87;
        if !det::x87_env(x.control, x.status, x.tag, free) {
            unimplemented!(
                "collision: {who}: x87 env (control {:#x}, status {:#x}, tag {:#x})",
                x.control,
                x.status,
                x.tag
            );
        }
        Self(X87Abi {
            st: x.st,
            control: x.control,
            status: x.status,
            tag: x.tag,
            opcode: x.opcode,
            instruction_pointer: x.instruction_pointer,
            data_pointer: x.data_pointer,
            instruction_selector: x.instruction_selector,
            data_selector: x.data_selector,
        })
    }

    fn done(code: u32, what: &str) {
        assert_eq!(code >> 24, 0, "collision: x87 {what} did not complete ({code:#x})");
    }

    /// `fld dword`.
    pub fn fld32(&mut self, bits: u32) {
        Self::done(fp::ld_f32(&mut self.0, bits), "fld");
    }

    /// `fchs`, `fabs`, `fsqrt`: [`unary_op`].
    pub fn unary(&mut self, op: u32) {
        Self::done(fp::unary(&mut self.0, op), "unary");
    }

    /// `fxch st(i)`.
    pub fn xch(&mut self, i: u32) {
        Self::done(fp::xch(&mut self.0, i), "fxch");
    }

    /// An arithmetic instruction: [`arith_op`] (or [`POP`]), the
    /// destination register and a [`src_kind`] source.
    pub fn arith(&mut self, op: u32, dst: u32, kind: u32, src: u64) {
        Self::done(fp::arith(&mut self.0, op, dst, kind, src), "arithmetic");
    }

    /// Leave the state in the guest's registers.
    pub fn commit(self, c: &mut CpuAbi) {
        let s = self.0;
        c.x87.st = s.st;
        c.x87.control = s.control;
        c.x87.status = s.status;
        c.x87.tag = s.tag;
        c.x87.opcode = s.opcode;
        c.x87.instruction_pointer = s.instruction_pointer;
        c.x87.data_pointer = s.data_pointer;
        c.x87.instruction_selector = s.instruction_selector;
        c.x87.data_selector = s.data_selector;
    }
}
