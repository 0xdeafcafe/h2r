//! The casts and penetration queries of one kind of agent each.

use super::cpu::{CURSOR, EAX, ECX, EDX, LIMIT, M, Step};
use super::families::{sphere_done, sphere_return};

/// The bounding-volume agent's linear cast: test the hull, and keep the child
/// agent alive only while it hits.
pub(super) fn bv_cast<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.seh(0x0037_43c8)?;
            m.sub_esp(0x58);
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.r32(LIMIT)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.c.ecx = m.r32(CURSOR)?;
            m.cmp(m.c.ecx, m.c.esi);
            m.c.eax = m.c.eax & !0xff | u32::from(m.below());
            m.test8(m.c.eax as u8);
            if !m.zf() {
                m.stamp(m.c.ecx, 0x0041_2a08, m.sp(0x18), EAX)?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.eax = m.arg(8)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.esi = m.r32(m.c.eax)?;
            m.set_s(0x2c, m.c.eax)?;
            m.set_s(0x28, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(4))?;
            m.set_s(0x24, m.c.edx)?;
            m.set_s(0x20, m.c.ecx)?;
            m.set_s(0x30, 0x0041_29d4)?;
            m.w8(m.sp(0x38), 0)?;
            m.set_s(0x4c, 0x7f7f_ffff)?;
            m.set_s(0x34, 0x7f7f_ffff)?;
            m.c.ebx = m.arg(0x10)?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.edx = m.sp(0x30);
            m.push(m.c.edx)?;
            m.push(m.c.edx)?;
            m.c.edx = m.arg(0x0c)?;
            m.push(m.c.ebx)?;
            m.push(m.c.edx)?;
            m.c.edx = m.sp(0x30);
            m.push(m.c.edx)?;
            m.set_s(0x80, 0)?;
            m.call_at(m.c.eax.wrapping_add(0x0c), E + 0xb5)
        }
        0xb5 => {
            m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.sp(0x38))?);
            m.test8(m.c.eax as u8);
            if m.zf() {
                m.c.ecx = m.r32(m.c.edi.wrapping_add(0x10))?;
                m.test(m.c.ecx);
                if m.zf() {
                    return bv_cast_end(m);
                }
                m.c.edx = m.r32(m.c.ecx)?;
                return m.call_at(m.c.edx.wrapping_add(0x14), E + 0x173);
            }
            m.c.ecx = m.r32(CURSOR)?;
            m.cmp(m.c.ecx, m.r32(LIMIT)?);
            if m.below() {
                m.stamp(m.c.ecx, 0x0041_2a00, m.sp(0x18), EAX)?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.edx = m.s(0x2c)?;
            m.c.eax = m.r32(m.c.edx.wrapping_add(4))?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.set_s(0x24, m.c.eax)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.test(m.c.eax);
            m.set_s(0x20, m.c.ecx)?;
            if !m.zf() {
                return bv_cast_child::<E>(m);
            }
            m.c.edx = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.eax = m.r32(m.c.ebx)?;
            m.set_s(0x1c, m.c.edx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.set_s(0x18, m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x116)
        }
        0x116 => {
            m.c.esi = m.c.eax;
            m.c.eax = m.arg(0x0c)?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x122)
        }
        0x122 => {
            m.c.ecx = m.s(0x1c)?;
            m.c.edx = m.arg(0x0c)?;
            m.c.esi = m.shl(m.c.esi, 5);
            m.c.esi = m.add(m.c.esi, m.c.eax);
            m.c.eax = m.s(0x18)?;
            let entry = m.c.eax.wrapping_add(m.c.esi.wrapping_mul(4));
            m.c.esi = m.r32(entry.wrapping_add(0x18c))?;
            m.push(m.c.ecx)?;
            m.push(m.c.ebx)?;
            m.push(m.c.edx)?;
            m.c.eax = m.sp(0x2c);
            m.push(m.c.eax)?;
            m.call(m.c.esi, E + 0x143)
        }
        0x143 => {
            m.add_esp(0x10);
            m.w32(m.c.edi.wrapping_add(0x10), m.c.eax)?;
            bv_cast_child::<E>(m)
        }
        0x165 => bv_cast_end(m),
        _ => {
            m.w32(m.c.edi.wrapping_add(0x10), 0)?;
            bv_cast_end(m)
        }
    }
}

fn bv_cast_child<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.arg(0x18)?;
    m.c.ecx = m.arg(0x14)?;
    m.c.edi = m.r32(m.c.edi.wrapping_add(0x10))?;
    m.c.edx = m.r32(m.c.edi)?;
    m.push(m.c.eax)?;
    m.c.eax = m.arg(0x0c)?;
    m.push(m.c.ecx)?;
    m.push(m.c.ebx)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.sp(0x30);
    m.push(m.c.ecx)?;
    m.c.ecx = m.c.edi;
    m.call_at(m.c.edx.wrapping_add(0x0c), E + 0x165)
}

fn bv_cast_end(m: &mut M) -> Step {
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    if m.below() {
        m.stamp(m.c.ecx, 0x0041_29fc, m.sp(0x1c), EAX)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    m.c.ecx = m.s(0x64)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.unlink()?;
    m.c.ebx = m.pop()?;
    m.leave(0x14)
}

/// The multi-sphere agent's linear cast: one child cast per sphere, last
/// first.
pub(super) fn sphere_casts<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.seh(0x0037_4476)?;
            m.sub_esp(0x98);
            m.push(m.c.ebx)?;
            m.c.ebx = m.arg(8)?;
            m.c.eax = m.r32(m.c.ebx)?;
            m.set_s(0x20, m.c.eax)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(8))?;
            m.at(E + 0x2e);
            m.load(0, m.c.eax)?;
            m.store(m.sp(0x38), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x10))?;
            m.store(m.sp(0x48), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x20))?;
            m.store(m.sp(0x58), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x30))?;
            m.push(m.c.esi)?;
            m.store(m.sp(0x6c), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x40))?;
            m.push(m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.store(m.sp(0x80), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x50))?;
            m.push(0)?;
            m.c.ecx = m.sp(0x1c);
            m.store(m.sp(0x94), 0)?;
            m.call(0x002d_ef90, E + 0x78)
        }
        0x78 => {
            m.c.edx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.esi = m.r32(m.c.esi.wrapping_add(0x10))?;
            m.c.esi = m.dec(m.c.esi);
            m.c.ecx = m.sp(0x40);
            m.set_s(0xac, 0)?;
            m.set_s(0x3c, m.c.ebx)?;
            m.set_s(0x38, m.c.ecx)?;
            m.set_s(0x2c, m.c.edx)?;
            if m.sf() {
                return casts_done::<E>(m);
            }
            m.c.eax = m.s(0x28)?;
            m.c.edi = m.c.esi.wrapping_add(1);
            m.c.edi = m.shl(m.c.edi, 4);
            m.c.edi = m.add(m.c.edi, m.c.eax);
            one_cast::<E>(m)
        }
        0x12e => {
            m.c.esi = m.dec(m.c.esi);
            m.c.edi = m.sub(m.c.edi, 0x10);
            m.test(m.c.esi);
            if m.sf() {
                casts_done::<E>(m)
            } else {
                one_cast::<E>(m)
            }
        }
        _ => casts_return(m),
    }
}

/// The multi-sphere casts' way out.
fn casts_return(m: &mut M) -> Step {
    m.c.ecx = m.s(0xa4)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.unlink()?;
    m.c.ebx = m.pop()?;
    m.leave(0x14)
}

fn one_cast<const E: u32>(m: &mut M) -> Step {
    m.at(E + 0xb0);
    m.load(0, m.c.edi)?;
    m.load(1, m.sp(0x60))?;
    m.load(3, m.sp(0x70))?;
    m.c.eax = m.r32(m.c.ebx.wrapping_add(8))?;
    m.c.edx = m.s(0x2c)?;
    m.mov(2, 0);
    m.shuf(2, 0, 0);
    m.mulps(E + 0xcb, 1, 2)?;
    m.mov(2, 0);
    m.shuf(2, 0, 0x55);
    m.mulps(E + 0xd5, 3, 2)?;
    m.load(2, m.sp(0x80))?;
    m.shuf(0, 0, 0xaa);
    m.c.eax = m.add(m.c.eax, 0x50);
    m.mulps(E + 0xe7, 2, 0)?;
    m.at(E + 0xea);
    m.load(0, m.c.eax)?;
    m.addps(E + 0xed, 1, 3)?;
    m.addps(E + 0xf0, 1, 2)?;
    m.addps(E + 0xf3, 0, 1)?;
    m.store(m.sp(0x90), 0)?;
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x0c))?;
    m.c.ecx = m.sp(0x18);
    m.set_s(0x24, m.c.eax)?;
    m.set_s(0x30, m.c.ecx)?;
    m.set_s(0x34, m.c.esi)?;
    m.c.ecx = m.r32(m.c.edx.wrapping_add(4))?;
    m.c.edx = m.arg(0x18)?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.push(m.c.edx)?;
    for offset in [0x14, 0x10, 0x0c] {
        m.c.edx = m.arg(offset)?;
        m.push(m.c.edx)?;
    }
    m.c.edx = m.sp(0x40);
    m.push(m.c.edx)?;
    m.call_at(m.c.eax.wrapping_add(0x0c), E + 0x12e)
}

fn casts_done<const E: u32>(m: &mut M) -> Step {
    m.set_s(0x18, 0x0045_2c1c)?;
    m.c.eax = m.s(0x1c)?;
    m.test8((m.c.eax >> 8) as u8);
    let owned = m.sf();
    m.set_s(0xac, 1)?;
    if !owned {
        return casts_return(m);
    }
    let byte = m.r8(m.sp(0x1d))?;
    let byte = m.and(u32::from(byte), 0x7f) as u8;
    m.w8(m.sp(0x1d), byte)?;
    m.push(0)?;
    m.c.ecx = m.sp(0x1c);
    m.call(0x002d_7240, E + 0x165)
}

/// The multi-sphere agent's static `getPenetrations`, which stops once the
/// collector has had its early out.
pub(super) fn sphere_penetrations<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.seh(0x0037_4456)?;
            m.sub_esp(0x88);
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.arg(8)?;
            m.c.eax = m.r32(m.c.esi)?;
            m.set_s(0x18, m.c.eax)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
            m.at(E + 0x2f);
            m.load(0, m.c.eax)?;
            m.store(m.sp(0x2c), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x10))?;
            m.store(m.sp(0x3c), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x20))?;
            m.store(m.sp(0x4c), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x30))?;
            m.store(m.sp(0x5c), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x40))?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.store(m.sp(0x70), 0)?;
            m.load(0, m.c.eax.wrapping_add(0x50))?;
            m.push(0)?;
            m.c.ecx = m.sp(0x10);
            m.store(m.sp(0x84), 0)?;
            m.call(0x002d_ef90, E + 0x75)
        }
        0x75 => {
            m.set_s(0x2c, m.c.esi)?;
            m.c.esi = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.c.edi = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.ebx = m.c.edi.wrapping_sub(1);
            m.test(m.c.ebx);
            m.c.ecx = m.sp(0x30);
            m.set_s(0x9c, 0)?;
            m.set_s(0x28, m.c.ecx)?;
            if m.less() {
                return sphere_done(m, E + 0x15c);
            }
            m.c.edi = m.arg(0x14)?;
            one_penetration::<E>(m)
        }
        0x120 => {
            m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.c.edi.wrapping_add(4))?);
            m.test8(m.c.eax as u8);
            if m.zf() {
                m.c.esi = m.add(m.c.esi, 8);
                m.c.ebx = m.dec(m.c.ebx);
                if !m.sf() {
                    return one_penetration::<E>(m);
                }
            }
            sphere_done(m, E + 0x15c)
        }
        _ => sphere_return(m),
    }
}

fn one_penetration<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.esi)?;
    m.c.ecx = m.s(0x1c)?;
    m.load(1, m.sp(0x50))?;
    m.c.edx = m.arg(8)?;
    m.load(3, m.sp(0x60))?;
    m.c.eax = m.inc(m.c.eax);
    m.c.eax = m.shl(m.c.eax, 4);
    m.at(E + 0xb7);
    m.load(0, m.c.eax.wrapping_add(m.c.ecx))?;
    m.c.eax = m.add(m.c.eax, m.c.ecx);
    m.c.ecx = m.r32(m.c.edx.wrapping_add(8))?;
    m.mov(2, 0);
    m.shuf(2, 0, 0);
    m.mulps(E + 0xc7, 1, 2)?;
    m.mov(2, 0);
    m.shuf(2, 0, 0x55);
    m.mulps(E + 0xd1, 3, 2)?;
    m.load(2, m.sp(0x70))?;
    m.shuf(0, 0, 0xaa);
    m.c.ecx = m.add(m.c.ecx, 0x50);
    m.mulps(E + 0xe0, 2, 0)?;
    m.at(E + 0xe3);
    m.load(0, m.c.ecx)?;
    m.addps(E + 0xe6, 1, 3)?;
    m.addps(E + 0xe9, 1, 2)?;
    m.addps(E + 0xec, 0, 1)?;
    m.store(m.sp(0x80), 0)?;
    m.c.eax = m.r32(m.c.eax.wrapping_add(0x0c))?;
    m.set_s(0x18, m.c.eax)?;
    m.c.eax = m.arg(0x10)?;
    m.push(m.c.edi)?;
    m.push(m.c.eax)?;
    m.c.eax = m.arg(0x0c)?;
    m.c.ecx = m.sp(0x14);
    m.set_s(0x28, m.c.ecx)?;
    m.set_s(0x2c, m.c.ebx)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(0x2c);
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(4), E + 0x120)
}

/// The shape-collection agent's linear cast. Retail never advances past the
/// first stored agent.
pub(super) fn child_casts<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x114);
            m.c.eax = m.r32(LIMIT)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.r32(CURSOR)?;
            m.cmp(m.c.esi, m.c.eax);
            let record = m.below();
            m.push(m.c.edi)?;
            if record {
                m.stamp(m.c.esi, 0x0041_2b4c, m.sp(0x0c), EAX)?;
                m.c.esi = m.add(m.c.esi, 0x0c);
                m.w32(CURSOR, m.c.esi)?;
            }
            m.c.eax = m.arg(8)?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.edi = m.r32(m.c.eax)?;
            m.c.ebx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
            m.set_s(0x1c, m.c.eax)?;
            m.c.eax = m.r32(m.c.ecx.wrapping_add(0x10))?;
            m.c.eax = m.dec(m.c.eax);
            m.set_s(0x18, m.c.edx)?;
            if m.sf() {
                return queried(m, 0x14);
            }
            m.c.eax = m.inc(m.c.eax);
            m.set_s(0x0c, m.c.eax)?;
            cast_shape::<E>(m)
        }
        0x67 => {
            m.set_s(0x10, m.c.eax)?;
            for offset in [0x18, 0x14, 0x10] {
                m.c.eax = m.arg(offset)?;
                m.push(m.c.eax)?;
            }
            m.c.eax = m.arg(0x0c)?;
            m.set_s(0x20, m.c.esi)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            m.c.eax = m.sp(0x20);
            m.push(m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(0x0c), E + 0x8c)
        }
        _ => {
            let left = m.s(0x0c)?;
            let left = m.dec(left);
            m.set_s(0x0c, left)?;
            if m.zf() {
                queried(m, 0x14)
            } else {
                cast_shape::<E>(m)
            }
        }
    }
}

fn cast_shape<const E: u32>(m: &mut M) -> Step {
    m.c.esi = m.r32(m.c.ebx)?;
    m.c.eax = m.r32(m.c.edi)?;
    m.c.ecx = m.sp(0x20);
    m.push(m.c.ecx)?;
    m.push(m.c.esi)?;
    m.c.ecx = m.c.edi;
    m.call_at(m.c.eax.wrapping_add(0x34), E + 0x67)
}

/// Close the collection query's record and return, popping `pop`.
fn queried(m: &mut M, pop: u32) -> Step {
    m.c.esi = m.r32(CURSOR)?;
    m.cmp(m.c.esi, m.r32(LIMIT)?);
    if m.below() {
        m.stamp(m.c.esi, 0x0041_22b4, m.sp(0x0c), ECX)?;
        m.c.esi = m.add(m.c.esi, 0x0c);
        m.w32(CURSOR, m.c.esi)?;
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(pop)
}

/// The shape-collection agent's static `getPenetrations`.
pub(super) fn child_penetrations<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x114);
            m.c.eax = m.r32(LIMIT)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.r32(CURSOR)?;
            m.cmp(m.c.esi, m.c.eax);
            let record = m.below();
            m.push(m.c.edi)?;
            if record {
                m.stamp(m.c.esi, 0x0041_2b4c, m.sp(0x0c), EAX)?;
                m.c.esi = m.add(m.c.esi, 0x0c);
                m.w32(CURSOR, m.c.esi)?;
            }
            m.c.eax = m.arg(8)?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.ebx = m.r32(m.c.eax)?;
            m.c.edi = m.r32(m.c.ecx.wrapping_add(0x0c))?;
            m.set_s(0x1c, m.c.eax)?;
            m.c.eax = m.r32(m.c.ecx.wrapping_add(0x10))?;
            m.c.eax = m.dec(m.c.eax);
            m.set_s(0x18, m.c.edx)?;
            m.set_s(0x0c, m.c.eax)?;
            if m.sf() {
                return queried(m, 0x10);
            }
            penetrate_shape::<E>(m)
        }
        0x66 => {
            m.set_s(0x10, m.c.eax)?;
            m.c.eax = m.arg(0x10)?;
            m.set_s(0x14, m.c.esi)?;
            m.c.esi = m.arg(0x14)?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(0x0c)?;
            m.push(m.c.eax)?;
            m.c.eax = m.sp(0x1c);
            m.push(m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(4), E + 0x87)
        }
        _ => {
            m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.c.esi.wrapping_add(4))?);
            m.test8(m.c.eax as u8);
            if m.zf() {
                m.c.eax = m.s(0x0c)?;
                m.c.edi = m.add(m.c.edi, 8);
                m.c.eax = m.dec(m.c.eax);
                m.set_s(0x0c, m.c.eax)?;
                if !m.sf() {
                    return penetrate_shape::<E>(m);
                }
            }
            queried(m, 0x10)
        }
    }
}

fn penetrate_shape<const E: u32>(m: &mut M) -> Step {
    m.c.esi = m.r32(m.c.edi)?;
    m.c.eax = m.r32(m.c.ebx)?;
    m.c.ecx = m.sp(0x20);
    m.push(m.c.ecx)?;
    m.push(m.c.esi)?;
    m.c.ecx = m.c.ebx;
    m.call_at(m.c.eax.wrapping_add(0x34), E + 0x66)
}

/// The tree agent's linear cast (`CAST`) or closest points: refresh the
/// pairs, then ask each pair's agent.
pub(super) fn tree_query<const E: u32, const PREPARE: u32, const CAST: bool>(
    m: &mut M,
    pc: u32,
) -> Step {
    let after = if CAST { 0xd6 } else { 0xd2 };
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x114);
            m.c.eax = m.r32(LIMIT)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.c.ecx;
            m.c.ecx = m.r32(CURSOR)?;
            m.cmp(m.c.ecx, m.c.eax);
            let record = m.below();
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            if record {
                m.stamp(m.c.ecx, 0x0041_2ac8, m.sp(0x0c), EAX)?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.ecx = m.arg(0x10)?;
            m.c.edi = m.arg(0x0c)?;
            m.c.edx = m.arg(8)?;
            m.push(0x002e_90f0)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edi)?;
            m.push(m.c.edx)?;
            m.c.ecx = m.c.ebx;
            m.call(PREPARE, E + 0x54)
        }
        0x54 => {
            m.c.ecx = m.r32(CURSOR)?;
            m.cmp(m.c.ecx, m.r32(LIMIT)?);
            if m.below() {
                m.stamp(m.c.ecx, 0x0041_2ab8, m.sp(0x0c), EAX)?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x10))?;
            m.c.esi = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.c.edx = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
            m.c.eax = m.c.esi;
            m.c.ebx = m.c.eax.wrapping_add(m.c.edx.wrapping_mul(4));
            m.cmp(m.c.esi, m.c.ebx);
            let empty = m.zf();
            m.c.edx = m.r32(m.c.edi.wrapping_add(8))?;
            m.c.eax = m.r32(m.c.edi)?;
            m.set_s(0x1c, m.c.edi)?;
            m.set_s(0x18, m.c.edx)?;
            m.c.edi = m.r32(m.c.eax.wrapping_add(0x0c))?;
            if empty {
                tree_queried::<CAST>(m)
            } else {
                pair_shape::<E>(m)
            }
        }
        0xaf => {
            m.c.ecx = m.r32(m.c.esi)?;
            m.set_s(0x10, m.c.eax)?;
            if CAST {
                m.c.eax = m.arg(0x18)?;
                m.push(m.c.eax)?;
            }
            m.c.eax = m.arg(0x14)?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(0x10)?;
            m.push(m.c.eax)?;
            if CAST {
                m.c.eax = m.sp(0x1c);
                m.set_s(0x20, m.c.ecx)?;
            } else {
                m.c.eax = m.sp(0x18);
                m.set_s(0x1c, m.c.ecx)?;
            }
            m.c.ecx = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.push(m.c.eax)?;
            let slot = if CAST { 0x0c } else { 8 };
            m.call_at(m.c.edx.wrapping_add(slot), E + after)
        }
        _ => {
            m.c.esi = m.add(m.c.esi, 0x0c);
            m.cmp(m.c.esi, m.c.ebx);
            if m.zf() {
                tree_queried::<CAST>(m)
            } else {
                pair_shape::<E>(m)
            }
        }
    }
}

fn pair_shape<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi)?;
    m.c.edx = m.r32(m.c.edi)?;
    m.c.eax = m.sp(0x20);
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.c.edi;
    m.call_at(m.c.edx.wrapping_add(0x34), E + 0xaf)
}

fn tree_queried<const CAST: bool>(m: &mut M) -> Step {
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    if m.below() {
        m.stamp(m.c.ecx, 0x0041_29fc, m.sp(0x0c), EDX)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(if CAST { 0x14 } else { 0x10 })
}

/// The tree agent's static `getPenetrations`, the one query compiled with a
/// scoped timer: its frame hangs off EBX.
pub(super) fn tree_penetrations<const E: u32>(m: &mut M, pc: u32) -> Step {
    // `lea ecx,[ebp-offset]; call`.
    let on = |m: &mut M, offset: i32, target: u32, resume: u32| -> Step {
        m.c.ecx = m.bp(-offset);
        m.call(target, resume)
    };
    // `cmp stream,end; setb; push; lea ecx; call` the timer's constructor.
    let timer = |m: &mut M, offset: i32, resume: u32| -> Step {
        m.push(m.c.ecx)?;
        on(m, offset, 0x0018_3e30, resume)
    };
    // `movzx r,al; test r,r`.
    let enabled = |m: &mut M, into: super::cpu::Register| -> bool {
        let v = m.c.eax & 0xff;
        *into(m.c) = v;
        m.test(v);
        !m.zf()
    };
    match pc - E {
        0 => {
            m.push(m.c.ebx)?;
            m.c.ebx = m.c.esp;
            m.push(m.c.ecx)?;
            m.c.esp = m.and(m.c.esp, 0xffff_fff0);
            m.add_esp(4);
            m.push(m.c.ebp)?;
            m.c.ebp = m.c.esp;
            m.sub_esp(0x160);
            m.w32(m.bp(-4), m.c.ecx)?;
            m.c.eax = m.r32(CURSOR)?;
            m.cmp(m.c.eax, m.r32(LIMIT)?);
            m.c.ecx = m.c.ecx & !0xff | u32::from(m.below());
            timer(m, 5, E + 0x2d)
        }
        0x2d => on(m, 5, 0x0018_3e20, E + 0x35),
        0x35 => {
            if enabled(m, EDX) {
                m.c.eax = m.r32(CURSOR)?;
                m.w32(m.bp(-0x0c), m.c.eax)?;
                m.c.ecx = m.r32(m.bp(-0x0c))?;
                m.stamp(m.c.ecx, 0x0041_2ac8, m.bp(-0x10), EAX)?;
                m.c.edx = m.r32(m.bp(-0x0c))?;
                m.c.ecx = m.r32(m.bp(-0x0c))?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.push(0x002e_90f0)?;
            m.c.edx = m.r32(m.c.ebx.wrapping_add(0x10))?;
            m.push(m.c.edx)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.push(m.c.eax)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(8))?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.r32(m.bp(-4))?;
            m.call(0x002e_96a0, E + 0x80)
        }
        0x80 => {
            m.c.edx = m.r32(CURSOR)?;
            m.cmp(m.c.edx, m.r32(LIMIT)?);
            m.c.eax = m.c.eax & !0xff | u32::from(m.below());
            m.push(m.c.eax)?;
            on(m, 0x11, 0x0018_3e30, E + 0x98)
        }
        0x98 => on(m, 0x11, 0x0018_3e20, E + 0xa0),
        0xa0 => {
            if enabled(m, ECX) {
                m.c.edx = m.r32(CURSOR)?;
                m.w32(m.bp(-0x18), m.c.edx)?;
                m.c.eax = m.r32(m.bp(-0x18))?;
                m.stamp(m.c.eax, 0x0041_2ab8, m.bp(-0x1c), EDX)?;
                m.c.ecx = m.r32(m.bp(-0x18))?;
                m.c.eax = m.r32(m.bp(-0x18))?;
                m.c.eax = m.add(m.c.eax, 0x0c);
                m.w32(CURSOR, m.c.eax)?;
            }
            m.c.ecx = m.r32(m.bp(-4))?;
            m.c.edx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
            m.w32(m.bp(-0x20), m.c.edx)?;
            m.c.eax = m.r32(m.bp(-4))?;
            m.c.eax = m.add(m.c.eax, 0x0c);
            m.w32(m.bp(-0x24), m.c.eax)?;
            m.c.ecx = m.r32(m.bp(-0x24))?;
            m.c.edx = m.r32(m.c.ecx.wrapping_add(4))?;
            m.c.edx = m.imul(m.c.edx, 0x0c);
            m.c.eax = m.r32(m.bp(-0x24))?;
            m.c.edx = m.add(m.c.edx, m.r32(m.c.eax)?);
            m.w32(m.bp(-0x28), m.c.edx)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.w32(m.bp(-0x2c), m.c.ecx)?;
            m.c.edx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.edx.wrapping_add(8))?;
            m.w32(m.bp(-0x30), m.c.eax)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.w32(m.bp(-0x3c), m.c.edx)?;
            m.c.ecx = m.r32(m.bp(-0x3c))?;
            m.call(0x0018_3d90, E + 0x114)
        }
        0x114 => {
            m.w32(m.bp(-0x40), m.c.eax)?;
            tree_pair::<E>(m)
        }
        0x13b => {
            m.w32(m.bp(-0x144), m.c.eax)?;
            m.c.eax = m.r32(m.bp(-0x20))?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.w32(m.bp(-0x148), m.c.ecx)?;
            m.c.edx = m.r32(m.bp(-0x144))?;
            m.w32(m.bp(-0x38), m.c.edx)?;
            m.c.eax = m.r32(m.bp(-0x148))?;
            m.w32(m.bp(-0x34), m.c.eax)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x14))?;
            m.push(m.c.ecx)?;
            m.c.edx = m.r32(m.c.ebx.wrapping_add(0x10))?;
            m.push(m.c.edx)?;
            m.c.eax = m.bp(-0x38);
            m.push(m.c.eax)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(8))?;
            m.push(m.c.ecx)?;
            m.c.edx = m.r32(m.bp(-0x20))?;
            m.c.eax = m.r32(m.c.edx.wrapping_add(8))?;
            m.c.ecx = m.r32(m.bp(-0x20))?;
            m.c.ecx = m.r32(m.c.ecx.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(4), E + 0x17f)
        }
        0x17f => {
            m.c.eax = m.bp(-0x149);
            m.push(m.c.eax)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x14))?;
            m.call(0x001c_e2e0, E + 0x18e)
        }
        0x18e => {
            m.c.ecx = m.c.eax;
            m.call(0x0018_3e20, E + 0x195)
        }
        0x195 => {
            if enabled(m, ECX) {
                return tree_pairs_done::<E>(m);
            }
            m.c.edx = m.r32(m.bp(-0x20))?;
            m.c.edx = m.add(m.c.edx, 0x0c);
            m.w32(m.bp(-0x20), m.c.edx)?;
            tree_pair::<E>(m)
        }
        0x1c6 => on(m, 0x14a, 0x0018_3e20, E + 0x1d1),
        _ => {
            if enabled(m, EDX) {
                m.c.eax = m.r32(CURSOR)?;
                m.w32(m.bp(-0x150), m.c.eax)?;
                m.c.ecx = m.r32(m.bp(-0x150))?;
                m.stamp(m.c.ecx, 0x0041_29fc, m.bp(-0x154), EAX)?;
                m.c.edx = m.r32(m.bp(-0x150))?;
                m.c.ecx = m.r32(m.bp(-0x150))?;
                m.c.ecx = m.add(m.c.ecx, 0x0c);
                m.w32(CURSOR, m.c.ecx)?;
            }
            m.c.esp = m.c.ebp;
            m.c.ebp = m.pop()?;
            m.c.esp = m.c.ebx;
            m.c.ebx = m.pop()?;
            m.ret(0x10)
        }
    }
}

fn tree_pair<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.bp(-0x20))?;
    m.cmp(m.c.eax, m.r32(m.bp(-0x28))?);
    if m.zf() {
        return tree_pairs_done::<E>(m);
    }
    m.c.ecx = m.bp(-0x140);
    m.push(m.c.ecx)?;
    m.c.edx = m.r32(m.bp(-0x20))?;
    m.c.eax = m.r32(m.c.edx)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.r32(m.bp(-0x40))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.ecx = m.r32(m.bp(-0x40))?;
    m.call_at(m.c.edx.wrapping_add(0x34), E + 0x13b)
}

fn tree_pairs_done<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(CURSOR)?;
    m.cmp(m.c.eax, m.r32(LIMIT)?);
    m.c.ecx = m.c.ecx & !0xff | u32::from(m.below());
    m.push(m.c.ecx)?;
    m.c.ecx = m.bp(-0x14a);
    m.call(0x0018_3e30, E + 0x1c6)
}
