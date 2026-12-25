//! The triangle's ray cast, `(out, input, hit)`: intersect the plane, then
//! keep the point inside all three edges.

use x87::abi::arith_op;

use crate::shape_math::{M, R, Step};

const ONES: u32 = 0x41_2420;
const SIGNS: u32 = 0x41_24a0;
const ZERO: u32 = 0x45_dbd8;
const TOLERANCE: u32 = 0x45_ddfc;

pub(super) fn cast(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_cc80)?;
    m.c.esp = m.sub(m.c.esp, 0x30);
    normal(m)?;
    if !crosses(m)? || !contains(m)? {
        m.c.eax = m.arg(0x2f_cfb8, 8)?;
        m.w8(0x2f_cfbb, m.c.eax, 0)?;
        return m.leave(0x2f_cfbe, 0xc);
    }
    report(m)
}

/// The unnormalised face normal in `xmm0`, the first corner in `xmm2` and
/// the others in `xmm4` and `[esp + 10h]`.
fn normal(m: &mut M) -> R {
    m.load_ps(0x2f_cc89, 2, m.c.ecx.wrapping_add(0x10))?;
    m.load_ps(0x2f_cc8d, 1, m.c.ecx.wrapping_add(0x30))?;
    m.load_ps(0x2f_cc91, 4, m.c.ecx.wrapping_add(0x20))?;
    m.store_ps(0x2f_cc95, 1, m.sp(0x10))?;
    m.subps(0x2f_cc9a, 1, 2)?;
    m.pick(3, 1, 0xc9);
    m.movaps(0, 4);
    m.subps(0x2f_cca7, 0, 2)?;
    m.pick(5, 0, 0xd2);
    m.mulps(0x2f_ccb1, 5, 3)?;
    m.pick(3, 1, 0xd2);
    m.pick(1, 0, 0xc9);
    m.movaps(0, 1);
    m.mulps(0x2f_ccc5, 0, 3)?;
    m.subps(0x2f_ccc8, 0, 5)
}

/// Whether the ray's ends straddle the plane nearer than the fraction in
/// `hit`. The fraction is left at `[esp + 8]`, the denominator's side at
/// `[esp]` and the point in `xmm5`.
fn crosses(m: &mut M) -> R<bool> {
    let (side, ends, offset) = (m.sp(0), m.sp(4), m.sp(8));
    m.movaps(1, 2);
    m.mulps(0x2f_ccce, 1, 0)?;
    m.dot([0x2f_ccd8, 0x2f_cce3], 1, 3, 5)?;
    m.c.eax = offset;
    m.store_ss(0x2f_cceb, 5, m.c.eax)?;
    m.c.eax = m.arg(0x2f_ccef, 0xc)?;
    let input = m.c.eax;
    m.load_ps(0x2f_ccf2, 3, input)?;
    m.movaps(1, 0);
    m.mulps(0x2f_ccf8, 1, 3)?;
    m.dot([0x2f_cd02, 0x2f_cd0d], 1, 5, 6)?;
    m.load_ps(0x2f_cd11, 5, input.wrapping_add(0x10))?;
    m.c.ecx = ends;
    m.store_ss(0x2f_cd19, 6, m.c.ecx)?;
    m.fld(0x2f_cd1d, 0x144, ends)?;
    m.farith(0x2f_cd21, 0x064, arith_op::SUB, offset)?;
    m.movaps(1, 0);
    m.mulps(0x2f_cd28, 1, 5)?;
    m.movaps(6, 1);
    m.fst(0x2f_cd2e, 0x11c, side, true)?;
    m.shufps(6, 1, 0x55);
    m.movaps(7, 1);
    m.addss(0x2f_cd38, 6, 1)?;
    m.shufps(7, 1, 0xaa);
    m.c.edx = ends;
    m.addss(0x2f_cd44, 7, 6)?;
    m.store_ss(0x2f_cd48, 7, m.c.edx)?;
    m.fld(0x2f_cd4c, 0x144, ends)?;
    m.farith(0x2f_cd50, 0x064, arith_op::SUB, offset)?;
    m.fst(0x2f_cd54, 0x154, ends, false)?;
    m.farith(0x2f_cd58, 0x00c, arith_op::MUL, side)?;
    m.fcomp(0x2f_cd5b, 0x01d, ZERO)?;
    if !m.status_any(1) {
        // Not opposite sides: only one end exactly on the plane counts.
        m.fld_abs(0x2f_cd68, ZERO)?;
        m.fld(0x2f_cd6e, 0x104, side)?;
        m.fucompp(0x2f_cd71)?;
        if m.status_parity(0x44) {
            return Ok(false);
        }
        m.fld_abs(0x2f_cd7e, ZERO)?;
        m.fld(0x2f_cd84, 0x144, ends)?;
        m.fucompp(0x2f_cd88)?;
        if !m.status_parity(0x44) {
            return Ok(false);
        }
    }
    m.fld(0x2f_cd95, 0x104, side)?;
    m.c.ecx = m.arg(0x2f_cd98, 0x10)?;
    m.farith(0x2f_cd9b, 0x064, arith_op::SUB, ends)?;
    m.farith(0x2f_cd9f, 0x03c, arith_op::DIVR, side)?;
    m.fst(0x2f_cda2, 0x15c, offset, true)?;
    m.fld(0x2f_cda6, 0x144, offset)?;
    m.fcomp(0x2f_cdaa, 0x059, m.c.ecx.wrapping_add(0x14))?;
    Ok(!m.status_parity(5))
}

/// Whether the crossing point is inside every edge, within a tolerance
/// scaled by the normal's squared length.
fn contains(m: &mut M) -> R<bool> {
    let (limit, scratch) = (m.sp(4), m.sp(0xc));
    m.c.edx = m.stack(0x2f_cdb8, 8)?;
    m.movaps(1, 0);
    m.mulps(0x2f_cdbf, 1, 0)?;
    m.dot([0x2f_cdc9, 0x2f_cdd4], 1, 6, 7)?;
    m.w32(0x2f_cdd8, scratch, m.c.edx)?;
    m.load_ss(0x2f_cddc, 1, scratch)?;
    m.splat(1);
    m.movaps(6, 1);
    m.mulps(0x2f_cde9, 6, 5)?;
    m.load_ps(0x2f_cdec, 5, ONES)?;
    m.subps(0x2f_cdf3, 5, 1)?;
    m.mulps(0x2f_cdf6, 5, 3)?;
    m.addps(0x2f_cdf9, 5, 6)?;
    m.subps(0x2f_cdfc, 2, 5)?;
    m.movaps(6, 2);
    m.movaps(1, 2);
    m.shufps(1, 2, 0xc9);
    m.subps(0x2f_ce09, 4, 5)?;
    m.shufps(6, 2, 0xd2);
    m.movaps(3, 4);
    m.c.eax = limit;
    m.store_ss(0x2f_ce17, 7, m.c.eax)?;
    m.fld(0x2f_ce1b, 0x144, limit)?;
    m.farith(0x2f_ce1f, 0x00d, arith_op::MUL, TOLERANCE)?;
    m.shufps(3, 4, 0xc9);
    m.store_ps(0x2f_ce29, 1, m.sp(0x20))?;
    m.shufps(4, 4, 0xd2);
    m.movaps(2, 6);
    m.fst(0x2f_ce35, 0x15c, limit, true)?;
    m.mulps(0x2f_ce39, 2, 3)?;
    m.mulps(0x2f_ce3c, 1, 4)?;
    m.subps(0x2f_ce3f, 1, 2)?;
    m.mulps(0x2f_ce42, 1, 0)?;
    let first = Edge {
        register: Register::Eax,
        sum: [0x2f_ce53, 0x2f_ce5b],
        store: 0x2f_ce5f,
        load: 0x2f_ce63,
        compare: 0x2f_ce67,
    };
    if !first.inside(m, 2, 7)? {
        return Ok(false);
    }
    m.load_ps(0x2f_ce76, 1, m.sp(0x10))?;
    m.subps(0x2f_ce7b, 1, 5)?;
    m.movaps(5, 1);
    m.pick(2, 5, 0xc9);
    m.mulps(0x2f_ce88, 4, 2)?;
    m.shufps(5, 5, 0xd2);
    m.mulps(0x2f_ce8f, 3, 5)?;
    m.subps(0x2f_ce92, 3, 4)?;
    m.movaps(1, 3);
    m.mulps(0x2f_ce98, 1, 0)?;
    let second = Edge {
        register: Register::Edx,
        sum: [0x2f_cea5, 0x2f_ceb1],
        store: 0x2f_ceb5,
        load: 0x2f_ceb9,
        compare: 0x2f_cebd,
    };
    if !second.inside(m, 3, 4)? {
        return Ok(false);
    }
    let edge = m.r128(0x2f_cecc, m.sp(0x20))?;
    m.packed(0x2f_cecc, simd::mulps, 5, edge)?;
    m.mulps(0x2f_ced1, 2, 6)?;
    m.subps(0x2f_ced4, 2, 5)?;
    m.movaps(1, 2);
    m.mulps(0x2f_ceda, 1, 0)?;
    let third = Edge {
        register: Register::Eax,
        sum: [0x2f_ceeb, 0x2f_cef3],
        store: 0x2f_cef7,
        load: 0x2f_cefb,
        compare: 0x2f_ceff,
    };
    third.inside(m, 2, 3)
}

/// Which register retail leaves pointing at the stored side.
enum Register {
    Eax,
    Edx,
}

/// The instructions that test one edge's side of the point.
struct Edge {
    register: Register,
    sum: [u32; 2],
    store: u32,
    load: u32,
    compare: u32,
}

impl Edge {
    /// Sum `xmm1`'s lanes into `second` through `first`, and whether it
    /// reaches the limit at `[esp + 4]`.
    fn inside(&self, m: &mut M, first: usize, second: usize) -> R<bool> {
        m.dot(self.sum, 1, first, second)?;
        let at = m.sp(0xc);
        match self.register {
            Register::Eax => m.c.eax = at,
            Register::Edx => m.c.edx = at,
        }
        m.store_ss(self.store, second, at)?;
        m.fld(self.load, 0x144, at)?;
        m.fcomp(self.compare, 0x05c, m.sp(4))?;
        Ok(!m.status_any(1))
    }
}

/// Write the normal towards the ray's start, unit length, with the fraction.
fn report(m: &mut M) -> Step {
    m.fld(0x2f_cf0e, 0x104, m.sp(0))?;
    m.c.edx = m.stack(0x2f_cf11, 8)?;
    m.fcomp(0x2f_cf15, 0x01d, ZERO)?;
    m.w32(0x2f_cf1b, m.c.ecx.wrapping_add(0x14), m.c.edx)?;
    if m.status_any(0x41) {
        m.load_ps(0x2f_cf25, 1, SIGNS)?;
        m.xorps(0, m.x(1));
    }
    let hit = m.c.ecx;
    m.store_ps(0x2f_cf2f, 0, hit)?;
    m.load_ps(0x2f_cf32, 1, hit)?;
    m.c.eax = m.arg(0x2f_cf35, 8)?;
    m.movaps(0, 1);
    m.mulps(0x2f_cf3b, 0, 1)?;
    m.pick(2, 0, 0x55);
    m.addss(0x2f_cf45, 2, 0)?;
    m.pick(3, 0, 0xaa);
    m.movaps(0, 3);
    m.addss(0x2f_cf53, 0, 2)?;
    let (root, constant) = (m.sp(0x10), m.sp(0xc));
    m.store_ps(0x2f_cf57, 0, root)?;
    m.rsqrtss(2, 0);
    m.store_ss(0x2f_cf60, 2, root)?;
    m.load_ps(0x2f_cf66, 2, root)?;
    m.mulss(0x2f_cf6b, 0, 2)?;
    m.mulss(0x2f_cf6f, 0, 2)?;
    m.constant_ss([0x2f_cf73, 0x2f_cf7b], 3, constant, 3.0)?;
    m.subss(0x2f_cf81, 3, 0)?;
    m.constant_ss([0x2f_cf85, 0x2f_cf8d], 0, constant, 0.5)?;
    m.mulss(0x2f_cf93, 0, 2)?;
    m.mulss(0x2f_cf97, 0, 3)?;
    m.pick(2, 0, 0);
    m.mulps(0x2f_cfa2, 2, 1)?;
    m.store_ps(0x2f_cfa5, 2, hit)?;
    m.w32(0x2f_cfa8, hit.wrapping_add(0x10), u32::MAX)?;
    m.w8(0x2f_cfaf, m.c.eax, 1)?;
    m.leave(0x2f_cfb2, 0xc)
}
