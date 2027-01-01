//! `0x0016a8e0`: the sphere contact query (docs/engine/sim-collision/collision-queries.md,
//! "Sphere contact"). Seven stack arguments (`ret 0x1c`): `[esp+8]` the
//! radius (`xmm0`), `[esp+4]` the sphere centre, `[esp+0x14]` the contact
//! point out, `[esp+0x18]` the distance out; the rest go to the volume query
//! `0x0016a440`. AL says whether a contact was found. The body is retail's,
//! instruction for instruction:
//!
//! * the frame is `0xb964` bytes behind the stack probe `0x00320560`, which
//!   replays inline (its return word, the saved `ecx`, one read per page
//!   down the frame and the final test's flags);
//! * the volume query resumes at the retail return site. All three
//!   contact probes share the native [`sweep()`] body and leave the
//!   return words and spills in the query's stack frame;
//! * SSE arithmetic goes through [`Fp`] under the guest's MXCSR, x87
//!   sequences through [`Fpu`] on the guest's x87 state (so the residual
//!   registers, tags and status flags are retail's);
//! * `idiv` takes the exact dividend `edx:eax` and divisor and leaves the
//!   quotient in `eax` and the remainder in `edx`. It leaves EFLAGS
//!   undefined, so the status flags are cleared as undefined there. Every
//!   consumer of a flag is a `jcc` evaluated directly from its operands, and
//!   every exit's last producer is the epilogue's `add esp`, so no other
//!   flag state is observable and none is modelled.
//!
//! An environment off the exact float model is a named gap.
mod apart;
mod sweep;
pub use apart::leave_out;
pub use sweep::sweep;

use super::regs::{self, load, lo, low8, low16, movaps, set_lo};
use crate::glue::{Memory, Result, add_flags, call, pop, push, ret};
use crate::replay::{self, Fpu, arith_op, src_kind, unary_op};
use runtime::{CpuAbi, GuestFault};
use sim_core::det::Fp;
use x87::abi as xfp;

const WHO: &str = "sphere contact";
const ENTRY: u32 = 0x0016_a8e0;
const FRAME: u32 = 0xb964;
/// The first retail instruction after the probe call.
const AFTER_PROBE: u32 = 0x0016_a8ea;

/// The volume query (`COLLISION_VOLUME_QUERY`).
const VOLUME_QUERY: u32 = 0x0016_a440;

pub(super) const AFTER_VOLUME: u32 = 0x0016_a994;
const AFTER_HELPER_A: u32 = 0x0016_afb7;
const AFTER_HELPER_B: u32 = 0x0016_b038;
const AFTER_HELPER_C: u32 = 0x0016_b14f;
pub const SITES: &[u32] = &[AFTER_VOLUME];

/// The constants the body reads.
const RADIUS_MIN: u32 = 0x0045_dbd8;
const FAR: u32 = 0x0044_aed4;
const FLAT: u32 = 0x0045_dbdc;
const LENGTH_MIN: u32 = 0x0045_dc7c;
const ONE: u32 = 0x0045_dbc0;
const HALF: u32 = 0x0045_dbbc;
/// The edge table: `i16` pairs, six bytes a row.
const TABLE: u32 = 0x0044_0b94;
/// The structure's scratch point (`[0x468788]`, three floats).
const ORIGIN: u32 = 0x0046_8788;

type Fault<T> = std::result::Result<T, GuestFault>;

fn w(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}

fn movsx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// `jbe` after `fcomip`: CF or ZF.
fn jbe(flags: u32) -> bool {
    flags & 0x41 != 0
}

/// The x87 instructions the helpers of [`Fpu`] do not cover.
trait FpuMore {
    fn fcomip(&mut self) -> u32;
    fn fstp_st0(&mut self);
    fn store32(&mut self, pop: bool) -> u32;
}

impl FpuMore for Fpu {
    /// `fcomip st, st(1)`: the EFLAGS bits (ZF, PF, CF).
    fn fcomip(&mut self) -> u32 {
        let r = xfp::cmp(&mut self.0, 0, xfp::src_kind::ST, 1, 1, true);
        assert_eq!(r >> 24, 0, "collision: x87 fcomip did not complete ({r:#x})");
        r & 0x45
    }

    /// `fstp st(0)`.
    fn fstp_st0(&mut self) {
        let r = xfp::st_st(&mut self.0, 0, true);
        assert_eq!(r >> 24, 0, "collision: x87 fstp did not complete ({r:#x})");
    }

    /// `fst`/`fstp dword`: the stored bits.
    fn store32(&mut self, pop: bool) -> u32 {
        let (code, store) = xfp::st_f32(&self.0, 0);
        assert_eq!(code >> 24, 0, "collision: x87 store did not complete ({code:#x})");
        xfp::store_commit(&mut self.0, store.status, pop);
        store.value
    }
}

/// `mov eax, 0b964h; call _chkstk` replayed: the call's return word, the
/// probe's saved `ecx`, its page reads and the new frame.
fn probe(c: &mut CpuAbi, g: &mut impl Memory) -> Fault<()> {
    let base = c.esp;
    g.set_u32(base.wrapping_sub(4), AFTER_PROBE)?;
    g.set_u32(base.wrapping_sub(8), c.ecx)?;
    // ecx = esp + 8; one read per page while the remainder is a page or
    // more, then the final read at the new frame.
    let (mut ecx, mut eax) = (base, FRAME);
    loop {
        ecx = ecx.wrapping_sub(0x1000);
        eax -= 0x1000;
        g.u32(ecx)?;
        if eax < 0x1000 {
            break;
        }
    }
    let low = ecx.wrapping_sub(eax);
    let at_probe = base.wrapping_sub(8);
    let word = g.u32(low)?;
    crate::glue::logic_flags(c, word & at_probe);
    g.set_u32(low.wrapping_sub(4), AFTER_PROBE)?;
    c.ecx = g.u32(at_probe)?;
    c.eax = AFTER_PROBE;
    c.esp = low;
    Ok(())
}

struct X<'a, M: Memory> {
    c: &'a mut CpuAbi,
    g: &'a mut M,
    fp: Fp,
}

impl<M: Memory> X<'_, M> {
    /// `esp + off`.
    fn sp(&self, off: u32) -> u32 {
        w(self.c.esp, off)
    }
    fn rd(&self, a: u32) -> Fault<u32> {
        self.g.u32(a)
    }
    fn wr(&mut self, a: u32, v: u32) -> Fault<()> {
        self.g.set_u32(a, v)
    }
    /// `movss xmm[r], [a]`.
    fn ld(&mut self, r: usize, a: u32) -> Fault<()> {
        let v = self.g.u32(a)?;
        load(self.c, r, v);
        Ok(())
    }
    /// `movss [a], xmm[r]`.
    fn st(&mut self, a: u32, r: usize) -> Fault<()> {
        self.g.set_u32(a, lo(self.c, r))
    }
    fn add_m(&mut self, d: usize, a: u32) -> Fault<()> {
        let v = self.g.u32(a)?;
        let r = self.fp.add(lo(self.c, d), v);
        set_lo(self.c, d, r);
        Ok(())
    }
    fn sub_m(&mut self, d: usize, a: u32) -> Fault<()> {
        let v = self.g.u32(a)?;
        let r = self.fp.sub(lo(self.c, d), v);
        set_lo(self.c, d, r);
        Ok(())
    }
    fn mul_m(&mut self, d: usize, a: u32) -> Fault<()> {
        let v = self.g.u32(a)?;
        let r = self.fp.mul(lo(self.c, d), v);
        set_lo(self.c, d, r);
        Ok(())
    }
    fn div_m(&mut self, d: usize, a: u32) -> Fault<()> {
        let v = self.g.u32(a)?;
        let r = self.fp.div(lo(self.c, d), v);
        set_lo(self.c, d, r);
        Ok(())
    }
    fn add_r(&mut self, d: usize, s: usize) {
        let r = self.fp.add(lo(self.c, d), lo(self.c, s));
        set_lo(self.c, d, r);
    }
    fn sub_r(&mut self, d: usize, s: usize) {
        let r = self.fp.sub(lo(self.c, d), lo(self.c, s));
        set_lo(self.c, d, r);
    }
    fn mul_r(&mut self, d: usize, s: usize) {
        let r = self.fp.mul(lo(self.c, d), lo(self.c, s));
        set_lo(self.c, d, r);
    }
    fn div_r(&mut self, d: usize, s: usize) {
        let r = self.fp.div(lo(self.c, d), lo(self.c, s));
        set_lo(self.c, d, r);
    }
    fn mov(&mut self, d: usize, s: usize) {
        movaps(self.c, d, s);
    }
    fn zero(&mut self, r: usize) {
        self.c.xmm[r] = [0; 16];
    }
    /// `comiss xmm[a], xmm[b]`.
    fn cmp_r(&mut self, a: usize, b: usize) -> Option<std::cmp::Ordering> {
        self.fp.comiss(lo(self.c, a), lo(self.c, b))
    }
    /// `cvtsi2ss xmm[d], v`: the low lane, PE when the integer rounds.
    fn cvtsi2ss(&mut self, d: usize, v: u32) {
        let f = v as i32 as f32;
        if f as f64 != f64::from(v as i32) {
            self.fp.raise(0x20);
        }
        set_lo(self.c, d, f.to_bits());
    }
    fn fpu(&self) -> Fpu {
        Fpu::new(self.c, WHO, 2)
    }
    /// `fld a; fabs; fld k; fcomip st, st(1); fstp st(0)`: the flags.
    fn abs_vs(&mut self, a: u32, k: u32) -> u32 {
        let mut f = self.fpu();
        f.fld32(a);
        f.unary(unary_op::ABS);
        f.fld32(k);
        let fl = f.fcomip();
        f.fstp_st0();
        f.commit(self.c);
        fl
    }
    /// `pop` into a register's place.
    fn pop(&mut self) -> Fault<u32> {
        pop(self.c, &*self.g)
    }
    fn push(&mut self, v: u32) -> Fault<()> {
        push(self.c, self.g, v)
    }
    fn call(&mut self, target: u32, site: u32) -> Result {
        call(self.c, self.g, target, site)
    }
    /// `add esp, 0b964h; ret 1ch`: the last flag producer of every exit.
    fn leave(&mut self) -> Result {
        add_flags(self.c, self.c.esp, FRAME);
        self.c.esp = w(self.c.esp, FRAME);
        ret(&*self.g, self.c, 0x1c)
    }
    /// `[esp + ecx + off]`-style address.
    fn idx(&self, a: u32, b: u32, off: u32) -> u32 {
        w(w(a, b), off)
    }

    fn run(&mut self, pc: u32) -> Result {
        let mut at = pc;
        loop {
            match at {
                ENTRY => {
                    probe(self.c, self.g)?;
                    let a = self.sp(0xb970);
                    self.ld(0, a)?;
                    self.push(self.c.ebp)?;
                    self.c.ebp = self.rd(self.sp(0xb980))?;
                    self.c.eax &= !0xff;
                    let k = self.rd(RADIUS_MIN)?;
                    let ord = self.fp.comiss(lo(self.c, 0), k);
                    self.push(self.c.edi)?;
                    self.c.edi = self.rd(self.sp(0xb974))?;
                    if replay::below_equal(ord) {
                        at = 0x0016_b3fb;
                        continue;
                    }
                    self.c.eax = self.rd(ORIGIN)?;
                    self.c.ecx = self.c.eax;
                    self.c.edx = self.rd(self.c.ecx)?;
                    self.wr(self.sp(0x5c), self.c.edx)?;
                    self.c.edx = self.rd(w(self.c.ecx, 4))?;
                    self.c.ecx = self.rd(w(self.c.ecx, 8))?;
                    self.push(self.c.esi)?;
                    self.wr(self.sp(0x64), self.c.edx)?;
                    self.c.edx = self.rd(self.c.eax)?;
                    self.wr(self.sp(0x68), self.c.ecx)?;
                    self.c.ecx = self.rd(w(self.c.eax, 4))?;
                    self.wr(self.sp(0x50), self.c.edx)?;
                    self.c.edx = self.rd(w(self.c.eax, 8))?;
                    self.wr(self.sp(0x54), self.c.ecx)?;
                    self.c.ecx = self.rd(self.sp(0xb984))?;
                    self.c.eax = self.sp(0x168);
                    self.push(self.c.eax)?;
                    self.c.eax = self.rd(self.sp(0xb980))?;
                    self.push(self.c.ecx)?;
                    self.c.ecx = self.rd(self.sp(0xb97c))?;
                    self.wr(self.sp(0x60), self.c.edx)?;
                    self.c.edx = self.rd(self.sp(0xb988))?;
                    self.push(self.c.edx)?;
                    self.c.esi = 0;
                    self.push(self.c.esi)?;
                    self.push(self.c.esi)?;
                    self.push(self.c.eax)?;
                    self.push(self.c.edi)?;
                    self.push(self.c.ecx)?;
                    self.wr(self.sp(0xac), self.c.esi)?;
                    self.st(self.sp(0xa8), 0)?;
                    self.wr(self.sp(0xa4), self.c.esi)?;
                    self.st(self.sp(0xb0), 0)?;
                    return self.call(VOLUME_QUERY, AFTER_VOLUME);
                }
                AFTER_VOLUME => {
                    let count = self.g.u16(self.sp(0x16c))? as i16;
                    self.wr(self.sp(0xa4), self.c.esi)?;
                    if count <= self.c.esi as u16 as i16 {
                        at = 0x0016_b3c8;
                        continue;
                    }
                    self.ld(5, self.sp(0xb97c))?;
                    self.mov(0, 5);
                    self.mul_r(0, 5);
                    self.push(self.c.ebx)?;
                    self.st(self.sp(0xd4), 0)?;
                    self.c.esi = self.sp(0x4d88);
                    at = 0x0016_a9e0;
                }
                // The outer loop's next record.
                0x0016_a9cc => {
                    self.ld(5, self.sp(0xb980))?;
                    at = 0x0016_a9e0;
                }
                // One record: the contact plane's distance and the foot of
                // the sphere's centre on it.
                // The alternate entry is a two-byte mov edi,edi before the loop.
                0x0016_a9de | 0x0016_a9e0 => {
                    let (esi, edi) = (self.c.esi, self.c.edi);
                    self.ld(1, edi)?;
                    self.mul_m(1, w(esi, 4u32.wrapping_neg()))?;
                    self.ld(0, w(edi, 4))?;
                    self.mul_m(0, esi)?;
                    self.zero(2);
                    self.ld(7, esi)?;
                    self.c.eax = self.rd(w(esi, 0x14))?;
                    let over = (self.c.eax as i32) > 8;
                    self.add_r(1, 0);
                    self.ld(0, w(esi, 4))?;
                    self.mul_m(0, w(edi, 8))?;
                    self.add_r(1, 0);
                    self.ld(0, FAR)?;
                    self.sub_m(1, w(esi, 8))?;
                    self.st(self.sp(0x60), 0)?;
                    self.mov(0, 2);
                    self.sub_r(0, 1);
                    self.mov(6, 0);
                    self.mul_m(6, w(esi, 4u32.wrapping_neg()))?;
                    self.add_m(6, edi)?;
                    self.mul_r(7, 0);
                    self.mul_m(0, w(esi, 4))?;
                    self.add_m(7, w(edi, 4))?;
                    self.add_m(0, w(edi, 8))?;
                    self.c.edx = low8(self.c.edx, 1);
                    self.g.set_u8(self.sp(0x13), 1)?;
                    self.st(self.sp(0xd8), 1)?;
                    self.st(self.sp(0x3c), 6)?;
                    self.st(self.sp(0x40), 7)?;
                    self.st(self.sp(0x44), 0)?;
                    self.c.ecx = if over { 8 } else { self.c.eax };
                    self.c.eax = 0;
                    self.wr(self.sp(0x14), self.c.ecx)?;
                    if (self.c.ecx as i32) <= 0 {
                        at = 0x0016_ae7b;
                        continue;
                    }
                    self.c.ebp = w(esi, 0x18);
                    self.wr(self.sp(0x98), self.c.ebp)?;
                    at = 0x0016_aa90;
                }
                // One edge of the record.
                0x0016_aa90 => {
                    self.edge()?;
                    at = 0x0016_ae38;
                }
                // The loop tail: the next edge or the closest point.
                0x0016_ae38 => {
                    self.c.ebp = self.rd(self.sp(0x98))?;
                    self.c.eax = self.rd(self.sp(0xd0))?;
                    self.c.ecx = self.rd(self.sp(0x14))?;
                    self.c.ebp = w(self.c.ebp, 8);
                    self.wr(self.sp(0x98), self.c.ebp)?;
                    if (self.c.eax as i32) < (self.c.ecx as i32) {
                        at = 0x0016_aa90;
                        continue;
                    }
                    let dl = self.g.u8(self.sp(0x13))?;
                    self.c.edx = low8(self.c.edx, dl);
                    self.c.edi = self.rd(self.sp(0xb97c))?;
                    self.c.ebp = self.rd(self.sp(0xb98c))?;
                    self.ld(5, self.sp(0xb980))?;
                    if dl == 0 {
                        self.ld(2, self.sp(0x60))?;
                        at = 0x0016_aea4;
                    } else {
                        at = 0x0016_ae7b;
                    }
                }
                0x0016_ae7b => {
                    self.c.eax = self.rd(self.sp(0x3c))?;
                    self.c.ecx = self.rd(self.sp(0x40))?;
                    self.wr(self.sp(0xb8), self.c.eax)?;
                    self.c.eax = self.rd(self.sp(0x44))?;
                    self.wr(self.sp(0xbc), self.c.ecx)?;
                    self.wr(self.sp(0xc0), self.c.eax)?;
                    at = 0x0016_aea4;
                }
                0x0016_aea4 => {
                    self.ld(0, self.sp(0xd4))?;
                    let ord = self.cmp_r(0, 2);
                    if replay::below_equal(ord) {
                        at = 0x0016_b2d1;
                        continue;
                    }
                    let a = self.rd(self.sp(0xd8))?;
                    self.c.ebx = low8(self.c.ebx, 1);
                    let k = self.rd(LENGTH_MIN)?;
                    let fl = self.abs_vs(a, k);
                    at = if jbe(fl) || self.c.edx & 0xff == 0 { 0x0016_aed5 } else { 0x0016_afe5 };
                }
                // The distance from the point to the record's best point.
                0x0016_aed5 => {
                    let edi = self.c.edi;
                    let mut f = self.fpu();
                    for (src, dst, point) in [(0xb8, 0x18, 0), (0xbc, 0x1c, 4), (0xc0, 0x20, 8)] {
                        f.fld32(self.rd(self.sp(src))?);
                        f.arith(arith_op::SUB, 0, src_kind::F32, self.rd(w(edi, point))?.into());
                        let v = f.store32(true);
                        self.wr(self.sp(dst), v)?;
                    }
                    f.fld32(self.rd(self.sp(0x18))?);
                    f.arith(arith_op::MUL, 0, src_kind::F32, self.rd(self.sp(0x18))?.into());
                    f.fld32(self.rd(self.sp(0x20))?);
                    f.arith(arith_op::MUL, 0, src_kind::F32, self.rd(self.sp(0x20))?.into());
                    f.arith(arith_op::ADD | replay::POP, 1, src_kind::ST, 0);
                    f.fld32(self.rd(self.sp(0x1c))?);
                    f.arith(arith_op::MUL, 0, src_kind::F32, self.rd(self.sp(0x1c))?.into());
                    f.arith(arith_op::ADD | replay::POP, 1, src_kind::ST, 0);
                    f.unary(unary_op::SQRT);
                    let len = f.store32(false);
                    self.wr(self.sp(0x14), len)?;
                    f.unary(unary_op::ABS);
                    f.fld32(self.rd(FLAT)?);
                    let fl = f.fcomip();
                    f.fstp_st0();
                    f.commit(self.c);
                    if !jbe(fl) {
                        at = 0x0016_afe5;
                        continue;
                    }
                    self.ld(4, self.sp(0x14))?;
                    let k = self.rd(LENGTH_MIN)?;
                    let ord = self.fp.comiss(lo(self.c, 4), k);
                    self.ld(0, ONE)?;
                    self.ld(2, self.sp(0x1c))?;
                    self.ld(3, self.sp(0x20))?;
                    self.div_r(0, 4);
                    self.mov(1, 0);
                    self.mul_m(1, self.sp(0x18))?;
                    self.mul_r(2, 0);
                    self.mul_r(3, 0);
                    self.st(self.sp(0x18), 1)?;
                    self.st(self.sp(0x1c), 2)?;
                    self.st(self.sp(0x20), 3)?;
                    if replay::below_equal(ord) {
                        at = 0x0016_afe5;
                        continue;
                    }
                    self.c.edx = self.sp(0xf4);
                    self.push(self.c.edx)?;
                    self.c.eax = self.sp(0x34);
                    self.push(self.c.eax)?;
                    self.push(self.c.edi)?;
                    self.c.ecx = self.sp(0x178);
                    self.mul_r(1, 5);
                    self.mul_r(2, 5);
                    self.mul_r(3, 5);
                    self.push(self.c.ecx)?;
                    self.c.ebx = low8(self.c.ebx, 0);
                    self.st(self.sp(0x40), 1)?;
                    self.st(self.sp(0x44), 2)?;
                    self.st(self.sp(0x48), 3)?;
                    self.probe_block(AFTER_HELPER_A)?;
                    at = AFTER_HELPER_A;
                }
                AFTER_HELPER_A => {
                    if self.c.eax & 0xff == 0 {
                        at = 0x0016_b0c7;
                        continue;
                    }
                    self.c.edx = self.rd(self.sp(0x108))?;
                    self.c.eax = self.rd(self.sp(0x10c))?;
                    self.c.ecx = self.rd(self.sp(0x110))?;
                    self.wr(self.sp(0x24), self.c.edx)?;
                    self.wr(self.sp(0x28), self.c.eax)?;
                    self.wr(self.sp(0x2c), self.c.ecx)?;
                    at = 0x0016_b0f9;
                }
                // The record's own point is the contact: the helper from
                // the scaled record normal.
                0x0016_afe5 => {
                    let (esi, edi) = (self.c.esi, self.c.edi);
                    self.ld(0, w(esi, 4u32.wrapping_neg()))?;
                    self.mul_r(0, 5);
                    self.st(self.sp(0xc4), 0)?;
                    self.ld(0, esi)?;
                    self.c.ecx = self.sp(0x13c);
                    self.push(self.c.ecx)?;
                    self.c.edx = self.sp(0xc8);
                    self.mul_r(0, 5);
                    self.push(self.c.edx)?;
                    self.st(self.sp(0xd0), 0)?;
                    self.ld(0, w(esi, 4))?;
                    self.push(edi)?;
                    self.c.eax = self.sp(0x178);
                    self.mul_r(0, 5);
                    self.push(self.c.eax)?;
                    self.st(self.sp(0xdc), 0)?;
                    self.probe_block(AFTER_HELPER_B)?;
                    at = AFTER_HELPER_B;
                }
                AFTER_HELPER_B => {
                    if self.c.eax & 0xff == 0 {
                        let edi = self.c.edi;
                        self.ld(0, self.sp(0xcc))?;
                        self.ld(3, edi)?;
                        self.ld(4, w(edi, 4))?;
                        self.add_m(0, w(edi, 8))?;
                        self.add_m(3, self.sp(0xc4))?;
                        self.add_m(4, self.sp(0xc8))?;
                        self.st(self.sp(0x2c), 0)?;
                    } else {
                        self.c.ecx = self.rd(self.sp(0x150))?;
                        self.c.edx = self.rd(self.sp(0x154))?;
                        self.c.eax = self.rd(self.sp(0x158))?;
                        self.wr(self.sp(0x24), self.c.ecx)?;
                        self.ld(3, self.sp(0x24))?;
                        self.wr(self.sp(0x28), self.c.edx)?;
                        self.ld(4, self.sp(0x28))?;
                        self.wr(self.sp(0x2c), self.c.eax)?;
                    }
                    self.c.ecx = self.c.edi;
                    self.c.edx = self.rd(self.c.ecx)?;
                    self.c.eax = self.rd(w(self.c.ecx, 4))?;
                    self.c.ecx = self.rd(w(self.c.ecx, 8))?;
                    at = 0x0016_b0a4;
                }
                0x0016_b0a4 => {
                    self.wr(self.sp(0x48), self.c.edx)?;
                    self.ld(0, self.sp(0x48))?;
                    self.wr(self.sp(0x4c), self.c.eax)?;
                    self.ld(1, self.sp(0x4c))?;
                    self.wr(self.sp(0x50), self.c.ecx)?;
                    self.ld(2, self.sp(0x50))?;
                    at = 0x0016_b199;
                }
                // The helper missed: the point plus the helper's offset.
                0x0016_b0c7 => {
                    let edi = self.c.edi;
                    self.ld(0, edi)?;
                    self.add_m(0, self.sp(0x30))?;
                    self.st(self.sp(0x24), 0)?;
                    self.ld(0, w(edi, 4))?;
                    self.add_m(0, self.sp(0x34))?;
                    self.st(self.sp(0x28), 0)?;
                    self.ld(0, self.sp(0x38))?;
                    self.add_m(0, w(edi, 8))?;
                    self.st(self.sp(0x2c), 0)?;
                    at = 0x0016_b0f9;
                }
                // The second probe: backwards along the radius.
                0x0016_b0f9 => {
                    let edi = self.c.edi;
                    self.zero(0);
                    self.sub_m(0, self.sp(0xb980))?;
                    self.c.edx = self.sp(0xf4);
                    self.push(self.c.edx)?;
                    self.mov(1, 0);
                    self.mul_m(1, self.sp(0x1c))?;
                    self.st(self.sp(0x34), 1)?;
                    self.ld(1, self.sp(0x20))?;
                    self.c.eax = self.sp(0x34);
                    self.mul_r(1, 0);
                    self.push(self.c.eax)?;
                    self.st(self.sp(0x3c), 1)?;
                    self.ld(1, self.sp(0x28))?;
                    self.push(edi)?;
                    self.c.ecx = self.sp(0x178);
                    self.mul_r(1, 0);
                    self.push(self.c.ecx)?;
                    self.st(self.sp(0x48), 1)?;
                    self.probe_block(AFTER_HELPER_C)?;
                    at = AFTER_HELPER_C;
                }
                AFTER_HELPER_C => {
                    let edi = self.c.edi;
                    let hit = self.c.eax & 0xff != 0;
                    self.ld(4, self.sp(0x28))?;
                    self.ld(3, self.sp(0x24))?;
                    if hit {
                        self.c.edx = self.rd(self.sp(0x108))?;
                        self.c.eax = self.rd(self.sp(0x10c))?;
                        self.c.ecx = self.rd(self.sp(0x110))?;
                        at = 0x0016_b0a4;
                        continue;
                    }
                    self.ld(0, edi)?;
                    self.ld(1, w(edi, 4))?;
                    self.ld(2, self.sp(0x38))?;
                    self.add_m(0, self.sp(0x30))?;
                    self.add_m(1, self.sp(0x34))?;
                    self.add_m(2, w(edi, 8))?;
                    at = 0x0016_b199;
                }
                // The midpoint of the two contacts and its distance.
                0x0016_b199 => {
                    let bl0 = self.c.ebx & 0xff == 0;
                    self.ld(5, HALF)?;
                    self.ld(6, self.sp(0x2c))?;
                    self.add_r(0, 3);
                    self.mul_r(0, 5);
                    self.add_r(1, 4);
                    self.mul_r(1, 5);
                    self.add_r(2, 6);
                    self.mul_r(2, 5);
                    self.mov(5, 0);
                    self.sub_r(5, 3);
                    self.mov(3, 1);
                    self.sub_r(3, 4);
                    self.st(self.sp(0xb0), 3)?;
                    self.st(self.sp(0xac), 5)?;
                    let mut f = self.fpu();
                    f.fld32(self.rd(self.sp(0xac))?);
                    f.arith(arith_op::MUL, 0, src_kind::F32, self.rd(self.sp(0xac))?.into());
                    self.mov(3, 2);
                    self.sub_r(3, 6);
                    self.st(self.sp(0xb4), 3)?;
                    f.fld32(self.rd(self.sp(0xb4))?);
                    f.arith(arith_op::MUL, 0, src_kind::F32, self.rd(self.sp(0xb4))?.into());
                    f.arith(arith_op::ADD | replay::POP, 1, src_kind::ST, 0);
                    f.fld32(self.rd(self.sp(0xb0))?);
                    f.arith(arith_op::MUL, 0, src_kind::F32, self.rd(self.sp(0xb0))?.into());
                    f.arith(arith_op::ADD | replay::POP, 1, src_kind::ST, 0);
                    f.unary(unary_op::SQRT);
                    let len = f.store32(true);
                    f.commit(self.c);
                    self.wr(self.sp(0x14), len)?;
                    // Accumulate into the near sum (`bl` set) or the far one.
                    let (sum, best, count) = if bl0 { (0x64, 0x8c, 0x90) } else { (0x54, 0x94, 0x88) };
                    self.ld(3, self.sp(sum))?;
                    self.add_r(3, 0);
                    self.ld(0, self.sp(sum + 4))?;
                    self.add_r(0, 1);
                    self.ld(1, self.sp(best))?;
                    self.st(self.sp(sum + 4), 0)?;
                    self.ld(0, self.sp(sum + 8))?;
                    self.add_r(0, 2);
                    self.st(self.sp(sum + 8), 0)?;
                    self.ld(0, self.sp(0x14))?;
                    let ord = self.cmp_r(1, 0);
                    self.st(self.sp(sum), 3)?;
                    if !replay::below_equal(ord) {
                        self.st(self.sp(best), 0)?;
                    }
                    let n = self.rd(self.sp(count))?;
                    self.wr(self.sp(count), n.wrapping_add(1))?;
                    at = 0x0016_b2d1;
                }
                // The next record, or the average of the contacts.
                0x0016_b2d1 => {
                    self.c.eax = self.rd(self.sp(0xa8))?;
                    self.c.edx = movsx16(self.g.u16(self.sp(0x170))?);
                    self.c.eax = self.c.eax.wrapping_add(1);
                    self.c.esi = w(self.c.esi, 0x6c);
                    self.wr(self.sp(0xa8), self.c.eax)?;
                    if (self.c.eax as i32) < (self.c.edx as i32) {
                        at = 0x0016_a9cc;
                        continue;
                    }
                    self.c.eax = self.rd(self.sp(0x88))?;
                    self.c.ebx = self.pop()?;
                    if (self.c.eax as i32) <= 0 {
                        self.c.eax = self.rd(self.sp(0x8c))?;
                        if (self.c.eax as i32) <= 0 {
                            at = 0x0016_b3c8;
                            continue;
                        }
                        return self.average(0x60, 0x84);
                    }
                    return self.average(0x50, 0x8c);
                }
                0x0016_b3c8 => {
                    let (edi, ebp) = (self.c.edi, self.c.ebp);
                    self.c.edx = self.rd(edi)?;
                    self.ld(0, self.sp(0xb97c))?;
                    self.wr(ebp, self.c.edx)?;
                    self.c.eax = self.rd(w(edi, 4))?;
                    self.c.edx = self.rd(self.sp(0xb98c))?;
                    self.wr(w(ebp, 4), self.c.eax)?;
                    self.c.ecx = self.rd(w(edi, 8))?;
                    self.c.esi = self.pop()?;
                    self.wr(w(ebp, 8), self.c.ecx)?;
                    self.c.edi = self.pop()?;
                    self.st(self.c.edx, 0)?;
                    self.c.eax = low8(self.c.eax, 0);
                    self.c.ebp = self.pop()?;
                    return self.leave();
                }
                0x0016_b3fb => {
                    let (edi, ebp) = (self.c.edi, self.c.ebp);
                    self.c.ecx = self.rd(edi)?;
                    self.wr(ebp, self.c.ecx)?;
                    self.c.edx = self.rd(w(edi, 4))?;
                    self.wr(w(ebp, 4), self.c.edx)?;
                    self.c.ecx = self.rd(w(edi, 8))?;
                    self.c.edx = self.rd(self.sp(0xb988))?;
                    self.wr(w(ebp, 8), self.c.ecx)?;
                    self.c.edi = self.pop()?;
                    self.st(self.c.edx, 0)?;
                    self.c.ebp = self.pop()?;
                    return self.leave();
                }
                _ => unimplemented!("collision: {WHO}: entered at {at:#x}"),
            }
        }
    }

    /// `0x16b2ff`/`0x16b369`: the summed contact points divided by their
    /// count into the point out, the nearest distance into the distance
    /// out and AL 1. `sum` is the slot of the sum's x (`[esp + sum]` after
    /// the `pop ebx`), `best` the distance's.
    fn average(&mut self, sum: u32, best: u32) -> Result {
        let ebp = self.c.ebp;
        let n = self.c.eax;
        self.ld(0, ONE)?;
        let out = if sum == 0x50 {
            self.cvtsi2ss(1, n);
            let out = self.rd(self.sp(0xb98c))?;
            self.c.eax = out;
            out
        } else {
            let out = self.rd(self.sp(0xb98c))?;
            self.c.ecx = out;
            self.cvtsi2ss(1, n);
            out
        };
        self.div_r(0, 1);
        self.ld(1, self.sp(sum))?;
        self.mul_r(1, 0);
        self.st(ebp, 1)?;
        self.ld(1, self.sp(sum + 4))?;
        self.mul_r(1, 0);
        self.st(w(ebp, 4), 1)?;
        self.ld(1, self.sp(sum + 8))?;
        self.c.esi = self.pop()?;
        self.mul_r(1, 0);
        self.ld(0, self.sp(best))?;
        self.st(w(ebp, 8), 1)?;
        self.c.edi = self.pop()?;
        self.st(out, 0)?;
        self.c.eax = low8(self.c.eax, 1);
        self.c.ebp = self.pop()?;
        self.leave()
    }

    /// `0x16aa90`..`0x16ae38`'s edge: the edge's two crossing points, the
    /// distance of each to the point, and the closest of the three
    /// candidates (the edge's start, its end, the foot of the perpendicular)
    /// into the best slot.
    fn edge(&mut self) -> Fault<()> {
        let (esi, ebp) = (self.c.esi, self.c.ebp);
        self.c.edi = movsx16(self.g.u16(w(esi, 0x10))?);
        self.c.eax = self.c.eax.wrapping_add(1);
        self.c.ebx = self.rd(ebp)?;
        let a = self.rd(w(w(esi, self.c.edi << 2), 4u32.wrapping_neg()))?;
        self.wr(self.sp(0xd0), self.c.eax)?;
        // cdq; idiv dword [esi + 14h]
        self.c.edx = ((self.c.eax as i32) >> 31) as u32;
        let divisor = i64::from(self.rd(w(esi, 0x14))? as i32);
        let dividend = ((u64::from(self.c.edx) << 32) | u64::from(self.c.eax)) as i64;
        if divisor == 0 || i32::try_from(dividend / divisor).is_err() {
            unimplemented!("collision: {WHO}: idiv #DE ({dividend} / {divisor})");
        }
        self.c.eax = (dividend / divisor) as u32;
        self.c.edx = (dividend % divisor) as u32;
        self.c.eflags &= !0x8d5;
        self.c.eflags_defined &= !0x8d5;
        self.c.eax = self.g.u8(w(esi, 0x12))?.into();
        self.c.eax = w(self.c.eax, self.c.edi.wrapping_mul(2));
        self.c.eax = w(self.c.eax, self.c.eax.wrapping_mul(2));
        self.c.eax <<= 1;
        let cx = self.g.u16(w(self.c.eax, TABLE))?;
        self.c.ecx = low16(self.c.ecx, cx);
        let ax = self.g.u16(w(self.c.eax, TABLE + 2))?;
        self.c.eax = low16(self.c.eax, ax);
        self.c.ecx = movsx16(cx) << 2;
        self.c.eax = movsx16(ax);
        self.wr(self.idx(self.c.esp, self.c.ecx, 0x70), self.c.ebx)?;
        let k = self.rd(FLAT)?;
        self.c.ebx = self.rd(w(ebp, 4))?;
        self.c.eax <<= 2;
        let fl = {
            let mut f = self.fpu();
            f.fld32(a);
            f.unary(unary_op::ABS);
            f.fld32(k);
            let fl = f.fcomip();
            f.fstp_st0();
            f.commit(self.c);
            fl
        };
        self.wr(self.idx(self.c.esp, self.c.eax, 0x70), self.c.ebx)?;
        let (ecx, eax, edi, edx) = (self.c.ecx, self.c.eax, self.c.edi, self.c.edx);
        if jbe(fl) {
            self.ld(1, w(w(ecx, esi), 4u32.wrapping_neg()))?;
            self.mul_m(1, ebp)?;
            self.ld(0, w(esi, 8))?;
            self.sub_r(0, 1);
            self.ld(1, w(w(eax, esi), 4u32.wrapping_neg()))?;
            self.mul_m(1, w(ebp, 4))?;
            self.sub_r(0, 1);
            self.div_m(0, w(w(esi, edi << 2), 4u32.wrapping_neg()))?;
        } else {
            self.mov(0, 2);
        }
        // The same for the second crossing point.
        self.c.ecx = self.g.u8(w(esi, 0x12))?.into();
        self.c.ebx = self.rd(w(esi, edx.wrapping_mul(8).wrapping_add(0x18)))?;
        self.st(self.idx(self.c.esp, edi << 2, 0x70), 0)?;
        self.c.edi = movsx16(self.g.u16(w(esi, 0x10))?);
        self.c.eax = w(self.c.ecx, self.c.edi.wrapping_mul(2));
        self.c.eax = w(self.c.eax, self.c.eax.wrapping_mul(2));
        let a = self.rd(w(w(esi, self.c.edi << 2), 4u32.wrapping_neg()))?;
        self.c.eax <<= 1;
        let cx = self.g.u16(w(self.c.eax, TABLE))?;
        self.c.ecx = low16(self.c.ecx, cx);
        let ax = self.g.u16(w(self.c.eax, TABLE + 2))?;
        self.c.eax = low16(self.c.eax, ax);
        self.c.ecx = movsx16(cx) << 2;
        self.c.eax = movsx16(ax);
        self.wr(self.idx(self.c.esp, self.c.ecx, 0x9c), self.c.ebx)?;
        let k = self.rd(FLAT)?;
        self.c.ebx = self.rd(w(esi, edx.wrapping_mul(8).wrapping_add(0x1c)))?;
        self.c.ebp = w(esi, edx.wrapping_mul(8).wrapping_add(0x1c));
        self.c.eax <<= 2;
        let fl = {
            let mut f = self.fpu();
            f.fld32(a);
            f.unary(unary_op::ABS);
            f.fld32(k);
            let fl = f.fcomip();
            f.fstp_st0();
            f.commit(self.c);
            fl
        };
        self.wr(self.idx(self.c.esp, self.c.eax, 0x9c), self.c.ebx)?;
        let (ecx, eax, edi, ebp) = (self.c.ecx, self.c.eax, self.c.edi, self.c.ebp);
        if jbe(fl) {
            self.ld(0, w(w(esi, ecx), 4u32.wrapping_neg()))?;
            self.mul_m(0, w(esi, edx.wrapping_mul(8).wrapping_add(0x18)))?;
            self.ld(2, w(esi, 8))?;
            self.sub_r(2, 0);
            self.ld(0, w(w(esi, eax), 4u32.wrapping_neg()))?;
            self.mul_m(0, ebp)?;
            self.sub_r(2, 0);
            self.div_m(2, w(w(esi, edi << 2), 4u32.wrapping_neg()))?;
        }
        self.ld(0, self.sp(0x70))?;
        self.st(self.idx(self.c.esp, edi << 2, 0x9c), 2)?;
        self.ld(2, self.sp(0x74))?;
        self.ld(3, self.sp(0x9c))?;
        self.ld(4, self.sp(0xa0))?;
        self.mov(1, 7);
        self.ld(7, self.sp(0x78))?;
        self.sub_r(1, 2);
        self.sub_r(4, 2);
        self.mov(5, 6);
        self.ld(6, self.sp(0x44))?;
        self.sub_r(6, 7);
        self.sub_r(5, 0);
        self.sub_r(3, 0);
        self.ld(0, self.sp(0xa4))?;
        self.sub_r(0, 7);
        self.mov(2, 4);
        self.mul_r(2, 6);
        self.mov(7, 0);
        self.mul_r(7, 1);
        self.sub_r(2, 7);
        self.st(self.sp(0x124), 2)?;
        self.st(self.sp(0xec), 1)?;
        self.mov(2, 0);
        self.mul_r(2, 5);
        self.mov(7, 6);
        self.mul_r(7, 3);
        self.sub_r(2, 7);
        self.mul_r(1, 3);
        self.mov(7, 4);
        self.mul_r(7, 5);
        self.sub_r(1, 7);
        self.ld(7, w(esi, 4))?;
        self.mul_r(7, 1);
        self.ld(1, esi)?;
        self.mul_r(1, 2);
        self.zero(2);
        self.add_r(7, 1);
        self.ld(1, w(esi, 4u32.wrapping_neg()))?;
        self.mul_m(1, self.sp(0x124))?;
        self.add_r(7, 1);
        let ord = self.cmp_r(2, 7);
        self.st(self.sp(0x138), 0)?;
        if !replay::below_equal(ord) {
            self.ld(7, self.sp(0x40))?;
            self.ld(6, self.sp(0x3c))?;
            self.g.set_u8(self.sp(0x13), 0)?;
            return Ok(());
        }
        // 0x16ac87: the foot of the record's point on the edge's plane.
        let m4 = 4u32.wrapping_neg();
        self.ld(1, w(esi, 4))?;
        self.ld(2, esi)?;
        self.ld(7, w(esi, m4))?;
        self.mul_r(2, 0);
        self.mul_m(0, w(esi, m4))?;
        self.mul_r(1, 4);
        self.sub_r(1, 2);
        self.ld(2, w(esi, 4))?;
        self.mul_r(2, 3);
        self.sub_r(0, 2);
        self.ld(2, esi)?;
        self.mul_r(2, 3);
        self.mul_r(7, 4);
        self.sub_r(2, 7);
        self.mov(7, 1);
        self.mul_r(7, 5);
        self.mov(5, 2);
        self.mul_r(5, 6);
        self.ld(6, self.sp(0x3c))?;
        self.add_r(7, 5);
        self.mov(5, 0);
        self.mul_m(5, self.sp(0xec))?;
        self.add_r(7, 5);
        self.zero(5);
        self.sub_r(5, 7);
        self.ld(7, self.sp(0x40))?;
        self.mul_r(1, 5);
        self.mul_r(2, 5);
        self.add_m(2, self.sp(0x44))?;
        self.add_r(1, 6);
        self.mul_r(0, 5);
        self.ld(5, self.sp(0x138))?;
        self.st(self.sp(0xdc), 1)?;
        self.sub_m(1, self.sp(0x70))?;
        self.add_r(0, 7);
        self.st(self.sp(0xe4), 2)?;
        self.sub_m(2, self.sp(0x78))?;
        self.st(self.sp(0xe0), 0)?;
        self.sub_m(0, self.sp(0x74))?;
        self.mul_r(1, 3);
        self.mul_r(2, 5);
        self.add_r(1, 2);
        self.zero(2);
        self.mul_r(0, 4);
        self.add_r(1, 0);
        let ord = self.cmp_r(2, 1);
        let from = if !replay::below(ord) {
            0x70
        } else {
            self.mov(0, 4);
            self.mul_r(0, 4);
            self.mov(4, 3);
            self.mul_r(4, 3);
            self.mov(3, 5);
            self.add_r(0, 4);
            self.mul_r(3, 5);
            self.add_r(0, 3);
            let ord = self.cmp_r(1, 0);
            if !replay::below(ord) { 0x9c } else { 0xdc }
        };
        // The three coordinates, from the slots `from` names.
        self.c.eax = self.rd(self.sp(from))?;
        self.c.ecx = self.rd(self.sp(from + 4))?;
        self.c.edx = self.rd(self.sp(from + 8))?;
        // 0x16adc0: the squared distance to the record's point.
        let (eax, ecx, edx) = (self.c.eax, self.c.ecx, self.c.edx);
        self.wr(self.sp(0x84), edx)?;
        self.ld(3, self.sp(0x84))?;
        self.sub_m(3, self.sp(0x44))?;
        self.mov(4, 3);
        self.wr(self.sp(0x7c), eax)?;
        self.ld(0, self.sp(0x7c))?;
        self.wr(self.sp(0x80), ecx)?;
        self.ld(1, self.sp(0x80))?;
        self.sub_r(0, 6);
        self.sub_r(1, 7);
        self.mul_r(4, 3);
        self.mul_r(0, 0);
        self.mov(3, 1);
        self.mul_r(3, 1);
        self.ld(1, self.sp(0x60))?;
        self.add_r(0, 4);
        self.add_r(0, 3);
        let ord = self.cmp_r(1, 0);
        if !replay::below_equal(ord) {
            self.st(self.sp(0x60), 0)?;
            self.wr(self.sp(0xb8), eax)?;
            self.wr(self.sp(0xbc), ecx)?;
            self.wr(self.sp(0xc0), edx)?;
        }
        Ok(())
    }
}

/// The contact helper's wrapper entry: the port.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    let fp = regs::begin(c, WHO);
    let mut x = X { c, g, fp };
    let t = x.run(pc)?;
    regs::end(x.c, &x.fp, WHO);
    Ok(t)
}
