//! `0x0011e800`: whether a point lies on a triangle, and its two
//! barycentric weights. `esi` is the point, `eax`, `ecx` and `edx` the
//! triangle's three vertices; the two weights go through the pointers at
//! `[esp + 4]` and `[esp + 8]`; `al` is the answer, `ret 8`. The triangle's
//! normal picks the projection plane through the dominant-axis helper
//! `0x00120850`, a guest call resumed at `0x0011e928`
//! (`guest_layout::points::COLLISION_RAY_TRIANGLE`). Replays retail
//! register, spill and flag producer for each exit.
use super::regs::{self, addr, movaps, mulr, mulss, subss};
use crate::glue::{Memory, Result, add_flags, call, ret};
use crate::replay;
use runtime::CpuAbi;
use sim_core::det::Fp;

pub const SITES: &[u32] = &[AFTER_AXIS];
const AFTER_AXIS: u32 = 0x0011_e928;
/// The dominant-axis helper: `ax` 0, 1 or 2 for the normal at `eax`.
const AXIS: u32 = 0x0012_0850;
/// `(u, v)` projection axes per row, three `i16` words each.
const ROWS: u32 = 0x0044_0b94;
/// The squared-length tolerance factor and the edge test's tolerance.
const EPSILON: u32 = 0x0045_dbdc;
/// One, for the weights' reciprocal.
const ONE: u32 = 0x0045_dbc0;
/// The floor the edge functions are compared against.
const FLOOR: u32 = 0x0045_ddfc;
/// The normal's component floor: positive when above it.
const COMPONENT: u32 = 0x0045_dbd8;
const FRAME: u32 = 0x30;

fn subr(c: &mut CpuAbi, fp: &mut Fp, d: usize, s: usize) {
    subss(c, fp, d, regs::lo(c, s));
}

fn leave(c: &mut CpuAbi, g: &mut impl Memory, fp: &Fp, found: bool) -> Result {
    regs::end(c, fp, "ray triangle");
    c.eax = regs::low8(c.eax, u8::from(found));
    add_flags(c, c.esp, FRAME);
    c.esp = c.esp.wrapping_add(FRAME);
    ret(g, c, 8)
}

fn store(c: &CpuAbi, g: &mut impl Memory, at: u32, r: usize) -> std::result::Result<(), runtime::GuestFault> {
    g.set_u32(at, regs::lo(c, r))
}

/// Entry, and resume after the axis helper.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    if pc == guest_layout::points::COLLISION_RAY_TRIANGLE.base {
        return entry(c, g);
    }
    if pc == AFTER_AXIS {
        return after_axis(c, g);
    }
    unimplemented!("collision: ray triangle: entered at {pc:#x}")
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let mut fp = regs::begin(c, "ray triangle");
    c.esp = c.esp.wrapping_sub(FRAME);
    let sp = c.esp;
    let (p, v0, v1, v2) = (c.esi, c.eax, c.ecx, c.edx);
    let at = |base: u32, k: u32| base.wrapping_add(k);
    regs::load(c, 0, g.u32(p)?);
    subss(c, &mut fp, 0, g.u32(v0)?);
    regs::load(c, 1, g.u32(at(v1, 4))?);
    subss(c, &mut fp, 1, g.u32(at(v0, 4))?);
    regs::load(c, 3, g.u32(at(v1, 8))?);
    subss(c, &mut fp, 3, g.u32(at(v0, 8))?);
    regs::load(c, 2, g.u32(at(v2, 4))?);
    subss(c, &mut fp, 2, g.u32(at(v0, 4))?);
    regs::load(c, 5, g.u32(v2)?);
    subss(c, &mut fp, 5, g.u32(v0)?);
    regs::load(c, 6, g.u32(v1)?);
    subss(c, &mut fp, 6, g.u32(v0)?);
    store(c, g, at(sp, 0xc), 0)?;
    regs::load(c, 0, g.u32(at(p, 4))?);
    subss(c, &mut fp, 0, g.u32(at(v0, 4))?);
    store(c, g, at(sp, 0x10), 0)?;
    regs::load(c, 0, g.u32(at(p, 8))?);
    subss(c, &mut fp, 0, g.u32(at(v0, 8))?);
    store(c, g, at(sp, 0x14), 0)?;
    regs::load(c, 0, g.u32(at(v2, 8))?);
    subss(c, &mut fp, 0, g.u32(at(v0, 8))?);
    store(c, g, at(sp, 0x1c), 2)?;
    movaps(c, 4, 3);
    mulr(c, &mut fp, 4, 2);
    mulr(c, &mut fp, 2, 6);
    store(c, g, at(sp, 0x2c), 3)?;
    movaps(c, 7, 1);
    mulr(c, &mut fp, 3, 5);
    mulr(c, &mut fp, 7, 0);
    store(c, g, at(sp, 0x20), 0)?;
    store(c, g, at(sp, 0x28), 1)?;
    mulr(c, &mut fp, 0, 6);
    subr(c, &mut fp, 0, 3);
    mulr(c, &mut fp, 1, 5);
    subr(c, &mut fp, 1, 2);
    movaps(c, 2, 0);
    mulss(c, &mut fp, 2, g.u32(at(sp, 0x10))?);
    movaps(c, 3, 1);
    mulss(c, &mut fp, 3, g.u32(at(sp, 0x14))?);
    addr(c, &mut fp, 2, 3);
    subr(c, &mut fp, 4, 7);
    movaps(c, 3, 4);
    mulss(c, &mut fp, 3, g.u32(at(sp, 0xc))?);
    addr(c, &mut fp, 2, 3);
    movaps(c, 3, 2);
    mulr(c, &mut fp, 3, 2);
    movaps(c, 2, 1);
    mulr(c, &mut fp, 2, 1);
    store(c, g, at(sp, 8), 1)?;
    movaps(c, 1, 0);
    mulr(c, &mut fp, 1, 0);
    store(c, g, at(sp, 4), 0)?;
    addr(c, &mut fp, 2, 1);
    movaps(c, 0, 4);
    mulr(c, &mut fp, 0, 4);
    addr(c, &mut fp, 2, 0);
    mulss(c, &mut fp, 2, g.u32(EPSILON)?);
    let ord = fp.comiss(regs::lo(c, 2), regs::lo(c, 3));
    store(c, g, at(sp, 0x18), 5)?;
    store(c, g, at(sp, 0x24), 6)?;
    store(c, g, sp, 4)?;
    if replay::below_equal(ord) {
        c.eax = regs::low8(c.eax, 0);
        return leave(c, g, &fp, false);
    }
    c.eax = sp;
    regs::end(c, &fp, "ray triangle");
    call(c, g, AXIS, AFTER_AXIS)
}

fn after_axis(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let mut fp = regs::begin(c, "ray triangle");
    let sp = c.esp;
    let at = |base: u32, k: u32| base.wrapping_add(k);
    c.eax = c.eax as u16 as i16 as i32 as u32;
    regs::load(c, 0, g.u32(at(sp, c.eax.wrapping_mul(4)))?);
    let ord = fp.comiss(regs::lo(c, 0), g.u32(COMPONENT)?);
    let positive = !replay::below_equal(ord);
    c.ecx = regs::low8(c.ecx, u8::from(positive));
    regs::load(c, 7, g.u32(FLOOR)?);
    c.ecx &= 0xff;
    c.eax = c.ecx.wrapping_add(c.eax.wrapping_mul(2));
    c.ecx = c.eax.wrapping_mul(3).wrapping_mul(2);
    c.eax = g.u16(at(ROWS, c.ecx))? as i16 as i32 as u32;
    c.ecx = g.u16(at(ROWS + 2, c.ecx))? as i16 as i32 as u32;
    c.ecx <<= 2;
    regs::load(c, 3, g.u32(at(sp, c.ecx.wrapping_add(0xc)))?);
    regs::load(c, 4, g.u32(at(sp, c.ecx.wrapping_add(0x18)))?);
    c.eax <<= 2;
    regs::load(c, 0, g.u32(at(sp, c.eax.wrapping_add(0x18)))?);
    regs::load(c, 6, g.u32(at(sp, c.eax.wrapping_add(0xc)))?);
    store(c, g, sp, 0)?;
    movaps(c, 2, 3);
    mulr(c, &mut fp, 2, 0);
    movaps(c, 0, 4);
    mulr(c, &mut fp, 0, 6);
    subr(c, &mut fp, 2, 0);
    if replay::below_equal(fp.comiss(regs::lo(c, 2), regs::lo(c, 7))) {
        return missed(c, g, &fp);
    }
    regs::load(c, 0, g.u32(at(sp, c.ecx.wrapping_add(0x24)))?);
    regs::load(c, 5, g.u32(at(sp, c.eax.wrapping_add(0x24)))?);
    movaps(c, 1, 0);
    mulr(c, &mut fp, 1, 6);
    mulr(c, &mut fp, 3, 5);
    subr(c, &mut fp, 1, 3);
    if replay::below_equal(fp.comiss(regs::lo(c, 1), regs::lo(c, 7))) {
        return missed(c, g, &fp);
    }
    mulss(c, &mut fp, 0, g.u32(sp)?);
    mulr(c, &mut fp, 4, 5);
    subr(c, &mut fp, 0, 4);
    if !replay::above(fp.comiss(regs::lo(c, 7), regs::lo(c, 0)))
        && replay::below_equal(fp.comiss(regs::lo(c, 0), g.u32(EPSILON)?))
    {
        return missed(c, g, &fp);
    }
    movaps(c, 3, 1);
    movaps(c, 4, 0);
    regs::addss(c, &mut fp, 4, g.u32(EPSILON)?);
    addr(c, &mut fp, 3, 2);
    if replay::below(fp.comiss(regs::lo(c, 4), regs::lo(c, 3))) {
        return missed(c, g, &fp);
    }
    regs::load(c, 3, g.u32(ONE)?);
    c.edx = g.u32(at(sp, 0x34))?;
    c.eax = g.u32(at(sp, 0x38))?;
    let q = fp.div(regs::lo(c, 3), regs::lo(c, 0));
    regs::set_lo(c, 3, q);
    movaps(c, 0, 3);
    mulr(c, &mut fp, 0, 1);
    store(c, g, c.edx, 0)?;
    mulr(c, &mut fp, 3, 2);
    store(c, g, c.eax, 3)?;
    leave(c, g, &fp, true)
}

fn missed(c: &mut CpuAbi, g: &mut impl Memory, fp: &Fp) -> Result {
    c.eax = regs::low8(c.eax, 0);
    leave(c, g, fp, false)
}
