//! `0x0011e6f0`: the first parameter at which a segment meets a sphere,
//! left on the x87 stack. `eax` is the sphere's centre, `ecx` the
//! segment's start, `edx` its direction, the radius at `[esp + 4]`;
//! `ret 4`. The sphere pretest's sibling (`sphere`): the same quadratic,
//! with `(-b - sqrt(d)) / |dir|^2` as the result, and `1` (`0x45dbd8`) or
//! the constant at `0x44aed4` where the segment starts inside or misses.
//! Replays retail register, spill and flag producer for each exit, and the
//! x87 sequence through the lifter's helpers
//! (`guest_layout::points::COLLISION_SPHERE_ROOT`).
use super::regs::{self, addr, movaps, mulr, subss};
use crate::glue::{Memory, Result, add_flags, ret};
use crate::replay::{self, Fpu, arith_op, src_kind, unary_op};
use runtime::CpuAbi;
use sim_core::det::Fp;

pub const SITES: &[u32] = &[];

/// Pushed when the start is inside the sphere.
const INSIDE: u32 = 0x0045_dbd8;
/// Pushed when the segment points away or misses.
const MISS: u32 = 0x0044_aed4;
const FRAME: u32 = 0x14;

fn subr(c: &mut CpuAbi, fp: &mut Fp, d: usize, s: usize) {
    subss(c, fp, d, regs::lo(c, s));
}

fn leave(c: &mut CpuAbi, g: &mut impl Memory, fp: &Fp, fpu: Fpu) -> Result {
    regs::end(c, fp, "sphere root");
    fpu.commit(c);
    add_flags(c, c.esp, FRAME);
    c.esp = c.esp.wrapping_add(FRAME);
    ret(g, c, 4)
}

fn constant(c: &mut CpuAbi, g: &mut impl Memory, fp: &Fp, at: u32) -> Result {
    let mut fpu = Fpu::new(c, "sphere root", 2);
    fpu.fld32(g.u32(at)?);
    leave(c, g, fp, fpu)
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    assert_eq!(pc, guest_layout::points::COLLISION_SPHERE_ROOT.base, "sphere root: entered at {pc:#x}");
    let mut fp = regs::begin(c, "sphere root");
    let (a, b, d) = (c.eax, c.ecx, c.edx);
    let at = |p: u32, k: u32| p.wrapping_add(k);
    regs::load(c, 4, g.u32(at(b, 4))?);
    subss(c, &mut fp, 4, g.u32(at(a, 4))?);
    regs::load(c, 5, g.u32(at(b, 8))?);
    subss(c, &mut fp, 5, g.u32(at(a, 8))?);
    regs::load(c, 3, g.u32(b)?);
    subss(c, &mut fp, 3, g.u32(a)?);
    c.xmm[6] = [0; 16];
    movaps(c, 2, 5);
    mulr(c, &mut fp, 2, 5);
    movaps(c, 0, 4);
    mulr(c, &mut fp, 0, 4);
    addr(c, &mut fp, 2, 0);
    movaps(c, 0, 3);
    mulr(c, &mut fp, 0, 3);
    addr(c, &mut fp, 2, 0);
    regs::load(c, 0, g.u32(at(c.esp, 4))?);
    movaps(c, 1, 0);
    mulr(c, &mut fp, 1, 0);
    c.esp = c.esp.wrapping_sub(FRAME);
    let sp = c.esp;
    subr(c, &mut fp, 2, 1);
    // comiss 0, gap; jbe: the start is inside when 0 > gap.
    if !replay::below_equal(fp.comiss(0, regs::lo(c, 2))) {
        return constant(c, g, &fp, INSIDE);
    }
    c.eax = g.u32(d)?;
    c.ecx = g.u32(at(d, 4))?;
    c.edx = g.u32(at(d, 8))?;
    g.set_u32(at(sp, 0x10), c.edx)?;
    regs::load(c, 0, g.u32(at(sp, 0x10))?);
    movaps(c, 1, 0);
    mulr(c, &mut fp, 1, 5);
    g.set_u32(at(sp, 0xc), c.ecx)?;
    regs::load(c, 5, g.u32(at(sp, 0xc))?);
    movaps(c, 7, 5);
    mulr(c, &mut fp, 7, 4);
    addr(c, &mut fp, 1, 7);
    g.set_u32(at(sp, 8), c.eax)?;
    regs::load(c, 4, g.u32(at(sp, 8))?);
    movaps(c, 7, 4);
    mulr(c, &mut fp, 7, 3);
    addr(c, &mut fp, 1, 7);
    let ord = fp.comiss(regs::lo(c, 1), regs::lo(c, 6));
    g.set_u32(at(sp, 0x18), regs::lo(c, 1))?;
    if !replay::below(ord) {
        return constant(c, g, &fp, MISS);
    }
    mulr(c, &mut fp, 0, 0);
    movaps(c, 3, 5);
    mulr(c, &mut fp, 3, 5);
    addr(c, &mut fp, 0, 3);
    movaps(c, 3, 4);
    mulr(c, &mut fp, 3, 4);
    addr(c, &mut fp, 0, 3);
    g.set_u32(at(sp, 4), regs::lo(c, 0))?;
    mulr(c, &mut fp, 1, 1);
    mulr(c, &mut fp, 0, 2);
    subr(c, &mut fp, 1, 0);
    let ord = fp.comiss(regs::lo(c, 6), regs::lo(c, 1));
    g.set_u32(sp, regs::lo(c, 1))?;
    if replay::above_equal(ord) {
        return constant(c, g, &fp, MISS);
    }
    let mut fpu = Fpu::new(c, "sphere root", 2);
    fpu.fld32(g.u32(at(sp, 0x18))?);
    fpu.unary(unary_op::CHS);
    fpu.fld32(g.u32(sp)?);
    fpu.unary(unary_op::SQRT);
    fpu.xch(1);
    fpu.xch(1);
    fpu.arith(arith_op::SUB | replay::POP, 1, src_kind::ST, 0);
    fpu.arith(arith_op::DIV, 0, src_kind::F32, u64::from(g.u32(at(sp, 4))?));
    leave(c, g, &fp, fpu)
}
