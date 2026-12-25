//! `hkSimpleConstraintContactMgr` and the contact points of the simple
//! contact constraint. Point ids index a byte table of slots, `0xff` free.

use super::{
    BUILD_CONTACT_JACOBIAN, FIRE_POINT_PROCESSED, FIRE_POINT_REMOVED, FREE_CONTACT_POINT,
    GET_ALL_USED_IDS, INIT_PROCESS_EVENT, INIT_REMOVAL_EVENT, NEW_ID, RESERVE, RESERVE_MORE,
    WORLD_REMOVE_CONSTRAINT,
};
use crate::shape_math::{M, R, Step};

const FREE_SLOT: u8 = 0xff;
/// A contact point's properties are seven words.
const PROPERTIES: u32 = 0x1c;
const CAPACITY: u32 = 0x7fff_ffff;

pub(super) fn get_contact_point(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r16(0x31_8f10, m.sp(4))?.into();
    m.c.edx = m.r32(0x31_8f15, m.c.ecx.wrapping_add(0x30))?;
    m.c.eax = m.r8(0x31_8f18, m.c.edx.wrapping_add(m.c.eax))?.into();
    m.c.edx = m.r32(0x31_8f1c, m.c.ecx.wrapping_add(0x44))?;
    m.c.eax <<= 5;
    m.c.eax = m.add(m.c.eax, m.c.edx);
    m.ret(0x31_8f24, 4)
}

pub(super) fn get_contact_point_properties(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r16(0x31_8f30, m.sp(4))?.into();
    m.c.edx = m.r32(0x31_8f35, m.c.ecx.wrapping_add(0x30))?;
    m.c.eax = m.r8(0x31_8f38, m.c.edx.wrapping_add(m.c.eax))?.into();
    m.c.edx = m.r32(0x31_8f3c, m.c.ecx.wrapping_add(0xa0))?;
    m.c.eax = m.imul(m.c.eax, PROPERTIES);
    m.c.eax = m.add(m.c.eax, m.c.edx);
    m.ret(0x31_8f47, 4)
}

/// Appends every id in use to the `hkArray<hkUint16>` argument.
pub(super) fn get_all_used_ids(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_8f50 {
        m.push(pc, m.c.ebx)?;
        m.c.ebx = m.c.ecx;
        m.c.eax = m.r32(0x31_8f53, m.c.ebx.wrapping_add(4))?;
        m.push(0x31_8f56, m.c.edi)?;
        m.c.edi = 0;
        m.test(m.c.eax);
        if (m.c.eax as i32) <= 0 {
            return used_ids_return(m);
        }
        m.push(0x31_8f5d, m.c.esi)?;
        m.c.esi = m.stack(0x31_8f5e, 0x10)?;
    } else {
        m.c.esp = m.add(m.c.esp, 8);
        append_id(m)?;
        if !next_id(m)? {
            return used_ids_end(m);
        }
    }
    // As many ids as the table holds.
    loop {
        m.c.eax = m.r32(0x31_8f62, m.c.ebx)?;
        let slot = m.r8(0x31_8f64, m.c.edi.wrapping_add(m.c.eax))?;
        m.cmp8(slot, FREE_SLOT);
        if !m.zero_flag() {
            m.c.ecx = m.r32(0x31_8f6a, m.c.esi.wrapping_add(8))?;
            m.c.eax = m.r32(0x31_8f6d, m.c.esi.wrapping_add(4))?;
            m.c.ecx = m.and(m.c.ecx, CAPACITY);
            m.cmp(m.c.eax, m.c.ecx);
            if m.zero_flag() {
                m.push(0x31_8f7a, 2)?;
                m.push(0x31_8f7c, m.c.esi)?;
                return m.call(0x31_8f7d, RESERVE_MORE, 0x31_8f82);
            }
            append_id(m)?;
        }
        if !next_id(m)? {
            return used_ids_end(m);
        }
    }
}

fn append_id(m: &mut M) -> R {
    m.c.edx = m.r32(0x31_8f85, m.c.esi.wrapping_add(4))?;
    m.c.eax = m.r32(0x31_8f88, m.c.esi)?;
    let slot = m.c.eax.wrapping_add(m.c.edx.wrapping_mul(2));
    m.w16(0x31_8f8a, slot, m.c.edi as u16)?;
    let count = m.c.esi.wrapping_add(4);
    let value = m.r32(0x31_8f8e, count)?;
    let value = m.inc(value);
    m.w32(0x31_8f8e, count, value)
}

fn next_id(m: &mut M) -> R<bool> {
    m.c.eax = m.r32(0x31_8f91, m.c.ebx.wrapping_add(4))?;
    m.c.edi = m.inc(m.c.edi);
    m.cmp(m.c.edi, m.c.eax);
    Ok(m.less())
}

fn used_ids_end(m: &mut M) -> Step {
    m.c.esi = m.pop(0x31_8f99)?;
    used_ids_return(m)
}

fn used_ids_return(m: &mut M) -> Step {
    m.c.edi = m.pop(0x31_8f9a)?;
    m.c.ebx = m.pop(0x31_8f9b)?;
    m.ret(0x31_8f9c, 4)
}

pub(super) fn get_all_contact_point_ids(m: &mut M, _: u32) -> Step {
    m.c.ecx = m.add(m.c.ecx, 0x30);
    m.jump(0x31_8fa3, GET_ALL_USED_IDS)
}

/// Tells both entities' listeners that a point goes, frees it, and takes the
/// constraint out of the world with its last point.
pub(super) fn remove_contact_point(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_8e60 => {
            m.c.esp = m.sub(m.c.esp, 0x14);
            m.push(0x31_8e63, m.c.ebx)?;
            m.push(0x31_8e64, m.c.ebp)?;
            m.c.ebp = m.stack(0x31_8e65, 0x20)?;
            m.push(0x31_8e69, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.r32(0x31_8e6c, m.c.esi.wrapping_add(8))?;
            m.c.ebx = m.r32(0x31_8e6f, m.c.esi.wrapping_add(0x20))?;
            m.push(0x31_8e72, m.c.edi)?;
            m.c.edi = m.r32(0x31_8e73, m.c.esi.wrapping_add(0x1c))?;
            m.c.eax = m.sp(0x10);
            m.push(0x31_8e7a, m.c.eax)?;
            m.push(0x31_8e7b, m.c.ecx)?;
            m.w16(0x31_8e7c, m.sp(0x18), m.c.ebp as u16)?;
            m.w32(0x31_8e81, m.sp(0x1c), m.c.esi)?;
            m.w32(0x31_8e85, m.sp(0x20), m.c.edi)?;
            m.w32(0x31_8e89, m.sp(0x24), m.c.ebx)?;
            m.call(0x31_8e8d, INIT_REMOVAL_EVENT, 0x31_8e92)
        }
        0x31_8e92 => {
            m.c.eax = m.r32(pc, m.c.edi.wrapping_add(0x64))?;
            m.c.esp = m.add(m.c.esp, 8);
            if m.test(m.c.eax) {
                m.c.edx = m.sp(0x10);
                m.push(0x31_8ea0, m.c.edx)?;
                m.push(0x31_8ea1, m.c.edi)?;
                return m.call(0x31_8ea2, FIRE_POINT_REMOVED, 0x31_8ea7);
            }
            removed_from_b(m)
        }
        0x31_8ea7 => {
            m.c.esp = m.add(m.c.esp, 8);
            removed_from_b(m)
        }
        0x31_8ebc => {
            m.c.esp = m.add(m.c.esp, 8);
            free_removed(m)
        }
        0x31_8eca => {
            m.c.eax = m.r32(pc, m.c.esi.wrapping_add(0xa4))?;
            if m.test(m.c.eax) {
                return removed_return(m);
            }
            m.c.eax = m.r32(0x31_8ed4, m.c.esi.wrapping_add(8))?;
            m.c.ebx = m.r8(0x31_8ed7, m.c.eax.wrapping_add(0x12c))? as i8 as u32;
            m.push(0x31_8ede, m.c.edi)?;
            m.c.ecx = m.sp(0x2c);
            m.w8(0x31_8ee3, m.c.eax.wrapping_add(0x12c), 0)?;
            m.push(0x31_8eea, m.c.ecx)?;
            m.c.ecx = m.r32(0x31_8eeb, m.c.esi.wrapping_add(8))?;
            m.call(0x31_8eee, WORLD_REMOVE_CONSTRAINT, 0x31_8ef3)
        }
        _ => {
            m.c.edx = m.r32(0x31_8ef3, m.c.esi.wrapping_add(8))?;
            m.w8(0x31_8ef6, m.c.edx.wrapping_add(0x12c), m.c.ebx as u8)?;
            removed_return(m)
        }
    }
}

fn removed_from_b(m: &mut M) -> Step {
    m.c.eax = m.r32(0x31_8eaa, m.c.ebx.wrapping_add(0x64))?;
    if m.test(m.c.eax) {
        m.c.eax = m.sp(0x10);
        m.push(0x31_8eb5, m.c.eax)?;
        m.push(0x31_8eb6, m.c.ebx)?;
        return m.call(0x31_8eb7, FIRE_POINT_REMOVED, 0x31_8ebc);
    }
    free_removed(m)
}

fn free_removed(m: &mut M) -> Step {
    m.c.edi = m.c.esi.wrapping_add(0x10);
    m.push(0x31_8ec2, m.c.ebp)?;
    m.c.ecx = m.c.edi;
    m.call(0x31_8ec5, FREE_CONTACT_POINT, 0x31_8eca)
}

fn removed_return(m: &mut M) -> Step {
    m.c.edi = m.pop(0x31_8efc)?;
    m.c.esi = m.pop(0x31_8efd)?;
    m.c.ebp = m.pop(0x31_8efe)?;
    m.c.ebx = m.pop(0x31_8eff)?;
    m.c.esp = m.add(m.c.esp, 0x14);
    m.ret(0x31_8f03, 4)
}

/// Copies the step's contact points into their slots; when the last pending
/// result arrives, sizes the next one and tells both entities' listeners.
pub(super) fn process_contact(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_8fb0 => collect(m),
        0x31_9045 => {
            m.c.eax = m.r32(pc, m.c.esi.wrapping_add(0x64))?;
            m.c.esp = m.add(m.c.esp, 8);
            if m.test(m.c.eax) {
                m.c.ecx = m.sp(0x10);
                m.push(0x31_9053, m.c.ecx)?;
                m.push(0x31_9054, m.c.esi)?;
                return m.call(0x31_9055, FIRE_POINT_PROCESSED, 0x31_905a);
            }
            processed_by_b(m)
        }
        0x31_905a => {
            m.c.esp = m.add(m.c.esp, 8);
            processed_by_b(m)
        }
        _ => {
            m.c.esp = m.add(m.c.esp, 8);
            m.c.ebp = m.pop(0x31_9072)?;
            processed_return(m)
        }
    }
}

fn processed_by_b(m: &mut M) -> Step {
    m.c.eax = m.r32(0x31_905d, m.c.ebp.wrapping_add(0x64))?;
    if m.test(m.c.eax) {
        m.c.edx = m.sp(0x10);
        m.push(0x31_9068, m.c.edx)?;
        m.push(0x31_9069, m.c.ebp)?;
        return m.call(0x31_906a, FIRE_POINT_PROCESSED, 0x31_906f);
    }
    m.c.ebp = m.pop(0x31_9072)?;
    processed_return(m)
}

fn processed_return(m: &mut M) -> Step {
    m.c.edi = m.pop(0x31_9073)?;
    m.c.esi = m.pop(0x31_9074)?;
    m.c.ebx = m.pop(0x31_9075)?;
    m.c.esp = m.add(m.c.esp, 0x14);
    m.ret(0x31_9079, 0x10)
}

fn collect(m: &mut M) -> Step {
    m.c.eax = m.stack(0x31_8fb0, 0x10)?;
    m.c.eax = m.r32(0x31_8fb4, m.c.eax)?;
    m.c.edx = m.r32(0x31_8fb6, m.c.eax)?;
    m.c.eax = m.r32(0x31_8fb8, m.c.eax.wrapping_add(4))?;
    m.c.esp = m.sub(m.c.esp, 0x14);
    m.c.eax = m.dec(m.c.eax);
    m.push(0x31_8fbf, m.c.ebx)?;
    m.push(0x31_8fc0, m.c.esi)?;
    m.push(0x31_8fc1, m.c.edi)?;
    if !m.sign_flag() {
        m.c.esi = m.c.eax.wrapping_add(1);
        // As many points as the result holds.
        loop {
            copy_point(m)?;
            if m.zero_flag() {
                break;
            }
        }
    }
    let pending = m.c.ecx.wrapping_add(0xc);
    let value = m.r32(0x31_8ff7, pending)?;
    let left = m.dec(value);
    m.w32(0x31_8ff7, pending, left)?;
    if !m.zero_flag() {
        return processed_return(m);
    }
    m.c.edi = m.stack(0x31_8ffc, 0x24)?;
    m.c.ebx = m.stack(0x31_9000, 0x28)?;
    m.c.esi = m.r32(0x31_9004, m.c.edi.wrapping_add(0x20))?;
    m.push(0x31_9007, m.c.ebp)?;
    m.c.ebp = m.r32(0x31_9008, m.c.ebx.wrapping_add(0x20))?;
    let b = m.r16(0x31_900b, m.c.ebp.wrapping_add(0x5c))?;
    m.c.eax = m.c.eax & !0xffff | u32::from(b);
    m.c.edx = 0;
    m.test(0);
    let a = m.r16(0x31_9011, m.c.esi.wrapping_add(0x5c))?;
    m.c.edx = a.into();
    m.cmp16(a, b);
    // The smaller of the two entities' listener counts.
    if a < b {
        m.c.eax = m.c.edx;
    }
    m.c.edx = m.c.eax & 0xffff;
    m.c.eax = m.stack(0x31_901f, 0x34)?;
    m.c.edx = m.inc(m.c.edx);
    m.w32(0x31_9024, m.c.ecx.wrapping_add(0xc), m.c.edx)?;
    m.c.edx = m.sp(0x10);
    m.w32(0x31_902b, m.sp(0x1c), m.c.eax)?;
    m.c.eax = m.r32(0x31_902f, m.c.ecx.wrapping_add(8))?;
    m.push(0x31_9032, m.c.edx)?;
    m.push(0x31_9033, m.c.eax)?;
    m.w32(0x31_9034, m.sp(0x18), m.c.ecx)?;
    m.w32(0x31_9038, m.sp(0x1c), m.c.edi)?;
    m.w32(0x31_903c, m.sp(0x20), m.c.ebx)?;
    m.call(0x31_9040, INIT_PROCESS_EVENT, 0x31_9045)
}

/// One 0x30-byte result point: its id picks the slot, its first eight words
/// are the contact point.
fn copy_point(m: &mut M) -> R {
    m.c.eax = m.r16(0x31_8fd0, m.c.edx.wrapping_add(0x20))?.into();
    m.c.edi = m.r32(0x31_8fd4, m.c.ecx.wrapping_add(0x30))?;
    m.c.eax = m.r8(0x31_8fd7, m.c.eax.wrapping_add(m.c.edi))?.into();
    m.c.ebx = m.r32(0x31_8fdb, m.c.ecx.wrapping_add(0x44))?;
    m.load_ps(0x31_8fde, 0, m.c.edx)?;
    m.c.eax <<= 5;
    m.c.eax = m.add(m.c.eax, m.c.ebx);
    m.store_ps(0x31_8fe6, 0, m.c.eax)?;
    m.load_ps(0x31_8fe9, 0, m.c.edx.wrapping_add(0x10))?;
    m.c.edx = m.add(m.c.edx, 0x30);
    m.c.esi = m.dec(m.c.esi);
    m.store_ps(0x31_8ff1, 0, m.c.eax.wrapping_add(0x10))
}

/// Removes a point's properties, keeping them dense, and renumbers the slots
/// above it.
pub(super) fn free_contact_point(m: &mut M, pc: u32) -> Step {
    if pc != 0x31_bc90 {
        m.c.eax = m.r32(0x31_bd76, m.c.ebx.wrapping_add(0x50))?;
        m.c.esi = m.pop(0x31_bd79)?;
        m.c.eax = m.or(m.c.eax, 5);
        m.c.ebp = m.pop(0x31_bd7d)?;
        m.w32(0x31_bd7e, m.c.ebx.wrapping_add(0x50), m.c.eax)?;
        m.c.ebx = m.pop(0x31_bd81)?;
        m.c.esp = m.add(m.c.esp, 0x10);
        return m.ret(0x31_bd85, 4);
    }
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.eax = m.r16(0x31_bc93, m.sp(0x14))?.into();
    m.push(0x31_bc98, m.c.ebx)?;
    m.c.ebx = m.c.ecx;
    m.c.ecx = m.r32(0x31_bc9b, m.c.ebx.wrapping_add(0x20))?;
    m.c.eax = m.add(m.c.eax, m.c.ecx);
    m.push(0x31_bca0, m.c.ebp)?;
    m.push(0x31_bca1, m.c.esi)?;
    m.c.esi = m.r8(0x31_bca2, m.c.eax)?.into();
    m.w8(0x31_bca5, m.c.eax, FREE_SLOT)?;
    m.c.ebp = m.r32(0x31_bca8, m.c.ebx.wrapping_add(0x94))?;
    m.c.eax = 0;
    m.test(0);
    m.cmp(m.c.ebp, 2);
    let two = m.zero_flag();
    m.w32(0x31_bcb3, m.sp(0x20), m.c.esi)?;
    for (pc, offset) in [
        (0x31_bcb7, 0xc),
        (0x31_bcbb, 0x10),
        (0x31_bcbf, 0x14),
        (0x31_bcc3, 0x18),
    ] {
        m.w32(pc, m.sp(offset), 0)?;
    }
    if two {
        m.w32(0x31_bcc9, m.sp(0x14), 4)?;
        m.w32(0x31_bcd1, m.sp(0x10), 0x20)?;
        m.w32(0x31_bcd9, m.sp(0x18), 1)?;
    }
    m.c.ebp = m.dec(m.c.ebp);
    m.cmp(m.c.esi, m.c.ebp);
    if m.less() {
        close_gap(m)?;
    }
    m.c.ecx = m.r32(0x31_bd10, m.c.ebx.wrapping_add(0x90))?;
    m.c.edx = m.c.esi;
    m.c.edx = m.imul(m.c.edx, PROPERTIES);
    let flag = m.c.ecx.wrapping_add(m.c.edx).wrapping_add(0x18);
    m.w16(0x31_bd1b, flag, m.c.eax as u16)?;
    m.w32(0x31_bd20, m.c.ebx.wrapping_add(0x94), m.c.ebp)?;
    let count = m.c.ebx.wrapping_add(0x38);
    let value = m.r32(0x31_bd26, count)?;
    let left = m.dec(value);
    m.w32(0x31_bd26, count, left)?;
    renumber(m)?;

    m.c.eax = m.stack(0x31_bd49, 0x10)?;
    m.c.ecx = m.stack(0x31_bd4d, 0x14)?;
    m.c.ebp = m.stack(0x31_bd51, 0x18)?;
    m.c.eax = m.add(m.c.eax, 0x30);
    m.c.ecx = m.add(m.c.ecx, 4);
    m.w32(0x31_bd5b, m.sp(0x10), m.c.eax)?;
    m.w32(0x31_bd5f, m.sp(0x14), m.c.ecx)?;
    m.c.ecx = m.r32(0x31_bd63, m.c.ebx.wrapping_add(0x14))?;
    m.c.eax = m.sp(0xc);
    m.c.ebp = m.inc(m.c.ebp);
    m.push(0x31_bd6b, m.c.eax)?;
    m.w32(0x31_bd6c, m.sp(0x1c), m.c.ebp)?;
    m.c.edx = m.r32(0x31_bd70, m.c.ecx)?;
    m.push(0x31_bd72, m.c.ebx)?;
    m.call_slot(0x31_bd73, m.c.edx, 0xc, 0x31_bd76)
}

/// Moves the properties above the freed one down by one.
fn close_gap(m: &mut M) -> R {
    m.c.eax = m.c.esi;
    m.c.edx = m.c.ebp;
    m.c.eax = m.imul(m.c.eax, PROPERTIES);
    m.c.edx = m.sub(m.c.edx, m.c.esi);
    m.push(0x31_bcef, m.c.edi)?;
    // As many records as sit above the freed one.
    loop {
        m.c.ecx = m.r32(0x31_bcf0, m.c.ebx.wrapping_add(0x90))?;
        m.c.edi = m.c.eax.wrapping_add(m.c.ecx);
        m.c.esi = m.c.edi.wrapping_add(PROPERTIES);
        m.c.ecx = 7;
        m.c.eax = m.add(m.c.eax, PROPERTIES);
        m.c.edx = m.dec(m.c.edx);
        m.rep_movsd(0x31_bd05)?;
        if m.zero_flag() {
            break;
        }
    }
    m.c.esi = m.stack(0x31_bd09, 0x24)?;
    m.c.eax = 0;
    m.test(0);
    m.c.edi = m.pop(0x31_bd0f)?;
    Ok(())
}

/// Every slot above the freed one now names the record below.
fn renumber(m: &mut M) -> R {
    m.c.eax = m.r32(0x31_bd29, m.c.ebx.wrapping_add(0x24))?;
    m.c.eax = m.dec(m.c.eax);
    // As many ids as the table holds.
    while !m.sign_flag() {
        m.c.edx = m.r32(0x31_bd30, m.c.ebx.wrapping_add(0x20))?;
        let slot = m.r8(0x31_bd33, m.c.edx.wrapping_add(m.c.eax))?;
        m.c.ecx = m.c.ecx & !0xff | u32::from(slot);
        m.c.edx = m.add(m.c.edx, m.c.eax);
        m.cmp8(slot, FREE_SLOT);
        if !m.zero_flag() {
            m.c.ecx = slot.into();
            m.cmp(m.c.ecx, m.c.esi);
            if !m.zero_flag() && !m.less() {
                let value = m.r8(0x31_bd44, m.c.edx)?;
                m.w8(0x31_bd44, m.c.edx, value.wrapping_sub(1))?;
            }
        }
        m.c.eax = m.dec(m.c.eax);
    }
    Ok(())
}

/// The sizes grow with the point count; two points or more add a row.
pub(super) fn contact_constraint_info(m: &mut M, _: u32) -> Step {
    m.c.eax = m.stack(0x31_bd90, 4)?;
    let out = m.c.eax;
    let at = |offset: u32| out.wrapping_add(offset);
    m.c.edx = 0;
    m.test(0);
    m.w32(0x31_bd96, out, 0)?;
    m.w32(0x31_bd98, at(4), 0)?;
    m.w32(0x31_bd9b, at(0xc), 0)?;
    m.w32(0x31_bd9e, at(8), 0x18)?;
    m.c.ecx = m.r32(0x31_bda5, m.c.ecx.wrapping_add(0x94))?;
    let points = m.c.ecx;
    m.c.edx = points.wrapping_mul(3) << 4;
    m.c.edx = m.add(m.c.edx, 0x80);
    m.push(0x31_bdb7, m.c.esi)?;
    m.w32(0x31_bdb8, out, m.c.edx)?;
    m.c.edx = points.wrapping_add(2);
    m.c.esi = m.c.edx.wrapping_mul(3);
    m.push(0x31_bdc0, m.c.edi)?;
    m.c.esi = m.shl(m.c.esi, 4);
    m.cmp(points, 2);
    let many = !m.less();
    m.c.edi = points.wrapping_mul(4).wrapping_add(0x2c);
    m.w32(0x31_bdce, at(4), m.c.esi)?;
    m.w32(0x31_bdd1, at(8), m.c.edi)?;
    m.w32(0x31_bdd4, at(0xc), m.c.edx)?;
    if many {
        m.c.esi = m.add(m.c.esi, 0x20);
        m.c.edi = m.add(m.c.edi, 4);
        m.c.edx = m.inc(m.c.edx);
        m.w32(0x31_bde0, at(4), m.c.esi)?;
        m.w32(0x31_bde3, at(8), m.c.edi)?;
        m.w32(0x31_bde6, at(0xc), m.c.edx)?;
    }
    m.c.edi = m.pop(0x31_bde9)?;
    m.c.esi = m.pop(0x31_bdea)?;
    m.ret(0x31_bdeb, 4)
}

pub(super) fn build_jacobian(m: &mut M, pc: u32) -> Step {
    if pc != 0x31_bdf0 {
        m.c.esp = m.add(m.c.esp, 0x18);
        return m.ret(0x31_be15, 8);
    }
    m.c.eax = m.stack(0x31_bdf0, 8)?;
    m.c.edx = m.stack(0x31_bdf4, 4)?;
    m.push(0x31_bdf8, m.c.eax)?;
    m.push(0x31_bdf9, m.c.edx)?;
    m.c.edx = m.r32(0x31_bdfa, m.c.ecx.wrapping_add(0x90))?;
    m.c.eax = m.c.ecx.wrapping_add(0x50);
    m.push(0x31_be03, m.c.eax)?;
    m.c.eax = m.r32(0x31_be04, m.c.ecx.wrapping_add(0x38))?;
    m.c.ecx = m.r32(0x31_be07, m.c.ecx.wrapping_add(0x34))?;
    m.push(0x31_be0a, m.c.edx)?;
    m.push(0x31_be0b, m.c.eax)?;
    m.push(0x31_be0c, m.c.ecx)?;
    m.call(0x31_be0d, BUILD_CONTACT_JACOBIAN, 0x31_be12)
}

/// Gives `record` the last free id, or appends one.
pub(super) fn new_id(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_be20 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.c.edx = m.r32(0x31_be23, m.c.esi.wrapping_add(4))?;
        m.c.eax = m.c.edx.wrapping_sub(1);
        m.test(m.c.eax);
        if (m.c.eax as i32) >= 0 {
            m.c.ecx = m.r32(0x31_be2d, m.c.esi)?;
            // As many ids as the table holds.
            loop {
                let slot = m.r8(0x31_be30, m.c.ecx.wrapping_add(m.c.eax))?;
                m.cmp8(slot, FREE_SLOT);
                if m.zero_flag() {
                    return reuse_id(m);
                }
                m.c.eax = m.dec(m.c.eax);
                if m.sign_flag() {
                    break;
                }
            }
        }
        m.c.eax = m.r32(0x31_be39, m.c.esi.wrapping_add(8))?;
        m.c.eax = m.and(m.c.eax, CAPACITY);
        m.cmp(m.c.edx, m.c.eax);
        if m.zero_flag() {
            m.push(0x31_be45, 1)?;
            m.push(0x31_be47, m.c.esi)?;
            return m.call(0x31_be48, RESERVE_MORE, 0x31_be4d);
        }
    } else {
        m.c.esp = m.add(m.c.esp, 8);
    }
    m.c.edx = m.r32(0x31_be50, m.c.esi.wrapping_add(4))?;
    m.c.ecx = m.r32(0x31_be53, m.c.esi)?;
    let record = m.r8(0x31_be55, m.sp(8))?;
    m.c.eax = m.c.eax & !0xff | u32::from(record);
    m.w8(0x31_be59, m.c.ecx.wrapping_add(m.c.edx), record)?;
    m.c.eax = m.r32(0x31_be5c, m.c.esi.wrapping_add(4))?;
    m.c.eax = m.inc(m.c.eax);
    m.w32(0x31_be60, m.c.esi.wrapping_add(4), m.c.eax)?;
    m.c.esi = m.c.eax;
    m.c.eax = m.c.esi.wrapping_sub(1);
    m.c.esi = m.pop(0x31_be68)?;
    m.ret(0x31_be69, 4)
}

fn reuse_id(m: &mut M) -> Step {
    let record = m.r8(0x31_be6c, m.sp(8))?;
    m.c.edx = m.c.edx & !0xff | u32::from(record);
    m.c.esi = m.pop(0x31_be70)?;
    m.w8(0x31_be71, m.c.ecx.wrapping_add(m.c.eax), record)?;
    m.ret(0x31_be74, 4)
}

/// Appends a contact point and its properties and returns both with a new id.
pub(super) fn allocate_contact_point(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_be80 => resize_constraint(m),
        0x31_bed7 => grow_points(m),
        0x31_bf08 => {
            m.c.edx = m.stack(pc, 0x1c)?;
            m.c.esp = m.add(m.c.esp, 0xc);
            add_point(m)
        }
        0x31_bf53 => {
            m.c.edx = m.stack(pc, 0x1c)?;
            m.c.ecx = m.stack(0x31_bf57, 0x20)?;
            m.c.esp = m.add(m.c.esp, 0xc);
            insert_properties(m)
        }
        _ => {
            m.c.edi = m.pop(0x31_bfef)?;
            m.c.esi = m.pop(0x31_bff0)?;
            m.c.ebp = m.pop(0x31_bff1)?;
            m.c.ebx = m.pop(0x31_bff2)?;
            m.c.esp = m.add(m.c.esp, 0x24);
            m.ret(0x31_bff6, 8)
        }
    }
}

/// Tells the constraint's owner the sizes the extra point adds.
fn resize_constraint(m: &mut M) -> Step {
    m.c.esp = m.sub(m.c.esp, 0x24);
    m.push(0x31_be83, m.c.ebx)?;
    m.push(0x31_be84, m.c.ebp)?;
    m.c.ebx = m.c.ecx;
    m.c.eax = m.r32(0x31_be87, m.c.ebx.wrapping_add(0x94))?;
    m.push(0x31_be8d, m.c.esi)?;
    m.push(0x31_be8e, m.c.edi)?;
    m.c.edi = m.c.eax.wrapping_mul(3) << 4;
    m.c.edi = m.add(m.c.edi, 0xb0);
    (m.c.edx, m.c.ecx, m.c.esi) = (0, 0, 0);
    m.cmp(m.c.eax, 1);
    let second = m.zero_flag();
    m.w32(0x31_bea4, m.sp(0x24), m.c.edi)?;
    if second {
        (m.c.ecx, m.c.edx, m.c.esi) = (4, 0x20, m.c.eax);
    }
    m.c.edx = m.add(m.c.edx, 0x30);
    m.c.ecx = m.add(m.c.ecx, 4);
    m.w32(0x31_bebc, m.sp(0x28), m.c.edx)?;
    m.w32(0x31_bec0, m.sp(0x2c), m.c.ecx)?;
    m.c.ecx = m.r32(0x31_bec4, m.c.ebx.wrapping_add(0x14))?;
    m.c.edx = m.sp(0x24);
    m.c.esi = m.inc(m.c.esi);
    m.push(0x31_becc, m.c.edx)?;
    m.w32(0x31_becd, m.sp(0x34), m.c.esi)?;
    m.c.eax = m.r32(0x31_bed1, m.c.ecx)?;
    m.push(0x31_bed3, m.c.ebx)?;
    m.call_slot(0x31_bed4, m.c.eax, 8, 0x31_bed7)
}

/// The doubled capacity, or `wanted` when that is more.
fn grown(m: &mut M, wanted: u32) {
    m.c.eax = m.add(m.c.eax, m.c.eax);
    m.cmp(wanted, m.c.eax);
    if !m.less() {
        m.c.eax = wanted;
    }
}

fn grow_points(m: &mut M) -> Step {
    let flags = m.c.ebx.wrapping_add(0x50);
    let value = m.r32(0x31_bed7, flags)?;
    let value = m.or(value, 6);
    m.w32(0x31_bed7, flags, value)?;
    m.c.esi = m.r32(0x31_bedb, m.c.ebx.wrapping_add(0x38))?;
    m.c.eax = m.r32(0x31_bede, m.c.ebx.wrapping_add(0x3c))?;
    m.c.edx = m.r32(0x31_bee1, m.c.ebx.wrapping_add(0x38))?;
    m.c.edi = m.c.ebx.wrapping_add(0x34);
    m.c.ebp = m.c.esi.wrapping_add(1);
    m.c.eax = m.and(m.c.eax, CAPACITY);
    m.cmp(m.c.eax, m.c.ebp);
    let short = m.less();
    m.w32(0x31_bef1, m.sp(0x10), m.c.edx)?;
    if short {
        grown(m, m.c.ebp);
        m.push(0x31_beff, 0x20)?;
        m.push(0x31_bf01, m.c.eax)?;
        m.push(0x31_bf02, m.c.edi)?;
        return m.call(0x31_bf03, RESERVE, 0x31_bf08);
    }
    add_point(m)
}

/// Counts the point, then makes room for its properties.
fn add_point(m: &mut M) -> Step {
    m.w32(0x31_bf0f, m.c.edi.wrapping_add(4), m.c.ebp)?;
    m.c.ebp = m.r32(0x31_bf12, m.c.edi)?;
    m.c.eax = m.r32(0x31_bf14, m.c.ebx.wrapping_add(0x94))?;
    m.c.esi = m.shl(m.c.esi, 5);
    m.c.esi = m.add(m.c.esi, m.c.ebp);
    m.c.ebp = m.c.ebx.wrapping_add(0x90);
    m.c.ecx = m.c.eax.wrapping_add(1);
    m.c.eax = m.sub(m.c.eax, m.c.edx);
    m.w32(0x31_bf2a, m.sp(0x18), m.c.eax)?;
    m.c.eax = m.r32(0x31_bf2e, m.c.ebp.wrapping_add(8))?;
    m.c.eax = m.and(m.c.eax, CAPACITY);
    m.cmp(m.c.eax, m.c.ecx);
    let short = m.less();
    m.w32(0x31_bf38, m.sp(0x20), m.c.esi)?;
    m.w32(0x31_bf3c, m.sp(0x14), m.c.ecx)?;
    if short {
        grown(m, m.c.ecx);
        m.push(0x31_bf4a, PROPERTIES)?;
        m.push(0x31_bf4c, m.c.eax)?;
        m.push(0x31_bf4d, m.c.ebp)?;
        return m.call(0x31_bf4e, RESERVE, 0x31_bf53);
    }
    insert_properties(m)
}

/// Opens the gap at the point's index, clears the new record and takes an id.
fn insert_properties(m: &mut M) -> Step {
    m.c.esi = m.r32(0x31_bf5e, m.c.ebp)?;
    m.c.eax = m.c.edx;
    m.c.eax = m.imul(m.c.eax, PROPERTIES);
    m.c.edi = m.c.esi.wrapping_add(m.c.eax);
    m.c.esi = m.stack(0x31_bf69, 0x18)?;
    m.c.esi = m.dec(m.c.esi);
    m.w32(0x31_bf6e, m.sp(0x1c), m.c.eax)?;
    if !m.sign_flag() {
        shift_up(m)?;
    }
    m.w32(0x31_bfb2, m.c.ebp.wrapping_add(4), m.c.ecx)?;
    m.c.ebp = m.r32(0x31_bfb5, m.c.ebp)?;
    m.c.ebp = m.add(m.c.ebp, m.c.eax);
    m.c.eax = 0;
    m.test(0);
    m.cmp(m.c.edx, 0);
    let first = m.zero_flag() || m.less();
    m.w32(0x31_bfbe, m.c.ebp, 0)?;
    m.w32(0x31_bfc1, m.c.ebp.wrapping_add(4), 0)?;
    m.w16(0x31_bfc4, m.c.ebp.wrapping_add(0x18), 0)?;
    if !first {
        let previous = m.r16(0x31_bfca, m.c.ebp.wrapping_sub(4))?;
        m.cmp16(previous, 0);
        if m.zero_flag() {
            m.w16(0x31_bfd0, m.c.ebp.wrapping_add(0x18), 1)?;
        }
    }
    m.c.eax = m.stack(0x31_bfd6, 0x38)?;
    m.c.ecx = m.stack(0x31_bfda, 0x20)?;
    m.w32(0x31_bfde, m.c.eax, m.c.ecx)?;
    m.c.eax = m.stack(0x31_bfe0, 0x3c)?;
    m.push(0x31_bfe4, m.c.edx)?;
    m.c.ecx = m.c.ebx.wrapping_add(0x20);
    m.w32(0x31_bfe8, m.c.eax, m.c.ebp)?;
    m.call(0x31_bfea, NEW_ID, 0x31_bfef)
}

/// Moves the records from the insertion point up by one, last first.
fn shift_up(m: &mut M) -> R {
    m.c.eax = m.c.esi;
    m.c.eax = m.imul(m.c.eax, PROPERTIES);
    m.c.ecx = m.c.edi.wrapping_add(PROPERTIES);
    m.c.edi = m.sub(m.c.edi, m.c.ecx);
    m.c.eax = m.add(m.c.eax, m.c.ecx);
    m.c.esi = m.inc(m.c.esi);
    m.w32(0x31_bf81, m.sp(0x18), m.c.edi)?;
    m.w32(0x31_bf85, m.sp(0x10), m.c.esi)?;
    // As many records as follow the insertion point.
    loop {
        m.c.esi = m.c.edi.wrapping_add(m.c.eax);
        m.c.edi = m.c.eax;
        m.c.ecx = 7;
        m.rep_movsd(0x31_bf9a)?;
        m.c.ecx = m.stack(0x31_bf9c, 0x10)?;
        m.c.eax = m.sub(m.c.eax, PROPERTIES);
        m.c.ecx = m.dec(m.c.ecx);
        m.w32(0x31_bfa4, m.sp(0x10), m.c.ecx)?;
        if m.zero_flag() {
            break;
        }
        m.c.edi = m.stack(0x31_bf8b, 0x18)?;
    }
    m.c.ecx = m.stack(0x31_bfaa, 0x14)?;
    m.c.eax = m.stack(0x31_bfae, 0x1c)?;
    Ok(())
}
