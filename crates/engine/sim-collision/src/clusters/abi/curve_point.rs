//! `0x212100`: a point on a curve through four control points. EAX, EDX,
//! ECX and ESI point at the four `(x, y, z)` control points; the stack
//! holds the output vector, two knot spacings and a parameter (`ret 0x10`).
//! Each component is a divided-difference blend of the control points,
//! evaluated in retail's operation order.
//!
//! The body is straight-line SSE with no call and no flag producer. It
//! replays retail's stack traffic too: the caller's argument slots and the
//! saved ECX slot are scratch, and ECX is restored from its slot after the
//! slot has held a float (`guest_layout::points::CURVE_POINT`).
use crate::glue::{Memory, Result, pop, push, ret};
use crate::queries::abi::regs::{self, addr, load, lo, movaps, mulr, mulss, subss};
use runtime::CpuAbi;
use sim_core::det::Fp;

pub const ENTRY: u32 = 0x0021_2100;
pub const SITES: &[u32] = &[];
const HALF: u32 = 0x0045_dc0c;
const ONE: u32 = 0x0045_dbc0;
const SCALE: u32 = 0x0045_dbd4;

fn subr(c: &mut CpuAbi, fp: &mut Fp, d: usize, s: usize) {
    let v = lo(c, s);
    subss(c, fp, d, v);
}

fn divss(c: &mut CpuAbi, fp: &mut Fp, d: usize, src: u32) {
    let r = fp.div(lo(c, d), src);
    regs::set_lo(c, d, r);
}

fn divr(c: &mut CpuAbi, fp: &mut Fp, d: usize, s: usize) {
    let v = lo(c, s);
    divss(c, fp, d, v);
}

fn at(base: u32, k: u32) -> u32 {
    base.wrapping_add(k)
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    assert_eq!(pc, ENTRY, "curve point: entered at {pc:#x}");
    let mut fp = regs::begin(c, "curve point");
    let fp = &mut fp;
    push(c, g, c.ecx)?;
    load(c, 1, g.u32(c.edx)?);
    load(c, 2, g.u32(c.esi)?);
    load(c, 0, g.u32(c.ecx)?);
    load(c, 3, g.u32(c.eax)?);
    load(c, 6, g.u32(at(c.esp, 0x10))?);
    subr(c, fp, 0, 1);
    load(c, 4, g.u32(at(c.esp, 0xc))?);
    load(c, 5, g.u32(at(c.esp, 0x14))?);
    subr(c, fp, 1, 2);
    subr(c, fp, 0, 1);
    subr(c, fp, 2, 3);
    subr(c, fp, 1, 2);
    push(c, g, c.edi)?;
    let sp = c.esp;
    c.edi = g.u32(at(sp, 0xc))?;
    g.set_u32(at(sp, 0xc), lo(c, 1))?;
    movaps(c, 1, 6);
    mulss(c, fp, 1, g.u32(HALF)?);
    g.set_u32(at(sp, 4), lo(c, 2))?;
    movaps(c, 2, 5);
    movaps(c, 7, 4);
    addr(c, fp, 7, 6);
    movaps(c, 3, 1);
    addr(c, fp, 3, 4);
    movaps(c, 4, 5);
    subss(c, fp, 5, g.u32(at(sp, 0x10))?);
    subr(c, fp, 4, 7);
    movaps(c, 7, 5);
    load(c, 5, g.u32(ONE)?);
    divr(c, fp, 5, 6);
    subr(c, fp, 2, 3);
    movaps(c, 3, 6);
    load(c, 6, g.u32(at(sp, 0xc))?);
    subr(c, fp, 0, 6);
    mulss(c, fp, 3, g.u32(SCALE)?);
    mulr(c, fp, 0, 2);
    divr(c, fp, 0, 3);
    addr(c, fp, 0, 6);
    load(c, 6, g.u32(c.eax)?);
    mulr(c, fp, 0, 4);
    divr(c, fp, 0, 1);
    regs::addss(c, fp, 0, g.u32(at(sp, 4))?);
    mulr(c, fp, 0, 5);
    mulr(c, fp, 0, 7);
    addr(c, fp, 0, 6);
    g.set_u32(c.edi, lo(c, 0))?;
    // y
    load(c, 6, g.u32(at(c.edx, 4))?);
    load(c, 0, g.u32(at(c.ecx, 4))?);
    subr(c, fp, 0, 6);
    g.set_u32(at(sp, 0x10), lo(c, 7))?;
    load(c, 7, g.u32(at(c.esi, 4))?);
    subr(c, fp, 6, 7);
    g.set_u32(at(sp, 0xc), lo(c, 6))?;
    load(c, 6, g.u32(at(c.eax, 4))?);
    subr(c, fp, 7, 6);
    load(c, 6, g.u32(at(sp, 0xc))?);
    subr(c, fp, 0, 6);
    subr(c, fp, 6, 7);
    subr(c, fp, 0, 6);
    mulr(c, fp, 0, 2);
    divr(c, fp, 0, 3);
    addr(c, fp, 0, 6);
    load(c, 6, g.u32(at(c.eax, 4))?);
    mulr(c, fp, 0, 4);
    divr(c, fp, 0, 1);
    addr(c, fp, 0, 7);
    mulr(c, fp, 0, 5);
    mulss(c, fp, 0, g.u32(at(sp, 0x10))?);
    addr(c, fp, 0, 6);
    g.set_u32(at(c.edi, 4), lo(c, 0))?;
    // z
    load(c, 6, g.u32(at(c.edx, 8))?);
    load(c, 7, g.u32(at(c.esi, 8))?);
    load(c, 0, g.u32(at(c.ecx, 8))?);
    subr(c, fp, 0, 6);
    subr(c, fp, 6, 7);
    g.set_u32(at(sp, 0xc), lo(c, 6))?;
    load(c, 6, g.u32(at(c.eax, 8))?);
    subr(c, fp, 7, 6);
    load(c, 6, g.u32(at(sp, 0xc))?);
    subr(c, fp, 0, 6);
    subr(c, fp, 6, 7);
    subr(c, fp, 0, 6);
    mulr(c, fp, 0, 2);
    divr(c, fp, 0, 3);
    addr(c, fp, 0, 6);
    mulr(c, fp, 0, 4);
    divr(c, fp, 0, 1);
    load(c, 1, g.u32(at(c.eax, 8))?);
    addr(c, fp, 0, 7);
    mulr(c, fp, 0, 5);
    mulss(c, fp, 0, g.u32(at(sp, 0x10))?);
    addr(c, fp, 0, 1);
    g.set_u32(at(c.edi, 8), lo(c, 0))?;
    c.edi = pop(c, g)?;
    c.ecx = pop(c, g)?;
    regs::end(c, fp, "curve point");
    ret(g, c, 0x10)
}
