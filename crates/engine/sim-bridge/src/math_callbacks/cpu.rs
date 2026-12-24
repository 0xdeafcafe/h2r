//! The instructions the math callbacks share, over one CPU and its memory.

use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
pub(super) use sim_collision_bridge::glue::{add_flags, inc_flags, logic_flags, sub_flags};

/// `1.0`, the matrices' unit scale.
pub(super) const ONE: u32 = 0x0045_dbc0;
/// The smallest squared length taken as a length.
pub(super) const EPSILON: u32 = 0x0045_dbdc;
pub(super) const ZERO: u32 = 0x0045_dbd8;
pub(super) const TWO: u32 = 0x0045_dc0c;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

pub(super) type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;
pub(super) type Packed = fn(&mut u32, u128, u128) -> Result<u128, simd::Xm>;
/// A general register of the CPU.
pub(super) type Reg = fn(&mut CpuAbi) -> &mut u32;

pub(super) fn eax(c: &mut CpuAbi) -> &mut u32 {
    &mut c.eax
}
pub(super) fn ecx(c: &mut CpuAbi) -> &mut u32 {
    &mut c.ecx
}
pub(super) fn edx(c: &mut CpuAbi) -> &mut u32 {
    &mut c.edx
}
pub(super) fn ebx(c: &mut CpuAbi) -> &mut u32 {
    &mut c.ebx
}
pub(super) fn ebp(c: &mut CpuAbi) -> &mut u32 {
    &mut c.ebp
}
pub(super) fn esp(c: &mut CpuAbi) -> &mut u32 {
    &mut c.esp
}
pub(super) fn esi(c: &mut CpuAbi) -> &mut u32 {
    &mut c.esi
}
pub(super) fn edi(c: &mut CpuAbi) -> &mut u32 {
    &mut c.edi
}

/// An unmasked SIMD exception is the guest's `#XM`.
fn xm(_: simd::Xm) -> GuestFault {
    GuestFault {
        addr: 0,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

pub(super) struct Op<'a> {
    pub c: &'a mut CpuAbi,
    pub m: &'a mut Guest,
    /// Where the body started or resumed.
    pub pc: u32,
}

type Done = Result<(), GuestFault>;

impl Op<'_> {
    pub fn word(&self, base: u32, off: u32) -> Result<u32, GuestFault> {
        self.m.u32(base.wrapping_add(off))
    }

    pub fn set(&mut self, base: u32, off: u32, value: u32) -> Done {
        self.m.set_u32(base.wrapping_add(off), value)
    }

    /// `mov reg, [from]; mov [to], reg`.
    pub fn copy(&mut self, reg: Reg, (from, f): (u32, u32), (to, t): (u32, u32)) -> Done {
        let value = self.word(from, f)?;
        *reg(self.c) = value;
        self.set(to, t, value)
    }

    /// `copy` of three dwords, as vectors move.
    pub fn copy3(&mut self, reg: Reg, (from, f): (u32, u32), (to, t): (u32, u32)) -> Done {
        for axis in [0, 4, 8] {
            self.copy(reg, (from, f + axis), (to, t + axis))?;
        }
        Ok(())
    }

    /// `rep movsd`, `ecx` dwords with the direction flag clear.
    pub fn rep_movsd(&mut self) -> Done {
        while self.c.ecx != 0 {
            let value = self.word(self.c.esi, 0)?;
            self.set(self.c.edi, 0, value)?;
            self.c.esi = self.c.esi.wrapping_add(4);
            self.c.edi = self.c.edi.wrapping_add(4);
            self.c.ecx -= 1;
        }
        Ok(())
    }

    pub fn push(&mut self, value: u32) -> Done {
        let esp = self.c.esp.wrapping_sub(4);
        self.m.set_u32(esp, value)?;
        self.c.esp = esp;
        Ok(())
    }

    pub fn pop(&mut self) -> Result<u32, GuestFault> {
        let value = self.m.u32(self.c.esp)?;
        self.c.esp = self.c.esp.wrapping_add(4);
        Ok(value)
    }

    /// `add reg, n`.
    pub fn add_to(&mut self, reg: Reg, n: u32) {
        let a = *reg(self.c);
        add_flags(self.c, a, n);
        *reg(self.c) = a.wrapping_add(n);
    }

    /// `sub reg, n`.
    pub fn sub_from(&mut self, reg: Reg, n: u32) {
        let a = *reg(self.c);
        sub_flags(self.c, a, n, 32);
        *reg(self.c) = a.wrapping_sub(n);
    }

    pub fn inc(&mut self, reg: Reg) {
        let a = *reg(self.c);
        inc_flags(self.c, a);
        *reg(self.c) = a.wrapping_add(1);
    }

    /// `dec reg`: CF is preserved.
    pub fn dec(&mut self, reg: Reg) {
        let carry = self.c.eflags & CF;
        let valid = self.c.eflags_defined & CF;
        self.sub_from(reg, 1);
        self.c.eflags = (self.c.eflags & !CF) | carry;
        self.c.eflags_defined = (self.c.eflags_defined & !CF) | valid;
    }

    /// The flags of a shift by `count`, not zero, that left `r`: OF is
    /// defined for a count of one only, AF never.
    pub fn shifted(&mut self, r: u32, carry: u32, overflow: Option<u32>) {
        let parity = u32::from((r as u8).count_ones() % 2 == 0);
        let value = (carry * CF)
            | (parity * PF)
            | (u32::from(r == 0) * ZF)
            | ((r >> 31) * SF)
            | (overflow.unwrap_or(0) * OF);
        let undefined = AF | if overflow.is_some() { 0 } else { OF };
        self.c.eflags = (self.c.eflags & !STATUS) | value;
        self.c.eflags_defined = (self.c.eflags_defined | STATUS) & !undefined;
    }

    pub fn ret(&mut self, cleanup: u32) -> Result<TransferAbi, GuestFault> {
        self.m.ret(self.c, cleanup)
    }

    pub fn call(&mut self, target: u32, resume: u32) -> Result<TransferAbi, GuestFault> {
        self.m.call(self.c, target, resume)
    }

    // SSE. Lane 0 of the scalar forms keeps the upper lanes.

    fn get(&self, r: usize) -> u128 {
        u128::from_le_bytes(self.c.xmm[r])
    }

    fn put(&mut self, r: usize, v: u128) {
        self.c.xmm[r] = v.to_le_bytes();
    }

    /// The low lane of `xmm{r}`.
    pub fn lane(&self, r: usize) -> u32 {
        self.get(r) as u32
    }

    /// `movss` from memory: the upper lanes clear.
    pub fn load(&mut self, r: usize, base: u32, off: u32) -> Done {
        let value = self.word(base, off)?;
        self.put(r, u128::from(value));
        Ok(())
    }

    /// `movss` to memory.
    pub fn store(&mut self, base: u32, off: u32, r: usize) -> Done {
        self.set(base, off, self.lane(r))
    }

    /// `movhps` from memory.
    pub fn load_high(&mut self, r: usize, base: u32, off: u32) -> Done {
        let high = u64::from_le_bytes(self.m.read::<8>(base.wrapping_add(off))?);
        let low = self.get(r) as u64;
        self.put(r, u128::from(low) | (u128::from(high) << 64));
        Ok(())
    }

    /// `movhps` to memory.
    pub fn store_high(&mut self, base: u32, off: u32, r: usize) -> Done {
        let high = (self.get(r) >> 64) as u64;
        self.m.write(base.wrapping_add(off), high.to_le_bytes())
    }

    pub fn mov(&mut self, d: usize, s: usize) {
        self.c.xmm[d] = self.c.xmm[s];
    }

    /// `xorps r, r`.
    pub fn zero(&mut self, r: usize) {
        self.c.xmm[r] = [0; 16];
    }

    /// `shufps r, r, 0`.
    pub fn splat(&mut self, r: usize) {
        let v = u128::from(self.lane(r));
        self.put(r, v | (v << 32) | (v << 64) | (v << 96));
    }

    pub fn ss(&mut self, op: Scalar, r: usize, src: u32) -> Done {
        let a = self.get(r);
        let v = op(&mut self.c.mxcsr, a, src).map_err(xm)?;
        self.put(r, v);
        Ok(())
    }

    pub fn ps(&mut self, op: Packed, d: usize, s: usize) -> Done {
        let (a, b) = (self.get(d), self.get(s));
        let v = op(&mut self.c.mxcsr, a, b).map_err(xm)?;
        self.put(d, v);
        Ok(())
    }

    pub fn add(&mut self, d: usize, s: usize) -> Done {
        self.ss(simd::addss, d, self.lane(s))
    }

    pub fn sub(&mut self, d: usize, s: usize) -> Done {
        self.ss(simd::subss, d, self.lane(s))
    }

    pub fn mul(&mut self, d: usize, s: usize) -> Done {
        self.ss(simd::mulss, d, self.lane(s))
    }

    pub fn div(&mut self, d: usize, s: usize) -> Done {
        self.ss(simd::divss, d, self.lane(s))
    }

    /// A scalar operation with its operand at `base + off`.
    pub fn with(&mut self, op: Scalar, r: usize, base: u32, off: u32) -> Done {
        let src = self.word(base, off)?;
        self.ss(op, r, src)
    }

    pub fn addm(&mut self, r: usize, base: u32, off: u32) -> Done {
        self.with(simd::addss, r, base, off)
    }

    pub fn subm(&mut self, r: usize, base: u32, off: u32) -> Done {
        self.with(simd::subss, r, base, off)
    }

    pub fn mulm(&mut self, r: usize, base: u32, off: u32) -> Done {
        self.with(simd::mulss, r, base, off)
    }

    /// A sum of products in `xmm0`, each later term built in `xmm1`. A term
    /// is its `movss` operand, its `mulss` operand and how it joins.
    pub fn products<const N: usize>(
        &mut self,
        terms: [(Scalar, (u32, u32), (u32, u32)); N],
    ) -> Done {
        for (i, (join, (a, ao), (b, bo))) in terms.into_iter().enumerate() {
            let r = usize::from(i != 0);
            self.load(r, a, ao)?;
            self.mulm(r, b, bo)?;
            if i != 0 {
                self.ss(join, 0, self.lane(1))?;
            }
        }
        Ok(())
    }

    fn compare(
        &mut self,
        flags: fn(&mut u32, u32, u32) -> Result<u32, simd::Xm>,
        r: usize,
        src: u32,
    ) -> Done {
        let lane = self.lane(r);
        let value = flags(&mut self.c.mxcsr, lane, src).map_err(xm)?;
        self.c.eflags = (self.c.eflags & !STATUS) | value;
        self.c.eflags_defined |= STATUS;
        Ok(())
    }

    pub fn comiss(&mut self, r: usize, src: u32) -> Done {
        self.compare(simd::comiss, r, src)
    }

    pub fn ucomiss(&mut self, r: usize, src: u32) -> Done {
        self.compare(simd::ucomiss, r, src)
    }

    /// `comiss` then `jbe`: whether the branch falls through.
    pub fn above(&mut self, r: usize, src: u32) -> Result<bool, GuestFault> {
        self.comiss(r, src)?;
        Ok(self.c.eflags & (CF | ZF) == 0)
    }

    /// `lahf; test ah, 44h; jnp`: after a `ucomiss`, whether the operands
    /// were ordered and equal, which takes the branch.
    pub fn equal(&mut self) -> bool {
        let ah = (self.c.eflags & (CF | PF | AF | ZF | SF)) | 2;
        self.c.eax = (self.c.eax & !0xff00) | (ah << 8);
        logic_flags(self.c, ah & 0x44);
        self.c.eflags & PF == 0
    }
}
