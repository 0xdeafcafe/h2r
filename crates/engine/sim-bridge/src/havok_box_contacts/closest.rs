//! Finding the closest feature pair and building the manifold from it:
//! `0x307c40` and its callers `0x307f90`, `0x3080a0` and `0x307840`.

use super::cpu::*;

// ---- 0x307c40: the deepest of the fifteen axes ----

const CLOSEST: u32 = 0x0030_7c40;
const FACE_A: u32 = 0x0030_7d19;
const FACE_B: u32 = 0x0030_7dda;
const EDGES: u32 = 0x0030_7eaa;
const EDGE_TESTED: u32 = 0x0030_7f49;
pub(super) const CLOSEST_RESUMES: &[u32] = &[FACE_A, FACE_B, EDGES, EDGE_TESTED];

fn closest_leave(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0xc)
}

/// The contact is valid: `eax = 2`.
fn closest_found(m: &mut M) -> Step {
    m.c.eax = 2;
    closest_leave(m)
}

/// The feature is in the manifold already: `eax = 1`.
fn closest_known(m: &mut M) -> Step {
    m.c.eax = 1;
    closest_leave(m)
}

/// Pick the axis of greatest separation and build its feature.
fn closest_axis(m: &mut M) -> Step {
    let base = m.c.ecx;
    m.fld((0x307c60, 0x181), base.wrapping_add(0xd0))?;
    m.c.edi = m.xor(m.c.edi, m.c.edi);
    m.c.edx = 3;
    m.c.ecx = m.add(m.c.ecx, 0xd8);
    loop {
        // Seven axes a pass, each the previous maximum's successor.
        for (k, (cmp, drop, load)) in [
            (0x307c73, 0x307c7d, 0x307c82),
            (0x307c85, 0x307c8e, 0x307c93),
            (0x307c95, 0x307c9f, 0x307ca3),
            (0x307ca6, 0x307cb0, 0x307cb5),
            (0x307cb8, 0x307cc2, 0x307cc7),
            (0x307cca, 0x307cd4, 0x307cd9),
            (0x307cdc, 0x307ce6, 0x307ceb),
        ]
        .into_iter()
        .enumerate()
        {
            let k = k as u32;
            let at = m.c.ecx.wrapping_add(4 * k).wrapping_sub(4);
            m.fcom((cmp, if k == 1 { 0x011 } else { 0x051 }), at, 0)?;
            m.status(5);
            if !m.pf() {
                m.fdrop((drop, 0x5d8))?;
                m.c.edi = m.c.edx.wrapping_add(k).wrapping_sub(2);
                m.fld((load, if k == 1 { 0x101 } else { 0x141 }), at)?;
            }
        }
        m.c.edx = m.add(m.c.edx, 7);
        m.c.eax = m.c.edx.wrapping_sub(2);
        m.c.ecx = m.add(m.c.ecx, 0x1c);
        m.cmp(m.c.eax, 0xf);
        if !m.less() {
            break;
        }
    }
    m.cmp(m.c.edi, 2);
    m.fdrop((0x307d03, 0x5d8))?;
    if m.greater() {
        m.cmp(m.c.edi, 5);
        if m.greater() {
            return cross_axis(m);
        }
        m.c.ecx = m.c.edi.wrapping_sub(3);
        m.push(m.c.ecx)?;
        m.c.ecx = m.r32(m.sp(0x1c))?;
        m.push(m.c.esi)?;
        m.w16(m.c.ebx, m.c.edi)?;
        return m.call(0x0030_6d00, FACE_B);
    }
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.push(m.c.edi)?;
    m.push(m.c.esi)?;
    m.w16(m.c.ebx, m.c.edi)?;
    m.call(0x0030_6b90, FACE_A)
}

/// The edge pair of a cross axis.
fn cross_axis(m: &mut M) -> Step {
    let row = m.c.edi.wrapping_mul(4);
    m.c.eax = m.c.eax & !0xffff | u32::from(m.r16(row.wrapping_add(0x41_35a8))?);
    m.w16(m.c.esi.wrapping_add(0x38), m.c.eax)?;
    m.c.ecx = m.c.ecx & !0xffff | u32::from(m.r16(row.wrapping_add(0x41_35cc))?);
    m.w16(m.c.esi.wrapping_add(0x3a), m.c.ecx)?;
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.push(m.c.esi)?;
    m.call(0x0030_6e70, EDGES)
}

/// The id of the deepest vertex under the face, `[ebx+2]`: the signs of the
/// vector at `[esi+vector]` and of the packed depth word, into `eax`/`scratch`;
/// `held` is the register retail leaves the depth word in.
fn face_id(
    m: &mut M,
    vector: u32,
    held: fn(&mut runtime::CpuAbi) -> &mut u32,
    scratch: fn(&mut runtime::CpuAbi) -> &mut u32,
    keep: u32,
) -> Fault {
    let depth = m.r32(m.c.esi.wrapping_add(0x30))?;
    *held(m.c) = depth;
    m.load(0, m.c.esi.wrapping_add(vector))?;
    let sign = m.shr(depth, 0x14);
    m.c.eax = m.movmskps(0);
    m.c.eax = m.and(m.c.eax, 7);
    let sign = m.and(sign, 0x800);
    *scratch(m.c) = sign;
    m.c.eax = m.shl(m.c.eax, 4);
    m.c.eax = m.or(m.c.eax, sign);
    m.w32(m.sp(keep), depth)
}

/// Whether the manifold holds the face id at `[ebx]`; `eax` its second word.
fn face_known(m: &mut M) -> Fault<bool> {
    let manifold = m.c.edx;
    m.w16(m.c.ebx.wrapping_add(2), m.c.eax)?;
    m.c.ecx = m.r32(manifold.wrapping_add(0x54))?;
    m.c.ecx = m.dec(m.c.ecx);
    if m.c.ecx >> 31 != 0 {
        return Ok(false);
    }
    m.c.ebx = m.c.ebx & !0xffff | u32::from(m.r16(m.c.ebx)?);
    m.w16(m.sp(0x1c), m.c.ebx)?;
    m.c.ebx = m.c.ecx.wrapping_mul(3);
    m.c.edx =
        m.c.edx
            .wrapping_add(m.c.ebx.wrapping_mul(2))
            .wrapping_add(0x22);
    m.c.ebx = m.r32(m.sp(0x1c))?;
    loop {
        let first = m.r16(m.c.edx.wrapping_sub(2))?;
        m.cmp16(u32::from(first), m.c.ebx);
        if m.zf() {
            let second = m.r16(m.c.edx)?;
            m.cmp16(u32::from(second), m.c.eax);
            if m.zf() {
                return Ok(true);
            }
        }
        m.c.ecx = m.dec(m.c.ecx);
        m.c.edx = m.sub(m.c.edx, 6);
        m.test(m.c.ecx);
        if m.less() {
            break;
        }
    }
    m.c.ebx = m.arg(0xc)?;
    Ok(false)
}

/// Whether the face contact at `[esi+vector]` is inside the face.
fn inside_face(
    m: &mut M,
    pc: u32,
    mask: fn(&mut runtime::CpuAbi) -> &mut u32,
    vector: u32,
    bound: u32,
) -> Fault<bool> {
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.load(1, MAGNITUDE)?;
    m.load(2, m.c.esi.wrapping_add(vector))?;
    m.load(0, m.c.ecx.wrapping_add(bound))?;
    m.andps(2, m.x(1));
    m.cmpltps(pc, 2, 0)?;
    let bits = m.movmskps(2);
    let lanes = m.and(bits, 7);
    *mask(m.c) = lanes;
    m.cmp8(lanes, 7);
    Ok(m.zf())
}

/// This axis failed: exclude it and try the next best.
fn retry(m: &mut M) -> Step {
    m.c.eax = m.r32(m.sp(0x20))?;
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.c.eax = m.dec(m.c.eax);
    m.test(m.c.eax);
    m.w32(
        m.c.ecx
            .wrapping_add(m.c.edi.wrapping_mul(4))
            .wrapping_add(0xd0),
        0xff7f_ffff,
    )?;
    m.w32(m.sp(0x20), m.c.eax)?;
    if m.greater() {
        return closest_axis(m);
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.eax = m.xor(m.c.eax, m.c.eax);
    m.c.ebx = m.pop()?;
    m.leave(0xc)
}

/// The edge-edge id and point, once the separating normal exists.
fn edge_pair(m: &mut M) -> Step {
    m.c.eax = u32::from(m.r16(m.c.esi.wrapping_add(0x3a))?);
    m.c.ecx = u32::from(m.r16(m.c.esi.wrapping_add(0x38))?);
    m.at(0x0030_7eb2);
    m.load(0, m.c.esi)?;
    m.store(m.sp(0x30), 0)?;
    m.load(0, m.c.esi.wrapping_add(0x10))?;
    m.c.edx = 0x3f80_0000;
    m.w32(m.sp(0x30).wrapping_add(m.c.ecx.wrapping_mul(4)), m.c.edx)?;
    m.store(m.sp(0x40), 0)?;
    m.load(0, m.sp(0x30))?;
    m.w32(m.sp(0x40).wrapping_add(m.c.eax.wrapping_mul(4)), m.c.edx)?;
    m.c.edx = m.movmskps(0);
    m.load(0, m.sp(0x40))?;
    m.c.edx = m.and(m.c.edx, 7);
    m.c.edx = m.add(m.c.edx, 0x400);
    m.c.edx = m.shl(m.c.edx, 4);
    m.c.ecx = m.add(m.c.ecx, m.c.edx);
    m.c.edx = m.movmskps(0);
    m.c.edx = m.c.edx & !0xff | !m.c.edx & 0xff;
    m.w16(m.c.ebx, m.c.ecx)?;
    m.c.edx = m.and(m.c.edx, 7);
    m.c.edx = m.shl(m.c.edx, 4);
    m.c.edx = m.add(m.c.edx, m.c.eax);
    m.w16(m.c.ebx.wrapping_add(2), m.c.edx)?;
    m.w16(m.c.esi.wrapping_add(0x38), m.c.ecx)?;
    m.c.eax = m.c.eax & !0xffff | u32::from(m.r16(m.c.ebx.wrapping_add(2))?);
    m.c.ecx = m.arg(8)?;
    m.w16(m.c.esi.wrapping_add(0x3a), m.c.eax)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x54))?;
    m.c.eax = m.dec(m.c.eax);
    if m.c.eax >> 31 == 0 {
        m.c.edx = m.c.eax.wrapping_mul(3);
        m.c.ecx =
            m.c.ecx
                .wrapping_add(m.c.edx.wrapping_mul(2))
                .wrapping_add(0x22);
        loop {
            m.c.edx = m.c.edx & !0xffff | u32::from(m.r16(m.c.ebx)?);
            let first = m.r16(m.c.ecx.wrapping_sub(2))?;
            m.cmp16(u32::from(first), m.c.edx);
            if m.zf() {
                m.c.edx = m.c.edx & !0xffff | u32::from(m.r16(m.c.ecx)?);
                let second = m.r16(m.c.ebx.wrapping_add(2))?;
                m.cmp16(m.c.edx, u32::from(second));
                if m.zf() {
                    return closest_known(m);
                }
            }
            m.c.eax = m.dec(m.c.eax);
            m.c.ecx = m.sub(m.c.ecx, 6);
            m.test(m.c.eax);
            if m.less() {
                break;
            }
        }
    }
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.push(m.c.esi)?;
    m.c.eax = m.sp(0x30);
    m.push(m.c.eax)?;
    m.call(0x0030_6f80, EDGE_TESTED)
}

/// `0x307c40(this, manifold, ids, data)`: 0 when the boxes make no contact,
/// 1 for a contact already held, 2 for a new one.
pub(super) fn find_closest(m: &mut M, pc: u32) -> Step {
    match pc {
        CLOSEST => {
            m.frame(0x44)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.arg(0xc)?;
            m.push(m.c.esi)?;
            m.c.esi = m.arg(0x10)?;
            m.push(m.c.edi)?;
            m.w32(m.sp(0x18), m.c.ecx)?;
            m.w32(m.sp(0x20), 8)?;
            closest_axis(m)
        }
        FACE_A => {
            m.at(0x0030_7d1c);
            face_id(m, 0x10, |c| &mut c.ecx, |c| &mut c.edx, 0x24)?;
            m.c.edx = m.arg(8)?;
            if face_known(m)? {
                return closest_known(m);
            }
            m.at(0x0030_7d88);
            if !inside_face(m, 0x307d8f, |c| &mut c.eax, 0, 0x40)? {
                return retry(m);
            }
            m.c.eax = u32::from(m.r16(m.c.esi.wrapping_add(0x38))?);
            let i = m.c.eax.wrapping_mul(4);
            m.fld((0x307da5, 0x104), m.c.esi.wrapping_add(i))?;
            m.fmul((0x307da8, 0x04e), m.c.esi.wrapping_add(0x30))?;
            m.fsub(
                (0x307dab, 0x064),
                m.c.ecx.wrapping_add(i).wrapping_add(0x20),
            )?;
            m.fstp((0x307daf, 0x15e), m.c.esi.wrapping_add(0x34))?;
            closest_found(m)
        }
        FACE_B => {
            m.at(0x0030_7ddd);
            face_id(m, 0, |c| &mut c.edx, |c| &mut c.ecx, 0x28)?;
            m.c.edx = m.arg(8)?;
            if face_known(m)? {
                return closest_known(m);
            }
            m.at(0x0030_7e49);
            if !inside_face(m, 0x307e50, |c| &mut c.edx, 0x10, 0x50)? {
                return retry(m);
            }
            m.c.eax = u32::from(m.r16(m.c.esi.wrapping_add(0x38))?);
            m.fld(
                (0x307e67, 0x144),
                m.c.esi
                    .wrapping_add(m.c.eax.wrapping_mul(4))
                    .wrapping_add(4),
            )?;
            m.c.eax = m.sub(m.c.eax, 3);
            m.fmul((0x307e6e, 0x04e), m.c.esi.wrapping_add(0x30))?;
            m.fchs((0x307e71, 0x1e0))?;
            m.fsub(
                (0x307e73, 0x064),
                m.c.ecx
                    .wrapping_add(m.c.eax.wrapping_mul(4))
                    .wrapping_add(0x30),
            )?;
            m.c.eax = 2;
            m.fstp((0x307e7c, 0x15e), m.c.esi.wrapping_add(0x34))?;
            closest_leave(m)
        }
        EDGES => edge_pair(m),
        _ => {
            m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.sp(0x2c))?);
            m.test8(m.c.eax);
            if !m.zf() {
                return closest_found(m);
            }
            retry(m)
        }
    }
}

// ---- 0x307f90: the single closest point ----

const POINT: u32 = 0x0030_7f90;
const CLEARED: u32 = 0x0030_7fae;
const PREPARED: u32 = 0x0030_7fba;
const INTERSECTED: u32 = 0x0030_7fc4;
const FOUND: u32 = 0x0030_7fe5;
const FROM_A: u32 = 0x0030_8013;
const FROM_B: u32 = 0x0030_8024;
const FROM_EDGE: u32 = 0x0030_802b;
pub(super) const POINT_RESUMES: &[u32] = &[
    CLEARED,
    PREPARED,
    INTERSECTED,
    FOUND,
    FROM_A,
    FROM_B,
    FROM_EDGE,
];

fn point_none(m: &mut M) -> Step {
    m.c.eax = m.arg(8)?;
    m.c.ecx = m.c.ecx & !0xff;
    m.xor(0, 0);
    m.c.esi = m.pop()?;
    m.w8(m.c.eax, m.c.ecx)?;
    m.c.ebx = m.pop()?;
    m.leave(8)
}

/// Copy the point, normal and depth out, moving face points onto the surface.
fn point_out(m: &mut M) -> Step {
    let kind = m.r16(m.sp(0x14))?;
    m.cmp16(u32::from(kind), 2);
    m.load(1, m.sp(0x30))?;
    if m.above() {
        m.fld((0x308038, 0x144), m.sp(0x2c))?;
        m.fchs((0x30803c, 0x1e0))?;
        m.fstp((0x30803e, 0x15c), m.sp(0x14))?;
        m.load_ss(0, m.sp(0x14))?;
        m.spread(2, 0, 0);
        m.load(0, m.sp(0x20))?;
        m.mulps(0x308054, 2, 1)?;
        m.addps(0x308057, 0, 2)?;
        m.store(m.sp(0x20), 0)?;
    } else {
        m.load(0, m.sp(0x20))?;
    }
    m.c.eax = m.arg(0xc)?;
    m.c.ecx = m.r32(m.sp(0x2c))?;
    m.at(0x0030_806d);
    m.store(m.c.eax.wrapping_add(0x10), 1)?;
    m.store(m.c.eax, 0)?;
    m.w32(m.c.eax.wrapping_add(0xc), m.c.ecx)?;
    point_answer(m)
}

/// `*out = bl`.
fn point_answer(m: &mut M) -> Step {
    m.c.eax = m.arg(8)?;
    m.w8(m.c.eax, m.c.ebx)?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(8)
}

/// `0x307f90(this, out, contact)`.
pub(super) fn closest_point(m: &mut M, pc: u32) -> Step {
    match pc {
        POINT => {
            m.frame(0xe8)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.sp(0x90);
            m.c.ebx = m.xor(m.c.ebx, m.c.ebx);
            m.call(0x0030_81b0, CLEARED)
        }
        CLEARED => {
            m.c.ecx = m.c.esi;
            m.w16(m.sp(0x18), m.c.ebx)?;
            m.call(0x0030_6400, PREPARED)
        }
        PREPARED => {
            m.c.eax = m.sp(0x1f);
            m.push(m.c.eax)?;
            m.call(0x0030_6580, INTERSECTED)
        }
        INTERSECTED => {
            let hit = m.r8(m.c.eax)?;
            m.cmp8(u32::from(hit), m.c.ebx);
            if m.zf() {
                return point_answer(m);
            }
            m.c.ecx = m.sp(0x50);
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0x18);
            m.push(m.c.edx)?;
            m.c.eax = m.sp(0x98);
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(0x0030_7c40, FOUND)
        }
        FOUND => {
            m.cmp(m.c.eax, 2);
            if !m.zf() {
                return point_none(m);
            }
            m.c.eax = u32::from(m.r16(m.sp(0x88))?);
            m.cmp(m.c.eax, 2);
            m.c.ecx = m.sp(0x50);
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0x18);
            m.c.ebx = m.c.ebx & !0xff | 1;
            m.c.ecx = m.c.esi;
            m.push(m.c.edx)?;
            if !m.greater() {
                m.c.eax = m.sp(0x28);
                m.push(m.c.eax)?;
                return m.call(0x0030_5ca0, FROM_A);
            }
            m.cmp(m.c.eax, 5);
            m.c.eax = m.sp(0x28);
            m.push(m.c.eax)?;
            if m.greater() {
                m.call(0x0030_5eb0, FROM_EDGE)
            } else {
                m.call(0x0030_5e10, FROM_B)
            }
        }
        _ => point_out(m),
    }
}

// ---- 0x3080a0: the manifold update ----

const UPDATE: u32 = 0x0030_80a0;
const WORKED: u32 = 0x0030_80b3;
const REFRESHED: u32 = 0x0030_80bc;
const CONSULTED: u32 = 0x0030_80c9;
const TOUCHING: u32 = 0x0030_80e8;
const LOCATED: u32 = 0x0030_810a;
const NORMAL: u32 = 0x0030_8135;
const CHECKED: u32 = 0x0030_8144;
const ADDED: u32 = 0x0030_815b;
const GROWN: u32 = 0x0030_8177;
pub(super) const UPDATE_RESUMES: &[u32] = &[
    WORKED, REFRESHED, CONSULTED, TOUCHING, LOCATED, NORMAL, CHECKED, ADDED, GROWN,
];

fn update_leave(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(4)
}

/// Add the new point to the manifold.
fn update_add(m: &mut M) -> Step {
    m.cmp(m.c.ebx, 2);
    if !m.zf() {
        return update_leave(m);
    }
    m.c.ecx = m.sp(0x18);
    m.push(m.c.ecx)?;
    m.c.edx = m.sp(0x24);
    m.push(m.c.edx)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi;
    m.call(0x0030_5f60, ADDED)
}

/// `0x3080a0(this, manifold)`.
pub(super) fn update(m: &mut M, pc: u32) -> Step {
    match pc {
        UPDATE => {
            m.frame(0x54)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.call(0x0030_6400, WORKED)
        }
        WORKED => {
            m.c.edi = m.arg(8)?;
            m.push(m.c.edi)?;
            m.call(0x0030_72f0, REFRESHED)
        }
        REFRESHED => {
            m.push(m.c.edi)?;
            m.c.eax = m.sp(0x18);
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(0x0030_5a60, CONSULTED)
        }
        CONSULTED => {
            m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.c.edi.wrapping_add(0x58))?);
            m.test8(m.c.eax);
            if !m.zf() {
                m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.sp(0x14))?);
                m.test8(m.c.eax);
                if m.zf() {
                    return update_leave(m);
                }
            }
            m.c.ecx = m.sp(0x13);
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.esi;
            m.call(0x0030_6580, TOUCHING)
        }
        TOUCHING => {
            let hit = m.r8(m.c.eax)?;
            m.cmp8(u32::from(hit), 0);
            if m.zf() {
                return update_leave(m);
            }
            m.c.edx = m.sp(0x20);
            m.push(m.c.edx)?;
            m.c.eax = m.sp(0x1c);
            m.push(m.c.eax)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.w16(m.sp(0x28), 0)?;
            m.call(0x0030_7c40, LOCATED)
        }
        LOCATED => {
            m.c.ebx = m.c.eax;
            m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.sp(0x14))?);
            m.test8(m.c.eax);
            if !m.zf() {
                m.test(m.c.ebx);
                if !m.zf() {
                    m.push(m.c.ecx)?;
                    m.c.eax = m.c.esp;
                    m.cmp(m.c.ebx, 2);
                    m.c.ecx = m.c.ecx & !0xff | u32::from(m.zf());
                    m.w8(m.c.eax, m.c.ecx)?;
                    m.c.edx = m.sp(0x24);
                    m.push(m.c.edx)?;
                    m.c.eax = m.sp(0x20);
                    m.push(m.c.eax)?;
                    m.push(m.c.edi)?;
                    m.c.ecx = m.c.esi;
                    return m.call(0x0030_59e0, NORMAL);
                }
            }
            update_add(m)
        }
        NORMAL => {
            m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.c.edi.wrapping_add(0x59))?);
            m.test8(m.c.eax);
            if m.zf() {
                return update_add(m);
            }
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(0x0030_7530, CHECKED)
        }
        CHECKED => update_add(m),
        ADDED => {
            m.c.ecx = m.r32(m.sp(0x18))?;
            m.c.edx = m.c.edx & !0xffff | u32::from(m.r16(m.sp(0x1c))?);
            m.c.esp = m.sub(m.c.esp, 8);
            m.c.eax = m.c.esp;
            m.w32(m.c.eax, m.c.ecx)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.w16(m.c.eax.wrapping_add(4), m.c.edx)?;
            m.call(0x0030_7840, GROWN)
        }
        _ => update_leave(m),
    }
}

// ---- 0x307840: grow the manifold from a single point ----

const ADDITIONAL: u32 = 0x0030_7840;
const ADDED_A: u32 = 0x0030_7b05;
const ADDED_B: u32 = 0x0030_7b28;
const EDGE_1: u32 = 0x0030_7bae;
const EDGE_2: u32 = 0x0030_7bd4;
const EDGE_3: u32 = 0x0030_7bfa;
const EDGE_4: u32 = 0x0030_7c20;
const COMPLETED: u32 = 0x0030_7c35;
pub(super) const ADDITIONAL_RESUMES: &[u32] =
    &[ADDED_A, ADDED_B, EDGE_1, EDGE_2, EDGE_3, EDGE_4, COMPLETED];

fn additional_leave(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0xc)
}

/// Whether the `ebp`-kept axis choice beats its rival: `fcomp [at]`, above.
fn not_below(m: &mut M, pc: u32, at: u32) -> Fault<bool> {
    m.fcom((pc, 0x05c), at, 1)?;
    m.status(0x41);
    Ok(!m.zf())
}

/// The faces' support features, then their vertices.
fn supports(m: &mut M) -> Step {
    m.frame(0x64)?;
    m.c.eax = m.arg(8)?;
    m.push(m.c.ebx)?;
    m.push(m.c.esi)?;
    m.push(m.c.edi)?;
    m.c.edi = m.r32(m.c.eax.wrapping_add(0x54))?;
    m.cmp(m.c.edi, 1);
    m.c.esi = m.c.ecx;
    if m.less() {
        return additional_leave(m);
    }
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
    m.c.ecx = m.r32(m.c.ecx)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(4))?;
    m.c.eax = m.sub(m.c.eax, m.c.edi);
    m.c.edx = m.c.eax.wrapping_mul(3);
    m.c.eax = m.r32(m.c.ecx)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x14))?;
    let a = m.c.ecx;
    m.at(0x0030_786f);
    m.load(3, a)?;
    m.load(1, a.wrapping_add(0x10))?;
    m.load(4, a.wrapping_add(0x20))?;
    m.mov(0, 3);
    m.shuf(0, 1, 0x44);
    m.c.edx = m.shl(m.c.edx, 4);
    m.c.ebx = m.c.edx.wrapping_add(m.c.eax);
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x18))?;
    let b = m.c.eax;
    m.at(0x0030_788a);
    m.load(6, b)?;
    m.load(2, b.wrapping_add(0x20))?;
    m.load(7, b.wrapping_add(0x10))?;
    m.shuf(2, 2, 0x44);
    m.store(m.sp(0x60), 2)?;
    m.at(0x0030_789e);
    m.load(2, m.c.ebx.wrapping_add(0x10))?;
    m.mov(1, 6);
    m.shuf(1, 7, 0x44);
    m.spread(7, 2, 0xaa);
    m.store(m.sp(0x50), 7)?;
    m.spread(7, 2, 0x55);
    m.store(m.sp(0x40), 7)?;
    m.spread(7, 2, 0);
    m.load(2, b.wrapping_add(0x20))?;
    m.store(m.sp(0x30), 7)?;
    m.spread(7, 2, 0xee);
    m.load(2, b.wrapping_add(0x10))?;
    m.shuf(6, 2, 0xee);
    m.shuf(6, 7, 0x88);
    m.mulps_m(0x3078e4, 6, m.sp(0x50))?;
    m.mov(2, 6);
    m.mov(6, 1);
    m.shuffle(6, m.m128(m.sp(0x60))?, 0xdd);
    m.mulps_m(0x3078f5, 6, m.sp(0x40))?;
    m.shuffle(1, m.m128(m.sp(0x60))?, 0x88);
    m.mov(7, 6);
    m.load(6, m.sp(0x30))?;
    m.mulps(0x307908, 1, 6)?;
    m.addps(0x30790b, 1, 7)?;
    m.load(7, SIGN)?;
    m.addps(0x307915, 1, 2)?;
    m.spread(5, 4, 0x44);
    m.spread(2, 4, 0xee);
    m.mov(4, 2);
    m.load(2, a.wrapping_add(0x10))?;
    m.shuf(3, 2, 0xee);
    m.mov(2, 0);
    m.shuf(3, 4, 0x88);
    m.mulps_m(0x307938, 3, m.sp(0x50))?;
    m.shuf(0, 5, 0x88);
    m.shuf(2, 5, 0xdd);
    m.mulps_m(0x307945, 2, m.sp(0x40))?;
    m.mulps(0x30794a, 0, 6)?;
    m.addps(0x30794d, 0, 2)?;
    m.load(2, MAGNITUDE)?;
    m.addps(0x307957, 0, 3)?;
    m.xorps(0, m.x(7));
    m.mov(3, 0);
    m.andps(3, m.x(2));
    m.store(m.sp(0x40), 3)?;
    m.fld((0x307968, 0x144), m.sp(0x40))?;
    m.fcom((0x30796c, 0x05c), m.sp(0x44), 1)?;
    m.mov(3, 1);
    m.andps(3, m.x(2));
    m.w32(m.sp(0x24), m.c.ebx)?;
    m.store(m.sp(0x30), 1)?;
    m.store(m.sp(0x60), 0)?;
    m.c.eax = m.c.eax & !0xffff | u32::from(m.c.x87.status);
    m.store(m.sp(0x50), 3)?;
    m.c.ecx = 0x20;
    m.test8(m.c.eax >> 8 & 0x41);
    if m.zf() {
        m.c.ebx = m.xor(m.c.ebx, m.c.ebx);
        m.w32(m.sp(0x10), m.c.ebx)?;
        m.w32(m.sp(0x1c), 0x10)?;
    } else {
        m.w32(m.sp(0x10), 1)?;
        m.c.ebx = m.r32(m.sp(0x10))?;
        m.w32(m.sp(0x1c), m.c.ecx)?;
    }
    m.fld((0x3079b5, 0x144), m.sp(0x48))?;
    m.c.edx = 0x40;
    let arg0 = m.sp(0x40).wrapping_add(m.c.ebx.wrapping_mul(4));
    if !not_below(m, 0x3079be, arg0)? {
        m.w32(m.sp(0x10), 2)?;
        m.c.ebx = m.r32(m.sp(0x10))?;
        m.w32(m.sp(0x1c), m.c.edx)?;
    }
    m.fld((0x3079d9, 0x144), m.sp(0x50))?;
    let arg0 = m.sp(0x54);
    if !not_below(m, 0x3079dd, arg0)? {
        m.c.ecx = m.xor(m.c.ecx, m.c.ecx);
        m.w32(m.sp(0x14), m.c.ecx)?;
        m.w32(m.sp(0x18), 0x10)?;
    } else {
        m.w32(m.sp(0x14), 1)?;
        m.w32(m.sp(0x18), m.c.ecx)?;
    }
    m.c.ecx = m.r32(m.sp(0x14))?;
    m.fld((0x307a08, 0x144), m.sp(0x58))?;
    let arg0 = m.sp(0x50).wrapping_add(m.c.ecx.wrapping_mul(4));
    if !not_below(m, 0x307a0c, arg0)? {
        m.w32(m.sp(0x14), 2)?;
        m.c.ecx = m.r32(m.sp(0x14))?;
        m.w32(m.sp(0x18), m.c.edx)?;
    }
    for (at, pc) in [
        (m.sp(0x40).wrapping_add(m.c.ebx.wrapping_mul(4)), 0x307a27),
        (m.sp(0x50).wrapping_add(m.c.ecx.wrapping_mul(4)), 0x307a3c),
    ] {
        m.fld((pc, 0x144), at)?;
        m.fcom((pc + 4, 0x01d), 0x0041_35b0, 1)?;
        m.status(5);
        if !m.pf() {
            return additional_leave(m);
        }
    }
    feature_ids(m)
}

/// Both support features' ids, the deepest held depth, then the faces'
/// vertices.
fn feature_ids(m: &mut M) -> Step {
    m.fld(
        (0x307a51, 0x184),
        m.c.esi
            .wrapping_add(m.c.ebx.wrapping_mul(4))
            .wrapping_add(0xb0),
    )?;
    m.c.edx = m.movmskps(1);
    m.c.edx = m.and(m.c.edx, 7);
    m.fstp((0x307a5e, 0x15c), m.sp(0x20))?;
    m.c.eax = m.r32(m.sp(0x20))?;
    m.fld(
        (0x307a66, 0x184),
        m.c.esi
            .wrapping_add(m.c.ecx.wrapping_mul(4))
            .wrapping_add(0xc0),
    )?;
    m.c.eax = m.shr(m.c.eax, 0x14);
    m.fstp((0x307a70, 0x15c), m.sp(0x20))?;
    m.c.edx = m.shl(m.c.edx, 4);
    m.c.eax = m.and(m.c.eax, 0x800);
    m.c.edx = m.or(m.c.edx, m.c.eax);
    m.c.eax = m.r32(m.sp(0x20))?;
    m.w16(m.c.ebp.wrapping_add(0xe), m.c.edx)?;
    m.c.edx = m.movmskps(0);
    m.c.edx = m.and(m.c.edx, 7);
    m.c.eax = m.shr(m.c.eax, 0x14);
    m.c.edx = m.shl(m.c.edx, 4);
    m.c.eax = m.and(m.c.eax, 0x800);
    m.c.edx = m.or(m.c.edx, m.c.eax);
    m.c.ecx = m.add(m.c.ecx, 3);
    m.test(m.c.edi);
    let empty = !m.greater();
    m.w16(m.sp(0x2a), m.c.edx)?;
    m.w16(m.c.ebp.wrapping_add(0xc), m.c.ebx)?;
    m.w16(m.sp(0x28), m.c.ecx)?;
    m.w32(m.sp(0x20), 0x3f80_0000)?;
    if !empty {
        m.c.ecx = m.r32(m.sp(0x24))?;
        m.c.edx = m.arg(8)?;
        m.c.edx = m.r32(m.c.edx.wrapping_add(0x54))?;
        m.c.ecx = m.add(m.c.ecx, 0xc);
        loop {
            m.fld((0x307ac3, 0x101), m.c.ecx)?;
            m.fcom((0x307ac5, 0x054), m.sp(0x20), 0)?;
            m.status(5);
            if !m.pf() {
                m.fstp((0x307ad0, 0x15c), m.sp(0x20))?;
            } else {
                m.fdrop((0x307ad6, 0x5d8))?;
            }
            m.c.ecx = m.add(m.c.ecx, 0x30);
            m.c.edx = m.dec(m.c.edx);
            if m.zf() {
                break;
            }
        }
    }
    m.c.edi = m.r32(m.sp(0x20))?;
    m.c.eax = m.r32(m.sp(0x18))?;
    m.c.edx = m.arg(0xc)?;
    m.push(m.c.edi)?;
    m.push(m.c.eax)?;
    m.c.eax = m.c.eax & !0xffff | u32::from(m.r16(m.c.ebp.wrapping_add(0x10))?);
    m.c.esp = m.sub(m.c.esp, 8);
    m.c.ecx = m.c.esp;
    m.w32(m.c.ecx, m.c.edx)?;
    m.w16(m.c.ecx.wrapping_add(4), m.c.eax)?;
    m.c.ecx = m.arg(8)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.c.esi;
    m.call(0x0030_61c0, ADDED_A)
}

/// The arguments of the four edge tries, then the try: `0x307720(manifold,
/// axis a, axis b, kind a, kind b, point a, point b, tolerance)`.
fn edge_try(m: &mut M, n: u32) -> Step {
    match n {
        0 => {
            m.c.ecx = m.r32(m.sp(0x10))?;
            m.c.eax = m.r32(m.c.ecx.wrapping_mul(4).wrapping_add(0x41_35c8))?;
            m.c.edx = m.r32(m.sp(0x14))?;
            m.c.ecx = m.r32(m.c.edx.wrapping_mul(4).wrapping_add(0x41_35c4))?;
            m.c.edx = m.r32(m.c.edx.wrapping_mul(4).wrapping_add(0x41_35c8))?;
            m.c.ebx = m.r32(m.c.ebx.wrapping_mul(4).wrapping_add(0x41_35c4))?;
            m.load(1, SIGN)?;
            m.load(0, m.sp(0x30))?;
            m.push(m.c.edi)?;
            m.w32(m.sp(0x18), m.c.edx)?;
            m.c.edx = m.sp(0x34);
            m.push(m.c.edx)?;
            m.c.edx = m.sp(0x68);
            m.push(m.c.edx)?;
            m.c.edx = m.r32(m.sp(0x20))?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.push(m.c.ecx)?;
            m.w32(m.sp(0x28), m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.ebx)?;
            m.w32(m.sp(0x3c), m.c.ecx)?;
            m.xorps(0, m.x(1));
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.store(m.sp(0x50), 0)?;
            m.call(0x0030_7720, EDGE_1)
        }
        1 => {
            m.c.eax = m.r32(m.sp(0x20))?;
            m.push(m.c.edi)?;
            m.c.ecx = m.sp(0x34);
            m.push(m.c.ecx)?;
            m.c.ecx = m.r32(m.sp(0x18))?;
            m.c.edx = m.sp(0x68);
            m.push(m.c.edx)?;
            m.c.edx = m.r32(m.sp(0x20))?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.push(m.c.ebx)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(0x0030_7720, EDGE_2)
        }
        2 => {
            m.c.eax = m.r32(m.sp(0x14))?;
            m.push(m.c.edi)?;
            m.c.ecx = m.sp(0x34);
            m.push(m.c.ecx)?;
            m.c.ecx = m.r32(m.sp(0x28))?;
            m.c.edx = m.sp(0x68);
            m.push(m.c.edx)?;
            m.c.edx = m.r32(m.sp(0x1c))?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.ebx)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(0x0030_7720, EDGE_3)
        }
        _ => {
            m.c.eax = m.r32(m.sp(0x20))?;
            m.push(m.c.edi)?;
            m.c.ecx = m.sp(0x34);
            m.push(m.c.ecx)?;
            m.c.ecx = m.r32(m.sp(0x1c))?;
            m.c.edx = m.sp(0x68);
            m.push(m.c.edx)?;
            m.c.edx = m.r32(m.sp(0x1c))?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.ebx)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(0x0030_7720, EDGE_4)
        }
    }
}

fn complete(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.c.edx = m.r32(m.sp(0x1c))?;
    m.push(m.c.ecx)?;
    m.push(m.c.edx)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.c.esi;
    m.call(0x0030_5790, COMPLETED)
}

/// `0x307840(this, manifold, ids (two words))`.
pub(super) fn additional_points(m: &mut M, pc: u32) -> Step {
    match pc {
        ADDITIONAL => supports(m),
        ADDED_A => {
            m.c.edx = m.r32(m.sp(0x1c))?;
            m.push(m.c.edi)?;
            m.push(m.c.edx)?;
            m.c.edx = m.r32(m.sp(0x30))?;
            m.c.esp = m.sub(m.c.esp, 8);
            m.c.ecx = m.c.esp;
            m.w32(m.c.ecx, m.c.edx)?;
            m.c.eax = m.xor(m.c.eax & 0xffff, m.c.eax & 0xffff) | m.c.eax & 0xffff_0000;
            m.w16(m.c.ecx.wrapping_add(4), m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(0x0030_62e0, ADDED_B)
        }
        ADDED_B => {
            m.c.eax = m.arg(8)?;
            let found = m.r32(m.c.eax.wrapping_add(0x50))?;
            m.cmp(found, 4);
            if !m.less() {
                m.w8(m.c.eax.wrapping_add(0x58), 1)?;
                return additional_leave(m);
            }
            m.c.ecx = m.c.ecx & !0xff | u32::from(m.r8(0x0048_0399)?);
            m.test8(m.c.ecx);
            if m.zf() {
                return complete(m);
            }
            edge_try(m, 0)
        }
        EDGE_1 => edge_try(m, 1),
        EDGE_2 => edge_try(m, 2),
        EDGE_3 => edge_try(m, 3),
        EDGE_4 => {
            m.c.eax = m.arg(8)?;
            complete(m)
        }
        _ => additional_leave(m),
    }
}
