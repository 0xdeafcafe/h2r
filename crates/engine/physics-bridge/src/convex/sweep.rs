//! The swept convex shape: an inner shape at `+30h` moved along the vector at
//! `+10h`, with its radius at `+0Ch`, `+24h` and squared radii beside them.

use x87::abi::arith_op;

use super::forward::{SWEEP_CHILD, base_record_call};
use crate::shape_math::{M, R, Step};

const VTABLE: u32 = 0x41_22f0;
const BASE_VTABLE: u32 = 0x45_53c8;
const CONVEX_VTABLE: u32 = 0x45_5388;
const DESTROY_HANDLER: u32 = 0x37_3e68;

/// The shape type the sweep shape reports.
pub(super) fn shape_type(m: &mut M, _: u32) -> Step {
    m.c.eax = 0x17;
    m.ret(0x9_f555, 0)
}

/// Drop a reference to the inner shape, destroying it at zero, then destroy
/// the base shape.
pub(super) fn destroy(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_bc40 => release(m),
        0x2d_bc80 => {
            m.c.esp = m.add(m.c.esp, 4);
            if m.test8(m.c.eax as u8) {
                m.w16(0x2d_bc87, m.c.esi.wrapping_add(6), 1)?;
                return destroy_base(m);
            }
            m.c.eax = m.r32(0x2d_bc8f, m.c.esi)?;
            m.push(0x2d_bc91, 1)?;
            m.c.ecx = m.c.esi;
            let target = m.r32(0x2d_bc95, m.c.eax)?;
            m.call(0x2d_bc95, target, 0x2d_bc97)
        }
        0x2d_bc97 => destroy_base(m),
        _ => {
            m.c.ecx = m.stack(pc, 0xc)?;
            m.c.edi = m.pop(0x2d_bcaa)?;
            m.c.esi = m.pop(0x2d_bcab)?;
            m.w32(0x2d_bcac, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.ret(0x2d_bcb6, 0)
        }
    }
}

fn release(m: &mut M) -> Step {
    m.push(0x2d_bc40, u32::MAX)?;
    m.push(0x2d_bc42, DESTROY_HANDLER)?;
    m.c.eax = m.r32(0x2d_bc47, m.c.fs_base)?;
    m.push(0x2d_bc4d, m.c.eax)?;
    m.w32(0x2d_bc4e, m.c.fs_base, m.c.esp)?;
    m.push(0x2d_bc55, m.c.ecx)?;
    m.push(0x2d_bc56, m.c.esi)?;
    m.push(0x2d_bc57, m.c.edi)?;
    m.c.edi = m.c.ecx;
    m.w32(0x2d_bc5a, m.sp(8), m.c.edi)?;
    m.w32(0x2d_bc5e, m.c.edi, VTABLE)?;
    m.c.esi = m.r32(0x2d_bc64, m.c.edi.wrapping_add(SWEEP_CHILD))?;
    let count = m.c.esi.wrapping_add(6);
    let old = m.r16(0x2d_bc67, count)?;
    let new = m.step16(old, false);
    m.w16(0x2d_bc67, count, new)?;
    let left = m.r16(0x2d_bc6b, count)?;
    m.cmp16(left, 0);
    m.w32(0x2d_bc70, m.sp(0x14), 0)?;
    if !m.zero_flag() {
        return destroy_base(m);
    }
    m.push(0x2d_bc7a, m.c.esi)?;
    m.call(0x2d_bc7b, 0x27_9740, 0x2d_bc80)
}

fn destroy_base(m: &mut M) -> Step {
    m.c.ecx = m.c.edi;
    m.w32(0x2d_bc99, m.sp(0x14), u32::MAX)?;
    m.call(0x2d_bca1, 0xd_c370, 0x2d_bca6)
}

/// The construction record: the base record, then the inner shape, radius
/// and sweep length.
pub(super) fn record(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_bcc0 {
        base_record_call(m, pc)?;
        return m.call(0x2d_bcc9, 0x2f_c4e0, 0x2d_bcce);
    }
    m.c.eax = m.r32(pc, m.c.esi.wrapping_add(SWEEP_CHILD))?;
    m.w32(0x2d_bcd1, m.c.edi.wrapping_add(8), m.c.eax)?;
    m.c.ecx = m.r32(0x2d_bcd4, m.c.esi.wrapping_add(0x24))?;
    m.w32(0x2d_bcd7, m.c.edi.wrapping_add(0xc), m.c.ecx)?;
    m.c.edx = m.r32(0x2d_bcda, m.c.esi.wrapping_add(0x28))?;
    m.w32(0x2d_bcdd, m.c.edi.wrapping_add(0x10), m.c.edx)?;
    m.c.edi = m.pop(0x2d_bce0)?;
    m.c.esi = m.pop(0x2d_bce1)?;
    m.ret(0x2d_bce2, 4)
}

/// `fld st; fmul st, st(1); fstp dword [at]`: store the square of the value
/// loaded, which stays on the stack.
fn store_square(m: &mut M, pc: u32, fop: u16, at: u32) -> R {
    m.fld_top(pc)?;
    m.fmul_next(pc + 2)?;
    m.fst(pc + 4, fop, at, true)
}

/// Take the radius and sweep length from a construction record.
pub(super) fn update(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_bcf0 {
        base_record_call(m, pc)?;
        return m.call(0x2d_bcf9, 0x2d_f200, 0x2d_bcfe);
    }
    let shape = m.c.esi;
    m.c.eax = m.r32(pc, m.c.edi.wrapping_add(0xc))?;
    m.w32(0x2d_bd01, shape.wrapping_add(0x24), m.c.eax)?;
    m.fld(0x2d_bd04, 0x147, m.c.edi.wrapping_add(0xc))?;
    store_square(m, 0x2d_bd07, 0x15e, shape.wrapping_add(0x20))?;
    m.fdrop(0x2d_bd0e)?;
    m.fld(0x2d_bd10, 0x147, m.c.edi.wrapping_add(0x10))?;
    m.c.edi = m.pop(0x2d_bd13)?;
    m.fst(0x2d_bd14, 0x156, shape.wrapping_add(0x28), false)?;
    m.farith(0x2d_bd17, 0x06e, arith_op::SUBR, shape.wrapping_add(0x24))?;
    store_square(m, 0x2d_bd1a, 0x15e, shape.wrapping_add(0x2c))?;
    m.c.esi = m.pop(0x2d_bd21)?;
    m.fdrop(0x2d_bd22)?;
    m.ret(0x2d_bd24, 4)
}

/// Sum lanes 0 to 2 of `xmm0` into lane 0 of `second`, through `first`.
pub(super) fn sum3(m: &mut M, pc: [u32; 2], first: usize, second: usize) -> R {
    m.movaps(first, 0);
    m.shufps(first, 0, 0x55);
    m.movaps(second, 0);
    m.scalar(pc[0], simd::addss, first, 0)?;
    m.shufps(second, 0, 0xaa);
    m.scalar(pc[1], simd::addss, second, first)
}

/// The inner shape's support vertex along a direction, moved to the far end
/// of the sweep when the direction points along it.
pub(super) fn support_vertex(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_bd40 {
        m.frame(pc)?;
        m.push(0x2d_bd46, m.c.ecx)?;
        m.push(0x2d_bd47, m.c.ebx)?;
        m.c.ebx = m.arg(0x2d_bd48, 8)?;
        m.push(0x2d_bd4b, m.c.esi)?;
        m.push(0x2d_bd4c, m.c.edi)?;
        m.c.edi = m.arg(0x2d_bd4d, 0xc)?;
        m.c.esi = m.c.ecx;
        m.c.ecx = m.r32(0x2d_bd52, m.c.esi.wrapping_add(SWEEP_CHILD))?;
        m.c.eax = m.r32(0x2d_bd55, m.c.ecx)?;
        m.push(0x2d_bd57, m.c.edi)?;
        m.push(0x2d_bd58, m.c.ebx)?;
        let target = m.r32(0x2d_bd59, m.c.eax.wrapping_add(0x30))?;
        return m.call(0x2d_bd59, target, 0x2d_bd5c);
    }
    m.load_ps(pc, 1, m.c.esi.wrapping_add(0x10))?;
    m.load_ps(0x2d_bd60, 2, m.c.ebx)?;
    m.movaps(0, 1);
    m.packed(0x2d_bd66, simd::mulps, 0, m.x(2))?;
    m.c.ecx = m.sp(0xc);
    sum3(m, [0x2d_bd73, 0x2d_bd7f], 2, 3)?;
    m.store_ss(0x2d_bd83, 3, m.c.ecx)?;
    m.fld(0x2d_bd87, 0x144, m.sp(0xc))?;
    m.fcomp(0x2d_bd8b, 0x01d, 0x45_dbd8)?;
    m.fnstsw();
    if !m.test_ah(0x41) {
        let vertex = m.c.edi;
        m.load_ps(0x2d_bd98, 0, vertex)?;
        m.fld(0x2d_bd9b, 0x147, vertex.wrapping_add(0xc))?;
        m.packed(0x2d_bd9e, simd::addps, 0, m.x(1))?;
        m.store_ps(0x2d_bda1, 0, vertex)?;
        m.fst(0x2d_bda4, 0x15f, vertex.wrapping_add(0xc), true)?;
    }
    m.c.edi = m.pop(0x2d_bda7)?;
    m.c.esi = m.pop(0x2d_bda8)?;
    m.c.ebx = m.pop(0x2d_bda9)?;
    m.leave(0x2d_bdaa, 8)
}

/// The inner shape's vertices for a list of ids, each moved by the sweep.
pub(super) fn convert_vertex_ids(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_bdb0 {
        m.frame(pc)?;
        m.push(0x2d_bdb6, m.c.ecx)?;
        m.c.edx = m.arg(0x2d_bdb7, 8)?;
        m.push(0x2d_bdba, m.c.ebx)?;
        m.c.ebx = m.arg(0x2d_bdbb, 0xc)?;
        m.push(0x2d_bdbe, m.c.esi)?;
        m.c.esi = m.arg(0x2d_bdbf, 0x10)?;
        m.push(0x2d_bdc2, m.c.edi)?;
        m.push(0x2d_bdc3, m.c.esi)?;
        m.c.edi = m.c.ecx;
        m.c.ecx = m.r32(0x2d_bdc6, m.c.edi.wrapping_add(SWEEP_CHILD))?;
        m.c.eax = m.r32(0x2d_bdc9, m.c.ecx)?;
        m.push(0x2d_bdcb, m.c.ebx)?;
        m.push(0x2d_bdcc, m.c.edx)?;
        let target = m.r32(0x2d_bdcd, m.c.eax.wrapping_add(0x34))?;
        return m.call(0x2d_bdcd, target, 0x2d_bdd0);
    }
    m.c.eax = m.c.ebx.wrapping_sub(1);
    m.test(m.c.eax);
    if !m.sign_flag() {
        m.c.eax = m.inc(m.c.eax);
        // A counted loop of EBX vertices.
        loop {
            let vertex = m.c.esi;
            m.load_ps(0x2d_bde0, 1, vertex)?;
            m.fld(0x2d_bde3, 0x146, vertex.wrapping_add(0xc))?;
            m.load_ps(0x2d_bde6, 0, m.c.edi.wrapping_add(0x10))?;
            m.packed(0x2d_bdea, simd::addps, 1, m.x(0))?;
            m.store_ps(0x2d_bded, 1, vertex)?;
            m.fst(0x2d_bdf0, 0x15e, vertex.wrapping_add(0xc), true)?;
            m.c.esi = m.add(m.c.esi, 0x10);
            m.c.eax = m.dec(m.c.eax);
            if m.zero_flag() {
                break;
            }
        }
    }
    m.c.edi = m.pop(0x2d_bdf9)?;
    m.c.esi = m.pop(0x2d_bdfa)?;
    m.c.ebx = m.pop(0x2d_bdfb)?;
    m.leave(0x2d_bdfc, 0xc)
}

/// The inner shape's bounds, grown to cover the swept motion of the body the
/// context at `+34h` names.
pub(super) fn bounds(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_be10 {
        m.frame(pc)?;
        m.c.esp = m.sub(m.c.esp, 8);
        m.c.edx = m.arg(0x2d_be19, 0xc)?;
        m.push(0x2d_be1c, m.c.esi)?;
        m.push(0x2d_be1d, m.c.edi)?;
        m.c.edi = m.arg(0x2d_be1e, 0x10)?;
        m.push(0x2d_be21, m.c.edi)?;
        m.c.esi = m.c.ecx;
        m.c.ecx = m.r32(0x2d_be24, m.c.esi.wrapping_add(SWEEP_CHILD))?;
        m.c.eax = m.r32(0x2d_be27, m.c.ecx)?;
        m.push(0x2d_be29, m.c.edx)?;
        m.c.edx = m.arg(0x2d_be2a, 8)?;
        m.push(0x2d_be2d, m.c.edx)?;
        let target = m.r32(0x2d_be2e, m.c.eax.wrapping_add(0x18))?;
        return m.call(0x2d_be2e, target, 0x2d_be31);
    }
    motion(m, pc)?;
    let aabb = m.c.edi;
    m.load_ps(0x2d_be68, 1, aabb.wrapping_add(0x10))?;
    m.movaps(2, 1);
    m.packed(0x2d_be6f, simd::addps, 2, m.x(0))?;
    m.packed(0x2d_be72, simd::maxps, 2, m.x(1))?;
    m.load_ps(0x2d_be75, 1, aabb)?;
    m.store_ps(0x2d_be78, 2, aabb.wrapping_add(0x10))?;
    m.movaps(2, 1);
    m.packed(0x2d_be7f, simd::addps, 2, m.x(0))?;
    m.packed(0x2d_be82, simd::minps, 2, m.x(1))?;
    m.store_ps(0x2d_be85, 2, aabb)?;
    m.c.edi = m.pop(0x2d_be88)?;
    m.c.esi = m.pop(0x2d_be89)?;
    m.leave(0x2d_be8a, 0xc)
}

/// Leave in `xmm0` the body's displacement over one step, or zero without a
/// body.
fn motion(m: &mut M, pc: u32) -> R {
    m.c.esi = m.r32(pc, m.c.esi.wrapping_add(0x34))?;
    if m.test(m.c.esi) {
        m.c.eax = m.r32(0x2d_be38, m.c.esi.wrapping_add(8))?;
        if m.test(m.c.eax) {
            m.c.eax = m.r32(0x2d_be3f, m.c.eax.wrapping_add(0x150))?;
            m.c.ecx = m.r32(0x2d_be45, m.c.esi.wrapping_add(0x3c))?;
            m.load_ps(0x2d_be48, 1, m.c.ecx.wrapping_add(0x40))?;
            m.w32(0x2d_be4c, m.sp(0xc), m.c.eax)?;
            m.load_ss(0x2d_be50, 0, m.sp(0xc))?;
            m.movaps(2, 0);
            m.shufps(2, 0, 0);
            m.movaps(0, 2);
            return m.packed(0x2d_be60, simd::mulps, 0, m.x(1));
        }
    }
    m.set_x(0, 0);
    Ok(())
}

/// Construct from a record of the inner shape, radius and sweep length.
pub(super) fn construct(m: &mut M, _: u32) -> Step {
    m.push(0x2d_bf10, m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.c.eax = m.c.ecx;
    m.c.ecx = m.arg(0x2d_bf15, 8)?;
    let (shape, record) = (m.c.eax, m.c.ecx);
    m.w32(0x2d_bf18, shape, BASE_VTABLE)?;
    m.w16(0x2d_bf1e, shape.wrapping_add(6), 1)?;
    m.c.edx = m.r32(0x2d_bf24, record)?;
    m.w32(0x2d_bf26, shape, CONVEX_VTABLE)?;
    m.w32(0x2d_bf2c, shape.wrapping_add(8), m.c.edx)?;
    m.c.edx = m.r32(0x2d_bf2f, record.wrapping_add(4))?;
    m.w32(0x2d_bf32, shape.wrapping_add(0xc), m.c.edx)?;
    m.w32(0x2d_bf35, shape, VTABLE)?;
    m.c.edx = m.r32(0x2d_bf3b, record.wrapping_add(8))?;
    m.w32(0x2d_bf3e, shape.wrapping_add(SWEEP_CHILD), m.c.edx)?;
    m.set_x(0, 0);
    m.store_ps(0x2d_bf44, 0, shape.wrapping_add(0x10))?;
    m.c.esp = m.and(m.c.esp, !0xf);
    add_reference(m, 0x2d_bf4b, m.c.edx)?;
    m.w32(0x2d_bf4f, shape.wrapping_add(0x34), 0)?;
    m.fld(0x2d_bf56, 0x141, record.wrapping_add(0xc))?;
    store_square(m, 0x2d_bf59, 0x158, shape.wrapping_add(0x20))?;
    m.c.edx = m.r32(0x2d_bf60, record.wrapping_add(0xc))?;
    m.w32(0x2d_bf63, shape.wrapping_add(0x24), m.c.edx)?;
    m.fdrop(0x2d_bf66)?;
    m.fld(0x2d_bf68, 0x141, record.wrapping_add(0x10))?;
    m.c.ecx = m.r32(0x2d_bf6b, shape.wrapping_add(SWEEP_CHILD))?;
    m.fst(0x2d_bf6e, 0x150, shape.wrapping_add(0x28), false)?;
    m.farith(0x2d_bf71, 0x068, arith_op::SUBR, shape.wrapping_add(0x24))?;
    store_square(m, 0x2d_bf74, 0x158, shape.wrapping_add(0x2c))?;
    m.c.edx = m.r32(0x2d_bf7b, m.c.ecx.wrapping_add(0xc))?;
    m.w32(0x2d_bf7e, shape.wrapping_add(0xc), m.c.edx)?;
    m.fdrop(0x2d_bf81)?;
    m.leave(0x2d_bf83, 4)
}

/// `inc word [shape + 6]`.
fn add_reference(m: &mut M, pc: u32, shape: u32) -> R {
    let count = shape.wrapping_add(6);
    let old = m.r16(pc, count)?;
    let new = m.step16(old, true);
    m.w16(pc, count, new)
}

/// Construct from an inner shape, a context and a radius.
pub(super) fn construct_swept(m: &mut M, _: u32) -> Step {
    m.push(0x2d_bfc0, m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.fld(0x2d_bfc3, 0x105, 0x46_1eec)?;
    m.c.edx = m.arg(0x2d_bfc9, 0xc)?;
    m.c.eax = m.c.ecx;
    m.c.ecx = m.arg(0x2d_bfce, 8)?;
    let (shape, child) = (m.c.eax, m.c.ecx);
    let radius = m.c.ebp.wrapping_add(0x10);
    m.fst(0x2d_bfd1, 0x158, shape.wrapping_add(0xc), true)?;
    m.fld(0x2d_bfd4, 0x145, radius)?;
    m.w16(0x2d_bfd7, shape.wrapping_add(6), 1)?;
    m.farith(0x2d_bfdd, 0x04d, arith_op::MUL, radius)?;
    m.w32(0x2d_bfe0, shape.wrapping_add(8), 0)?;
    m.w32(0x2d_bfe7, shape, VTABLE)?;
    m.w32(0x2d_bfed, shape.wrapping_add(SWEEP_CHILD), child)?;
    m.set_x(0, 0);
    m.store_ps(0x2d_bff3, 0, shape.wrapping_add(0x10))?;
    m.c.esp = m.and(m.c.esp, !0xf);
    add_reference(m, 0x2d_bffa, child)?;
    m.fst(0x2d_bffe, 0x158, shape.wrapping_add(0x20), true)?;
    m.fld(0x2d_c001, 0x145, radius)?;
    m.w32(0x2d_c004, shape.wrapping_add(0x34), m.c.edx)?;
    m.farith(0x2d_c007, 0x025, arith_op::SUB, 0x45_dbf0)?;
    m.c.edx = m.arg(0x2d_c00d, 0x10)?;
    m.w32(0x2d_c010, shape.wrapping_add(0x24), m.c.edx)?;
    m.w32(0x2d_c013, shape.wrapping_add(0x28), 5.0f32.to_bits())?;
    store_square(m, 0x2d_c01a, 0x158, shape.wrapping_add(0x2c))?;
    m.c.ecx = m.r32(0x2d_c021, child.wrapping_add(0xc))?;
    m.w32(0x2d_c024, shape.wrapping_add(0xc), m.c.ecx)?;
    m.fdrop(0x2d_c027)?;
    m.leave(0x2d_c029, 0xc)
}
