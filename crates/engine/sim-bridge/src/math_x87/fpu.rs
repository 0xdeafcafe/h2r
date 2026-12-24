//! The x87 instructions, over the guest's x87 state and the `x87` crate's
//! arithmetic. Each records itself as the last instruction: its address, its
//! opcode (read from the guest's own bytes) and its memory operand. A faulting
//! access leaves the state as it was.

use runtime::GuestFault;
use x87::abi::{self, X87Abi, src_kind, status};
pub(super) use x87::abi::{arith_op, unary_op};

use super::sse::Op;

/// The flat code and data selectors (`ir::x87::GUEST_CS`, `GUEST_DS`).
const CS: u16 = 0x0008;
const DS: u16 = 0x0010;

type Done = Result<(), GuestFault>;

/// An unmasked exception, or a form the crate does not model, stops the guest.
fn checked(result: u32) -> Done {
    match result & status::MASK {
        status::OK | status::SUPPRESS => Ok(()),
        _ => Err(super::unsupported()),
    }
}

impl Op<'_> {
    /// Run `f` on the x87 state.
    fn x87<R>(&mut self, f: impl FnOnce(&mut X87Abi) -> R) -> R {
        let x = &mut self.c.x87;
        let mut s = X87Abi {
            st: x.st,
            control: x.control,
            status: x.status,
            tag: x.tag,
            opcode: x.opcode,
            instruction_pointer: x.instruction_pointer,
            data_pointer: x.data_pointer,
            instruction_selector: x.instruction_selector,
            data_selector: x.data_selector,
        };
        let result = f(&mut s);
        (x.st, x.status, x.tag, x.control) = (s.st, s.status, s.tag, s.control);
        result
    }

    /// `ModRM` and the low opcode bits of the instruction at `pc`.
    fn fop(&self, pc: u32) -> Result<u16, GuestFault> {
        let [first, modrm] = self.m.read::<2>(pc)?;
        Ok(u16::from(first & 7) << 8 | u16::from(modrm))
    }

    fn mark(&mut self, pc: u32, fop: u16, operand: Option<u32>) {
        let x = &mut self.c.x87;
        (x.instruction_pointer, x.instruction_selector, x.opcode) = (pc, CS, fop);
        if let Some(at) = operand {
            (x.data_pointer, x.data_selector) = (at, DS);
        }
    }

    /// An instruction on registers only.
    fn run(&mut self, pc: u32, f: impl FnOnce(&mut X87Abi) -> u32) -> Done {
        let fop = self.fop(pc)?;
        checked(self.x87(f))?;
        self.mark(pc, fop, None);
        Ok(())
    }

    /// An instruction reading the dword at `base + off`.
    fn read_op(
        &mut self,
        pc: u32,
        (base, off): (u32, u32),
        f: impl FnOnce(&mut X87Abi, u32) -> u32,
    ) -> Done {
        let fop = self.fop(pc)?;
        let at = base.wrapping_add(off);
        let bits = self.word(at, 0)?;
        checked(self.x87(|s| f(s, bits)))?;
        self.mark(pc, fop, Some(at));
        Ok(())
    }

    pub fn fld(&mut self, pc: u32, base: u32, off: u32) -> Done {
        self.read_op(pc, (base, off), abi::ld_f32)
    }

    pub fn fld_st(&mut self, pc: u32, i: u32) -> Done {
        self.run(pc, |s| abi::ld_st(s, i))
    }

    /// `fadd`/`fsub`/`fmul`/`fdiv`/`fdivr dword`.
    pub fn fop_m(&mut self, pc: u32, op: u32, base: u32, off: u32) -> Done {
        self.read_op(pc, (base, off), |s, bits| {
            abi::arith(s, op, 0, src_kind::F32, bits.into())
        })
    }

    /// `op st(dst), st(src)`, popping for the `p` forms.
    pub fn fop_st(&mut self, pc: u32, op: u32, dst: u32, src: u32, pop: bool) -> Done {
        let op = op | if pop { abi::ARITH_POP } else { 0 };
        self.run(pc, |s| abi::arith(s, op, dst, src_kind::ST, src.into()))
    }

    pub fn funary(&mut self, pc: u32, op: u32) -> Done {
        self.run(pc, |s| abi::unary(s, op))
    }

    pub fn fxch(&mut self, pc: u32, i: u32) -> Done {
        self.run(pc, |s| abi::xch(s, i))
    }

    /// `fstp st(i)`.
    pub fn fstp_st(&mut self, pc: u32, i: u32) -> Done {
        self.run(pc, |s| abi::st_st(s, i, true))
    }

    /// Convert `st(0)`, write it, then commit and pop.
    fn store_x87(
        &mut self,
        pc: u32,
        (base, off): (u32, u32),
        pop: bool,
        convert: impl FnOnce(&X87Abi) -> (u32, u32, u16),
    ) -> Done {
        let fop = self.fop(pc)?;
        let at = base.wrapping_add(off);
        let (code, bits, word) = self.x87(|s| convert(s));
        match code & status::MASK {
            status::OK => {
                self.set(at, 0, bits)?;
                self.x87(|s| abi::store_commit(s, word, pop));
            }
            status::SUPPRESS => self.x87(|s| abi::store_commit(s, word, false)),
            _ => return Err(super::unsupported()),
        }
        self.mark(pc, fop, Some(at));
        Ok(())
    }

    fn store_f32(&mut self, pc: u32, to: (u32, u32), pop: bool) -> Done {
        self.store_x87(pc, to, pop, |s| {
            let (code, out) = abi::st_f32(s, 0);
            (code, out.value, out.status)
        })
    }

    pub fn fst(&mut self, pc: u32, base: u32, off: u32) -> Done {
        self.store_f32(pc, (base, off), false)
    }

    pub fn fstp(&mut self, pc: u32, base: u32, off: u32) -> Done {
        self.store_f32(pc, (base, off), true)
    }

    pub fn fistp(&mut self, pc: u32, base: u32, off: u32) -> Done {
        self.store_x87(pc, (base, off), true, |s| {
            let (code, out) = abi::st_i32(s, 0);
            (code, out.value as u32, out.status)
        })
    }

    /// `fcomip st, st(1)`: ZF, PF and CF from the compare, OF, SF and AF
    /// clear.
    pub fn fcomip(&mut self, pc: u32) -> Done {
        let fop = self.fop(pc)?;
        let result = self.x87(|s| abi::cmp(s, 0, src_kind::ST, 1, 1, true));
        checked(result)?;
        let zpc = abi::EFL_ZF | abi::EFL_PF | abi::EFL_CF;
        let mut written = (1 << 4) | (1 << 7) | (1 << 11);
        if result & status::MASK != status::SUPPRESS {
            written |= zpc;
        }
        self.c.eflags = (self.c.eflags & !written) | (result & zpc & written);
        self.c.eflags_defined |= zpc | (1 << 4) | (1 << 7) | (1 << 11);
        self.mark(pc, fop, None);
        Ok(())
    }

    /// `fabs; fld dword [limit]; fcomip st, st(1); fstp st(0)`: compares the
    /// limit with `st(0)`'s magnitude and drops both. `pc` is the `fld`.
    pub fn bound(&mut self, pc: u32, limit: u32) -> Done {
        self.fld(pc, limit, 0)?;
        self.fcomip(pc + 6)?;
        self.fstp_st(pc + 8, 0)
    }

    /// `ja` after a compare.
    pub fn ja(&self) -> bool {
        self.c.eflags & (abi::EFL_CF | abi::EFL_ZF) == 0
    }

    /// `jb` after a compare.
    pub fn jb(&self) -> bool {
        self.c.eflags & abi::EFL_CF != 0
    }
}
