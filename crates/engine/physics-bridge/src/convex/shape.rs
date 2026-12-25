//! Queries every convex shape inherits, built on its own virtual methods.

use x87::abi::arith_op;

use super::sweep::sum3;
use crate::shape_math::{M, Step};

/// The support vertex's projection on a direction, plus the radius, in ST0.
pub(super) fn maximum_projection(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_f0b0 {
        m.frame(pc)?;
        m.c.esp = m.sub(m.c.esp, 0x18);
        m.push(0x2d_f0b9, m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.c.eax = m.r32(0x2d_f0bc, m.c.esi)?;
        m.push(0x2d_f0be, m.c.edi)?;
        m.c.edi = m.arg(0x2d_f0bf, 8)?;
        m.c.ecx = m.sp(0x10);
        m.push(0x2d_f0c6, m.c.ecx)?;
        m.push(0x2d_f0c7, m.c.edi)?;
        m.c.ecx = m.c.esi;
        let target = m.r32(0x2d_f0ca, m.c.eax.wrapping_add(0x30))?;
        return m.call(0x2d_f0ca, target, 0x2d_f0cd);
    }
    m.load_ps(pc, 1, m.c.edi)?;
    m.load_ps(0x2d_f0d0, 0, m.sp(0x10))?;
    m.packed(0x2d_f0d5, simd::mulps, 0, m.x(1))?;
    sum3(m, [0x2d_f0e2, 0x2d_f0ee], 1, 2)?;
    m.c.edx = m.sp(0xc);
    m.store_ss(0x2d_f0f2, 2, m.c.edx)?;
    m.fld(0x2d_f0f6, 0x144, m.sp(0xc))?;
    m.farith(0x2d_f0fa, 0x046, arith_op::ADD, m.c.esi.wrapping_add(0xc))?;
    m.c.edi = m.pop(0x2d_f0fd)?;
    m.c.esi = m.pop(0x2d_f0fe)?;
    m.leave(0x2d_f0ff, 4)
}

/// Cast a ray with the shape's `+20h` method and, on a hit, rotate the normal
/// into the world and hand it to the collector.
pub(super) fn cast_ray_collect(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_f110 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x2c);
            m.c.edx = m.r32(0x2d_f119, m.c.ecx)?;
            m.push(0x2d_f11b, m.c.esi)?;
            m.c.esi = m.arg(0x2d_f11c, 0x10)?;
            m.c.eax = m.r32(0x2d_f11f, m.c.esi.wrapping_add(4))?;
            m.w32(0x2d_f122, m.sp(0x24), m.c.eax)?;
            m.c.eax = m.sp(0x10);
            m.push(0x2d_f12a, m.c.eax)?;
            m.c.eax = m.arg(0x2d_f12b, 8)?;
            m.push(0x2d_f12e, m.c.eax)?;
            m.c.eax = m.sp(0x17);
            m.push(0x2d_f133, m.c.eax)?;
            let target = m.r32(0x2d_f134, m.c.edx.wrapping_add(0x20))?;
            m.call(0x2d_f134, target, 0x2d_f137)
        }
        0x2d_f137 => {
            let hit = m.r8(pc, m.c.eax)?;
            m.cmp8(hit, 0);
            if hit == 0 {
                return done(m);
            }
            report_hit(m)
        }
        _ => done(m),
    }
}

fn report_hit(m: &mut M) -> Step {
    m.load_ps(0x2d_f13c, 0, m.sp(0x10))?;
    m.c.ecx = m.arg(0x2d_f141, 0xc)?;
    m.c.edx = m.r32(0x2d_f144, m.c.ecx.wrapping_add(4))?;
    m.c.eax = m.r32(0x2d_f147, m.c.ecx.wrapping_add(8))?;
    m.c.eax = m.add(m.c.eax, 0x20);
    let columns = m.c.eax;
    m.movaps(1, 0);
    m.shufps(1, 0, 0xaa);
    m.w32(0x2d_f154, m.sp(0x20), m.c.edx)?;
    m.load_ps(0x2d_f158, 2, columns.wrapping_add(0x20))?;
    m.load_ps(0x2d_f15c, 3, columns.wrapping_add(0x10))?;
    m.packed(0x2d_f160, simd::mulps, 2, m.x(1))?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0x55);
    m.packed(0x2d_f16a, simd::mulps, 3, m.x(1))?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0);
    m.load_ps(0x2d_f174, 0, columns)?;
    m.c.eax = m.r32(0x2d_f177, m.c.esi)?;
    m.c.edx = m.sp(0x10);
    m.packed(0x2d_f17d, simd::mulps, 0, m.x(1))?;
    m.push(0x2d_f180, m.c.edx)?;
    m.packed(0x2d_f181, simd::addps, 0, m.x(3))?;
    m.push(0x2d_f184, m.c.ecx)?;
    m.packed(0x2d_f185, simd::addps, 0, m.x(2))?;
    m.c.ecx = m.c.esi;
    m.store_ps(0x2d_f18a, 0, m.sp(0x18))?;
    let target = m.r32(0x2d_f18f, m.c.eax)?;
    m.call(0x2d_f18f, target, 0x2d_f191)
}

fn done(m: &mut M) -> Step {
    m.c.esi = m.pop(0x2d_f191)?;
    m.leave(0x2d_f192, 0xc)
}
