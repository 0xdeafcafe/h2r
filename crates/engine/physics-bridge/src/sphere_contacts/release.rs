//! Agent and contact array teardown, and the welder's shape test.

use super::frame::{drop_stack, link};
use crate::shape_math::{M, Step};

const MEMORY: u32 = 0x48_0118;
const ARRAY_CLASS: u32 = 0x12;

/// Drop the agent's contact point from its manager, then delete the agent.
pub(super) fn agent(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_0070 => {
            m.push(pc, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.test(0);
            m.c.eax = u32::from(m.r16(0x2f_0075, m.c.esi.wrapping_add(0xc))?);
            m.cmp16(m.c.eax as u16, 0xffff);
            if m.zero_flag() {
                return delete(m);
            }
            m.c.ecx = m.r32(0x2f_007f, m.c.esi.wrapping_add(8))?;
            m.c.edx = m.r32(0x2f_0082, m.c.ecx)?;
            m.push(0x2f_0084, m.c.eax)?;
            let target = m.r32(0x2f_0085, m.c.edx.wrapping_add(8))?;
            m.call(0x2f_0085, target, 0x2f_0088)
        }
        0x2f_0088 => delete(m),
        _ => {
            m.c.esi = m.pop(0x2f_0090)?;
            m.ret(0x2f_0091, 0)
        }
    }
}

fn delete(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2f_0088, m.c.esi)?;
    m.push(0x2f_008a, 1)?;
    m.c.ecx = m.c.esi;
    let target = m.r32(0x2f_008e, m.c.eax)?;
    m.call(0x2f_008e, target, 0x2f_0090)
}

/// Free an array `(data, size, capacity)` of `1 << shift`-byte elements,
/// unless its top capacity bit says it was never allocated.
pub(super) fn array(m: &mut M, pc: u32, entry: u32, shift: u32) -> Step {
    if pc != entry {
        m.c.esi = m.pop(entry + 0x23)?;
        return m.ret(entry + 0x24, 0);
    }
    m.c.edx = m.c.ecx;
    m.c.eax = m.r32(entry + 2, m.c.edx.wrapping_add(8))?;
    m.test(m.c.eax);
    if m.sign_flag() {
        return m.ret(entry + 0x24, 0);
    }
    m.c.ecx = m.r32(entry + 9, MEMORY)?;
    m.push(entry + 0xf, m.c.esi)?;
    m.c.esi = m.r32(entry + 0x10, m.c.ecx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(entry + 0x17, ARRAY_CLASS)?;
    m.c.eax = m.shl(m.c.eax, shift);
    m.push(entry + 0x1c, m.c.eax)?;
    m.c.eax = m.r32(entry + 0x1d, m.c.edx)?;
    m.push(entry + 0x1f, m.c.eax)?;
    let target = m.r32(entry + 0x20, m.c.esi.wrapping_add(0x14))?;
    m.call(entry + 0x20, target, entry + 0x23)
}

/// Release the welder's working storage, last in first out when the thread's
/// stack block allows it, then its array of 48-byte contacts.
pub(super) fn welder_storage(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_af50 => release_storage(m),
        0x2f_afa2 => release_contacts(m),
        _ => unlinked(m),
    }
}

fn release_storage(m: &mut M) -> Step {
    link(m, 0x2f_af50, 0x37_4d68)?;
    m.push(0x2f_af65, m.c.ecx)?;
    m.push(0x2f_af66, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.push(0x2f_af69, m.c.edi)?;
    m.w32(0x2f_af6a, m.sp(8), m.c.esi)?;
    m.c.eax = m.r32(0x2f_af6e, m.c.esi.wrapping_add(0x10))?;
    m.c.edx = m.r32(0x2f_af71, m.c.esi.wrapping_add(0xc))?;
    m.c.ecx = m.r32(0x2f_af74, MEMORY)?;
    m.c.eax = m.c.eax.wrapping_mul(3);
    m.c.eax = m.shl(m.c.eax, 4);
    m.c.eax = m.add(m.c.eax, 0xf);
    m.c.eax = m.and(m.c.eax, 0xffff_fff0);
    let empty = m.zero_flag();
    m.w32(0x2f_af86, m.sp(0x14), 0)?;
    if !empty {
        m.c.edi = m.r32(0x2f_af90, m.c.ecx.wrapping_add(0x14))?;
        m.cmp(m.c.edx, m.c.edi);
        if m.zero_flag() || !m.test(m.c.edi) {
            m.c.edi = m.r32(0x2f_af9b, m.c.ecx)?;
            m.push(0x2f_af9d, m.c.eax)?;
            m.push(0x2f_af9e, m.c.edx)?;
            let target = m.r32(0x2f_af9f, m.c.edi.wrapping_add(0x28))?;
            return m.call(0x2f_af9f, target, 0x2f_afa2);
        }
    }
    let (used, free) = (m.c.ecx.wrapping_add(8), m.c.ecx.wrapping_add(0xc));
    m.c.edi = m.r32(0x2f_afa4, used)?;
    m.c.edx = m.r32(0x2f_afa7, free)?;
    m.c.edi = m.sub(m.c.edi, m.c.eax);
    m.c.edx = m.add(m.c.edx, m.c.eax);
    m.w32(0x2f_afae, used, m.c.edi)?;
    m.w32(0x2f_afb1, free, m.c.edx)?;
    release_contacts(m)
}

fn release_contacts(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2f_afb4, m.c.esi.wrapping_add(8))?;
    m.test(m.c.eax);
    m.w32(0x2f_afb9, m.sp(0x14), u32::MAX)?;
    if m.sign_flag() {
        return unlinked(m);
    }
    m.c.ecx = m.r32(0x2f_afc3, MEMORY)?;
    m.c.edx = m.r32(0x2f_afc9, m.c.ecx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.c.eax = m.c.eax.wrapping_mul(3);
    m.push(0x2f_afd3, ARRAY_CLASS)?;
    m.c.eax = m.shl(m.c.eax, 4);
    m.push(0x2f_afd8, m.c.eax)?;
    m.c.eax = m.r32(0x2f_afd9, m.c.esi)?;
    m.push(0x2f_afdb, m.c.eax)?;
    let target = m.r32(0x2f_afdc, m.c.edx.wrapping_add(0x14))?;
    m.call(0x2f_afdc, target, 0x2f_afdf)
}

fn unlinked(m: &mut M) -> Step {
    m.c.ecx = m.stack(0x2f_afdf, 0xc)?;
    m.c.edi = m.pop(0x2f_afe3)?;
    m.c.esi = m.pop(0x2f_afe4)?;
    m.w32(0x2f_afe5, m.c.fs_base, m.c.ecx)?;
    drop_stack(m, 0x10);
    m.ret(0x2f_afef, 0)
}

/// Whether the dispatcher's entry for a pair of shape types is the standard
/// convex welder test, `(out, table, type a, type b)`.
pub(super) fn uses_convex_test(m: &mut M, _: u32) -> Step {
    m.c.eax = m.stack(0x2f_98a0, 0xc)?;
    m.c.ecx = m.stack(0x2f_98a4, 0x10)?;
    m.c.eax = m.shl(m.c.eax, 5);
    m.c.eax = m.add(m.c.eax, m.c.ecx);
    m.c.ecx = m.stack(0x2f_98ad, 8)?;
    let slot =
        m.c.ecx
            .wrapping_add(m.c.eax.wrapping_mul(4))
            .wrapping_add(0x18c);
    let test = m.r32(0x2f_98b1, slot)?;
    m.cmp(test, 0x2e_e390);
    let standard = m.zero_flag();
    m.c.eax = m.stack(0x2f_98bc, 4)?;
    let at = if standard { 0x2f_98c2 } else { 0x2f_98c6 };
    m.w8(at, m.c.eax, standard.into())?;
    m.ret(at + 3, 0)
}
