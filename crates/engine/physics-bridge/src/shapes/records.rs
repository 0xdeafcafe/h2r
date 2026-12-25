//! Constructors and construction records of the five shapes. The base class
//! methods stay guest calls.

use crate::shape_math::{M, R, Step};

const BASE: u32 = 0x45_53c8;
const CONVEX: u32 = 0x45_5388;
const SPHERE: u32 = 0x45_5418;
const CAPSULE: u32 = 0x45_5458;
const BOX: u32 = 0x45_5d88;
const MULTISPHERE: u32 = 0x45_5e44;

const BASE_RECORD: u32 = 0x2f_c4e0;
const BASE_UPDATE: u32 = 0x2d_f200;
const BASE_MULTI_RECORD: u32 = 0x2d_f210;
const GROW_ARRAY: u32 = 0x2d_91d0;

/// A sphere of radius `[esp + 4]`.
pub(super) fn sphere(m: &mut M, _: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = m.stack(0x2d_ef92, 4)?;
    let shape = m.c.eax;
    m.w16(0x2d_ef96, shape.wrapping_add(6), 1)?;
    m.w32(0x2d_ef9c, shape.wrapping_add(8), 0)?;
    m.w32(0x2d_efa3, shape.wrapping_add(0xc), m.c.ecx)?;
    m.w32(0x2d_efa6, shape, SPHERE)?;
    m.ret(0x2d_efac, 4)
}

/// A sphere from a record of two words.
pub(super) fn sphere_from_record(m: &mut M, _: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = m.stack(0x2d_eff2, 4)?;
    let shape = m.c.eax;
    m.w32(0x2d_eff6, shape, BASE)?;
    m.w16(0x2d_effc, shape.wrapping_add(6), 1)?;
    m.c.edx = m.r32(0x2d_f002, m.c.ecx)?;
    m.w32(0x2d_f004, shape, CONVEX)?;
    m.w32(0x2d_f00a, shape.wrapping_add(8), m.c.edx)?;
    m.c.ecx = m.r32(0x2d_f00d, m.c.ecx.wrapping_add(4))?;
    m.w32(0x2d_f010, shape.wrapping_add(0xc), m.c.ecx)?;
    m.w32(0x2d_f013, shape, SPHERE)?;
    m.ret(0x2d_f019, 4)
}

/// A box from a record with half extents at `+10h`, keeping in `+1Ch` the
/// third of the smallest and largest comparisons retail makes.
pub(super) fn box_from_record(m: &mut M, _: u32) -> Step {
    m.c.eax = m.stack(0x2f_e6d0, 4)?;
    let (shape, record) = (m.c.ecx, m.c.eax);
    m.w32(0x2f_e6d4, shape, BASE)?;
    m.w16(0x2f_e6da, shape.wrapping_add(6), 1)?;
    m.c.edx = m.r32(0x2f_e6e0, record)?;
    m.w32(0x2f_e6e2, shape, CONVEX)?;
    m.w32(0x2f_e6e8, shape.wrapping_add(8), m.c.edx)?;
    m.c.edx = m.r32(0x2f_e6eb, record.wrapping_add(4))?;
    m.w32(0x2f_e6ee, shape.wrapping_add(0xc), m.c.edx)?;
    m.w32(0x2f_e6f1, shape, BOX)?;
    m.load_ps(0x2f_e6f7, 0, record.wrapping_add(0x10))?;
    m.store_ps(0x2f_e6fb, 0, shape.wrapping_add(0x10))?;
    let [x, y, z, least] = [0x10, 0x14, 0x18, 0x1c].map(|at| shape.wrapping_add(at));
    m.fld(0x2f_e6ff, 0x141, x)?;
    m.fcomp(0x2f_e702, 0x059, y)?;
    if m.status_parity(5) {
        m.fld(0x2f_e711, 0x141, y)?;
    } else {
        m.fld(0x2f_e70c, 0x141, x)?;
    }
    m.fst(0x2f_e714, 0x151, least, false)?;
    m.fcom(0x2f_e717, 0x051, z)?;
    if !m.status_any(0x41) {
        m.fdrop(0x2f_e721)?;
        m.fld(0x2f_e723, 0x141, z)?;
    }
    m.fst(0x2f_e726, 0x159, least, true)?;
    m.c.eax = m.c.ecx;
    m.ret(0x2f_e72b, 4)
}

/// A capsule from its two ends and radius, `(first, second, radius)`.
pub(super) fn capsule(m: &mut M, _: u32) -> Step {
    m.c.edx = m.stack(0x2d_e0a0, 4)?;
    m.c.eax = m.c.ecx;
    let shape = m.c.eax;
    m.c.ecx = m.stack(0x2d_e0a6, 0xc)?;
    m.w32(0x2d_e0aa, shape.wrapping_add(0xc), m.c.ecx)?;
    m.c.ecx = m.stack(0x2d_e0ad, 8)?;
    m.w16(0x2d_e0b1, shape.wrapping_add(6), 1)?;
    m.w32(0x2d_e0b7, shape.wrapping_add(8), 0)?;
    m.w32(0x2d_e0be, shape, CAPSULE)?;
    m.load_ps(0x2d_e0c4, 0, m.c.edx)?;
    m.c.edx = m.stack(0x2d_e0c7, 0xc)?;
    m.store_ps(0x2d_e0cb, 0, shape.wrapping_add(0x10))?;
    m.load_ps(0x2d_e0cf, 0, m.c.ecx)?;
    m.store_ps(0x2d_e0d2, 0, shape.wrapping_add(0x20))?;
    m.c.ecx = m.c.edx;
    m.w32(0x2d_e0d8, shape.wrapping_add(0x1c), m.c.edx)?;
    m.w32(0x2d_e0db, shape.wrapping_add(0x2c), m.c.ecx)?;
    m.ret(0x2d_e0de, 0xc)
}

/// A capsule from a record.
pub(super) fn capsule_from_record(m: &mut M, _: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = m.stack(0x2d_e752, 4)?;
    let (shape, record) = (m.c.eax, m.c.ecx);
    m.w32(0x2d_e756, shape, BASE)?;
    m.w16(0x2d_e75c, shape.wrapping_add(6), 1)?;
    m.c.edx = m.r32(0x2d_e762, record)?;
    m.w32(0x2d_e764, shape, CONVEX)?;
    m.w32(0x2d_e76a, shape.wrapping_add(8), m.c.edx)?;
    m.c.edx = m.r32(0x2d_e76d, record.wrapping_add(4))?;
    m.w32(0x2d_e770, shape.wrapping_add(0xc), m.c.edx)?;
    m.w32(0x2d_e773, shape, CAPSULE)?;
    m.load_ps(0x2d_e779, 0, record.wrapping_add(0x10))?;
    m.store_ps(0x2d_e77d, 0, shape.wrapping_add(0x10))?;
    m.c.edx = m.r32(0x2d_e781, record.wrapping_add(4))?;
    m.w32(0x2d_e784, shape.wrapping_add(0x1c), m.c.edx)?;
    m.load_ps(0x2d_e787, 0, record.wrapping_add(0x20))?;
    m.store_ps(0x2d_e78b, 0, shape.wrapping_add(0x20))?;
    m.c.ecx = m.r32(0x2d_e78f, record.wrapping_add(4))?;
    m.w32(0x2d_e792, shape.wrapping_add(0x2c), m.c.ecx)?;
    m.ret(0x2d_e795, 4)
}

/// A multisphere from a record of its spheres' count and address.
pub(super) fn multisphere_from_record(m: &mut M, _: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.push(0x2f_ca12, m.c.esi)?;
    m.push(0x2f_ca13, m.c.edi)?;
    m.c.edi = m.stack(0x2f_ca14, 0xc)?;
    let (shape, record) = (m.c.eax, m.c.edi);
    m.w32(0x2f_ca18, shape, BASE)?;
    m.w16(0x2f_ca1e, shape.wrapping_add(6), 1)?;
    m.c.ecx = m.r32(0x2f_ca24, record)?;
    m.w32(0x2f_ca26, shape.wrapping_add(8), m.c.ecx)?;
    m.w32(0x2f_ca29, shape, MULTISPHERE)?;
    m.c.ecx = m.r32(0x2f_ca2f, record.wrapping_add(8))?;
    m.c.esi = 0;
    m.test(0);
    m.test(m.c.ecx);
    m.w32(0x2f_ca36, shape.wrapping_add(0xc), m.c.ecx)?;
    if !m.less_or_equal() {
        m.c.ecx = 0;
        m.test(0);
        m.c.edx = shape.wrapping_add(0x10);
        m.push(0x2f_ca40, m.c.ebx)?;
        // A counted loop up to the sphere count.
        loop {
            m.c.ebx = m.r32(0x2f_ca41, record.wrapping_add(4))?;
            m.load_ps(0x2f_ca44, 0, m.c.ebx.wrapping_add(m.c.ecx))?;
            m.store_ps(0x2f_ca48, 0, m.c.edx)?;
            m.c.ebx = m.r32(0x2f_ca4b, shape.wrapping_add(0xc))?;
            m.c.esi = m.inc(m.c.esi);
            m.c.ecx = m.add(m.c.ecx, 0x10);
            m.c.edx = m.add(m.c.edx, 0x10);
            m.cmp(m.c.esi, m.c.ebx);
            if !m.less() {
                break;
            }
        }
        m.c.ebx = m.pop(0x2f_ca59)?;
    }
    m.c.edi = m.pop(0x2f_ca5a)?;
    m.c.esi = m.pop(0x2f_ca5b)?;
    m.ret(0x2f_ca5c, 4)
}

/// `push esi; push edi; edi = record; push edi; esi = this; call`, the head
/// of the methods that hand their record to the base class first.
fn base_call(m: &mut M, entry: u32, target: u32) -> Step {
    m.push(entry, m.c.esi)?;
    m.push(entry + 1, m.c.edi)?;
    m.c.edi = m.stack(entry + 2, 0xc)?;
    m.push(entry + 6, m.c.edi)?;
    m.c.esi = m.c.ecx;
    m.call(entry + 9, target, entry + 0xe)
}

/// The base record, then `vectors` 16-byte fields from `+10h` on.
fn record(m: &mut M, pc: u32, entry: u32, vectors: u32) -> Step {
    if pc == entry {
        return base_call(m, entry, BASE_RECORD);
    }
    for i in 0..vectors {
        let at = 0x10 + i * 0x10;
        m.load_ps(pc + i * 8, 0, m.c.esi.wrapping_add(at))?;
        m.store_ps(pc + i * 8 + 4, 0, m.c.edi.wrapping_add(at))?;
    }
    let end = pc + vectors * 8;
    m.c.edi = m.pop(end)?;
    m.c.esi = m.pop(end + 1)?;
    m.ret(end + 2, 4)
}

pub(super) fn box_record(m: &mut M, pc: u32) -> Step {
    record(m, pc, 0x2f_e3f0, 1)
}

pub(super) fn capsule_record(m: &mut M, pc: u32) -> Step {
    record(m, pc, 0x2d_dcd0, 2)
}

pub(super) fn triangle_record(m: &mut M, pc: u32) -> Step {
    record(m, pc, 0x2f_cb70, 3)
}

/// Take a capsule's ends and radius from a record.
pub(super) fn capsule_update(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_dd00 {
        return base_call(m, pc, BASE_UPDATE);
    }
    let (from, to) = (m.c.edi, m.c.esi);
    m.load_ps(pc, 0, from.wrapping_add(0x10))?;
    m.store_ps(0x2d_dd12, 0, to.wrapping_add(0x10))?;
    m.c.eax = m.r32(0x2d_dd16, from.wrapping_add(4))?;
    m.w32(0x2d_dd19, to.wrapping_add(0x1c), m.c.eax)?;
    m.load_ps(0x2d_dd1c, 0, from.wrapping_add(0x20))?;
    m.store_ps(0x2d_dd20, 0, to.wrapping_add(0x20))?;
    m.c.ecx = m.r32(0x2d_dd24, from.wrapping_add(4))?;
    m.c.edi = m.pop(0x2d_dd27)?;
    m.w32(0x2d_dd28, to.wrapping_add(0x2c), m.c.ecx)?;
    m.c.esi = m.pop(0x2d_dd2b)?;
    m.ret(0x2d_dd2c, 4)
}

/// The multisphere record: the base record, then each sphere appended to the
/// record's array at `+4`.
pub(super) fn multisphere_record(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_c820 => {
            m.push(pc, m.c.ebx)?;
            m.push(0x2f_c821, m.c.ebp)?;
            m.push(0x2f_c822, m.c.esi)?;
            m.c.esi = m.stack(0x2f_c823, 0x10)?;
            m.push(0x2f_c827, m.c.esi)?;
            m.c.ebp = m.c.ecx;
            m.call(0x2f_c82a, BASE_MULTI_RECORD, 0x2f_c82f)
        }
        0x2f_c82f => {
            m.c.eax = m.r32(pc, m.c.ebp.wrapping_add(0xc))?;
            m.c.ebx = 0;
            m.test(0);
            m.test(m.c.eax);
            if m.less_or_equal() {
                return finish_record(m);
            }
            m.push(0x2f_c838, m.c.edi)?;
            m.c.esi = m.add(m.c.esi, 4);
            m.c.edi = m.c.ebp.wrapping_add(0x10);
            append_spheres(m)
        }
        _ => {
            m.c.esp = m.add(m.c.esp, 8);
            if append_one(m)? {
                append_spheres(m)
            } else {
                m.c.edi = m.pop(0x2f_c87b)?;
                finish_record(m)
            }
        }
    }
}

/// Append spheres until the array is full, which grows it first, or done.
fn append_spheres(m: &mut M) -> Step {
    // Counted by EBX up to the sphere count.
    loop {
        m.c.eax = m.r32(0x2f_c840, m.c.esi.wrapping_add(8))?;
        m.c.ecx = m.r32(0x2f_c843, m.c.esi.wrapping_add(4))?;
        m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
        m.cmp(m.c.ecx, m.c.eax);
        if m.zero_flag() {
            m.push(0x2f_c84f, 0x10)?;
            m.push(0x2f_c851, m.c.esi)?;
            return m.call(0x2f_c852, GROW_ARRAY, 0x2f_c857);
        }
        if !append_one(m)? {
            m.c.edi = m.pop(0x2f_c87b)?;
            return finish_record(m);
        }
    }
}

/// Append one sphere, returning whether more remain.
fn append_one(m: &mut M) -> R<bool> {
    m.c.ecx = m.r32(0x2f_c85a, m.c.esi.wrapping_add(4))?;
    m.c.edx = m.r32(0x2f_c85d, m.c.esi)?;
    m.c.eax = m.c.ecx;
    m.c.eax = m.shl(m.c.eax, 4);
    m.c.eax = m.add(m.c.eax, m.c.edx);
    m.c.ecx = m.inc(m.c.ecx);
    m.w32(0x2f_c867, m.c.esi.wrapping_add(4), m.c.ecx)?;
    m.load_ps(0x2f_c86a, 0, m.c.edi)?;
    m.store_ps(0x2f_c86d, 0, m.c.eax)?;
    m.c.eax = m.r32(0x2f_c870, m.c.ebp.wrapping_add(0xc))?;
    m.c.ebx = m.inc(m.c.ebx);
    m.c.edi = m.add(m.c.edi, 0x10);
    m.cmp(m.c.ebx, m.c.eax);
    Ok(m.less())
}

fn finish_record(m: &mut M) -> Step {
    m.c.esi = m.pop(0x2f_c87c)?;
    m.c.ebp = m.pop(0x2f_c87d)?;
    m.c.ebx = m.pop(0x2f_c87e)?;
    m.ret(0x2f_c87f, 4)
}
