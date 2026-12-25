//! Support vertices, vertices by id and collision spheres. A vertex or sphere
//! is `(x, y, z, w)` with the id or radius in `w`.

use crate::shape_math::{M, Step};

/// The bits OR'ed into a vertex id to make its `w`.
const ID_BITS: u32 = 0x3f00_0000;
const SIGNS: u32 = 0x41_24a0;
/// The eight corners' signs, and the same eight as four pairs.
const CORNER_SIGNS: u32 = 0x41_3460;
const SPHERE_SIGNS: u32 = 0x41_34e0;
const ZERO: u32 = 0x45_dbd8;

/// `mov eax, [ebp + slot]; movaps [eax], xmm0 = 0; ret pops`.
fn zero_vector(m: &mut M, entry: u32, pc: [u32; 2], slot: u32, pops: u32) -> Step {
    m.frame(entry)?;
    m.c.eax = m.arg(pc[0], slot)?;
    m.set_x(0, 0);
    m.store_ps(pc[1], 0, m.c.eax)?;
    m.leave(pc[1] + 3, pops)
}

/// A sphere's support vertex is its centre, the origin.
pub(super) fn sphere(m: &mut M, _: u32) -> Step {
    zero_vector(m, 0x2d_ecf0, [0x2d_ecf3, 0x2d_ecfc], 0xc, 8)
}

pub(super) fn sphere_first_vertex(m: &mut M, _: u32) -> Step {
    zero_vector(m, 0x2d_ed40, [0x2d_ed43, 0x2d_ed4c], 8, 4)
}

/// Every id names the one vertex: zero it, then `rep movsd` it forward over
/// the rest.
pub(super) fn sphere_vertex_ids(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_ed10)?;
    m.c.esp = m.sub(m.c.esp, 8);
    m.c.ecx = m.arg(0x2d_ed19, 0xc)?;
    m.c.ecx = m.dec(m.c.ecx);
    m.push(0x2d_ed1d, m.c.esi)?;
    m.push(0x2d_ed1e, m.c.edi)?;
    if !m.sign_flag() {
        m.c.esi = m.arg(0x2d_ed21, 0x10)?;
        m.c.ecx = m.and(m.c.ecx, 0x0fff_ffff);
        m.set_x(0, 0);
        m.c.ecx = m.shl(m.c.ecx, 2);
        m.c.edi = m.c.esi.wrapping_add(0x10);
        m.store_ps(0x2d_ed33, 0, m.c.esi)?;
        // ECX words.
        while m.c.ecx != 0 {
            let word = m.r32(0x2d_ed36, m.c.esi)?;
            m.w32(0x2d_ed36, m.c.edi, word)?;
            m.c.esi = m.c.esi.wrapping_add(4);
            m.c.edi = m.c.edi.wrapping_add(4);
            m.c.ecx -= 1;
        }
    }
    m.c.edi = m.pop(0x2d_ed38)?;
    m.c.esi = m.pop(0x2d_ed39)?;
    m.leave(0x2d_ed3a, 0xc)
}

/// A sphere's one collision sphere: the origin with its radius.
pub(super) fn sphere_spheres(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_efb0)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.eax = m.r32(0x2d_efb9, m.c.ecx.wrapping_add(0xc))?;
    m.w32(0x2d_efbc, m.sp(0xc), m.c.eax)?;
    m.c.eax = m.arg(0x2d_efc0, 8)?;
    m.w32(0x2d_efc3, m.sp(0), 0)?;
    m.w32(0x2d_efca, m.sp(4), 0)?;
    m.w32(0x2d_efd2, m.sp(8), 0)?;
    m.load_ps(0x2d_efda, 0, m.sp(0))?;
    m.store_ps(0x2d_efde, 0, m.c.eax)?;
    m.leave(0x2d_efe1, 4)
}

/// The box corner towards a direction: each half extent takes its sign, and
/// the id's low bits are those signs.
pub(super) fn box_vertex(m: &mut M, _: u32) -> Step {
    m.push(0x2f_e450, m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.load_ps(0x2f_e453, 0, m.c.ecx.wrapping_add(0x10))?;
    m.c.eax = m.arg(0x2f_e457, 0xc)?;
    m.c.ecx = m.arg(0x2f_e45a, 8)?;
    m.store_ps(0x2f_e45d, 0, m.c.eax)?;
    m.load_ps(0x2f_e460, 1, SIGNS)?;
    m.load_ps(0x2f_e467, 2, m.c.ecx)?;
    m.andps(2, m.x(1));
    m.xorps(0, m.x(2));
    m.c.edx = m.movmskps(0);
    m.c.edx = m.and(m.c.edx, 7);
    m.c.esp = m.and(m.c.esp, !0xf);
    m.c.edx = m.or(m.c.edx, ID_BITS);
    m.store_ps(0x2f_e47f, 0, m.c.eax)?;
    m.w32(0x2f_e482, m.c.eax.wrapping_add(0xc), m.c.edx)?;
    m.leave(0x2f_e485, 8)
}

/// The box corner of each 16-bit id, `(ids, count, out)`.
pub(super) fn box_vertex_ids(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_e490)?;
    m.c.esp = m.sub(m.c.esp, 8);
    m.c.eax = m.arg(0x2f_e499, 0xc)?;
    m.c.eax = m.dec(m.c.eax);
    m.push(0x2f_e49d, m.c.esi)?;
    m.push(0x2f_e49e, m.c.edi)?;
    if !m.sign_flag() {
        m.c.edx = m.arg(0x2f_e4a1, 8)?;
        m.c.esi = m.c.eax.wrapping_add(1);
        m.c.eax = m.arg(0x2f_e4a7, 0x10)?;
        // A counted loop down the ids.
        loop {
            m.c.edi = m.r16(0x2f_e4b0, m.c.edx)?.into();
            m.load_ps(0x2f_e4b3, 1, m.c.ecx.wrapping_add(0x10))?;
            m.c.edi = m.shl(m.c.edi, 4);
            m.c.edi = m.add(m.c.edi, CORNER_SIGNS);
            m.load_ps(0x2f_e4c0, 0, m.c.edi)?;
            m.mulps(0x2f_e4c3, 1, 0)?;
            m.store_ps(0x2f_e4c6, 1, m.c.eax)?;
            m.c.edi = m.r16(0x2f_e4c9, m.c.edx)?.into();
            m.c.edi = m.or(m.c.edi, ID_BITS);
            m.w32(0x2f_e4d2, m.c.eax.wrapping_add(0xc), m.c.edi)?;
            m.c.eax = m.add(m.c.eax, 0x10);
            m.c.edx = m.add(m.c.edx, 2);
            m.c.esi = m.dec(m.c.esi);
            if m.zero_flag() {
                break;
            }
        }
    }
    m.c.edi = m.pop(0x2f_e4de)?;
    m.c.esi = m.pop(0x2f_e4df)?;
    m.leave(0x2f_e4e0, 0xc)
}

/// The eight corners as spheres of the box's radius.
pub(super) fn box_spheres(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_e4f0)?;
    m.c.esp = m.sub(m.c.esp, 0x18);
    m.c.eax = m.r32(0x2f_e4f9, m.c.ecx.wrapping_add(0xc))?;
    m.load_ps(0x2f_e4fc, 0, m.c.ecx.wrapping_add(0x10))?;
    m.store_ps(0x2f_e500, 0, m.sp(8))?;
    m.w32(0x2f_e505, m.sp(0x14), m.c.eax)?;
    m.c.eax = m.arg(0x2f_e509, 8)?;
    m.load_ps(0x2f_e50c, 1, m.sp(8))?;
    m.push(0x2f_e511, m.c.esi)?;
    m.c.ecx = SPHERE_SIGNS;
    m.c.esi = m.c.eax;
    m.push(0x2f_e519, m.c.edi)?;
    m.c.edx = m.c.eax.wrapping_add(0x10);
    m.c.esi = m.sub(m.c.esi, m.c.ecx);
    m.c.edi = 4;
    // Four pairs of corners.
    loop {
        m.load_ps(0x2f_e524, 2, m.c.ecx.wrapping_add(0x10))?;
        m.movaps(0, 1);
        m.mulps(0x2f_e52b, 0, 2)?;
        m.load_ps(0x2f_e52e, 2, m.c.ecx)?;
        m.movaps(3, 1);
        m.mulps(0x2f_e534, 3, 2)?;
        m.store_ps(0x2f_e537, 3, m.c.esi.wrapping_add(m.c.ecx))?;
        m.store_ps(0x2f_e53b, 0, m.c.edx)?;
        m.c.ecx = m.add(m.c.ecx, 0x20);
        m.c.edx = m.add(m.c.edx, 0x20);
        m.c.edi = m.dec(m.c.edi);
        if m.zero_flag() {
            break;
        }
    }
    m.c.edi = m.pop(0x2f_e547)?;
    m.c.esi = m.pop(0x2f_e548)?;
    m.leave(0x2f_e549, 4)
}

/// The capsule end towards a direction, its `w` marking which.
pub(super) fn capsule_vertex(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_dd30)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.load_ps(0x2d_dd39, 2, m.c.ecx.wrapping_add(0x20))?;
    m.load_ps(0x2d_dd3d, 1, m.c.ecx.wrapping_add(0x10))?;
    m.c.eax = m.arg(0x2d_dd41, 8)?;
    m.load_ps(0x2d_dd44, 3, m.c.eax)?;
    m.movaps(0, 2);
    m.subps(0x2d_dd4a, 0, 1)?;
    m.mulps(0x2d_dd4d, 0, 3)?;
    m.c.ecx = m.sp(0xc);
    m.dot([0x2d_dd5e, 0x2d_dd66], 0, 3, 4)?;
    m.store_ss(0x2d_dd6a, 4, m.c.ecx)?;
    m.fld(0x2d_dd6e, 0x144, m.sp(0xc))?;
    m.fcomp(0x2d_dd72, 0x01d, ZERO)?;
    m.c.ecx = m.arg(0x2d_dd78, 0xc)?;
    let second = m.status_parity(5);
    let (mark, register) = if second { (0x10, 2) } else { (0, 1) };
    if second {
        m.c.eax = mark;
    } else {
        m.c.eax = 0;
        m.test(0);
    }
    m.c.eax = m.or(m.c.eax, ID_BITS);
    let at = if second { 0x2d_dd9f } else { 0x2d_dd89 };
    m.store_ps(at, register, m.c.ecx)?;
    m.w32(at + 3, m.c.ecx.wrapping_add(0xc), m.c.eax)?;
    m.leave(at + 6, 8)
}

/// The triangle's three corners as spheres of its radius.
pub(super) fn triangle_spheres(m: &mut M, _: u32) -> Step {
    m.load_ps(0x2f_cc40, 0, m.c.ecx.wrapping_add(0x10))?;
    m.c.eax = m.stack(0x2f_cc44, 4)?;
    m.store_ps(0x2f_cc48, 0, m.c.eax)?;
    m.c.edx = m.r32(0x2f_cc4b, m.c.ecx.wrapping_add(0xc))?;
    m.w32(0x2f_cc4e, m.c.eax.wrapping_add(0xc), m.c.edx)?;
    m.load_ps(0x2f_cc51, 0, m.c.ecx.wrapping_add(0x20))?;
    m.store_ps(0x2f_cc55, 0, m.c.eax.wrapping_add(0x10))?;
    m.c.edx = m.c.eax.wrapping_add(0x10);
    m.push(0x2f_cc5c, m.c.esi)?;
    m.c.esi = m.r32(0x2f_cc5d, m.c.ecx.wrapping_add(0xc))?;
    m.w32(0x2f_cc60, m.c.edx.wrapping_add(0xc), m.c.esi)?;
    m.load_ps(0x2f_cc63, 0, m.c.ecx.wrapping_add(0x30))?;
    m.c.edx = m.add(m.c.edx, 0x10);
    m.store_ps(0x2f_cc6a, 0, m.c.edx)?;
    m.c.ecx = m.r32(0x2f_cc6d, m.c.ecx.wrapping_add(0xc))?;
    m.w32(0x2f_cc70, m.c.edx.wrapping_add(0xc), m.c.ecx)?;
    m.c.esi = m.pop(0x2f_cc73)?;
    m.ret(0x2f_cc74, 4)
}

/// The triangle corner farthest along a direction. The corners are
/// transposed, dotted, and the two largest compared on the x87 stack.
pub(super) fn triangle_vertex(m: &mut M, _: u32) -> Step {
    m.frame(0x2f_cfd0)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.load_ps(0x2f_cfd9, 3, m.c.ecx.wrapping_add(0x30))?;
    m.load_ps(0x2f_cfdd, 2, m.c.ecx.wrapping_add(0x10))?;
    m.load_ps(0x2f_cfe1, 5, m.c.ecx.wrapping_add(0x20))?;
    m.c.eax = m.arg(0x2f_cfe5, 8)?;
    m.load_ps(0x2f_cfe8, 1, m.c.eax)?;
    m.movaps(4, 3);
    m.shufps(4, 3, 0x44);
    m.movaps(7, 3);
    m.movaps(0, 2);
    m.shufps(0, 5, 0x44);
    m.shufps(7, 3, 0xee);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 0);
    m.pick(3, 1, 0x55);
    m.shufps(5, 4, 0xdd);
    m.mulps(0x2f_d012, 5, 3)?;
    m.shufps(0, 4, 0x88);
    m.movaps(3, 1);
    m.movaps(6, 1);
    m.shufps(3, 1, 0);
    m.mulps(0x2f_d023, 0, 3)?;
    m.shufps(6, 1, 0xaa);
    m.shufps(2, 7, 0x88);
    m.mulps(0x2f_d02e, 2, 6)?;
    m.addps(0x2f_d031, 0, 5)?;
    m.addps(0x2f_d034, 0, 2)?;
    m.store_ps(0x2f_d037, 0, m.sp(0))?;
    m.fld(0x2f_d03b, 0x144, m.sp(8))?;
    m.fcomp(0x2f_d03f, 0x05c, m.sp(4))?;
    if m.status_any(0x41) {
        m.fld(0x2f_d055, 0x144, m.sp(4))?;
        m.c.edx = 0x10;
    } else {
        m.fld(0x2f_d04a, 0x144, m.sp(8))?;
        m.c.edx = 0x20;
    }
    m.fld(0x2f_d05e, 0x104, m.sp(0))?;
    m.fcomp_next(0x2f_d061)?;
    m.fnstsw();
    m.fdrop(0x2f_d065)?;
    if !m.test_ah(0x41) {
        m.c.edx = 0;
        m.test(0);
    }
    m.load_ps(
        0x2f_d06e,
        0,
        m.c.edx.wrapping_add(m.c.ecx).wrapping_add(0x10),
    )?;
    m.c.eax = m.arg(0x2f_d073, 0xc)?;
    m.c.edx = m.or(m.c.edx, ID_BITS);
    m.store_ps(0x2f_d07c, 0, m.c.eax)?;
    m.w32(0x2f_d07f, m.c.eax.wrapping_add(0xc), m.c.edx)?;
    m.leave(0x2f_d082, 8)
}
