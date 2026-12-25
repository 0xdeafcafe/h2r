//! Axis-aligned bounds, `(transform, tolerance, aabb out)`. A transform is
//! three rotation columns then a translation.

use x87::abi::arith_op;

use crate::shape_math::{M, R, Step};

const ABSOLUTE: u32 = 0x45_5940;
const SIGNS: u32 = 0x41_24a0;
const BOX_BOUNDS: u32 = 0x2f_e350;
const TRANSFORM_POINT: u32 = 0x2d_a610;

pub(super) fn sphere(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_ed60)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.fld(0x2d_ed69, 0x145, m.c.ebp.wrapping_add(0xc))?;
    m.c.eax = m.arg(0x2d_ed6c, 8)?;
    m.farith(0x2d_ed6f, 0x041, arith_op::ADD, m.c.ecx.wrapping_add(0xc))?;
    let centre = m.c.eax.wrapping_add(0x30);
    m.load_ps(0x2d_ed72, 1, centre)?;
    m.c.ecx = m.arg(0x2d_ed76, 0x10)?;
    m.fst(0x2d_ed79, 0x15c, m.sp(0xc), true)?;
    m.load_ss(0x2d_ed7d, 0, m.sp(0xc))?;
    m.splat(0);
    m.subps(0x2d_ed87, 1, 0)?;
    m.store_ps(0x2d_ed8a, 1, m.c.ecx)?;
    m.load_ps(0x2d_ed8d, 1, centre)?;
    m.addps(0x2d_ed91, 1, 0)?;
    m.store_ps(0x2d_ed94, 1, m.c.ecx.wrapping_add(0x10))?;
    m.leave(0x2d_ed98, 0xc)
}

/// The bounds of a box, `(transform, half extents, radius, out)`: the
/// centre's translation plus the half extents rotated by absolute value.
pub(super) fn oriented_box(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_e350)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.ecx = m.arg(0x2f_e359, 0xc)?;
    m.load_ps(0x2f_e35c, 0, m.c.ecx)?;
    m.c.ecx = m.arg(0x2f_e35f, 8)?;
    let transform = m.c.ecx;
    m.load_ps(0x2f_e362, 2, transform.wrapping_add(0x20))?;
    m.load_ps(0x2f_e366, 3, ABSOLUTE)?;
    m.c.edx = m.arg(0x2f_e36d, 0x10)?;
    m.c.eax = m.arg(0x2f_e370, 0x14)?;
    let aabb = m.c.eax;
    m.pick(4, 0, 0xaa);
    m.mulps(0x2f_e37a, 4, 2)?;
    m.movaps(2, 4);
    m.pick(4, 0, 0x55);
    m.w32(0x2f_e387, m.sp(0xc), m.c.edx)?;
    m.load_ss(0x2f_e38b, 1, m.sp(0xc))?;
    m.splat(1);
    m.pick(5, 0, 0);
    m.andps(2, m.x(3));
    m.addps(0x2f_e39f, 2, 1)?;
    m.load_ps(0x2f_e3a2, 1, transform.wrapping_add(0x10))?;
    m.mulps(0x2f_e3a6, 4, 1)?;
    m.load_ps(0x2f_e3a9, 1, transform)?;
    m.mulps(0x2f_e3ac, 5, 1)?;
    m.andps(5, m.x(3));
    m.andps(4, m.x(3));
    m.movaps(0, 5);
    m.addps(0x2f_e3b8, 0, 4)?;
    m.addps(0x2f_e3bb, 0, 2)?;
    let (low, high) = (aabb, aabb.wrapping_add(0x10));
    m.store_ps(0x2f_e3be, 0, high)?;
    m.load_ps(0x2f_e3c2, 1, SIGNS)?;
    m.xorps(0, m.x(1));
    m.store_ps(0x2f_e3cc, 0, low)?;
    let translation = transform.wrapping_add(0x30);
    m.load_ps(0x2f_e3cf, 0, translation)?;
    m.load_ps(0x2f_e3d3, 1, high)?;
    m.addps(0x2f_e3d7, 1, 0)?;
    m.store_ps(0x2f_e3da, 1, high)?;
    m.load_ps(0x2f_e3de, 0, translation)?;
    m.load_ps(0x2f_e3e2, 1, low)?;
    m.addps(0x2f_e3e5, 1, 0)?;
    m.store_ps(0x2f_e3e8, 1, low)?;
    m.leave(0x2f_e3eb, 0)
}

/// A box's own bounds: the box bounds of its half extents and radius plus the
/// tolerance.
pub(super) fn box_shape(m: &mut M, pc: u32) -> Step {
    if pc != 0x2f_e420 {
        m.c.esp = m.add(m.c.esp, 0x10);
        return m.ret(0x2f_e441, 0xc);
    }
    m.c.eax = m.stack(pc, 0xc)?;
    m.fld(0x2f_e424, 0x144, m.sp(8))?;
    m.farith(0x2f_e428, 0x041, arith_op::ADD, m.c.ecx.wrapping_add(0xc))?;
    m.push(0x2f_e42b, m.c.eax)?;
    m.push(0x2f_e42c, m.c.ecx)?;
    m.c.ecx = m.add(m.c.ecx, 0x10);
    m.fst(0x2f_e430, 0x11c, m.sp(0), true)?;
    m.push(0x2f_e433, m.c.ecx)?;
    m.c.ecx = m.stack(0x2f_e434, 0x10)?;
    m.push(0x2f_e438, m.c.ecx)?;
    m.call(0x2f_e439, BOX_BOUNDS, 0x2f_e43e)
}

pub(super) fn capsule(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_e0f0)?;
    m.c.esp = m.sub(m.c.esp, 0x40);
    m.fld(0x2d_e0f9, 0x145, m.c.ebp.wrapping_add(0xc))?;
    m.c.eax = m.c.ecx.wrapping_add(0x10);
    m.farith(0x2d_e0ff, 0x041, arith_op::ADD, m.c.ecx.wrapping_add(0xc))?;
    m.c.ecx = m.arg(0x2d_e102, 8)?;
    let transform = m.c.ecx;
    m.load_ps(0x2d_e105, 0, transform)?;
    m.load_ps(0x2d_e108, 2, transform.wrapping_add(0x30))?;
    m.load_ps(0x2d_e10c, 3, transform.wrapping_add(0x20))?;
    m.fst(0x2d_e110, 0x15c, m.sp(0xc), true)?;
    m.load_ps(0x2d_e114, 4, transform.wrapping_add(0x10))?;
    m.load_ss(0x2d_e118, 1, m.sp(0xc))?;
    m.c.ecx = m.sp(0x20);
    m.splat(1);
    m.store_ps(0x2d_e126, 0, m.sp(0x10))?;
    m.c.ecx = m.sub(m.c.ecx, m.c.eax);
    m.c.edx = 2;
    // Both ends.
    loop {
        m.load_ps(0x2d_e132, 0, m.c.eax)?;
        m.pick(5, 0, 0xaa);
        m.movaps(6, 3);
        m.mulps(0x2d_e13f, 6, 5)?;
        m.pick(5, 0, 0x55);
        m.movaps(7, 4);
        m.mulps(0x2d_e14c, 7, 5)?;
        m.pick(5, 0, 0);
        m.load_ps(0x2d_e156, 0, m.sp(0x10))?;
        m.mulps(0x2d_e15b, 0, 5)?;
        m.addps(0x2d_e15e, 6, 2)?;
        m.addps(0x2d_e161, 0, 7)?;
        m.addps(0x2d_e164, 0, 6)?;
        m.store_ps(0x2d_e167, 0, m.c.ecx.wrapping_add(m.c.eax))?;
        m.c.eax = m.add(m.c.eax, 0x10);
        m.c.edx = m.dec(m.c.edx);
        if m.zero_flag() {
            break;
        }
    }
    m.load_ps(0x2d_e171, 0, m.sp(0x20))?;
    m.c.eax = m.arg(0x2d_e176, 0x10)?;
    m.load_ps(0x2d_e179, 2, m.sp(0x30))?;
    m.movaps(3, 0);
    m.maxps(0x2d_e181, 0, 2)?;
    m.minps(0x2d_e184, 3, 2)?;
    let (low, high) = (m.c.eax, m.c.eax.wrapping_add(0x10));
    m.store_ps(0x2d_e187, 0, high)?;
    m.subps(0x2d_e18b, 3, 1)?;
    m.store_ps(0x2d_e18e, 3, low)?;
    m.load_ps(0x2d_e191, 0, high)?;
    m.addps(0x2d_e195, 0, 1)?;
    m.store_ps(0x2d_e198, 0, high)?;
    m.leave(0x2d_e19c, 0xc)
}

/// The box around a triangle's three transformed corners.
pub(super) fn triangle(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_cba0 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x48);
            m.fld(0x2f_cba9, 0x145, m.c.ebp.wrapping_add(0xc))?;
            m.push(0x2f_cbac, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.farith(0x2f_cbaf, 0x046, arith_op::ADD, m.c.esi.wrapping_add(0xc))?;
            m.push(0x2f_cbb2, m.c.edi)?;
            m.c.edi = m.arg(0x2f_cbb3, 8)?;
            m.c.eax = m.c.esi.wrapping_add(0x10);
            m.fst(0x2f_cbb9, 0x15c, m.sp(0xc), true)?;
            m.push(0x2f_cbbd, m.c.eax)?;
            m.load_ss(0x2f_cbbe, 0, m.sp(0x10))?;
            m.splat(0);
            m.push(0x2f_cbc8, m.c.edi)?;
            m.c.ecx = m.sp(0x38);
            m.store_ps(0x2f_cbcd, 0, m.sp(0x48))?;
            m.call(0x2f_cbd2, TRANSFORM_POINT, 0x2f_cbd7)
        }
        0x2f_cbd7 => {
            m.c.ecx = m.c.esi.wrapping_add(0x20);
            m.push(0x2f_cbda, m.c.ecx)?;
            m.push(0x2f_cbdb, m.c.edi)?;
            m.c.ecx = m.sp(0x28);
            m.call(0x2f_cbe0, TRANSFORM_POINT, 0x2f_cbe5)
        }
        0x2f_cbe5 => {
            m.c.esi = m.add(m.c.esi, 0x30);
            m.push(0x2f_cbe8, m.c.esi)?;
            m.push(0x2f_cbe9, m.c.edi)?;
            m.c.ecx = m.sp(0x18);
            m.call(0x2f_cbee, TRANSFORM_POINT, 0x2f_cbf3)
        }
        _ => {
            m.load_ps(pc, 0, m.sp(0x30))?;
            m.load_ps(0x2f_cbf8, 1, m.sp(0x10))?;
            m.load_ps(0x2f_cbfd, 2, m.sp(0x20))?;
            m.c.eax = m.arg(0x2f_cc02, 0x10)?;
            m.movaps(3, 0);
            m.minps(0x2f_cc08, 0, 2)?;
            m.minps(0x2f_cc0b, 0, 1)?;
            m.maxps(0x2f_cc0e, 3, 2)?;
            m.maxps(0x2f_cc11, 3, 1)?;
            m.movaps(1, 0);
            m.load_ps(0x2f_cc17, 0, m.sp(0x40))?;
            m.subps(0x2f_cc1c, 1, 0)?;
            let (low, high) = (m.c.eax, m.c.eax.wrapping_add(0x10));
            m.store_ps(0x2f_cc1f, 1, low)?;
            m.store_ps(0x2f_cc22, 3, high)?;
            m.load_ps(0x2f_cc26, 1, high)?;
            m.c.edi = m.pop(0x2f_cc2a)?;
            m.addps(0x2f_cc2b, 1, 0)?;
            m.store_ps(0x2f_cc2e, 1, high)?;
            m.c.esi = m.pop(0x2f_cc32)?;
            m.leave(0x2f_cc33, 0xc)
        }
    }
}

/// The box around each sphere's transformed centre grown by its radius.
pub(super) fn multisphere(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_c890)?;
    m.c.esp = m.sub(m.c.esp, 0x88);
    m.push(0x2f_c89c, m.c.esi)?;
    m.push(0x2f_c89d, m.c.edi)?;
    m.c.edi = m.r32(0x2f_c89e, m.c.ecx.wrapping_add(0xc))?;
    m.c.esi = m.c.edi.wrapping_sub(1);
    m.test(m.c.esi);
    m.c.edx = m.c.ecx.wrapping_add(0x10);
    m.c.eax = m.c.edx;
    if !m.less() {
        transform_centres(m)?;
    }
    m.test(m.c.edi);
    let empty = m.less_or_equal();
    m.constant_ss([0x2f_c905, 0x2f_c90d], 2, m.sp(0xc), f32::MAX)?;
    m.constant_ss([0x2f_c913, 0x2f_c91b], 3, m.sp(0xc), -f32::MAX)?;
    m.splat(2);
    m.splat(3);
    if !empty {
        m.c.ecx = m.sp(0x10);
        m.c.eax = m.c.edx;
        // A counted loop down the spheres.
        loop {
            m.load_ps(0x2f_c931, 1, m.c.ecx)?;
            m.load_ps(0x2f_c934, 0, m.c.eax)?;
            m.shufps(0, 0, 0xff);
            m.movaps(4, 1);
            m.c.eax = m.add(m.c.eax, 0x10);
            m.c.ecx = m.add(m.c.ecx, 0x10);
            m.c.edi = m.dec(m.c.edi);
            m.subps(0x2f_c945, 4, 0)?;
            m.addps(0x2f_c948, 1, 0)?;
            m.minps(0x2f_c94b, 2, 4)?;
            m.maxps(0x2f_c94e, 3, 1)?;
            if m.zero_flag() {
                break;
            }
        }
    }
    m.c.eax = m.arg(0x2f_c953, 0xc)?;
    m.w32(0x2f_c956, m.sp(0xc), m.c.eax)?;
    m.load_ss(0x2f_c95a, 0, m.sp(0xc))?;
    m.c.eax = m.arg(0x2f_c960, 0x10)?;
    m.splat(0);
    m.c.edi = m.pop(0x2f_c967)?;
    m.subps(0x2f_c968, 2, 0)?;
    m.addps(0x2f_c96b, 3, 0)?;
    m.store_ps(0x2f_c96e, 2, m.c.eax)?;
    m.store_ps(0x2f_c971, 3, m.c.eax.wrapping_add(0x10))?;
    m.c.esi = m.pop(0x2f_c975)?;
    m.leave(0x2f_c976, 0xc)
}

/// Transform every centre into the stack array at `esp + 10h`.
fn transform_centres(m: &mut M) -> R {
    m.c.ecx = m.arg(0x2f_c8ad, 8)?;
    let transform = m.c.ecx;
    m.load_ps(0x2f_c8b0, 1, transform.wrapping_add(0x30))?;
    m.load_ps(0x2f_c8b4, 2, transform.wrapping_add(0x20))?;
    m.load_ps(0x2f_c8b8, 3, transform.wrapping_add(0x10))?;
    m.load_ps(0x2f_c8bc, 4, transform)?;
    m.c.ecx = m.sp(0x10);
    m.c.ecx = m.sub(m.c.ecx, m.c.edx);
    m.c.esi = m.inc(m.c.esi);
    // A counted loop up to the sphere count.
    loop {
        m.load_ps(0x2f_c8c6, 0, m.c.eax)?;
        m.pick(5, 0, 0xaa);
        m.movaps(6, 2);
        m.mulps(0x2f_c8d3, 6, 5)?;
        m.pick(5, 0, 0x55);
        m.movaps(7, 3);
        m.mulps(0x2f_c8e0, 7, 5)?;
        m.pick(5, 0, 0);
        m.movaps(0, 4);
        m.mulps(0x2f_c8ed, 0, 5)?;
        m.addps(0x2f_c8f0, 6, 1)?;
        m.addps(0x2f_c8f3, 0, 7)?;
        m.addps(0x2f_c8f6, 0, 6)?;
        m.store_ps(0x2f_c8f9, 0, m.c.ecx.wrapping_add(m.c.eax))?;
        m.c.eax = m.add(m.c.eax, 0x10);
        m.c.esi = m.dec(m.c.esi);
        if m.zero_flag() {
            return Ok(());
        }
    }
}
