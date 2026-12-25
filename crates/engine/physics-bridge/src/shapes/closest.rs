//! Closest points between the ray and a capsule's axis.

use x87::abi::{ARITH_POP, arith_op, unary_op};

use crate::shape_math::{M, R, Step};

const ZERO: u32 = 0x45_dbd8;
const PARALLEL: u32 = 0x45_dd4c;

/// `(start, end, point, out)`: the point of the segment nearest `point`.
pub(super) fn point_on_segment(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_dfc0)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.eax = m.arg(0x2d_dfc9, 0xc)?;
    m.load_ps(0x2d_dfcc, 2, m.c.eax)?;
    m.c.ecx = m.arg(0x2d_dfcf, 0x10)?;
    m.load_ps(0x2d_dfd2, 3, m.c.ecx)?;
    m.c.edx = m.arg(0x2d_dfd5, 8)?;
    m.load_ps(0x2d_dfd8, 0, m.c.edx)?;
    m.movaps(1, 3);
    m.subps(0x2d_dfde, 1, 2)?;
    m.movaps(4, 2);
    m.subps(0x2d_dfe4, 4, 0)?;
    m.movaps(0, 1);
    m.mulps(0x2d_dfea, 0, 4)?;
    m.dot([0x2d_dff4, 0x2d_dfff], 0, 4, 5)?;
    let (along, length) = (m.sp(8), m.sp(0xc));
    m.c.eax = along;
    m.store_ss(0x2d_e007, 5, m.c.eax)?;
    m.fld(0x2d_e00b, 0x144, along)?;
    m.funary(0x2d_e00f, 0x1e0, unary_op::CHS)?;
    m.movaps(0, 1);
    m.fst(0x2d_e014, 0x154, along, false)?;
    m.mulps(0x2d_e018, 0, 1)?;
    m.fcomp(0x2d_e01b, 0x01d, ZERO)?;
    m.pick(4, 0, 0x55);
    m.movaps(5, 0);
    m.addss(0x2d_e02b, 4, 0)?;
    m.fnstsw();
    m.shufps(5, 0, 0xaa);
    m.c.ecx = length;
    m.test_ah(0x41);
    let before = !m.parity();
    m.addss(0x2d_e03c, 5, 4)?;
    m.store_ss(0x2d_e040, 5, m.c.ecx)?;
    if before {
        m.c.edx = m.arg(0x2d_e046, 0x14)?;
        m.store_ps(0x2d_e049, 2, m.c.edx)?;
        return m.leave(0x2d_e04c, 0x10);
    }
    m.fld(0x2d_e052, 0x144, along)?;
    m.fcomp(0x2d_e056, 0x05c, length)?;
    if !m.status_any(1) {
        m.c.eax = m.arg(0x2d_e061, 0x14)?;
        m.store_ps(0x2d_e064, 3, m.c.eax)?;
        return m.leave(0x2d_e067, 0x10);
    }
    m.fld(0x2d_e06d, 0x144, along)?;
    m.c.ecx = m.arg(0x2d_e071, 0x14)?;
    m.farith(0x2d_e074, 0x074, arith_op::DIV, length)?;
    m.fst(0x2d_e078, 0x15c, length, true)?;
    m.load_ss(0x2d_e07c, 0, length)?;
    m.pick(3, 0, 0);
    m.mulps(0x2d_e089, 3, 1)?;
    m.addps(0x2d_e08c, 2, 3)?;
    m.store_ps(0x2d_e08f, 2, m.c.ecx)?;
    m.leave(0x2d_e092, 0x10)
}

/// `(p, u, q, v, distance, s, t, on_first, on_second)`: the nearest points of
/// the lines `p + s u` and `q + t v` and their squared distance.
pub(super) fn line_to_line(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_ddf0)?;
    m.c.esp = m.sub(m.c.esp, 0x24);
    dot_products(m)?;
    let (uu, ww, uv, uw) = (m.sp(0x1c), m.sp(0x24), m.sp(0x18), m.sp(0x28));
    let (vw, denominator) = (m.sp(0x2c), m.sp(0x24));
    let uv2 = m.sp(0x20);
    m.fld(0x2d_decb, 0x144, uu)?;
    m.farith(0x2d_decf, 0x04c, arith_op::MUL, ww)?;
    m.fld(0x2d_ded3, 0x144, uv)?;
    m.farith(0x2d_ded7, 0x04c, arith_op::MUL, uv)?;
    m.fst(0x2d_dedb, 0x154, uv2, false)?;
    m.freg(0x2d_dedf, 0x0e9, arith_op::SUBR, 0, 1)?;
    m.fst(0x2d_dee1, 0x154, denominator, false)?;
    m.funary(0x2d_dee5, 0x1e1, unary_op::ABS)?;
    m.fxch(0x2d_dee7)?;
    m.funary(0x2d_dee9, 0x1e1, unary_op::ABS)?;
    m.fxch(0x2d_deeb)?;
    m.fxch(0x2d_deed)?;
    m.farith(0x2d_deef, 0x044, arith_op::ADD, uv2)?;
    m.farith(0x2d_def3, 0x00d, arith_op::MUL, PARALLEL)?;
    m.fcompp(0x2d_def9)?;
    m.fnstsw();
    m.test_ah(5);
    m.c.eax = m.arg(0x2d_df00, 0x1c)?;
    let s = m.c.eax;
    if m.parity() {
        m.w32(0x2d_df1f, s, 0)?;
    } else {
        m.fld(0x2d_df05, 0x144, uu)?;
        m.farith(0x2d_df09, 0x04c, arith_op::MUL, vw)?;
        m.fld(0x2d_df0d, 0x144, uw)?;
        m.farith(0x2d_df11, 0x04c, arith_op::MUL, uv)?;
        m.freg(0x2d_df15, 0x6e9, arith_op::SUB | ARITH_POP, 1, 0)?;
        m.farith(0x2d_df17, 0x074, arith_op::DIV, denominator)?;
        m.fst(0x2d_df1b, 0x118, s, true)?;
    }
    m.fld(0x2d_df25, 0x144, uv)?;
    m.c.ebx = m.arg(0x2d_df29, 0x20)?;
    m.farith(0x2d_df2c, 0x008, arith_op::MUL, m.c.eax)?;
    m.farith(0x2d_df2e, 0x064, arith_op::SUB, uw)?;
    m.farith(0x2d_df32, 0x074, arith_op::DIV, uu)?;
    m.fld_st(0x2d_df36, 0)?;
    m.fst(0x2d_df38, 0x11b, m.c.ebx, true)?;
    points(m)
}

/// `u.v`, `w.u`, `w.v`, `u.u` and `v.v` for `w = q - p`, stored on the stack.
fn dot_products(m: &mut M) -> R {
    m.c.ecx = m.arg(0x2d_ddf9, 8)?;
    m.c.edx = m.arg(0x2d_ddfc, 0x10)?;
    m.load_ps(0x2d_ddff, 0, m.c.ecx)?;
    m.load_ps(0x2d_de02, 1, m.c.edx)?;
    m.subps(0x2d_de05, 1, 0)?;
    m.push(0x2d_de08, m.c.ebx)?;
    m.push(0x2d_de09, m.c.esi)?;
    m.c.esi = m.arg(0x2d_de0a, 0x14)?;
    m.load_ps(0x2d_de0d, 2, m.c.esi)?;
    m.push(0x2d_de10, m.c.edi)?;
    m.c.edi = m.arg(0x2d_de11, 0xc)?;
    m.load_ps(0x2d_de14, 3, m.c.edi)?;
    m.movaps(0, 3);
    m.mulps(0x2d_de1a, 0, 2)?;
    m.dot([0x2d_de24, 0x2d_de2f], 0, 4, 5)?;
    m.movaps(0, 3);
    m.mulps(0x2d_de36, 0, 1)?;
    m.pick(4, 0, 0x55);
    m.addss(0x2d_de40, 4, 0)?;
    m.c.eax = m.sp(0x18);
    m.store_ss(0x2d_de48, 5, m.c.eax)?;
    m.pick(5, 0, 0xaa);
    m.movaps(0, 2);
    m.mulps(0x2d_de56, 0, 1)?;
    m.pick(1, 0, 0x55);
    m.addss(0x2d_de60, 1, 0)?;
    m.addss(0x2d_de64, 5, 4)?;
    m.pick(4, 0, 0xaa);
    m.addss(0x2d_de6f, 4, 1)?;
    m.movaps(0, 3);
    m.mulps(0x2d_de76, 0, 3)?;
    m.c.eax = m.sp(0x2c);
    m.store_ss(0x2d_de7d, 5, m.c.eax)?;
    m.pick(1, 0, 0x55);
    m.addss(0x2d_de88, 1, 0)?;
    m.movaps(3, 0);
    m.c.eax = m.sp(0x28);
    m.shufps(3, 0, 0xaa);
    m.movaps(0, 2);
    m.mulps(0x2d_de9a, 0, 2)?;
    m.addss(0x2d_de9d, 3, 1)?;
    m.store_ss(0x2d_dea1, 4, m.c.eax)?;
    m.c.eax = m.sp(0x24);
    m.store_ss(0x2d_dea9, 3, m.c.eax)?;
    m.pick(1, 0, 0x55);
    m.movaps(2, 0);
    m.addss(0x2d_deb7, 1, 0)?;
    m.shufps(2, 0, 0xaa);
    m.c.eax = m.sp(0x1c);
    m.addss(0x2d_dec3, 2, 1)?;
    m.store_ss(0x2d_dec7, 2, m.c.eax)
}

/// Store both nearest points and the squared distance between them. ST0 is
/// `t`, whose slot is in EBX, and `s` is at `[eax]`.
fn points(m: &mut M) -> Step {
    let scratch = m.sp(0x2c);
    m.c.eax = m.r32(0x2d_df3a, m.c.eax)?;
    m.load_ps(0x2d_df3c, 1, m.c.edi)?;
    m.w32(0x2d_df3f, scratch, m.c.eax)?;
    m.load_ss(0x2d_df43, 0, scratch)?;
    m.fst(0x2d_df49, 0x15c, scratch, true)?;
    m.pick(2, 0, 0);
    m.load_ss(0x2d_df54, 0, scratch)?;
    m.mulps(0x2d_df5a, 2, 1)?;
    m.load_ps(0x2d_df5d, 1, m.c.ecx)?;
    m.c.ecx = m.arg(0x2d_df60, 0x24)?;
    m.addps(0x2d_df63, 1, 2)?;
    m.load_ps(0x2d_df66, 2, m.c.esi)?;
    m.pick(3, 0, 0);
    m.mulps(0x2d_df70, 3, 2)?;
    m.load_ps(0x2d_df73, 2, m.c.edx)?;
    m.c.edx = m.arg(0x2d_df76, 0x28)?;
    m.addps(0x2d_df79, 2, 3)?;
    m.movaps(0, 1);
    m.store_ps(0x2d_df7f, 1, m.c.ecx)?;
    m.c.ecx = m.arg(0x2d_df82, 0x18)?;
    m.subps(0x2d_df85, 0, 2)?;
    m.mulps(0x2d_df88, 0, 0)?;
    m.store_ps(0x2d_df8b, 2, m.c.edx)?;
    m.pick(1, 0, 0x55);
    m.movaps(2, 0);
    m.addss(0x2d_df98, 1, 0)?;
    m.shufps(2, 0, 0xaa);
    m.c.eax = m.sp(0x2c);
    m.c.edi = m.pop(0x2d_dfa4)?;
    m.addss(0x2d_dfa5, 2, 1)?;
    m.store_ss(0x2d_dfa9, 2, m.c.eax)?;
    m.fld(0x2d_dfad, 0x144, m.sp(0x28))?;
    m.c.esi = m.pop(0x2d_dfb1)?;
    m.fst(0x2d_dfb2, 0x119, m.c.ecx, true)?;
    m.c.ebx = m.pop(0x2d_dfb4)?;
    m.leave(0x2d_dfb5, 0x24)
}
