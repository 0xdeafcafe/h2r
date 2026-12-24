//! Keeping the contact manifold: adding points, refreshing and re-checking
//! them, and growing it along the faces' edges. The manifold's own methods,
//! the array growth and the contact manager's virtuals stay guest calls.

use super::cpu::*;

type Reg = fn(&mut runtime::CpuAbi) -> &mut u32;

const GROW: u32 = 0x002d_91d0;
const REMOVE_POINT: u32 = 0x0030_8180;

/// Whether `|[vector]|` is inside `[bound]` on all three lanes, through `mask`.
fn within(m: &mut M, pc: u32, mask: Reg, vector: u32, bound: u32) -> Fault<bool> {
    m.load(1, MAGNITUDE)?;
    m.load(2, vector)?;
    m.load(0, bound)?;
    m.andps(2, m.x(1));
    m.cmpltps(pc, 2, 0)?;
    let bits = m.movmskps(2);
    let lanes = m.and(bits, 7);
    *mask(m.c) = lanes;
    m.cmp8(lanes, 7);
    Ok(m.zf())
}

/// Grow the contact array in `ebx` by one 48-byte element's worth.
fn grow(m: &mut M, resume: u32) -> Step {
    m.push(0x30)?;
    m.push(m.c.ebx)?;
    m.call(GROW, resume)
}

// ---- 0x305f60: add one point ----

const ADD: u32 = 0x0030_5f60;
const ADD_SLOT: u32 = 0x0030_6068;
const ADD_GROWN: u32 = 0x0030_6091;
const ADD_FROM_A: u32 = 0x0030_60be;
const ADD_FROM_B: u32 = 0x0030_60d1;
const ADD_FROM_EDGE: u32 = 0x0030_60df;
const ADD_REDUNDANT: u32 = 0x0030_614e;
const ADD_MANAGED: u32 = 0x0030_616b;
const ADD_REFUSED: u32 = 0x0030_6196;
pub(super) const ADD_RESUMES: &[u32] = &[
    ADD_SLOT,
    ADD_GROWN,
    ADD_FROM_A,
    ADD_FROM_B,
    ADD_FROM_EDGE,
    ADD_REDUNDANT,
    ADD_MANAGED,
    ADD_REFUSED,
];

fn add_leave(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0xc)
}

/// The world point the new feature would make, then the duplicate search.
fn add_entry(m: &mut M) -> Step {
    m.frame(0x14)?;
    m.c.eax = m.arg(0x10)?;
    m.c.eax = m.c.eax & !0xffff | u32::from(m.r16(m.c.eax)?);
    m.cmp16(m.c.eax, 5);
    m.push(m.c.ebx)?;
    m.push(m.c.esi)?;
    m.push(m.c.edi)?;
    m.c.esi = m.c.ecx;
    if !m.above() {
        m.cmp16(m.c.eax, 2);
        if !m.above() {
            m.c.ecx = m.arg(0xc)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x18))?;
            m.at(0x0030_5f8a);
            m.load(0, m.c.ecx.wrapping_add(0x10))?;
        } else {
            m.c.edx = m.arg(0xc)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x14))?;
            m.at(0x0030_5f96);
            m.load(0, m.c.edx)?;
        }
        let body = m.c.eax;
        m.at(0x0030_5f99);
        m.load(3, body.wrapping_add(0x20))?;
        m.load(1, body.wrapping_add(0x30))?;
        m.c.ecx = m.arg(8)?;
        m.spread(2, 0, 0xaa);
        m.mulps(0x305fab, 3, 2)?;
        m.load(2, body.wrapping_add(0x10))?;
        m.addps(0x305fb2, 3, 1)?;
        m.spread(1, 0, 0x55);
        m.mulps(0x305fbc, 2, 1)?;
        m.spread(1, 0, 0);
        m.load(0, body)?;
        m.c.eax = m.r32(m.c.ecx.wrapping_add(0x54))?;
        m.mulps(0x305fcc, 0, 1)?;
        m.mov(1, 0);
        m.c.edx = m.xor(m.c.edx, m.c.edx);
        m.test(m.c.eax);
        let empty = !m.greater();
        m.addps(0x305fd6, 1, 2)?;
        m.addps(0x305fd9, 1, 3)?;
        if !empty {
            m.c.ebx = m.xor(m.c.ebx, m.c.ebx);
            m.c.edi = m.c.ecx.wrapping_add(0x20);
            loop {
                let kind = m.r16(m.c.edi)?;
                m.cmp16(u32::from(kind), 5);
                if !m.above() && coincides(m)? {
                    return add_leave(m);
                }
                m.c.eax = m.r32(m.c.ecx.wrapping_add(0x54))?;
                m.c.edx = m.inc(m.c.edx);
                m.c.edi = m.add(m.c.edi, 6);
                m.c.ebx = m.add(m.c.ebx, 0x30);
                m.cmp(m.c.edx, m.c.eax);
                if !m.less() {
                    break;
                }
            }
        }
    } else {
        m.c.ecx = m.arg(8)?;
    }
    let count = m.r32(m.c.ecx.wrapping_add(0x54))?;
    m.cmp(count, 8);
    if !m.less() {
        return add_leave(m);
    }
    m.c.edx = m.arg(0x10)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
    m.push(m.c.edx)?;
    m.c.edx = m.r32(m.c.esi)?;
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.call(0x0030_8200, ADD_SLOT)
}

/// Whether the point at contact `ebx` lies within the manifold's tolerance.
fn coincides(m: &mut M) -> Fault<bool> {
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x10))?;
    m.fld((0x305fec, 0x146), m.c.esi.wrapping_add(0x60))?;
    m.c.eax = m.r32(m.c.eax)?;
    m.fld_st((0x305ff1, 0x1c0), 0)?;
    m.c.eax = m.r32(m.c.eax)?;
    m.fmul_st((0x305ff5, 0x0c9), 1)?;
    m.at(0x0030_5ff7);
    m.load(2, m.c.eax.wrapping_add(m.c.ebx))?;
    m.mov(0, 1);
    m.fadd((0x305ffe, 0x005), 0x0041_36a0)?;
    m.subps(0x306004, 0, 2)?;
    m.mulps(0x306007, 0, 0)?;
    m.c.eax = m.sp(0x18);
    m.sum3([0x306018, 0x306020], 0, 2, 3)?;
    m.store_ss(m.c.eax, 3)?;
    m.fld((0x306028, 0x144), m.sp(0x18))?;
    m.fcompp((0x30602c, 0x6d9))?;
    m.status(0x41);
    m.fdrop((0x306030, 0x5d8))?;
    Ok(!m.pf())
}

/// Append the slot's contact and ask the body pair for its data.
fn add_contact(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.ebx.wrapping_add(4))?;
    m.c.ecx = m.r32(m.c.ebx)?;
    m.c.edi = m.c.eax.wrapping_mul(3);
    m.c.edi = m.shl(m.c.edi, 4);
    m.c.edi = m.add(m.c.edi, m.c.ecx);
    m.c.eax = m.inc(m.c.eax);
    m.w32(m.c.ebx.wrapping_add(4), m.c.eax)?;
    m.c.eax = m.arg(0xc)?;
    m.c.ecx = u32::from(m.r16(m.c.eax.wrapping_add(0x38))?);
    m.cmp(m.c.ecx, 2);
    m.push(m.c.eax)?;
    if !m.greater() {
        m.c.edx = m.arg(0x10)?;
        m.push(m.c.edx)?;
        m.push(m.c.edi)?;
        m.c.ecx = m.c.esi;
        return m.call(0x0030_5ca0, ADD_FROM_A);
    }
    m.cmp(m.c.ecx, 5);
    if !m.greater() {
        m.c.eax = m.arg(0x10)?;
        m.push(m.c.eax)?;
        m.push(m.c.edi)?;
        m.c.ecx = m.c.esi;
        return m.call(0x0030_5e10, ADD_FROM_B);
    }
    m.c.ecx = m.arg(0x10)?;
    m.push(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi;
    m.call(0x0030_5eb0, ADD_FROM_EDGE)
}

/// Drop the new point if it faces the previous one, else register it.
fn add_check(m: &mut M) -> Step {
    m.c.ebx = m.arg(8)?;
    let count = m.r32(m.c.ebx.wrapping_add(0x54))?;
    m.cmp(count, 1);
    if m.greater() {
        m.c.edx = m.r32(m.c.esi.wrapping_add(0x10))?;
        m.c.eax = m.r32(m.c.edx)?;
        m.c.ecx = m.r32(m.c.eax.wrapping_add(4))?;
        m.c.edx = m.r32(m.c.eax)?;
        m.at(0x0030_60f2);
        m.load(1, m.c.edi.wrapping_add(0x10))?;
        m.c.ecx = m.c.ecx.wrapping_mul(3);
        m.c.ecx = m.shl(m.c.ecx, 4);
        m.at(0x0030_60fc);
        m.load(0, m.c.ecx.wrapping_add(m.c.edx).wrapping_sub(0x50))?;
        m.mulps(0x306101, 0, 1)?;
        m.spread(1, 0, 0x55);
        m.mov(2, 0);
        m.c.eax = m.sp(0x1c);
        m.addss(0x306112, 1, 0)?;
        m.shuf(2, 0, 0xaa);
        m.addss(0x30611a, 2, 1)?;
        m.store_ss(m.c.eax, 2)?;
        m.fld((0x306122, 0x144), m.sp(0x1c))?;
        m.fcom((0x306126, 0x01d), 0x0045_dbd8, 1)?;
        m.status(0x41);
        if !m.pf() {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.eax = m.r32(m.c.ecx)?;
            let size = m.r32(m.c.eax.wrapping_add(4))?;
            let size = m.dec(size);
            m.w32(m.c.eax.wrapping_add(4), size)?;
            m.c.edx = m.r32(m.c.esi.wrapping_add(4))?;
            m.c.eax = m.r32(m.c.esi)?;
            m.c.ecx = m.r32(m.sp(0x18))?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.ebx;
            return m.call(REMOVE_POINT, ADD_REDUNDANT);
        }
    }
    m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0xc))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.push(m.c.eax)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
    m.push(m.c.eax)?;
    m.c.eax = m.r32(m.c.esi)?;
    m.push(m.c.eax)?;
    m.call_virtual(4, ADD_MANAGED)
}

/// The contact manager's id for the new point, or take the point back.
fn add_managed(m: &mut M) -> Step {
    m.cmp16(m.c.eax, 0xffff);
    m.c.edx = m.r32(m.sp(0x18))?;
    m.c.ecx = m.c.edx.wrapping_mul(3).wrapping_add(0x12);
    m.c.ecx = m.c.ebx.wrapping_add(m.c.ecx.wrapping_mul(2));
    m.w16(m.c.ecx, m.c.eax)?;
    if m.zf() {
        m.c.eax = m.r32(m.c.esi.wrapping_add(0x10))?;
        m.c.eax = m.r32(m.c.eax)?;
        let size = m.r32(m.c.eax.wrapping_add(4))?;
        let size = m.dec(size);
        m.w32(m.c.eax.wrapping_add(4), size)?;
        m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
        m.c.eax = m.r32(m.c.esi)?;
        m.push(m.c.ecx)?;
        m.push(m.c.eax)?;
        m.push(m.c.edx)?;
        m.c.ecx = m.c.ebx;
        return m.call(REMOVE_POINT, ADD_REFUSED);
    }
    m.c.edx = m.arg(0x10)?;
    m.w16(m.c.edx.wrapping_add(4), m.c.eax)?;
    m.c.ecx = m.c.ecx & !0xffff | u32::from(m.r16(m.c.ecx)?);
    m.w16(m.c.edi.wrapping_add(0x20), m.c.ecx)?;
    let kind = m.r16(m.c.edx)?;
    m.cmp16(u32::from(kind), 5);
    if !m.above() {
        let found = m.r32(m.c.ebx.wrapping_add(0x50))?;
        let found = m.inc(found);
        m.w32(m.c.ebx.wrapping_add(0x50), found)?;
    }
    add_leave(m)
}

/// `0x305f60(this, manifold, data, ids)`.
pub(super) fn add_point(m: &mut M, pc: u32) -> Step {
    match pc {
        ADD => add_entry(m),
        ADD_SLOT => {
            m.test(m.c.eax);
            m.w32(m.sp(0x18), m.c.eax)?;
            if m.less() {
                return add_leave(m);
            }
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.ebx = m.r32(m.c.eax)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(4))?;
            m.c.ecx = m.and(m.c.ecx, 0x7fff_ffff);
            m.cmp(m.c.eax, m.c.ecx);
            if m.zf() {
                return grow(m, ADD_GROWN);
            }
            add_contact(m)
        }
        ADD_GROWN => {
            m.c.esp = m.add(m.c.esp, 8);
            add_contact(m)
        }
        ADD_FROM_A | ADD_FROM_B | ADD_FROM_EDGE => add_check(m),
        ADD_MANAGED => add_managed(m),
        _ => add_leave(m),
    }
}

// ---- 0x3061c0 / 0x3062e0: add the face's other vertices ----

/// What differs between the two faces.
struct Face {
    top: u32,
    resumes: [u32; 2],
    contact: u32,
}

const FACE_A: Face = Face {
    top: 0x0030_61c0,
    resumes: [0x0030_6250, 0x0030_62ad],
    contact: 0x0030_5bf0,
};
const FACE_B: Face = Face {
    top: 0x0030_62e0,
    resumes: [0x0030_6374, 0x0030_63d6],
    contact: 0x0030_5d40,
};
pub(super) const FACE_A_RESUMES: &[u32] = &[0x0030_6250, 0x0030_62ad];
pub(super) const FACE_B_RESUMES: &[u32] = &[0x0030_6374, 0x0030_63d6];

/// The depth of the vertex in `eax`'s slot against its face, into
/// `[esp+0x54]`; whether it is deep enough to keep.
fn depth_face_a(m: &mut M, pc: u32, extents: u32) -> Fault {
    m.fld((pc, 0x144), m.sp(0x50))?;
    m.fmul(
        (pc + 4, 0x04c),
        m.sp(0x20).wrapping_add(m.c.eax.wrapping_mul(4)),
    )?;
    m.fsub(
        (pc + 8, 0x064),
        extents
            .wrapping_add(m.c.eax.wrapping_mul(4))
            .wrapping_add(0x20),
    )
}

/// From the next vertex mask to the first call it needs.
fn face_vertices(m: &mut M, face: &Face) -> Step {
    loop {
        m.c.eax = u32::from(m.r16(m.c.eax)?);
        m.c.edx = m.arg(0x14)?;
        m.c.ecx = m.c.eax;
        m.c.ecx = m.and(m.c.ecx, m.c.edx);
        m.test16(m.c.ecx);
        if m.zf() {
            m.c.edx = m.arg(0xc)?;
            m.c.ecx = m.arg(0xe)?;
            m.c.ecx = m.xor(m.c.ecx, m.c.eax);
            m.w32(m.sp(0x18), m.c.edx)?;
            m.w16(m.sp(0x1c), m.c.ebx)?;
            m.c.eax = m.r32(m.sp(0x1a))?;
            m.c.eax = m.and(m.c.eax, 0xff0f);
            m.c.ecx = m.or(m.c.ecx, m.c.eax);
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x54))?;
            m.c.eax = m.dec(m.c.eax);
            m.w16(m.sp(0x1a), m.c.ecx)?;
            if !listed(m)? {
                m.c.eax = m.sp(0x18);
                m.push(m.c.eax)?;
                m.c.ecx = m.sp(0x24);
                m.push(m.c.ecx)?;
                m.c.ecx = m.c.edi;
                return m.call(face.contact, face.resumes[0]);
            }
            m.c.edi = m.r32(m.sp(0x10))?;
        }
        if !next_mask(m)? {
            break;
        }
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x14)
}

fn next_mask(m: &mut M) -> Fault<bool> {
    m.c.eax = m.r32(m.sp(0x14))?;
    m.c.eax = m.add(m.c.eax, 2);
    m.cmp(m.c.eax, 0x41_369e);
    m.w32(m.sp(0x14), m.c.eax)?;
    Ok(m.less())
}

/// Whether the manifold already has the feature at `[esp+0x18]`; `eax` is
/// its last index.
fn listed(m: &mut M) -> Fault<bool> {
    if m.c.eax >> 31 != 0 {
        return Ok(false);
    }
    m.c.edi = m.c.edi & !0xffff | u32::from(m.r16(m.sp(0x18))?);
    m.c.edx = m.c.eax.wrapping_mul(3);
    m.c.edx =
        m.c.esi
            .wrapping_add(m.c.edx.wrapping_mul(2))
            .wrapping_add(0x22);
    loop {
        let first = m.r16(m.c.edx.wrapping_sub(2))?;
        m.cmp16(u32::from(first), m.c.edi);
        if m.zf() {
            let second = m.r16(m.c.edx)?;
            m.cmp16(u32::from(second), m.c.ecx);
            if m.zf() {
                return Ok(true);
            }
        }
        m.c.eax = m.dec(m.c.eax);
        m.c.edx = m.sub(m.c.edx, 6);
        m.test(m.c.eax);
        if m.less() {
            break;
        }
    }
    m.c.edi = m.r32(m.sp(0x10))?;
    Ok(false)
}

fn face_entry(m: &mut M, face: &Face) -> Step {
    m.frame(0x54)?;
    m.push(m.c.ebx)?;
    m.c.ebx = m.c.ebx & !0xffff | u32::from(m.r16(m.c.ebp.wrapping_add(0x10))?);
    m.push(m.c.esi)?;
    m.c.esi = m.arg(8)?;
    m.push(m.c.edi)?;
    m.c.edi = m.c.ecx;
    m.c.eax = 0x41_3690;
    m.w32(m.sp(0x10), m.c.edi)?;
    m.w32(m.sp(0x14), m.c.eax)?;
    face_vertices(m, face)
}

/// The contact is built: keep it when it is inside the face and deep enough.
fn face_built(m: &mut M, face: &Face) -> Step {
    let b = face.top == FACE_B.top;
    let (vector, bound) = if b { (0x30, 0x50) } else { (0x20, 0x40) };
    let arg1 = m.sp(vector);
    let arg2 = m.c.edi.wrapping_add(bound);
    m.at(if b { 0x0030_6380 } else { 0x0030_625c });
    let inside = within(
        m,
        if b { 0x306387 } else { 0x306263 },
        |c| &mut c.edx,
        arg1,
        arg2,
    )?;
    if inside {
        m.c.eax = u32::from(m.r16(m.sp(0x58))?);
        if b {
            m.fld((0x30639b, 0x144), m.sp(0x50))?;
            m.fmul(
                (0x30639f, 0x04c),
                m.sp(0x24).wrapping_add(m.c.eax.wrapping_mul(4)),
            )?;
            m.c.eax = m.sub(m.c.eax, 3);
            m.fchs((0x3063a6, 0x1e0))?;
            m.fsub(
                (0x3063a8, 0x064),
                m.c.edi
                    .wrapping_add(m.c.eax.wrapping_mul(4))
                    .wrapping_add(0x30),
            )?;
        } else {
            let arg0 = m.c.edi;
            depth_face_a(m, 0x306277, arg0)?;
        }
        let pc = if b { 0x3063ac } else { 0x306283 };
        m.fst((pc, 0x154), m.sp(0x54))?;
        m.fld((pc + 4, 0x145), m.c.ebp.wrapping_add(0x18))?;
        m.fsub((pc + 7, 0x025), 0x0041_36a0)?;
        m.fxch((pc + 13, 0x1c9))?;
        m.fcompp((pc + 15, 0x6d9))?;
        m.status(1);
        if m.zf() {
            m.c.eax = m.sp(0x18);
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x24);
            m.push(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.c.ecx = m.c.edi;
            return m.call(0x0030_5f60, face.resumes[1]);
        }
    }
    face_next(m, face)
}

fn face_next(m: &mut M, face: &Face) -> Step {
    if next_mask(m)? {
        return face_vertices(m, face);
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x14)
}

fn face_step(m: &mut M, face: &Face, pc: u32) -> Step {
    if pc == face.top {
        face_entry(m, face)
    } else if pc == face.resumes[0] {
        face_built(m, face)
    } else {
        face_next(m, face)
    }
}

/// `0x3061c0(this, manifold, ids (two words), mask, tolerance)`.
pub(super) fn add_face_a(m: &mut M, pc: u32) -> Step {
    face_step(m, &FACE_A, pc)
}

/// `0x3062e0(this, manifold, ids (two words), mask, tolerance)`.
pub(super) fn add_face_b(m: &mut M, pc: u32) -> Step {
    face_step(m, &FACE_B, pc)
}

// ---- 0x3072f0: refresh every point ----

const REFRESH: u32 = 0x0030_72f0;
const BUILT_A: u32 = 0x0030_733d;
const GREW_A: u32 = 0x0030_7395;
const POINT_A: u32 = 0x0030_73b7;
const BUILT_B: u32 = 0x0030_73d2;
const GREW_B: u32 = 0x0030_7437;
const POINT_B: u32 = 0x0030_7459;
const BUILT_EDGE: u32 = 0x0030_74a0;
const GREW_EDGE: u32 = 0x0030_74c1;
const POINT_EDGE: u32 = 0x0030_74e6;
const RELEASED: u32 = 0x0030_7504;
const REMOVED: u32 = 0x0030_7517;
pub(super) const REFRESH_RESUMES: &[u32] = &[
    BUILT_A, GREW_A, POINT_A, BUILT_B, GREW_B, POINT_B, BUILT_EDGE, GREW_EDGE, POINT_EDGE,
    RELEASED, REMOVED,
];

fn refresh_leave(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(4)
}

/// Rebuild contact `edi`'s data by its kind.
fn refresh_point(m: &mut M) -> Step {
    m.c.eax = m.c.eax & !0xffff | u32::from(m.r16(m.c.edi)?);
    m.c.ecx = m.c.eax & 0xffff;
    m.cmp(m.c.ecx, 2);
    if !m.greater() {
        m.push(m.c.edi)?;
        m.c.ecx = m.sp(0x24);
        m.push(m.c.ecx)?;
        m.c.ecx = m.c.esi;
        return m.call(0x0030_5bf0, BUILT_A);
    }
    m.cmp(m.c.ecx, 5);
    if !m.greater() {
        m.push(m.c.edi)?;
        m.c.eax = m.sp(0x64);
        m.push(m.c.eax)?;
        m.c.ecx = m.c.esi;
        return m.call(0x0030_5d40, BUILT_B);
    }
    m.c.edx = m.c.edx & !0xffff | u32::from(m.r16(m.c.edi.wrapping_add(2))?);
    m.w16(m.sp(0xd8), m.c.eax)?;
    m.c.eax = m.sp(0xa0);
    m.push(m.c.eax)?;
    m.c.ecx = m.sp(0x23);
    m.push(m.c.ecx)?;
    m.c.ecx = m.c.esi;
    m.w16(m.sp(0xe2), m.c.edx)?;
    m.call(0x0030_6f80, BUILT_EDGE)
}

/// Step past a kept point.
fn refresh_advance(m: &mut M) -> Step {
    m.c.edx = m.r32(m.sp(0x14))?;
    m.c.eax = m.r32(m.sp(0x18))?;
    m.c.ebx = m.arg(8)?;
    m.c.edx = m.inc(m.c.edx);
    m.c.edi = m.add(m.c.edi, 6);
    m.c.eax = m.add(m.c.eax, 6);
    m.w32(m.sp(0x14), m.c.edx)?;
    m.w32(m.sp(0x18), m.c.eax)?;
    refresh_check(m)
}

fn refresh_check(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.sp(0x14))?;
    let count = m.r32(m.c.ebx.wrapping_add(0x54))?;
    m.cmp(m.c.ecx, count);
    if m.less() {
        refresh_point(m)
    } else {
        refresh_leave(m)
    }
}

/// The point no longer holds: release its id and remove it.
fn refresh_drop(m: &mut M) -> Step {
    let kind = m.r16(m.c.edi)?;
    m.cmp16(u32::from(kind), 5);
    if !m.above() {
        let found = m.r32(m.c.ebx.wrapping_add(0x50))?;
        let found = m.dec(found);
        m.w32(m.c.ebx.wrapping_add(0x50), found)?;
    }
    m.c.eax = m.r32(m.sp(0x18))?;
    m.c.eax = u32::from(m.r16(m.c.eax)?);
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0xc))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.call_virtual(8, RELEASED)
}

/// Take the manifold's next contact slot: `eax` its address.
fn next_slot(m: &mut M) -> Fault {
    m.c.ecx = m.r32(m.c.ebx.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.ebx)?;
    m.c.eax = m.c.ecx.wrapping_mul(3);
    m.c.eax = m.shl(m.c.eax, 4);
    m.c.eax = m.add(m.c.eax, m.c.edx);
    Ok(())
}

fn refresh_write_a(m: &mut M) -> Step {
    next_slot(m)?;
    m.c.edx = m.sp(0x20);
    m.push(m.c.edx)?;
    m.c.ecx = m.inc(m.c.ecx);
    m.push(m.c.edi)?;
    m.w32(m.c.ebx.wrapping_add(4), m.c.ecx)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.c.esi;
    m.call(0x0030_5ca0, POINT_A)
}

fn refresh_write_b(m: &mut M) -> Step {
    next_slot(m)?;
    m.c.ecx = m.inc(m.c.ecx);
    m.w32(m.c.ebx.wrapping_add(4), m.c.ecx)?;
    m.c.ecx = m.sp(0x60);
    m.push(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.c.esi;
    m.call(0x0030_5e10, POINT_B)
}

fn refresh_write_edge(m: &mut M) -> Step {
    next_slot(m)?;
    m.c.ecx = m.inc(m.c.ecx);
    m.w32(m.c.ebx.wrapping_add(4), m.c.ecx)?;
    m.c.ecx = m.sp(0xa0);
    m.push(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.c.esi;
    m.call(0x0030_5eb0, POINT_EDGE)
}

/// `0x3072f0(this, manifold)`.
pub(super) fn refresh(m: &mut M, pc: u32) -> Step {
    match pc {
        REFRESH => {
            m.frame(0xd4)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.arg(8)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x54))?;
            m.test(m.c.eax);
            let empty = !m.greater();
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.w32(m.sp(0x14), 0)?;
            if empty {
                return refresh_leave(m);
            }
            m.c.eax = m.c.ebx.wrapping_add(0x24);
            m.w32(m.sp(0x18), m.c.eax)?;
            m.c.edi = m.c.ebx.wrapping_add(0x20);
            refresh_point(m)
        }
        BUILT_A => {
            let arg1 = m.sp(0x20);
            let arg2 = m.c.esi.wrapping_add(0x40);
            m.at(0x0030_7349);
            if !within(m, 0x307350, |c| &mut c.edx, arg1, arg2)? {
                return refresh_drop(m);
            }
            m.c.eax = u32::from(m.r16(m.sp(0x58))?);
            let arg0 = m.c.esi;
            depth_face_a(m, 0x307368, arg0)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.ebx = m.r32(m.c.eax)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(4))?;
            m.fstp((0x30737f, 0x15c), m.sp(0x54))?;
            m.c.ecx = m.and(m.c.ecx, 0x7fff_ffff);
            m.cmp(m.c.eax, m.c.ecx);
            if m.zf() {
                return grow(m, GREW_A);
            }
            refresh_write_a(m)
        }
        GREW_A => {
            m.c.esp = m.add(m.c.esp, 8);
            refresh_write_a(m)
        }
        BUILT_B => {
            let arg1 = m.sp(0x70);
            let arg2 = m.c.esi.wrapping_add(0x50);
            m.at(0x0030_73de);
            if !within(m, 0x3073e5, |c| &mut c.ecx, arg1, arg2)? {
                return refresh_drop(m);
            }
            m.c.eax = u32::from(m.r16(m.sp(0x98))?);
            m.fld((0x307400, 0x184), m.sp(0x90))?;
            m.fmul(
                (0x307407, 0x04c),
                m.sp(0x64).wrapping_add(m.c.eax.wrapping_mul(4)),
            )?;
            m.c.edx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.ebx = m.r32(m.c.edx)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(4))?;
            m.c.eax = m.sub(m.c.eax, 3);
            m.fchs((0x307416, 0x1e0))?;
            m.fsub(
                (0x307418, 0x064),
                m.c.esi
                    .wrapping_add(m.c.eax.wrapping_mul(4))
                    .wrapping_add(0x30),
            )?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
            m.cmp(m.c.ecx, m.c.eax);
            let full = m.zf();
            m.fstp((0x307426, 0x19c), m.sp(0x94))?;
            if full {
                return grow(m, GREW_B);
            }
            refresh_write_b(m)
        }
        GREW_B => {
            m.c.esp = m.add(m.c.esp, 8);
            refresh_write_b(m)
        }
        POINT_A | POINT_B | POINT_EDGE => refresh_advance(m),
        BUILT_EDGE => {
            let made = m.r8(m.c.eax)?;
            m.cmp8(u32::from(made), 0);
            if m.zf() {
                return refresh_drop(m);
            }
            m.c.edx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.ebx = m.r32(m.c.edx)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(4))?;
            m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
            m.cmp(m.c.ecx, m.c.eax);
            if m.zf() {
                return grow(m, GREW_EDGE);
            }
            refresh_write_edge(m)
        }
        GREW_EDGE => {
            m.c.esp = m.add(m.c.esp, 8);
            refresh_write_edge(m)
        }
        RELEASED => {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.esi)?;
            m.c.eax = m.r32(m.sp(0x14))?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.ebx;
            m.call(REMOVE_POINT, REMOVED)
        }
        _ => refresh_check(m),
    }
}

// ---- 0x307530: drop points whose normal disagrees ----

const CONSISTENCY: u32 = 0x0030_7530;
const NORMAL_TURNED: u32 = 0x0030_754f;
const DROPPED: u32 = 0x0030_7626;
const TAKEN_OUT: u32 = 0x0030_7639;
const NORMAL_STORED: u32 = 0x0030_768e;
pub(super) const CONSISTENCY_RESUMES: &[u32] = &[NORMAL_TURNED, DROPPED, TAKEN_OUT, NORMAL_STORED];

fn consistency_point(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.eax = m.r32(m.c.edx)?;
    m.at(0x0030_7587);
    m.load(0, m.c.eax.wrapping_add(m.c.ebx).wrapping_add(0x10))?;
    m.mulps_m(0x30758c, 0, m.sp(0x20))?;
    m.spread(1, 0, 0x55);
    m.mov(2, 0);
    m.addss(0x30759b, 1, 0)?;
    m.shuf(2, 0, 0xaa);
    m.c.ecx = m.sp(0x1c);
    m.addss(0x3075a7, 2, 1)?;
    m.store_ss(m.c.ecx, 2)?;
    m.fld((0x3075af, 0x144), m.sp(0x1c))?;
    m.fcom((0x3075b3, 0x01d), 0x0041_35b8, 1)?;
    m.status(5);
    if !m.pf() {
        // Move the last contact over this one and release its id.
        m.c.edx = m.r32(m.c.esi.wrapping_add(0x10))?;
        m.c.eax = m.r32(m.c.edx)?;
        m.c.edx = m.r32(m.c.eax)?;
        m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
        m.c.eax = m.c.eax.wrapping_mul(3);
        m.c.eax = m.shl(m.c.eax, 4);
        let last = m.c.eax.wrapping_add(m.c.edx).wrapping_sub(0x30);
        m.at(0x0030_75d4);
        m.load(0, last)?;
        m.c.ecx = last;
        m.c.eax = m.c.ebx.wrapping_add(m.c.edx);
        m.at(0x0030_75e0);
        m.store(m.c.eax, 0)?;
        m.at(0x0030_75e3);
        m.load(0, m.c.ecx.wrapping_add(0x10))?;
        m.store(m.c.eax.wrapping_add(0x10), 0)?;
        m.c.edx = m.c.edx & !0xffff | u32::from(m.r16(m.c.ecx.wrapping_add(0x20))?);
        m.w16(m.c.eax.wrapping_add(0x20), m.c.edx)?;
        m.c.edx = m.c.eax.wrapping_add(0x22);
        m.c.ecx = m.sub(m.c.ecx, m.c.eax);
        m.c.edi = 0xe;
        loop {
            let byte = m.r8(m.c.ecx.wrapping_add(m.c.edx))?;
            m.c.eax = m.c.eax & !0xff | u32::from(byte);
            m.w8(m.c.edx, m.c.eax)?;
            m.c.edx = m.inc(m.c.edx);
            m.c.edi = m.dec(m.c.edi);
            if m.zf() {
                break;
            }
        }
        m.c.eax = m.r32(m.sp(0x18))?;
        let kind = m.r16(m.c.eax.wrapping_sub(4))?;
        m.cmp16(u32::from(kind), 5);
        m.c.edi = m.arg(8)?;
        if !m.above() {
            let found = m.r32(m.c.edi.wrapping_add(0x50))?;
            let found = m.dec(found);
            m.w32(m.c.edi.wrapping_add(0x50), found)?;
        }
        m.c.eax = u32::from(m.r16(m.c.eax)?);
        m.c.ecx = m.r32(m.c.esi.wrapping_add(0xc))?;
        m.c.edx = m.r32(m.c.ecx)?;
        m.push(m.c.eax)?;
        return m.call_virtual(8, DROPPED);
    }
    m.c.edx = m.r32(m.sp(0x14))?;
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.c.edx = m.inc(m.c.edx);
    m.c.ecx = m.add(m.c.ecx, 6);
    m.w32(m.sp(0x14), m.c.edx)?;
    m.w32(m.sp(0x18), m.c.ecx)?;
    m.c.ebx = m.add(m.c.ebx, 0x30);
    consistency_check(m)
}

fn consistency_check(m: &mut M) -> Step {
    m.c.edx = m.r32(m.sp(0x14))?;
    let count = m.r32(m.c.edi.wrapping_add(0x54))?;
    m.cmp(m.c.edx, count);
    if m.less() {
        consistency_point(m)
    } else {
        consistency_end(m)
    }
}

fn consistency_end(m: &mut M) -> Step {
    let count = m.r32(m.c.edi.wrapping_add(0x54))?;
    m.cmp(count, 2);
    if m.less() {
        m.w8(m.c.edi.wrapping_add(0x59), 0)?;
        return consistency_leave(m);
    }
    m.push(m.c.edi)?;
    m.c.esi = m.add(m.c.esi, 0x70);
    m.push(m.c.esi)?;
    m.c.ecx = m.c.edi.wrapping_add(0x10);
    m.call(0x002d_a730, NORMAL_STORED)
}

fn consistency_leave(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(4)
}

/// `0x307530(this, manifold)`.
pub(super) fn check_consistency(m: &mut M, pc: u32) -> Step {
    match pc {
        CONSISTENCY => {
            m.frame(0x24)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.arg(8)?;
            m.c.esi = m.c.ecx;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x14))?;
            m.push(m.c.edi)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x28);
            m.call(0x002d_a6e0, NORMAL_TURNED)
        }
        NORMAL_TURNED => {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x54))?;
            m.c.ebx = m.r32(m.c.edx.wrapping_add(4))?;
            m.c.ebx = m.sub(m.c.ebx, m.c.eax);
            m.test(m.c.eax);
            let empty = !m.greater();
            m.w32(m.sp(0x14), 0)?;
            if empty {
                return consistency_end(m);
            }
            m.c.ebx = m.c.ebx.wrapping_mul(3);
            m.c.eax = m.c.edi.wrapping_add(0x24);
            m.c.ebx = m.shl(m.c.ebx, 4);
            m.w32(m.sp(0x18), m.c.eax)?;
            consistency_point(m)
        }
        DROPPED => {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.esi)?;
            m.c.eax = m.r32(m.sp(0x14))?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.edi;
            m.call(REMOVE_POINT, TAKEN_OUT)
        }
        TAKEN_OUT => {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(4))?;
            m.c.edi = m.arg(8)?;
            m.c.ecx = m.dec(m.c.ecx);
            m.w32(m.c.eax.wrapping_add(4), m.c.ecx)?;
            consistency_check(m)
        }
        _ => {
            m.w8(m.c.edi.wrapping_add(0x59), 1)?;
            consistency_leave(m)
        }
    }
}

// ---- 0x3076a0 / 0x307720: grow along an edge ----

const HELPER: u32 = 0x0030_76a0;
const SOUGHT: u32 = 0x0030_76c1;
const TESTED: u32 = 0x0030_76e8;
const ADDED: u32 = 0x0030_770f;
pub(super) const HELPER_RESUMES: &[u32] = &[SOUGHT, TESTED, ADDED];

fn helper_leave(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0xc)
}

/// `0x3076a0(this, manifold, ids, tolerance)`.
pub(super) fn add_edge_helper(m: &mut M, pc: u32) -> Step {
    match pc {
        HELPER => {
            m.frame(0x44)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.arg(8)?;
            m.push(m.c.esi)?;
            m.c.esi = m.arg(0xc)?;
            m.push(m.c.edi)?;
            m.push(m.c.esi)?;
            m.c.eax = m.sp(0x13);
            m.c.edi = m.c.ecx;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.ebx;
            m.call(0x0030_58b0, SOUGHT)
        }
        SOUGHT => {
            let held = m.r8(m.c.eax)?;
            m.cmp8(u32::from(held), 0);
            if !m.zf() {
                return helper_leave(m);
            }
            m.c.ecx = m.c.ecx & !0xffff | u32::from(m.r16(m.c.esi)?);
            m.c.edx = m.c.edx & !0xffff | u32::from(m.r16(m.c.esi.wrapping_add(2))?);
            m.w16(m.sp(0x48), m.c.ecx)?;
            m.c.eax = m.sp(0x10);
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x13);
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.edi;
            m.w16(m.sp(0x52), m.c.edx)?;
            m.call(0x0030_6f80, TESTED)
        }
        TESTED => {
            let made = m.r8(m.c.eax)?;
            m.cmp8(u32::from(made), 0);
            if m.zf() {
                return helper_leave(m);
            }
            m.fld((0x3076ed, 0x145), m.c.ebp.wrapping_add(0x10))?;
            m.fmul((0x3076f0, 0x00d), 0x0045_dd6c)?;
            m.fcom((0x3076f6, 0x05c), m.sp(0x44), 1)?;
            m.status(0x41);
            if m.pf() {
                return helper_leave(m);
            }
            m.push(m.c.esi)?;
            m.c.edx = m.sp(0x14);
            m.push(m.c.edx)?;
            m.push(m.c.ebx)?;
            m.c.ecx = m.c.edi;
            m.call(0x0030_5f60, ADDED)
        }
        _ => helper_leave(m),
    }
}

const ON_EDGE: u32 = 0x0030_7720;
const BOTH: u32 = 0x0030_77a4;
const FIRST: u32 = 0x0030_77f0;
const SECOND: u32 = 0x0030_7814;
const THIRD: u32 = 0x0030_782a;
pub(super) const ON_EDGE_RESUMES: &[u32] = &[BOTH, FIRST, SECOND, THIRD];

/// Call the edge helper with the ids at `[esp+0x1c]`; `flip` toggles a bit of
/// one of them once the arguments are pushed.
fn try_ids(
    m: &mut M,
    this: fn(&mut runtime::CpuAbi) -> &mut u32,
    id: fn(&mut runtime::CpuAbi) -> &mut u32,
    resume: u32,
) -> Step {
    m.push(m.c.ebx)?;
    let ids = m.sp(0x1c);
    *id(m.c) = ids;
    m.push(ids)?;
    let manifold = *this(m.c);
    m.push(manifold)?;
    m.c.ecx = m.c.esi;
    m.call(HELPER, resume)
}

/// `xor word ptr [at],bits`.
fn xor16(m: &mut M, at: u32, bits: u32) -> Fault {
    let v = u32::from(m.r16(at)?) ^ (bits & 0xffff);
    m.test16(v);
    m.w16(at, v)
}

/// `0x307720(this, manifold, axis a, axis b, kind a, kind b, point a,
/// point b, tolerance)`.
pub(super) fn try_points_on_edge(m: &mut M, pc: u32) -> Step {
    match pc {
        ON_EDGE => {
            m.frame(0x34)?;
            m.c.eax = m.arg(0x1c)?;
            m.at(0x0030_772c);
            m.load(0, m.c.eax)?;
            m.c.eax = m.arg(0xc)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.ebx = m.arg(0x24)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.arg(0x20)?;
            m.store(m.sp(0x1c), 0)?;
            m.at(0x0030_7741);
            m.load(0, m.c.ecx)?;
            m.c.ecx = m.arg(0x10)?;
            m.c.edx = 0x3f80_0000;
            m.w32(m.sp(0x1c).wrapping_add(m.c.eax.wrapping_mul(4)), m.c.edx)?;
            m.store(m.sp(0x2c), 0)?;
            m.load(0, m.sp(0x1c))?;
            m.w32(m.sp(0x2c).wrapping_add(m.c.ecx.wrapping_mul(4)), m.c.edx)?;
            m.c.edx = m.movmskps(0);
            m.load(0, m.sp(0x2c))?;
            m.c.edx = m.and(m.c.edx, 7);
            m.c.edx = m.add(m.c.edx, 0x400);
            m.c.edx = m.shl(m.c.edx, 4);
            m.c.edx = m.add(m.c.edx, m.c.eax);
            m.c.eax = m.movmskps(0);
            m.c.eax = m.c.eax & !0xff | !m.c.eax & 0xff;
            m.push(m.c.edi)?;
            m.push(m.c.ebx)?;
            m.w16(m.sp(0x1c), m.c.edx)?;
            m.c.edx = m.arg(8)?;
            m.w16(m.sp(0x20), 0)?;
            m.c.eax = m.and(m.c.eax, 7);
            m.c.eax = m.shl(m.c.eax, 4);
            m.c.eax = m.add(m.c.eax, m.c.ecx);
            m.c.ecx = m.sp(0x1c);
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.ecx = m.c.esi;
            m.w16(m.sp(0x26), m.c.eax)?;
            m.call(HELPER, BOTH)
        }
        BOTH => {
            m.c.eax = m.arg(0x14)?;
            m.test(m.c.eax);
            if !m.zf() {
                m.c.ecx = m.xor(m.c.ecx, m.c.ecx);
                m.cmp(m.c.eax, 1);
                m.c.ecx = u32::from(!m.zf());
                m.c.ecx = m.inc(m.c.ecx);
                m.c.eax = m.c.ecx;
            }
            m.c.ecx = m.c.eax.wrapping_add(4);
            m.c.eax = m.arg(0x18)?;
            m.c.edi = 1;
            m.c.edi = m.shl(m.c.edi, m.c.ecx);
            m.test(m.c.eax);
            if m.zf() {
                m.w32(m.sp(0x14), m.c.eax)?;
            } else {
                m.c.edx = m.xor(m.c.edx, m.c.edx);
                m.cmp(m.c.eax, 1);
                m.c.edx = u32::from(!m.zf());
                m.c.edx = m.inc(m.c.edx);
                m.w32(m.sp(0x14), m.c.edx)?;
            }
            m.c.ecx = m.arg(8)?;
            let arg0 = m.sp(0x18);
            let arg1 = m.c.edi;
            xor16(m, arg0, arg1)?;
            try_ids(m, |c| &mut c.ecx, |c| &mut c.eax, FIRST)
        }
        FIRST => {
            m.c.ecx = m.r32(m.sp(0x14))?;
            m.c.ecx = m.add(m.c.ecx, 4);
            m.push(m.c.ebx)?;
            m.c.edx = 1;
            m.c.edx = m.shl(m.c.edx, m.c.ecx);
            m.c.ecx = m.arg(8)?;
            m.c.eax = m.sp(0x1c);
            m.push(m.c.eax)?;
            let arg0 = m.sp(0x22);
            let arg1 = m.c.edx;
            xor16(m, arg0, arg1)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.esi;
            m.call(HELPER, SECOND)
        }
        SECOND => {
            m.c.eax = m.arg(8)?;
            let arg0 = m.sp(0x18);
            let arg1 = m.c.edi;
            xor16(m, arg0, arg1)?;
            try_ids(m, |c| &mut c.eax, |c| &mut c.edx, THIRD)
        }
        _ => {
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.c.ebx = m.pop()?;
            m.leave(0x20)
        }
    }
}
