//! Constructors and destructors, with their unwind frames.

use super::{
    CINFO_UNWIND, CONSTRAINT_CTOR, CONSTRAINT_DTOR, CONTACT_CONSTRAINT_CTOR,
    CONTACT_CONSTRAINT_DTOR, CONTACT_MGR_CTOR, CREATE_UNWIND, CTOR_UNWIND, DTOR_UNWIND,
    ENTITY_REMOVE_CONSTRAINT, KEEP_CONSTRAINT, MEMBER_DTOR, MEMORY, MGR_UNWIND, OPERATOR_DELETE,
    RAGDOLL_DTOR, RAGDOLL_UPDATE, REFERENCED_OBJECT_DTOR, SET_ENTITY_A, SET_ENTITY_B,
    SET_RADIUS_SQRD, WORLD_REMOVE_CONSTRAINT,
};
use crate::shape_math::{M, R, Step};

const BASE_VTABLE: u32 = 0x41_5340;
const CONSTRAINT_VTABLE: u32 = 0x41_5360;
const CONSTRAINT_LISTENER_VTABLE: u32 = 0x41_5350;
const CONTACT_MGR_VTABLE: u32 = 0x41_5074;
const DEACTIVATOR_VTABLE: u32 = 0x41_4abc;
/// The heap class of a deleted constraint.
const CONSTRAINT_CLASS: u32 = 0x27;

/// Links an unwind frame: state -1, the handler and `fs:[0]`. `pcs` are the
/// two pushes, the load and the store.
fn enter_frame(m: &mut M, handler: u32, pcs: [u32; 4]) -> R {
    m.push(pcs[0], u32::MAX)?;
    m.push(pcs[1], handler)?;
    m.c.eax = m.r32(pcs[2], m.c.fs_base)?;
    m.push(pcs[2] + 6, m.c.eax)?;
    m.w32(pcs[3], m.c.fs_base, m.c.esp)
}

/// `hkConstraint` from its cinfo: the two entities and the priority.
pub(super) fn construct_constraint(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_bbd0 => {
            enter_frame(
                m,
                CINFO_UNWIND,
                [0x31_bbd0, 0x31_bbd2, 0x31_bbd7, 0x31_bbde],
            )?;
            m.push(0x31_bbe5, m.c.ecx)?;
            m.push(0x31_bbe6, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = 1;
            m.push(0x31_bbee, m.c.edi)?;
            let this = m.c.esi;
            m.w32(0x31_bbef, m.sp(8), this)?;
            m.w16(0x31_bbf3, this.wrapping_add(6), 1)?;
            m.c.eax = 0;
            m.test(0);
            m.w32(0x31_bbf9, m.sp(0x14), 0)?;
            m.w32(0x31_bbfd, this.wrapping_add(8), BASE_VTABLE)?;
            m.c.edi = m.stack(0x31_bc04, 0x1c)?;
            for (pc, offset, value) in [
                (0x31_bc08, 0, CONSTRAINT_VTABLE),
                (0x31_bc0e, 8, CONSTRAINT_LISTENER_VTABLE),
                (0x31_bc15, 0x14, 0),
                (0x31_bc18, 0xc, 0),
                (0x31_bc1b, 0x10, 0),
            ] {
                m.w32(pc, this.wrapping_add(offset), value)?;
            }
            m.c.eax = m.r32(0x31_bc1e, m.c.edi)?;
            m.w8(0x31_bc20, m.sp(0x14), 1)?;
            m.push(0x31_bc24, m.c.eax)?;
            m.c.ecx = this;
            m.call(0x31_bc27, SET_ENTITY_A, 0x31_bc2c)
        }
        0x31_bc2c => {
            m.c.ecx = m.r32(pc, m.c.edi.wrapping_add(4))?;
            m.push(0x31_bc2f, m.c.ecx)?;
            m.c.ecx = m.c.esi;
            m.call(0x31_bc32, SET_ENTITY_B, 0x31_bc37)
        }
        _ => {
            m.c.edx = m.r32(0x31_bc37, m.c.edi.wrapping_add(8))?;
            m.c.ecx = m.stack(0x31_bc3a, 0xc)?;
            m.w32(0x31_bc3e, m.c.esi.wrapping_add(0x18), m.c.edx)?;
            m.c.edi = m.pop(0x31_bc41)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(0x31_bc44)?;
            m.w32(0x31_bc45, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.ret(0x31_bc4f, 4)
        }
    }
}

/// Where the destructor releases one entity. `removed`, `asked` and `end` are
/// the resume addresses of its three calls.
struct Release {
    field: u32,
    load: u32,
    push: u32,
    removed: u32,
    asked: u32,
    end: u32,
    /// The vtable is loaded through `edx` instead of `eax`.
    through_edx: bool,
    /// The instructions after the second resume.
    set: u32,
    delete: u32,
}

const RELEASE_A: Release = Release {
    field: 0xc,
    load: 0x31_ba0d,
    push: 0x31_ba1c,
    removed: 0x31_ba22,
    asked: 0x31_ba36,
    end: 0x31_ba4d,
    through_edx: false,
    set: 0x31_ba3d,
    delete: 0x31_ba45,
};

const RELEASE_B: Release = Release {
    field: 0x10,
    load: 0x31_ba4d,
    push: 0x31_ba54,
    removed: 0x31_ba5a,
    asked: 0x31_ba6e,
    end: 0x31_ba85,
    through_edx: true,
    set: 0x31_ba75,
    delete: 0x31_ba7d,
};

/// Takes the constraint off an entity if it has one. `None` when it has none.
fn detach(m: &mut M, side: &Release) -> R<Option<Step>> {
    m.c.ecx = m.r32(side.load, m.c.esi.wrapping_add(side.field))?;
    let attached = m.test(m.c.ecx);
    if side.field == 0xc {
        m.w32(0x31_ba12, m.sp(0x18), 1)?;
    }
    if !attached {
        return Ok(None);
    }
    m.push(side.push, m.c.esi)?;
    Ok(Some(m.call(
        side.push + 1,
        ENTITY_REMOVE_CONSTRAINT,
        side.removed,
    )))
}

/// Drops the entity's reference, asking before it is destroyed. `None` when
/// references remain.
fn drop_reference(m: &mut M, side: &Release) -> R<Option<Step>> {
    let pc = side.removed;
    m.c.edi = m.r32(pc, m.c.esi.wrapping_add(side.field))?;
    let count = m.c.edi.wrapping_add(6);
    let value = m.r16(pc + 3, count)?;
    let value = m.step16(value, false);
    m.w16(pc + 3, count, value)?;
    let left = m.r16(pc + 7, count)?;
    m.cmp16(left, 0);
    if !m.zero_flag() {
        return Ok(None);
    }
    m.push(pc + 0xe, m.c.edi)?;
    Ok(Some(m.call(pc + 0xf, KEEP_CONSTRAINT, side.asked)))
}

/// Destroys the entity unless it asked to be kept. `None` when kept.
fn destroy(m: &mut M, side: &Release) -> R<Option<Step>> {
    m.c.esp = m.add(m.c.esp, 4);
    if m.test8(m.c.eax as u8) {
        m.w16(side.set, m.c.edi.wrapping_add(6), 1)?;
        return Ok(None);
    }
    let table = m.r32(side.delete, m.c.edi)?;
    if side.through_edx {
        m.c.edx = table;
    } else {
        m.c.eax = table;
    }
    m.push(side.delete + 2, 1)?;
    m.c.ecx = m.c.edi;
    Ok(Some(m.call_slot(side.delete + 6, table, 0, side.end)))
}

pub(super) fn destruct_constraint(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_b9e0 => {
            enter_frame(m, DTOR_UNWIND, [0x31_b9e0, 0x31_b9e2, 0x31_b9e7, 0x31_b9ee])?;
            m.c.esp = m.sub(m.c.esp, 8);
            m.push(0x31_b9f8, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.push(0x31_b9fb, m.c.edi)?;
            let this = m.c.esi;
            m.w32(0x31_b9fc, m.sp(0xc), this)?;
            m.w32(0x31_ba00, this, CONSTRAINT_VTABLE)?;
            m.w32(0x31_ba06, this.wrapping_add(8), CONSTRAINT_LISTENER_VTABLE)?;
            match detach(m, &RELEASE_A)? {
                Some(call) => call,
                None => release_b(m),
            }
        }
        0x31_ba22 => match drop_reference(m, &RELEASE_A)? {
            Some(call) => call,
            None => release_b(m),
        },
        0x31_ba36 => match destroy(m, &RELEASE_A)? {
            Some(call) => call,
            None => release_b(m),
        },
        0x31_ba4d => release_b(m),
        0x31_ba5a => match drop_reference(m, &RELEASE_B)? {
            Some(call) => call,
            None => destruct_base(m),
        },
        0x31_ba6e => match destroy(m, &RELEASE_B)? {
            Some(call) => call,
            None => destruct_base(m),
        },
        0x31_ba85 => destruct_base(m),
        _ => {
            m.c.ecx = m.stack(0x31_ba9b, 0x10)?;
            m.c.edi = m.pop(0x31_ba9f)?;
            m.c.esi = m.pop(0x31_baa0)?;
            m.w32(0x31_baa1, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 0x14);
            m.ret(0x31_baab, 0)
        }
    }
}

fn release_b(m: &mut M) -> Step {
    match detach(m, &RELEASE_B)? {
        Some(call) => call,
        None => destruct_base(m),
    }
}

fn destruct_base(m: &mut M) -> Step {
    m.c.ecx = m.c.esi;
    m.w32(0x31_ba87, m.c.esi.wrapping_add(8), BASE_VTABLE)?;
    m.w32(0x31_ba8e, m.sp(0x18), u32::MAX)?;
    m.call(0x31_ba96, REFERENCED_OBJECT_DTOR, 0x31_ba9b)
}

pub(super) fn delete_listener(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_b9c0 {
        let flags = m.r8(pc, m.sp(4))?;
        let delete = m.test8(flags & 1);
        m.push(0x31_b9c5, m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.w32(0x31_b9c8, m.c.esi, BASE_VTABLE)?;
        if delete {
            m.push(0x31_b9d0, m.c.esi)?;
            return m.call(0x31_b9d1, OPERATOR_DELETE, 0x31_b9d6);
        }
    } else {
        m.c.esp = m.add(m.c.esp, 4);
    }
    m.c.eax = m.c.esi;
    m.c.esi = m.pop(0x31_b9db)?;
    m.ret(0x31_b9dc, 4)
}

/// A scalar deleting destructor: destroy, then free when bit 0 is set.
fn delete(m: &mut M, pc: u32, entry: u32, destructor: u32) -> Step {
    let at = |offset: u32| entry + offset;
    match pc - entry {
        0 => {
            m.push(at(0), m.c.esi)?;
            m.c.esi = m.c.ecx;
            return m.call(at(3), destructor, at(8));
        }
        8 => {
            let flags = m.r8(at(8), m.sp(8))?;
            if m.test8(flags & 1) {
                m.c.edx = m.r16(at(0x0f), m.c.esi.wrapping_add(4))?.into();
                m.c.ecx = m.r32(at(0x13), MEMORY)?;
                m.c.eax = m.r32(at(0x19), m.c.ecx)?;
                m.push(at(0x1b), CONSTRAINT_CLASS)?;
                m.push(at(0x1d), m.c.edx)?;
                m.push(at(0x1e), m.c.esi)?;
                return m.call_slot(at(0x1f), m.c.eax, 0x14, at(0x22));
            }
        }
        _ => {}
    }
    m.c.eax = m.c.esi;
    m.c.esi = m.pop(at(0x24))?;
    m.ret(at(0x25), 4)
}

pub(super) fn delete_constraint(m: &mut M, pc: u32) -> Step {
    delete(m, pc, 0x31_bba0, CONSTRAINT_DTOR)
}

pub(super) fn delete_contact_constraint(m: &mut M, pc: u32) -> Step {
    delete(m, pc, 0x31_c0d0, CONTACT_CONSTRAINT_DTOR)
}

pub(super) fn delete_ragdoll(m: &mut M, pc: u32) -> Step {
    delete(m, pc, 0x31_42c0, RAGDOLL_DTOR)
}

pub(super) fn free_ragdoll_cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_2900 {
        m.c.eax = m.stack(pc, 4)?;
        m.c.ecx = m.r32(0x31_2904, MEMORY)?;
        m.c.edx = m.r32(0x31_290a, m.c.ecx)?;
        m.push(0x31_290c, m.c.esi)?;
        m.c.esi = m.r16(0x31_290d, m.c.eax.wrapping_add(4))?.into();
        m.push(0x31_2911, CONSTRAINT_CLASS)?;
        m.push(0x31_2913, m.c.esi)?;
        m.push(0x31_2914, m.c.eax)?;
        return m.call_slot(0x31_2915, m.c.edx, 0x14, 0x31_2918);
    }
    m.c.esi = m.pop(0x31_2918)?;
    m.ret(0x31_2919, 0)
}

/// `hkRagdollConstraint` from its cinfo.
pub(super) fn construct_ragdoll(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_2d50 => {
            m.push(pc, m.c.esi)?;
            m.push(0x31_2d51, m.c.edi)?;
            m.c.edi = m.stack(0x31_2d52, 0xc)?;
            m.push(0x31_2d56, m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.call(0x31_2d59, CONSTRAINT_CTOR, 0x31_2d5e)
        }
        0x31_2d5e => {
            clear_ragdoll(m)?;
            m.push(0x31_2dc3, m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(0x31_2dc6, RAGDOLL_UPDATE, 0x31_2dcb)
        }
        _ => {
            m.c.edi = m.pop(0x31_2dcb)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(0x31_2dce)?;
            m.ret(0x31_2dcf, 4)
        }
    }
}

/// The vtables and the zeroed atom header of a new ragdoll constraint.
fn clear_ragdoll(m: &mut M) -> R {
    let this = m.c.esi;
    m.c.ecx = 0;
    m.test(0);
    m.w32(0x31_2d60, this, 0x41_46fc)?;
    m.w32(0x31_2d66, this.wrapping_add(8), 0x41_46ec)?;
    m.w32(0x31_2d6d, this.wrapping_add(0x98), 0)?;
    m.w32(0x31_2d73, this.wrapping_add(0x9c), 0)?;
    m.c.eax = this.wrapping_add(0x98);
    // Pairs of words, the cursor stepping by eight between them.
    for (steps, pcs, offset) in [
        (0, [0x31_2d7f, 0x31_2d82], 8),
        (1, [0x31_2d88, 0x31_2d8b], 8),
        (1, [0x31_2d91, 0x31_2d94], 8),
        (1, [0x31_2d9a, 0x31_2d9d], 8),
        (2, [0x31_2da6, 0x31_2da8], 0),
        (1, [0x31_2dae, 0x31_2db0], 0),
        (1, [0x31_2db6, 0x31_2db8], 0),
        (1, [0x31_2dbe, 0x31_2dc0], 0),
    ] {
        for _ in 0..steps {
            m.c.eax = m.add(m.c.eax, 8);
        }
        m.w32(pcs[0], m.c.eax.wrapping_add(offset), 0)?;
        m.w32(pcs[1], m.c.eax.wrapping_add(offset + 4), 0)?;
    }
    Ok(())
}

/// `hkSimpleContactConstraint` with its two empty inline arrays.
pub(super) fn construct_contact_constraint(m: &mut M, _: u32) -> Step {
    m.c.eax = m.c.ecx;
    let this = m.c.eax;
    let at = |offset: u32| this.wrapping_add(offset);
    m.w16(0x31_c002, at(6), 1)?;
    m.w32(0x31_c008, at(8), BASE_VTABLE)?;
    m.w32(0x31_c00f, this, 0x41_53c8)?;
    m.w32(0x31_c015, at(8), 0x41_53b8)?;
    m.c.edx = 0;
    m.test(0);
    for (pc, offset) in [
        (0x31_c01e, 0x14),
        (0x31_c021, 0x10),
        (0x31_c024, 0xc),
        (0x31_c027, 0x18),
        (0x31_c02a, 0x24),
    ] {
        m.w32(pc, at(offset), 0)?;
    }
    m.w32(0x31_c02d, at(0x28), 0x8000_0008)?;
    m.c.ecx = at(0x2c);
    m.w32(0x31_c037, at(0x20), m.c.ecx)?;
    m.w32(0x31_c03a, at(0x34), 0)?;
    m.w32(0x31_c03d, at(0x38), 0)?;
    m.w32(0x31_c040, at(0x3c), 0x8000_0000)?;
    for (pc, offset) in [
        (0x31_c047, 0x50),
        (0x31_c04a, 0x54),
        (0x31_c04d, 0x58),
        (0x31_c050, 0x5c),
        (0x31_c053, 0x60),
        (0x31_c056, 0x64),
        (0x31_c059, 0x68),
        (0x31_c05c, 0x6c),
    ] {
        m.w32(pc, at(offset), 0)?;
    }
    m.w32(0x31_c05f, at(0x70), 0x3e88_d677)?;
    m.w32(0x31_c066, at(0x74), 0x3f08_d677)?;
    m.c.ecx = 0x3f4d_41b3;
    m.w32(0x31_c072, at(0x78), m.c.ecx)?;
    m.w32(0x31_c075, at(0x7c), m.c.ecx)?;
    m.w32(0x31_c078, at(0x94), 0)?;
    m.w32(0x31_c07e, at(0x98), 0x8000_0004)?;
    m.c.ecx = at(0x9c);
    m.w32(0x31_c08e, at(0x90), m.c.ecx)?;
    for (step, first, second) in [
        (false, 0x31_c094, 0x31_c096),
        (true, 0x31_c09c, 0x31_c09e),
        (true, 0x31_c0a4, 0x31_c0a6),
        (true, 0x31_c0ac, 0x31_c0ae),
    ] {
        if step {
            m.c.ecx = m.add(m.c.ecx, 0x1c);
        }
        m.w32(first, m.c.ecx, 0)?;
        m.w32(second, m.c.ecx.wrapping_add(4), 0)?;
    }
    m.ret(0x31_c0b1, 0)
}

/// The simple constraint contact manager's factory.
pub(super) fn construct_factory(m: &mut M, _: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = m.stack(0x31_9082, 4)?;
    m.w16(0x31_9086, m.c.eax.wrapping_add(6), 1)?;
    m.w32(0x31_908c, m.c.eax, 0x41_506c)?;
    m.w32(0x31_9092, m.c.eax.wrapping_add(8), m.c.ecx)?;
    m.ret(0x31_9095, 4)
}

pub(super) fn destruct_contact_mgr(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_90a0 => {
            enter_frame(m, MGR_UNWIND, [0x31_90a0, 0x31_90a2, 0x31_90a7, 0x31_90ae])?;
            m.c.esp = m.sub(m.c.esp, 8);
            m.push(0x31_90b8, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.w32(0x31_90bb, m.sp(8), m.c.esi)?;
            m.w32(0x31_90bf, m.c.esi, CONTACT_MGR_VTABLE)?;
            m.c.eax = m.r32(0x31_90c5, m.c.esi.wrapping_add(0xa4))?;
            let in_world = m.test(m.c.eax);
            m.w32(0x31_90cd, m.sp(0x14), 1)?;
            if !in_world {
                return destruct_contact(m);
            }
            m.c.eax = m.c.esi.wrapping_add(0x10);
            m.push(0x31_90da, m.c.eax)?;
            m.c.ecx = m.sp(0xb);
            m.push(0x31_90df, m.c.ecx)?;
            m.c.ecx = m.r32(0x31_90e0, m.c.esi.wrapping_add(8))?;
            m.call(0x31_90e3, WORLD_REMOVE_CONSTRAINT, 0x31_90e8)
        }
        0x31_90e8 => destruct_contact(m),
        _ => {
            m.c.ecx = m.stack(0x31_90f5, 0xc)?;
            m.w32(0x31_90f9, m.c.esi, 0x45_2c30)?;
            m.c.esi = m.pop(0x31_90ff)?;
            m.w32(0x31_9100, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 0x14);
            m.ret(0x31_910a, 0)
        }
    }
}

fn destruct_contact(m: &mut M) -> Step {
    m.c.ecx = m.c.esi.wrapping_add(0x10);
    m.w8(0x31_90eb, m.sp(0x14), 0)?;
    m.call(0x31_90f0, CONTACT_CONSTRAINT_DTOR, 0x31_90f5)
}

/// The contact manager: a contact constraint between the two bodies.
pub(super) fn construct_contact_mgr(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_9110 => {
            enter_frame(m, MGR_UNWIND, [0x31_9110, 0x31_9112, 0x31_9117, 0x31_911e])?;
            m.push(0x31_9125, m.c.ecx)?;
            m.push(0x31_9126, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.push(0x31_9129, m.c.edi)?;
            m.w32(0x31_912a, m.sp(8), m.c.esi)?;
            m.c.edi = m.c.esi.wrapping_add(0x10);
            m.c.ecx = m.c.edi;
            m.w32(0x31_9133, m.sp(0x14), 0)?;
            m.w32(0x31_913b, m.c.esi, CONTACT_MGR_VTABLE)?;
            m.call(0x31_9141, CONTACT_CONSTRAINT_CTOR, 0x31_9146)
        }
        0x31_9146 => {
            m.c.ecx = m.stack(pc, 0x20)?;
            m.c.eax = m.stack(0x31_914a, 0x1c)?;
            m.push(0x31_914e, m.c.ecx)?;
            m.c.ecx = m.c.edi;
            m.w8(0x31_9151, m.sp(0x18), 1)?;
            m.w32(0x31_9156, m.c.esi.wrapping_add(8), m.c.eax)?;
            m.call(0x31_9159, SET_ENTITY_A, 0x31_915e)
        }
        0x31_915e => {
            m.c.edx = m.stack(pc, 0x24)?;
            m.push(0x31_9162, m.c.edx)?;
            m.c.ecx = m.c.edi;
            m.call(0x31_9165, SET_ENTITY_B, 0x31_916a)
        }
        _ => {
            m.c.ecx = m.stack(0x31_916a, 0xc)?;
            m.w32(0x31_916e, m.c.esi.wrapping_add(0xc), 1)?;
            m.c.edi = m.pop(0x31_9175)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(0x31_9178)?;
            m.w32(0x31_9179, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.ret(0x31_9183, 0xc)
        }
    }
}

/// `createContactMgr`: allocates the manager and constructs it.
pub(super) fn create_contact_mgr(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_91c0 => {
            m.c.eax = m.r32(pc, m.c.fs_base)?;
            m.push(0x31_91c6, u32::MAX)?;
            m.push(0x31_91c8, CREATE_UNWIND)?;
            m.push(0x31_91cd, m.c.eax)?;
            m.c.eax = m.stack(0x31_91ce, 0x10)?;
            m.w32(0x31_91d2, m.c.fs_base, m.c.esp)?;
            m.push(0x31_91d9, m.c.ebx)?;
            m.push(0x31_91da, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.stack(0x31_91dd, 0x1c)?;
            m.c.ebx = m.r32(0x31_91e1, m.c.ecx.wrapping_add(0x20))?;
            m.c.ecx = m.r32(0x31_91e4, MEMORY)?;
            m.c.edx = m.r32(0x31_91ea, m.c.ecx)?;
            m.push(0x31_91ec, m.c.edi)?;
            m.c.edi = m.r32(0x31_91ed, m.c.eax.wrapping_add(0x20))?;
            m.push(0x31_91f0, 0x1d)?;
            m.push(0x31_91f2, 0x120)?;
            m.call_slot(0x31_91f7, m.c.edx, 0x10, 0x31_91fa)
        }
        0x31_91fa => {
            m.w16(pc, m.c.eax.wrapping_add(4), 0x120)?;
            m.w32(0x31_9200, m.sp(0x1c), m.c.eax)?;
            m.c.ecx = m.r32(0x31_9204, m.c.esi.wrapping_add(8))?;
            m.push(0x31_9207, m.c.ebx)?;
            m.push(0x31_9208, m.c.edi)?;
            m.push(0x31_9209, m.c.ecx)?;
            m.c.ecx = m.c.eax;
            m.w32(0x31_920c, m.sp(0x20), 0)?;
            m.call(0x31_9214, CONTACT_MGR_CTOR, 0x31_9219)
        }
        _ => {
            m.c.ecx = m.stack(0x31_9219, 0xc)?;
            m.c.edi = m.pop(0x31_921d)?;
            m.c.esi = m.pop(0x31_921e)?;
            m.w32(0x31_921f, m.c.fs_base, m.c.ecx)?;
            m.c.ebx = m.pop(0x31_9226)?;
            m.c.esp = m.add(m.c.esp, 0xc);
            m.ret(0x31_922a, 0xc)
        }
    }
}

/// `hkSpatialRigidBodyDeactivator`'s empty samples: the two positions at
/// `FLT_MAX`, the two rotations zero with `w` of one.
struct Samples {
    far: [u32; 2],
    near: u32,
    w: [u32; 2],
    rotation: u32,
}

fn clear_samples(m: &mut M, this: u32, scratch: u32, load: u32, pcs: &Samples) -> R<()> {
    m.load_ss(load, 0, scratch)?;
    m.shufps(0, 0, 0);
    m.store_ps(pcs.far[0], 0, this.wrapping_add(0x10))?;
    m.store_ps(pcs.far[1], 0, this.wrapping_add(0x30))?;
    m.set_x(0, 0);
    m.store_ps(pcs.near, 0, this.wrapping_add(0x20))?;
    m.w32(pcs.w[0], this.wrapping_add(0x2c), 0x3f80_0000)?;
    m.store_ps(pcs.rotation, 0, this.wrapping_add(0x40))?;
    m.w32(pcs.w[1], this.wrapping_add(0x4c), 0x3f80_0000)
}

/// The default deactivator, its radius taken from the entity's shape.
pub(super) fn construct_deactivator(m: &mut M, pc: u32) -> Step {
    if pc != 0x31_4710 {
        m.fdrop(0x31_47a3)?;
        m.c.ecx = m.stack(0x31_47a5, 0x14)?;
        m.c.eax = m.c.esi;
        m.w32(0x31_47ab, m.c.fs_base, m.c.ecx)?;
        m.c.esi = m.pop(0x31_47b2)?;
        return m.leave(0x31_47b3, 4);
    }
    m.frame(pc)?;
    enter_frame(m, CTOR_UNWIND, [0x31_4716, 0x31_4718, 0x31_471d, 0x31_4724])?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.push(0x31_472e, m.c.esi)?;
    m.c.esi = m.c.ecx;
    let this = m.c.esi;
    m.w32(0x31_4731, m.sp(0xc), this)?;
    m.w16(0x31_4735, this.wrapping_add(6), 1)?;
    for (pc, offset, value) in [
        (0x31_473b, 0, DEACTIVATOR_VTABLE),
        (0x31_4741, 0x50, 0x3c23_d70a),
        (0x31_4748, 0x54, 0x3ba3_d70a),
        (0x31_474f, 0x58, 0x3dcc_cccd),
        (0x31_4756, 0x5c, 0x3e4c_cccd),
    ] {
        m.w32(pc, this.wrapping_add(offset), value)?;
    }
    let scratch = m.sp(8);
    m.w32(0x31_475d, scratch, 0x7f7f_ffff)?;
    m.c.eax = 0x3f80_0000;
    clear_samples(
        m,
        this,
        scratch,
        0x31_4765,
        &Samples {
            far: [0x31_476f, 0x31_4773],
            near: 0x31_477a,
            w: [0x31_4783, 0x31_478a],
            rotation: 0x31_4786,
        },
    )?;
    m.c.eax = m.arg(0x31_478d, 8)?;
    m.c.ecx = m.r32(0x31_4790, m.c.eax.wrapping_add(0xc))?;
    m.push(0x31_4793, m.c.ecx)?;
    m.c.ecx = this;
    m.w32(0x31_4796, m.sp(0x20), 0)?;
    m.call(0x31_479e, SET_RADIUS_SQRD, 0x31_47a3)
}

pub(super) fn construct_deactivator_from_cinfo(m: &mut M, _: u32) -> Step {
    m.frame(0x31_47c0)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.eax = m.c.ecx;
    let this = m.c.eax;
    m.c.ecx = m.arg(0x31_47cb, 8)?;
    m.w16(0x31_47ce, this.wrapping_add(6), 1)?;
    m.w32(0x31_47d4, this, DEACTIVATOR_VTABLE)?;
    for (load, store, offset) in [
        (0x31_47da, 0x31_47dd, 0),
        (0x31_47e0, 0x31_47e3, 4),
        (0x31_47e6, 0x31_47e9, 8),
        (0x31_47ec, 0x31_47ef, 0xc),
    ] {
        m.c.edx = m.r32(load, m.c.ecx.wrapping_add(4 + offset))?;
        m.w32(store, this.wrapping_add(0x50 + offset), m.c.edx)?;
    }
    let scratch = m.sp(0xc);
    m.w32(0x31_47f2, scratch, 0x7f7f_ffff)?;
    m.c.edx = 0x3f80_0000;
    clear_samples(
        m,
        this,
        scratch,
        0x31_47fa,
        &Samples {
            far: [0x31_4804, 0x31_4808],
            near: 0x31_480f,
            w: [0x31_4818, 0x31_481f],
            rotation: 0x31_481b,
        },
    )?;
    m.c.ecx = m.r32(0x31_4822, m.c.ecx)?;
    m.w32(0x31_4824, this.wrapping_add(8), m.c.ecx)?;
    m.leave(0x31_4827, 4)
}

/// The unwind handler's member destructor.
pub(super) fn unwind_member(m: &mut M, _: u32) -> Step {
    let held = m.arg(0x37_5e68, 0xffff_fff0)?;
    m.cmp(held, 0);
    let slot = m.c.ebp.wrapping_sub(0x14);
    if m.zero_flag() {
        m.w32(0x37_5e80, slot, 0)?;
    } else {
        m.c.eax = m.arg(0x37_5e72, 0xffff_fff0)?;
        m.c.eax = m.add(m.c.eax, 8);
        m.w32(0x37_5e78, slot, m.c.eax)?;
    }
    m.c.ecx = m.r32(0x37_5e87, slot)?;
    m.jump(0x37_5e8a, MEMBER_DTOR)
}
