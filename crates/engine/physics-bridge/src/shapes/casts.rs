//! Ray casts, `(out, input, hit)`: `input` holds the ray's two ends, `hit` a
//! normal, key and fraction, and `out` receives whether the ray hit. The x87
//! and SSE steps follow retail one instruction at a time, as their rounding
//! and stack state are observable.

use x87::abi::{ARITH_POP, arith_op, unary_op};

use crate::shape_math::{M, R, Step};

const ONES: u32 = 0x41_2420;
const EPSILON_SCALE: u32 = 0x41_2430;
const SIGNS: u32 = 0x41_24a0;
const ZERO: u32 = 0x45_dbd8;
const ONE: u32 = 0x45_dbc0;
const HALF: u32 = 0x45_dbbc;
const MINUS_ONE: u32 = 0x45_dbcc;
const FOUR: u32 = 0x45_dc10;

/// Write the miss byte and return.
fn miss(m: &mut M, load: u32, store: u32, end: u32) -> Step {
    m.c.eax = m.arg(load, 8)?;
    m.w8(store, m.c.eax, 0)?;
    m.leave(end, 0xc)
}

/// The base ray cast with a collector: cast with `+20h` and, on a hit, rotate
/// the normal into the world and hand it over.
pub(super) fn with_collector(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_c980 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x2c);
            m.c.edx = m.r32(0x2f_c989, m.c.ecx)?;
            m.push(0x2f_c98b, m.c.esi)?;
            m.c.esi = m.arg(0x2f_c98c, 0x10)?;
            m.c.eax = m.r32(0x2f_c98f, m.c.esi.wrapping_add(4))?;
            m.w32(0x2f_c992, m.sp(0x24), m.c.eax)?;
            m.c.eax = m.sp(0x10);
            m.push(0x2f_c99a, m.c.eax)?;
            m.c.eax = m.arg(0x2f_c99b, 8)?;
            m.push(0x2f_c99e, m.c.eax)?;
            m.c.eax = m.sp(0x17);
            m.push(0x2f_c9a3, m.c.eax)?;
            let target = m.r32(0x2f_c9a4, m.c.edx.wrapping_add(0x20))?;
            m.call(0x2f_c9a4, target, 0x2f_c9a7)
        }
        0x2f_c9a7 => {
            let hit = m.r8(pc, m.c.eax)?;
            m.cmp8(hit, 0);
            if hit == 0 {
                return collected(m);
            }
            m.load_ps(0x2f_c9ac, 0, m.sp(0x10))?;
            m.c.ecx = m.arg(0x2f_c9b1, 0xc)?;
            m.c.eax = m.r32(0x2f_c9b4, m.c.ecx.wrapping_add(8))?;
            m.load_ps(0x2f_c9b7, 2, m.c.eax.wrapping_add(0x40))?;
            m.load_ps(0x2f_c9bb, 3, m.c.eax.wrapping_add(0x30))?;
            m.c.edx = m.r32(0x2f_c9bf, m.c.esi)?;
            m.c.eax = m.add(m.c.eax, 0x20);
            m.pick(1, 0, 0xaa);
            m.mulps(0x2f_c9cb, 2, 1)?;
            m.pick(1, 0, 0x55);
            m.mulps(0x2f_c9d5, 3, 1)?;
            m.pick(1, 0, 0);
            m.load_ps(0x2f_c9df, 0, m.c.eax)?;
            m.c.eax = m.sp(0x10);
            m.mulps(0x2f_c9e6, 0, 1)?;
            m.push(0x2f_c9e9, m.c.eax)?;
            m.addps(0x2f_c9ea, 0, 3)?;
            m.push(0x2f_c9ed, m.c.ecx)?;
            m.addps(0x2f_c9ee, 0, 2)?;
            m.c.ecx = m.c.esi;
            m.store_ps(0x2f_c9f3, 0, m.sp(0x18))?;
            let target = m.r32(0x2f_c9f8, m.c.edx)?;
            m.call(0x2f_c9f8, target, 0x2f_c9fa)
        }
        _ => collected(m),
    }
}

fn collected(m: &mut M) -> Step {
    m.c.esi = m.pop(0x2f_c9fa)?;
    m.leave(0x2f_c9fb, 0xc)
}

/// The quadratic for a sphere of radius at the origin.
pub(super) fn sphere(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_eda0)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.edx = m.arg(0x2d_eda9, 0xc)?;
    let input = m.c.edx;
    m.fld(0x2d_edac, 0x141, m.c.ecx.wrapping_add(0xc))?;
    m.load_ps(0x2d_edaf, 2, input)?;
    m.fld_st(0x2d_edb2, 0)?;
    m.load_ps(0x2d_edb4, 3, input.wrapping_add(0x10))?;
    m.fmul_next(0x2d_edb8)?;
    m.movaps(1, 3);
    m.subps(0x2d_edbd, 1, 2)?;
    let (radius2, a, b) = (m.sp(8), m.sp(4), m.sp(0));
    m.fst(0x2d_edc0, 0x15c, radius2, true)?;
    m.movaps(0, 1);
    m.mulps(0x2d_edc7, 0, 2)?;
    m.movaps(4, 0);
    m.fdrop(0x2d_edcd)?;
    m.shufps(4, 0, 0x55);
    m.movaps(5, 0);
    m.c.eax = a;
    m.addss(0x2d_edda, 4, 0)?;
    m.shufps(5, 0, 0xaa);
    m.addss(0x2d_ede2, 5, 4)?;
    m.store_ss(0x2d_ede6, 5, m.c.eax)?;
    m.fld(0x2d_edea, 0x144, a)?;
    m.fld(0x2d_edee, 0x144, a)?;
    m.fcomp(0x2d_edf2, 0x01d, ZERO)?;
    if !m.status_any(1) {
        m.fdrop(0x2d_eee0)?;
        return miss(m, 0x2d_eee2, 0x2d_eee5, 0x2d_eee8);
    }
    sphere_roots(m, radius2, a, b)
}

fn sphere_roots(m: &mut M, radius2: u32, a: u32, b: u32) -> Step {
    m.fld(0x2d_ee03, 0x144, a)?;
    m.movaps(0, 1);
    m.farith(0x2d_ee0a, 0x04c, arith_op::MUL, a)?;
    m.mulps(0x2d_ee0e, 0, 1)?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0x55);
    m.movaps(4, 0);
    m.c.eax = b;
    m.addss(0x2d_ee1e, 1, 0)?;
    m.shufps(4, 0, 0xaa);
    m.addss(0x2d_ee26, 4, 1)?;
    m.store_ss(0x2d_ee2a, 4, m.c.eax)?;
    m.fld(0x2d_ee2e, 0x104, b)?;
    m.farith(0x2d_ee31, 0x04c, arith_op::MUL, radius2)?;
    m.farith(0x2d_ee35, 0x00d, arith_op::MUL, EPSILON_SCALE)?;
    m.fcompp(0x2d_ee3b)?;
    if !m.status_parity(5) {
        m.fdrop(0x2d_ee44)?;
        m.fld(0x2d_ee46, 0x104, b)?;
        m.fcomp(0x2d_ee49, 0x05c, radius2)?;
        if !m.status_parity(5) {
            return miss(m, 0x2d_eee2, 0x2d_eee5, 0x2d_eee8);
        }
        m.fld(0x2d_ee58, 0x144, a)?;
        m.funary(0x2d_ee5c, 0x1e0, unary_op::CHS)?;
        m.fst(0x2d_ee5e, 0x154, a, false)?;
        m.farith(0x2d_ee62, 0x034, arith_op::DIV, b)?;
        m.fst(0x2d_ee65, 0x15c, m.sp(0xc), true)?;
        m.fld_abs(0x2d_ee69, ZERO)?;
        m.load_ss(0x2d_ee6f, 0, m.sp(0xc))?;
        m.splat(0);
        m.movaps(1, 0);
        m.mulps(0x2d_ee7c, 1, 3)?;
        m.load_ps(0x2d_ee7f, 3, ONES)?;
        m.subps(0x2d_ee86, 3, 0)?;
        m.movaps(0, 3);
        m.mulps(0x2d_ee8c, 0, 2)?;
        m.addps(0x2d_ee8f, 0, 1)?;
    } else {
        m.w32(0x2d_ee94, a, 0)?;
        m.movaps(0, 2);
    }
    m.mulps(0x2d_ee9f, 0, 0)?;
    m.fld_st(0x2d_eea2, 0)?;
    m.movaps(1, 0);
    m.fmul_next(0x2d_eea7)?;
    m.shufps(1, 0, 0x55);
    m.movaps(2, 0);
    m.c.eax = m.sp(0xc);
    m.addss(0x2d_eeb4, 1, 0)?;
    m.shufps(2, 0, 0xaa);
    m.addss(0x2d_eebc, 2, 1)?;
    m.store_ss(0x2d_eec0, 2, m.c.eax)?;
    m.fld(0x2d_eec4, 0x144, m.sp(0xc))?;
    m.farith(0x2d_eec8, 0x064, arith_op::SUB, radius2)?;
    m.farith(0x2d_eecc, 0x00c, arith_op::MUL, b)?;
    m.freg(0x2d_eecf, 0x6e9, arith_op::SUB | ARITH_POP, 1, 0)?;
    m.fcom(0x2d_eed1, 0x015, ZERO)?;
    if !m.status_parity(0x41) {
        m.fdrop(0x2d_eede)?;
        m.fdrop(0x2d_eee0)?;
        return miss(m, 0x2d_eee2, 0x2d_eee5, 0x2d_eee8);
    }
    sphere_hit(m, radius2, a, b)
}

fn sphere_hit(m: &mut M, radius2: u32, a: u32, b: u32) -> Step {
    m.fxch(0x2d_eeee)?;
    m.funary(0x2d_eef0, 0x1e0, unary_op::CHS)?;
    m.fxch(0x2d_eef2)?;
    m.funary(0x2d_eef4, 0x1fa, unary_op::SQRT)?;
    m.freg(0x2d_eef6, 0x6e9, arith_op::SUB | ARITH_POP, 1, 0)?;
    m.farith(0x2d_eef8, 0x044, arith_op::ADD, a)?;
    m.fst(0x2d_eefc, 0x154, radius2, false)?;
    m.fcomp(0x2d_ef00, 0x01c, b)?;
    if !m.status_any(1) {
        return miss(m, 0x2d_eee2, 0x2d_eee5, 0x2d_eee8);
    }
    m.fld(0x2d_ef0a, 0x144, radius2)?;
    m.fcomp(0x2d_ef0e, 0x01d, ZERO)?;
    if !m.status_parity(5) {
        return miss(m, 0x2d_eee2, 0x2d_eee5, 0x2d_eee8);
    }
    m.fld(0x2d_ef1b, 0x144, radius2)?;
    m.c.eax = m.arg(0x2d_ef1f, 0x10)?;
    let hit = m.c.eax;
    m.farith(0x2d_ef22, 0x034, arith_op::DIV, b)?;
    m.fld_st(0x2d_ef25, 0)?;
    m.fst(0x2d_ef27, 0x158, hit.wrapping_add(0x14), true)?;
    m.load_ps(0x2d_ef2a, 1, m.c.edx.wrapping_add(0x10))?;
    m.load_ps(0x2d_ef2e, 3, ONES)?;
    m.fst(0x2d_ef35, 0x15c, m.sp(0xc), true)?;
    m.load_ss(0x2d_ef39, 0, m.sp(0xc))?;
    m.fld_abs(0x2d_ef3f, ONE)?;
    m.splat(0);
    m.movaps(2, 0);
    m.mulps(0x2d_ef4c, 2, 1)?;
    m.load_ps(0x2d_ef4f, 1, m.c.edx)?;
    m.subps(0x2d_ef52, 3, 0)?;
    m.movaps(0, 3);
    m.mulps(0x2d_ef58, 0, 1)?;
    m.addps(0x2d_ef5b, 0, 2)?;
    m.store_ps(0x2d_ef5e, 0, hit)?;
    m.farith(0x2d_ef61, 0x071, arith_op::DIV, m.c.ecx.wrapping_add(0xc))?;
    m.w32(0x2d_ef64, hit.wrapping_add(0x10), u32::MAX)?;
    scale_normal(m, 0x2d_ef6b, 0x2d_ef6f, 0x2d_ef7c, 0x2d_ef7f)?;
    m.c.eax = m.arg(0x2d_ef82, 8)?;
    m.w8(0x2d_ef85, m.c.eax, 1)?;
    m.leave(0x2d_ef88, 0xc)
}

/// `fstp` the scale, broadcast it and multiply the normal in `xmm0` into
/// `[eax]`.
fn scale_normal(m: &mut M, store: u32, load: u32, multiply: u32, save: u32) -> R {
    m.fst(store, 0x15c, m.sp(0xc), true)?;
    m.load_ss(load, 1, m.sp(0xc))?;
    m.pick(2, 1, 0);
    m.mulps(multiply, 2, 0)?;
    m.store_ps(save, 2, m.c.eax)
}

/// Clip the ray against the three slabs of a box.
pub(super) fn oriented_box(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_e550)?;
    m.c.esp = m.sub(m.c.esp, 0x44);
    m.load_ps(0x2f_e559, 0, m.c.ecx.wrapping_add(0x10))?;
    m.load_ps(0x2f_e55d, 2, SIGNS)?;
    m.push(0x2f_e564, m.c.ebx)?;
    m.push(0x2f_e565, m.c.esi)?;
    m.c.esi = m.arg(0x2f_e566, 0xc)?;
    m.movaps(1, 0);
    m.xorps(1, m.x(2));
    m.load_ps(0x2f_e56f, 2, m.c.esi)?;
    m.movaps(3, 0);
    m.cmpleps(0x2f_e575, 3, 2)?;
    m.cmpleps(0x2f_e579, 2, 1)?;
    m.c.ebx = m.movmskps(2);
    m.load_ps(0x2f_e580, 2, m.c.esi.wrapping_add(0x10))?;
    m.cmpleps(0x2f_e584, 0, 2)?;
    m.c.ecx = m.movmskps(3);
    m.c.eax = m.movmskps(0);
    m.cmpleps(0x2f_e58e, 2, 1)?;
    m.c.ecx = m.and(m.c.ecx, 7);
    m.c.eax = m.and(m.c.eax, 7);
    m.c.edx = m.movmskps(2);
    m.c.edx = m.and(m.c.edx, 7);
    m.c.ebx = m.and(m.c.ebx, 7);
    m.test(m.c.ecx & m.c.eax);
    let below = m.c.ecx & m.c.eax != 0;
    m.push(0x2f_e5a3, m.c.edi)?;
    m.store_ps(0x2f_e5a4, 1, m.sp(0x40))?;
    m.w32(0x2f_e5a9, m.sp(0x20), m.c.edx)?;
    if below {
        return box_miss(m);
    }
    m.test(m.c.ebx & m.c.edx);
    if m.c.ebx & m.c.edx != 0 {
        return box_miss(m);
    }
    m.c.edx = m.c.ebx;
    m.c.edx = m.or(m.c.edx, m.c.ecx);
    if m.zero_flag() {
        return box_miss(m);
    }
    m.fld_abs(0x2f_e5c5, ONE)?;
    m.c.eax = m.or(m.c.eax, m.c.ecx);
    m.c.edx = m.c.eax;
    m.c.eax = m.arg(0x2f_e5cf, 0x10)?;
    m.c.edi = m.c.ecx;
    m.c.ecx = m.r32(0x2f_e5d4, m.c.eax.wrapping_add(0x14))?;
    for (pc, offset, value) in [
        (0x2f_e5d7, 0x24, 1),
        (0x2f_e5df, 0x28, 2),
        (0x2f_e5e7, 0x2c, 4),
        (0x2f_e5ef, 0x14, 0),
    ] {
        m.w32(pc, m.sp(offset), value)?;
    }
    m.w32(0x2f_e5f7, m.sp(0x18), m.c.ecx)?;
    m.w32(0x2f_e5fb, m.sp(0x1c), 1)?;
    box_slabs(m)
}

/// The two passes over the three axes: the faces entered, then those left.
fn box_slabs(m: &mut M) -> Step {
    // Two passes of three axes each.
    loop {
        m.c.ecx = 8;
        // ECX counts down the axes, as offsets 8, 4 and 0.
        loop {
            m.c.eax = m.r32(0x2f_e608, m.sp(0x24).wrapping_add(m.c.ecx))?;
            m.test(m.c.edx & m.c.eax);
            if m.c.edx & m.c.eax != 0 && !box_face(m)? {
                m.fdrop(0x2f_e6bc)?;
                return box_miss(m);
            }
            m.c.ecx = m.sub(m.c.ecx, 4);
            if m.sign_flag() {
                break;
            }
        }
        m.c.edx = m.stack(0x2f_e673, 0x20)?;
        m.fdrop(0x2f_e677)?;
        m.c.eax = m.stack(0x2f_e679, 0x1c)?;
        m.fld_abs(0x2f_e67d, MINUS_ONE)?;
        m.c.edx = m.or(m.c.edx, m.c.ebx);
        m.c.eax = m.dec(m.c.eax);
        m.c.edi = m.c.ebx;
        let last = m.sign_flag();
        m.w32(0x2f_e688, m.sp(0x1c), m.c.eax)?;
        if last {
            break;
        }
    }
    m.c.eax = m.arg(0x2f_e692, 0x10)?;
    m.fdrop(0x2f_e695)?;
    m.c.edx = m.stack(0x2f_e697, 0x14)?;
    m.load_ps(0x2f_e69b, 0, m.sp(0x30))?;
    m.store_ps(0x2f_e6a0, 0, m.c.eax)?;
    m.w32(0x2f_e6a3, m.c.eax.wrapping_add(0x14), m.c.edx)?;
    m.w32(0x2f_e6a6, m.c.eax.wrapping_add(0x10), u32::MAX)?;
    m.c.eax = m.arg(0x2f_e6ad, 8)?;
    m.w8(0x2f_e6b0, m.c.eax, 1)?;
    m.c.edi = m.pop(0x2f_e6b3)?;
    m.c.esi = m.pop(0x2f_e6b4)?;
    m.c.ebx = m.pop(0x2f_e6b5)?;
    m.leave(0x2f_e6b6, 0xc)
}

/// Narrow the interval by the face on axis ECX; false once it is empty.
fn box_face(m: &mut M) -> R<bool> {
    m.test(m.c.edi & m.c.eax);
    let entering = m.c.edi & m.c.eax != 0;
    let axis = m.c.ecx.wrapping_add(m.c.esi);
    m.fld(0x2f_e612, 0x144, m.sp(0x40).wrapping_add(m.c.ecx))?;
    m.fld_st(0x2f_e616, 1)?;
    m.farith(0x2f_e618, 0x00c, arith_op::MUL, axis)?;
    m.freg(0x2f_e61b, 0x0c1, arith_op::ADD, 0, 1)?;
    m.fld_st(0x2f_e61d, 2)?;
    m.farith(0x2f_e61f, 0x04c, arith_op::MUL, axis.wrapping_add(0x10))?;
    m.freg(0x2f_e623, 0x6c2, arith_op::ADD | ARITH_POP, 2, 0)?;
    m.fxch(0x2f_e625)?;
    m.freg(0x2f_e627, 0x0e9, arith_op::SUBR, 0, 1)?;
    m.freg(0x2f_e629, 0x6f9, arith_op::DIV | ARITH_POP, 1, 0)?;
    let (entry, exit) = (m.sp(0x14), m.sp(0x18));
    if entering {
        m.fcom(0x2f_e62d, 0x054, entry)?;
        if m.status_any(1) {
            m.fdrop(0x2f_e65d)?;
        } else {
            m.fst(0x2f_e638, 0x15c, entry, true)?;
            m.set_x(0, 0);
            m.store_ps(0x2f_e63f, 0, m.sp(0x30))?;
            m.fst(0x2f_e644, 0x154, m.sp(0x30).wrapping_add(m.c.ecx), false)?;
        }
    } else {
        m.fld(0x2f_e64a, 0x144, exit)?;
        m.fcomp_next(0x2f_e64e)?;
        if m.status_parity(5) {
            m.fst(0x2f_e657, 0x15c, exit, true)?;
        } else {
            m.fdrop(0x2f_e65d)?;
        }
    }
    m.fld(0x2f_e65f, 0x144, exit)?;
    m.fcomp(0x2f_e663, 0x05c, entry)?;
    Ok(m.status_parity(5))
}

fn box_miss(m: &mut M) -> Step {
    m.c.eax = m.arg(0x2f_e6be, 8)?;
    m.c.edi = m.pop(0x2f_e6c1)?;
    m.c.esi = m.pop(0x2f_e6c2)?;
    m.w8(0x2f_e6c3, m.c.eax, 0)?;
    m.c.ebx = m.pop(0x2f_e6c6)?;
    m.leave(0x2f_e6c7, 0xc)
}

/// The nearest of the multisphere's spheres the ray enters before the
/// fraction in `hit`.
pub(super) fn multisphere(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_c670)?;
    m.c.esp = m.sub(m.c.esp, 0x14);
    m.c.eax = m.r32(0x2f_c679, m.c.ecx.wrapping_add(0xc))?;
    m.push(0x2f_c67c, m.c.ebx)?;
    m.push(0x2f_c67d, m.c.esi)?;
    m.push(0x2f_c67e, m.c.edi)?;
    m.c.ebx &= !0xff;
    m.test8(0);
    m.c.edi = 0;
    m.test(0);
    m.test(m.c.eax);
    if !m.less_or_equal() {
        m.c.edx = m.arg(0x2f_c68b, 0x10)?;
        m.c.esi = m.c.ecx.wrapping_add(0x1c);
        // A counted loop up to the sphere count.
        loop {
            multisphere_one(m)?;
            m.c.eax = m.r32(0x2f_c800, m.c.ecx.wrapping_add(0xc))?;
            m.c.edi = m.inc(m.c.edi);
            m.c.esi = m.add(m.c.esi, 0x10);
            m.cmp(m.c.edi, m.c.eax);
            if !m.less() {
                break;
            }
        }
    }
    m.c.eax = m.arg(0x2f_c80f, 8)?;
    m.c.edi = m.pop(0x2f_c812)?;
    m.c.esi = m.pop(0x2f_c813)?;
    m.w8(0x2f_c814, m.c.eax, m.c.ebx as u8)?;
    m.c.ebx = m.pop(0x2f_c816)?;
    m.leave(0x2f_c817, 0xc)
}

/// The quadratic against the sphere whose radius is at ESI.
fn multisphere_one(m: &mut M) -> R {
    m.c.eax = m.arg(0x2f_c691, 0xc)?;
    m.load_ps(0x2f_c694, 2, m.c.eax.wrapping_add(0x10))?;
    m.load_ps(0x2f_c698, 1, m.c.eax)?;
    m.load_ps(0x2f_c69b, 0, m.c.esi.wrapping_sub(0xc))?;
    m.subps(0x2f_c69f, 2, 0)?;
    m.subps(0x2f_c6a2, 1, 0)?;
    m.movaps(0, 1);
    m.mulps(0x2f_c6a8, 0, 1)?;
    m.dot([0x2f_c6b2, 0x2f_c6bd], 0, 4, 5)?;
    m.movaps(3, 2);
    m.subps(0x2f_c6c4, 3, 1)?;
    let (b, c, scaled, four_ac) = (m.sp(0x1c), m.sp(0x18), m.sp(0x10), m.sp(0x14));
    m.c.eax = b;
    m.store_ss(0x2f_c6cb, 5, m.c.eax)?;
    m.movaps(0, 3);
    m.mulps(0x2f_c6d2, 0, 1)?;
    m.movaps(4, 0);
    m.shufps(4, 0, 0x55);
    m.movaps(5, 0);
    m.c.eax = c;
    m.addss(0x2f_c6e3, 4, 0)?;
    m.shufps(5, 0, 0xaa);
    m.addss(0x2f_c6eb, 5, 4)?;
    m.store_ss(0x2f_c6ef, 5, m.c.eax)?;
    m.fld(0x2f_c6f3, 0x144, c)?;
    m.freg(0x2f_c6f7, 0x4c0, arith_op::ADD, 0, 0)?;
    m.fst(0x2f_c6f9, 0x154, scaled, false)?;
    m.fcomp(0x2f_c6fd, 0x01d, ZERO)?;
    if !m.status_any(1) {
        return Ok(());
    }
    m.fld(0x2f_c70e, 0x106, m.c.esi)?;
    m.movaps(0, 3);
    m.fld(0x2f_c713, 0x144, scaled)?;
    m.mulps(0x2f_c717, 0, 3)?;
    m.farith(0x2f_c71a, 0x04c, arith_op::MUL, scaled)?;
    m.movaps(3, 0);
    m.fld_st(0x2f_c721, 1)?;
    m.shufps(3, 0, 0x55);
    m.freg(0x2f_c727, 0x0ca, arith_op::MUL, 0, 2)?;
    m.movaps(4, 0);
    m.c.eax = four_ac;
    m.addss(0x2f_c730, 3, 0)?;
    m.farith(0x2f_c734, 0x06c, arith_op::SUBR, b)?;
    m.shufps(4, 0, 0xaa);
    m.addss(0x2f_c73c, 4, 3)?;
    m.store_ss(0x2f_c740, 4, m.c.eax)?;
    m.farith(0x2f_c744, 0x04c, arith_op::MUL, four_ac)?;
    m.farith(0x2f_c748, 0x00d, arith_op::MUL, FOUR)?;
    m.freg(0x2f_c74e, 0x6e9, arith_op::SUB | ARITH_POP, 1, 0)?;
    m.fstp_st(0x2f_c750, 1)?;
    m.fcom(0x2f_c752, 0x015, ZERO)?;
    if !m.status_parity(0x41) {
        return m.fdrop(0x2f_c7fe);
    }
    m.fld(0x2f_c763, 0x144, scaled)?;
    m.funary(0x2f_c767, 0x1e0, unary_op::CHS)?;
    m.fxch(0x2f_c769)?;
    m.funary(0x2f_c76b, 0x1fa, unary_op::SQRT)?;
    m.fxch(0x2f_c76d)?;
    m.fxch(0x2f_c76f)?;
    m.freg(0x2f_c771, 0x6e9, arith_op::SUB | ARITH_POP, 1, 0)?;
    m.farith(0x2f_c773, 0x00d, arith_op::MUL, HALF)?;
    m.fst(0x2f_c779, 0x154, scaled, false)?;
    m.fcomp(0x2f_c77d, 0x05c, four_ac)?;
    if !m.status_any(1) {
        return Ok(());
    }
    m.fld(0x2f_c788, 0x144, scaled)?;
    m.fcomp(0x2f_c78c, 0x01d, ZERO)?;
    if !m.status_parity(5) {
        return Ok(());
    }
    m.fld(0x2f_c799, 0x144, scaled)?;
    m.farith(0x2f_c79d, 0x074, arith_op::DIV, four_ac)?;
    let hit = m.c.edx;
    m.fcom(0x2f_c7a1, 0x052, hit.wrapping_add(0x14))?;
    if m.status_parity(5) {
        return m.fdrop(0x2f_c7fe);
    }
    m.fst(0x2f_c7ab, 0x152, hit.wrapping_add(0x14), false)?;
    m.c.ebx = m.c.ebx & !0xff | 1;
    m.fst(0x2f_c7b0, 0x15c, scaled, true)?;
    m.load_ss(0x2f_c7b4, 0, scaled)?;
    m.fld_abs(0x2f_c7ba, ONE)?;
    m.splat(0);
    m.movaps(3, 0);
    m.mulps(0x2f_c7c7, 3, 2)?;
    m.load_ps(0x2f_c7ca, 2, ONES)?;
    m.subps(0x2f_c7d1, 2, 0)?;
    m.movaps(0, 2);
    m.mulps(0x2f_c7d7, 0, 1)?;
    m.addps(0x2f_c7da, 0, 3)?;
    m.store_ps(0x2f_c7dd, 0, hit)?;
    m.farith(0x2f_c7e0, 0x036, arith_op::DIV, m.c.esi)?;
    m.w32(0x2f_c7e2, hit.wrapping_add(0x10), m.c.edi)?;
    m.fst(0x2f_c7e5, 0x15c, scaled, true)?;
    m.load_ss(0x2f_c7e9, 1, scaled)?;
    m.pick(2, 1, 0);
    m.mulps(0x2f_c7f6, 2, 0)?;
    m.store_ps(0x2f_c7f9, 2, hit)
}
