//! The capsule's ray cast, `(out, input, hit)`: the cylinder around the axis,
//! then the nearer end's sphere. An SEH frame guards the temporary sphere.

use x87::abi::{ARITH_POP, arith_op, unary_op};

use crate::shape_math::{M, R, Step};

const ONES: u32 = 0x41_2420;
const ZERO: u32 = 0x45_dbd8;
const ONE: u32 = 0x45_dbc0;
const SMALL: u32 = 0x41_240c;
const HANDLER: u32 = 0x37_3eeb;

const POINT_ON_SEGMENT: u32 = 0x2d_dfc0;
const LINE_TO_LINE: u32 = 0x2d_ddf0;
/// Cast `p + t d` against the cylinder's surface.
const ON_CYLINDER: u32 = 0x1c_58f0;
const SPHERE: u32 = 0x2d_ef90;
const SPHERE_CAST: u32 = 0x2d_eda0;
const DESTROY_SPHERE: u32 = 0x0d_c370;

pub(super) fn cast(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_e1b0 => begin(m),
        0x2d_e1ee => near_axis(m),
        0x2d_e2a4 => cylinder(m),
        0x2d_e549 => side_hit(m),
        0x2d_e6fe => cast_end(m),
        0x2d_e71e => {
            m.c.ecx = m.sp(0x30);
            m.w32(0x2d_e722, m.sp(0xcc), u32::MAX)?;
            m.call(0x2d_e72d, DESTROY_SPHERE, 0x2d_e732)
        }
        _ => {
            m.c.ecx = m.stack(pc, 0xc4)?;
            m.c.edi = m.pop(0x2d_e739)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(0x2d_e73c)?;
            m.w32(0x2d_e73d, m.c.fs_base, m.c.ecx)?;
            m.c.ebx = m.pop(0x2d_e744)?;
            m.leave(0x2d_e745, 0xc)
        }
    }
}

fn begin(m: &mut M) -> Step {
    m.frame(0x2d_e1b0)?;
    m.push(0x2d_e1b6, u32::MAX)?;
    m.push(0x2d_e1b8, HANDLER)?;
    m.c.eax = m.r32(0x2d_e1bd, m.c.fs_base)?;
    m.push(0x2d_e1c3, m.c.eax)?;
    m.w32(0x2d_e1c4, m.c.fs_base, m.c.esp)?;
    m.c.esp = m.sub(m.c.esp, 0xb8);
    m.push(0x2d_e1d1, m.c.ebx)?;
    m.c.ebx = m.arg(0x2d_e1d2, 0xc)?;
    m.push(0x2d_e1d5, m.c.esi)?;
    m.push(0x2d_e1d6, m.c.edi)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.sp(0x30);
    m.push(0x2d_e1dd, m.c.ecx)?;
    m.c.eax = m.c.esi.wrapping_add(0x20);
    m.push(0x2d_e1e1, m.c.eax)?;
    m.c.edi = m.c.esi.wrapping_add(0x10);
    m.push(0x2d_e1e5, m.c.edi)?;
    m.push(0x2d_e1e6, m.c.ebx)?;
    m.c.ecx = m.c.esi;
    m.call(0x2d_e1e9, POINT_ON_SEGMENT, 0x2d_e1ee)
}

/// Miss when the ray starts inside the radius of the axis, else find the
/// nearest points of the ray and the axis.
fn near_axis(m: &mut M) -> Step {
    m.load_ps(0x2d_e1ee, 7, m.c.ebx)?;
    m.load_ps(0x2d_e1f1, 1, m.sp(0x30))?;
    m.movaps(0, 7);
    m.subps(0x2d_e1f9, 0, 1)?;
    m.mulps(0x2d_e1fc, 0, 0)?;
    m.dot([0x2d_e206, 0x2d_e20e], 0, 1, 0)?;
    let root = m.sp(0x20);
    m.store_ps(0x2d_e212, 0, root)?;
    m.sqrtss(0x2d_e217, 0)?;
    m.store_ss(0x2d_e21b, 0, root)?;
    m.load_ps(0x2d_e221, 0, root)?;
    m.c.edx = m.sp(0x10);
    m.store_ss(0x2d_e22a, 0, m.c.edx)?;
    m.fld(0x2d_e22e, 0x144, m.sp(0x10))?;
    m.fcomp(0x2d_e232, 0x05e, m.c.esi.wrapping_add(0xc))?;
    if !m.status_parity(5) {
        return miss(m);
    }
    nearest_points(m)
}

fn nearest_points(m: &mut M) -> Step {
    m.load_ps(0x2d_e240, 6, m.c.ebx.wrapping_add(0x10))?;
    m.load_ps(0x2d_e244, 1, m.c.edi)?;
    m.load_ps(0x2d_e247, 0, m.c.esi.wrapping_add(0x20))?;
    m.c.eax = m.sp(0x80);
    m.push(0x2d_e252, m.c.eax)?;
    m.c.ecx = m.sp(0x74);
    m.push(0x2d_e257, m.c.ecx)?;
    m.c.edx = m.sp(0x24);
    m.push(0x2d_e25c, m.c.edx)?;
    m.c.eax = m.sp(0x24);
    m.push(0x2d_e261, m.c.eax)?;
    m.c.ecx = m.sp(0x24);
    m.push(0x2d_e266, m.c.ecx)?;
    m.c.edx = m.sp(0x34);
    m.push(0x2d_e26b, m.c.edx)?;
    m.push(0x2d_e26c, m.c.edi)?;
    m.c.eax = m.sp(0x6c);
    m.push(0x2d_e271, m.c.eax)?;
    m.store_ps(0x2d_e272, 0, m.sp(0x50))?;
    m.store_ps(0x2d_e277, 6, m.sp(0x80))?;
    m.subps(0x2d_e27f, 0, 1)?;
    m.subps(0x2d_e282, 6, 7)?;
    m.push(0x2d_e285, m.c.ebx)?;
    m.c.ecx = m.c.esi;
    m.w32(0x2d_e288, m.sp(0x38), f32::MAX.to_bits())?;
    m.store_ps(0x2d_e290, 6, m.sp(0x74))?;
    m.store_ps(0x2d_e295, 1, m.sp(0x64))?;
    m.store_ps(0x2d_e29a, 0, m.sp(0x44))?;
    m.call(0x2d_e29f, LINE_TO_LINE, 0x2d_e2a4)
}

/// The entry into the infinite cylinder, as a parameter along the ray.
fn cylinder(m: &mut M) -> Step {
    m.fld(0x2d_e2a4, 0x146, m.c.esi.wrapping_add(0xc))?;
    m.fld_st(0x2d_e2a7, 0)?;
    m.fmul_next(0x2d_e2a9)?;
    m.fld(0x2d_e2ab, 0x144, m.sp(0x14))?;
    m.fcompp(0x2d_e2af)?;
    m.fnstsw();
    m.fdrop(0x2d_e2b3)?;
    if !m.test_ah(0x41) {
        return miss(m);
    }
    axis_length(m)?;
    entry(m)?;
    m.fld(0x2d_e444, 0x144, m.sp(0x18))?;
    m.fcomp(0x2d_e448, 0x01d, ONE)?;
    if !m.status_any(0x41) {
        m.fdrop(0x2d_e455)?;
        return miss(m);
    }
    side_or_end(m)
}

/// Push the axis length and leave the unit axis in `xmm1`, or zero both for
/// a capsule too short to have one.
fn axis_length(m: &mut M) -> R {
    m.load_ps(0x2d_e2be, 5, m.sp(0x20))?;
    m.movaps(0, 5);
    m.mulps(0x2d_e2c6, 0, 5)?;
    m.dot([0x2d_e2d3, 0x2d_e2df], 0, 1, 2)?;
    m.c.ecx = m.sp(0x10);
    m.store_ss(0x2d_e2e3, 2, m.c.ecx)?;
    m.fld(0x2d_e2e7, 0x144, m.sp(0x10))?;
    m.fcomp(0x2d_e2eb, 0x01d, SMALL)?;
    if m.status_any(0x41) {
        m.fld_abs(0x2d_e36e, ZERO)?;
        m.set_x(1, 0);
        return Ok(());
    }
    m.dot([0x2d_e2ff, 0x2d_e307], 0, 1, 0)?;
    let (root, scratch) = (m.sp(0x20), m.sp(0x10));
    m.store_ps(0x2d_e30b, 0, root)?;
    m.rsqrtss(1, 0);
    m.store_ss(0x2d_e314, 1, root)?;
    m.load_ps(0x2d_e31a, 4, root)?;
    m.constant_ss([0x2d_e31f, 0x2d_e327], 2, scratch, 0.5)?;
    m.constant_ss([0x2d_e32d, 0x2d_e335], 3, scratch, 3.0)?;
    m.movaps(1, 0);
    m.mulss(0x2d_e33e, 1, 4)?;
    m.mulss(0x2d_e342, 1, 4)?;
    m.subss(0x2d_e346, 3, 1)?;
    m.mulss(0x2d_e34a, 2, 4)?;
    m.mulss(0x2d_e34e, 2, 3)?;
    m.splat(2);
    m.c.edx = scratch;
    m.mulss(0x2d_e35a, 0, 2)?;
    m.movaps(1, 2);
    m.store_ss(0x2d_e361, 0, m.c.edx)?;
    m.fld(0x2d_e365, 0x144, scratch)?;
    m.mulps(0x2d_e369, 1, 5)
}

/// Remove the ray's component along the axis and solve for where it crosses
/// the radius, leaving the parameter at `[esp + 18h]`.
fn entry(m: &mut M) -> R {
    let scratch = m.sp(0x10);
    let radius = m.c.esi.wrapping_add(0xc);
    m.movaps(0, 6);
    m.mulps(0x2d_e37a, 0, 1)?;
    m.dot([0x2d_e384, 0x2d_e38c], 0, 2, 0)?;
    m.c.eax = scratch;
    m.store_ss(0x2d_e394, 0, m.c.eax)?;
    m.fld(0x2d_e398, 0x144, scratch)?;
    m.funary(0x2d_e39c, 0x1e0, unary_op::CHS)?;
    m.c.ecx = scratch;
    m.fst(0x2d_e3a2, 0x15c, scratch, true)?;
    m.load_ss(0x2d_e3a6, 0, scratch)?;
    m.fld(0x2d_e3ac, 0x146, radius)?;
    m.splat(0);
    m.fld_st(0x2d_e3b3, 0)?;
    m.mulps(0x2d_e3b5, 0, 1)?;
    m.freg(0x2d_e3b8, 0x6c9, arith_op::MUL | ARITH_POP, 1, 0)?;
    m.addps(0x2d_e3ba, 6, 0)?;
    m.movaps(0, 6);
    m.mulps(0x2d_e3c0, 0, 0)?;
    m.farith(0x2d_e3c3, 0x064, arith_op::SUB, m.sp(0x14))?;
    m.pick(2, 0, 0x55);
    m.addss(0x2d_e3ce, 2, 0)?;
    m.funary(0x2d_e3d2, 0x1fa, unary_op::SQRT)?;
    m.shufps(0, 0, 0xaa);
    m.addss(0x2d_e3d8, 0, 2)?;
    let root = m.sp(0x20);
    m.store_ps(0x2d_e3dc, 0, root)?;
    m.rsqrtss(2, 0);
    m.constant_ss([0x2d_e3e5, 0x2d_e3ed], 4, scratch, 0.5)?;
    m.constant_ss([0x2d_e3f3, 0x2d_e3fb], 3, scratch, 3.0)?;
    m.store_ss(0x2d_e401, 2, root)?;
    m.load_ps(0x2d_e407, 2, root)?;
    m.mulss(0x2d_e40c, 0, 2)?;
    m.mulss(0x2d_e410, 0, 2)?;
    m.store_ps(0x2d_e414, 3, m.sp(0x70))?;
    m.subss(0x2d_e419, 3, 0)?;
    m.movaps(0, 4);
    m.mulss(0x2d_e420, 0, 2)?;
    m.mulss(0x2d_e424, 0, 3)?;
    m.store_ss(0x2d_e428, 0, m.c.ecx)?;
    m.store_ps(0x2d_e42c, 4, m.sp(0x80))?;
    m.farith(0x2d_e434, 0x04c, arith_op::MUL, scratch)?;
    m.fld(0x2d_e438, 0x144, m.sp(0x18))?;
    m.freg(0x2d_e43c, 0x0e1, arith_op::SUB, 0, 1)?;
    m.fst(0x2d_e43e, 0x15c, m.sp(0x18), true)?;
    m.fdrop(0x2d_e442)
}

/// Whether the entry lands on the straight side, or beyond one of the ends.
fn side_or_end(m: &mut M) -> Step {
    let (along, entry_length, side) = (m.sp(0x10), m.sp(0x18), m.sp(0x14));
    m.load_ps(0x2d_e474, 4, m.sp(0x40))?;
    m.c.eax = m.stack(0x2d_e479, 0x18)?;
    m.load_ps(0x2d_e47d, 3, ONES)?;
    m.load_ps(0x2d_e484, 5, m.sp(0x60))?;
    m.movaps(0, 4);
    m.mulps(0x2d_e48c, 0, 1)?;
    m.dot([0x2d_e496, 0x2d_e49e], 0, 2, 0)?;
    m.w32(0x2d_e4a2, side, m.c.eax)?;
    m.c.edx = along;
    m.store_ss(0x2d_e4aa, 0, m.c.edx)?;
    m.load_ss(0x2d_e4ae, 0, side)?;
    m.splat(0);
    m.movaps(2, 3);
    m.subps(0x2d_e4bb, 2, 0)?;
    m.mulps(0x2d_e4be, 0, 5)?;
    m.mulps(0x2d_e4c1, 2, 7)?;
    m.addps(0x2d_e4c4, 2, 0)?;
    m.movaps(0, 2);
    m.mulps(0x2d_e4ca, 0, 1)?;
    m.store_ps(0x2d_e4cd, 2, m.sp(0x50))?;
    m.pick(2, 0, 0x55);
    m.addss(0x2d_e4d9, 2, 0)?;
    m.shufps(0, 0, 0xaa);
    m.c.ecx = side;
    m.addss(0x2d_e4e5, 0, 2)?;
    m.store_ss(0x2d_e4e9, 0, m.c.ecx)?;
    m.fld(0x2d_e4ed, 0x144, side)?;
    m.farith(0x2d_e4f1, 0x064, arith_op::SUB, along)?;
    m.fst(0x2d_e4f5, 0x15c, side, true)?;
    m.fld(0x2d_e4f9, 0x144, entry_length)?;
    m.fcomp(0x2d_e4fd, 0x01d, ZERO)?;
    if m.status_any(1) {
        return end_sphere(m);
    }
    m.fld(0x2d_e50e, 0x144, side)?;
    m.fcomp(0x2d_e512, 0x01d, ZERO)?;
    if m.status_any(0x41) {
        return end_sphere(m);
    }
    m.fld(0x2d_e523, 0x144, side)?;
    m.fcomp_next(0x2d_e527)?;
    if m.status_parity(5) {
        return end_sphere(m);
    }
    m.fld(0x2d_e534, 0x144, side)?;
    m.push(0x2d_e538, m.c.ecx)?;
    m.freg(0x2d_e539, 0x0f1, arith_op::DIV, 0, 1)?;
    m.c.ecx = m.sp(0x64);
    m.fst(0x2d_e53f, 0x11c, m.sp(0), true)?;
    m.fdrop(0x2d_e542)?;
    m.call(0x2d_e544, ON_CYLINDER, 0x2d_e549)
}

/// Report the hit on the side: the normal from the axis point.
fn side_hit(m: &mut M) -> Step {
    m.load_ps(0x2d_e549, 0, m.sp(0x60))?;
    m.splat(0);
    m.movaps(1, 0);
    let along = m.r128(0x2d_e555, m.sp(0x30))?;
    m.packed(0x2d_e555, simd::mulps, 1, along)?;
    m.movaps(2, 1);
    m.load_ps(0x2d_e55d, 1, ONES)?;
    m.subps(0x2d_e564, 1, 0)?;
    let start = m.r128(0x2d_e567, m.sp(0x40))?;
    m.packed(0x2d_e567, simd::mulps, 1, start)?;
    m.addps(0x2d_e56c, 1, 2)?;
    m.c.eax = m.arg(0x2d_e56f, 0x10)?;
    m.c.edx = m.stack(0x2d_e572, 0x18)?;
    m.movaps(0, 1);
    m.load_ps(0x2d_e579, 1, m.sp(0x50))?;
    m.subps(0x2d_e57e, 1, 0)?;
    m.movaps(0, 1);
    m.mulps(0x2d_e584, 0, 1)?;
    m.pick(2, 0, 0x55);
    m.addss(0x2d_e58e, 2, 0)?;
    m.pick(3, 0, 0xaa);
    m.movaps(0, 3);
    m.addss(0x2d_e59c, 0, 2)?;
    let root = m.sp(0x40);
    m.store_ps(0x2d_e5a0, 0, root)?;
    m.rsqrtss(2, 0);
    m.store_ss(0x2d_e5a9, 2, root)?;
    m.load_ps(0x2d_e5af, 2, root)?;
    m.mulss(0x2d_e5b4, 0, 2)?;
    m.mulss(0x2d_e5b8, 0, 2)?;
    m.movaps(3, 0);
    m.load_ps(0x2d_e5bf, 0, m.sp(0x70))?;
    m.subss(0x2d_e5c4, 0, 3)?;
    m.movaps(3, 0);
    m.load_ps(0x2d_e5cb, 0, m.sp(0x80))?;
    m.mulss(0x2d_e5d3, 0, 2)?;
    m.mulss(0x2d_e5d7, 0, 3)?;
    m.pick(2, 0, 0);
    m.mulps(0x2d_e5e2, 2, 1)?;
    let hit = m.c.eax;
    m.store_ps(0x2d_e5e5, 2, hit)?;
    m.w32(0x2d_e5e8, hit.wrapping_add(0x14), m.c.edx)?;
    m.w32(0x2d_e5eb, hit.wrapping_add(0x10), u32::MAX)?;
    m.c.eax = m.arg(0x2d_e5f2, 8)?;
    m.w8(0x2d_e5f5, m.c.eax, 1)?;
    leave_frame(m, 0x2d_e5f8, 0x2d_e5ff)
}

/// Pick the end the ray would reach and whether it can.
fn end_sphere(m: &mut M) -> Step {
    let (along, t) = (m.sp(0x10), m.sp(0x1c));
    m.movaps(0, 7);
    m.mulps(0x2d_e612, 0, 1)?;
    m.dot([0x2d_e61c, 0x2d_e624], 0, 1, 0)?;
    m.c.eax = t;
    m.store_ss(0x2d_e62c, 0, m.c.eax)?;
    m.fld(0x2d_e630, 0x144, t)?;
    m.farith(0x2d_e634, 0x064, arith_op::SUB, along)?;
    m.load_ps(0x2d_e638, 2, m.sp(0x30))?;
    m.c.ecx = t;
    m.freg(0x2d_e641, 0x0f1, arith_op::DIV, 0, 1)?;
    m.fst(0x2d_e643, 0x15c, t, true)?;
    m.load_ss(0x2d_e647, 0, t)?;
    m.splat(0);
    m.subps(0x2d_e651, 3, 0)?;
    m.fdrop(0x2d_e654)?;
    m.mulps(0x2d_e656, 0, 2)?;
    m.movaps(1, 3);
    m.mulps(0x2d_e65c, 1, 4)?;
    m.addps(0x2d_e65f, 1, 0)?;
    m.movaps(0, 7);
    m.subps(0x2d_e665, 0, 1)?;
    m.mulps(0x2d_e668, 0, 0)?;
    m.dot([0x2d_e672, 0x2d_e67a], 0, 1, 0)?;
    let root = m.sp(0x30);
    m.store_ps(0x2d_e67e, 0, root)?;
    m.sqrtss(0x2d_e683, 0)?;
    m.store_ss(0x2d_e687, 0, root)?;
    m.load_ps(0x2d_e68d, 0, root)?;
    m.store_ss(0x2d_e692, 0, m.c.ecx)?;
    m.fld(0x2d_e696, 0x144, t)?;
    m.fcomp(0x2d_e69a, 0x05e, m.c.esi.wrapping_add(0xc))?;
    if !m.status_any(0x41) {
        m.fld(0x2d_e6a4, 0x144, m.sp(0x18))?;
        m.fcomp(0x2d_e6a8, 0x01d, ZERO)?;
        if !m.status_parity(5) {
            return miss(m);
        }
    }
    make_sphere(m)
}

/// Construct a sphere on the stack at the chosen end, with the ray moved to
/// its frame.
fn make_sphere(m: &mut M) -> Step {
    m.fld(0x2d_e6b9, 0x144, m.sp(0x14))?;
    m.c.edi = 0;
    m.test(0);
    m.fcomp(0x2d_e6bf, 0x01d, ZERO)?;
    m.w32(0x2d_e6c5, m.sp(0xb4), m.c.edi)?;
    let end = if m.status_parity(0x41) { 2 } else { 4 };
    let at = if end == 4 { 0x2d_e6d3 } else { 0x2d_e6db };
    m.subps(at, 7, end)?;
    m.subps(at + 3, 5, end)?;
    m.c.edx = m.r32(0x2d_e6e1, m.c.esi.wrapping_add(0xc))?;
    m.push(0x2d_e6e4, m.c.edx)?;
    m.c.ecx = m.sp(0x34);
    m.store_ps(0x2d_e6e9, 7, m.sp(0x94))?;
    m.store_ps(0x2d_e6f1, 5, m.sp(0xa4))?;
    m.call(0x2d_e6f9, SPHERE, 0x2d_e6fe)
}

fn cast_end(m: &mut M) -> Step {
    m.c.eax = m.arg(0x2d_e6fe, 0x10)?;
    m.c.esi = m.arg(0x2d_e701, 8)?;
    m.push(0x2d_e704, m.c.eax)?;
    m.c.ecx = m.sp(0x94);
    m.push(0x2d_e70c, m.c.ecx)?;
    m.push(0x2d_e70d, m.c.esi)?;
    m.c.ecx = m.sp(0x3c);
    m.w32(0x2d_e712, m.sp(0xd8), m.c.edi)?;
    m.call(0x2d_e719, SPHERE_CAST, 0x2d_e71e)
}

fn miss(m: &mut M) -> Step {
    m.c.eax = m.arg(0x2d_e457, 8)?;
    m.w8(0x2d_e45a, m.c.eax, 0)?;
    leave_frame(m, 0x2d_e45d, 0x2d_e464)
}

/// Unlink the SEH record and return.
fn leave_frame(m: &mut M, load: u32, unlink: u32) -> Step {
    m.c.ecx = m.stack(load, 0xc4)?;
    m.w32(unlink, m.c.fs_base, m.c.ecx)?;
    m.c.edi = m.pop(unlink + 7)?;
    m.c.esi = m.pop(unlink + 8)?;
    m.c.ebx = m.pop(unlink + 9)?;
    m.leave(unlink + 0xa, 0xc)
}
