//! `hkConstraint`: its entities and friction torque.

use super::{ENTITY_ADD_CONSTRAINT, ENTITY_REMOVE_CONSTRAINT, KEEP_CONSTRAINT};
use crate::shape_math::{M, Step};

/// `entityRemovedCallback`: the constraint's listener base tail calls its
/// owner.
pub(super) fn entity_removed(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(0x31_b990, m.c.ecx.wrapping_add(0xc))?;
    if !m.test(m.c.eax) {
        return m.ret(0x31_b9a5, 4);
    }
    m.c.edx = m.r32(0x31_b997, m.c.eax)?;
    m.c.ecx = m.add(m.c.ecx, 0xffff_fff8);
    let slot = m.sp(4);
    m.w32(0x31_b99c, slot, m.c.ecx)?;
    m.c.ecx = m.c.eax;
    let target = m.r32(0x31_b9a2, m.c.edx.wrapping_add(4))?;
    m.jump(0x31_b9a2, target)
}

/// One of the two entity setters, which differ only in the field.
struct Entity {
    entry: u32,
    field: u32,
}

pub(super) fn set_entity_a(m: &mut M, pc: u32) -> Step {
    set_entity(
        m,
        pc,
        Entity {
            entry: 0x31_bac0,
            field: 0xc,
        },
    )
}

pub(super) fn set_entity_b(m: &mut M, pc: u32) -> Step {
    set_entity(
        m,
        pc,
        Entity {
            entry: 0x31_bb30,
            field: 0x10,
        },
    )
}

fn set_entity(m: &mut M, pc: u32, side: Entity) -> Step {
    let at = |offset: u32| side.entry + offset;
    match pc - side.entry {
        0 => {
            m.push(at(0), m.c.ebx)?;
            m.c.ebx = m.stack(at(1), 8)?;
            let entity = m.test(m.c.ebx);
            m.push(at(7), m.c.edi)?;
            m.c.edi = m.c.ecx;
            if !entity {
                return detach(m, &side);
            }
            let count = m.c.ebx.wrapping_add(6);
            let value = m.r16(at(0x0c), count)?;
            let value = m.step16(value, true);
            m.w16(at(0x0c), count, value)?;
            m.push(at(0x10), m.c.edi)?;
            m.c.ecx = m.c.ebx;
            m.call(at(0x13), ENTITY_ADD_CONSTRAINT, at(0x18))
        }
        0x18 => detach(m, &side),
        0x26 => {
            m.c.esi = m.r32(at(0x26), m.c.edi.wrapping_add(side.field))?;
            let count = m.c.esi.wrapping_add(6);
            let value = m.r16(at(0x29), count)?;
            let value = m.step16(value, false);
            m.w16(at(0x29), count, value)?;
            let left = m.r16(at(0x2d), count)?;
            m.cmp16(left, 0);
            if !m.zero_flag() {
                return store(m, &side);
            }
            m.push(at(0x34), m.c.esi)?;
            m.call(at(0x35), KEEP_CONSTRAINT, at(0x3a))
        }
        0x3a => {
            m.c.esp = m.add(m.c.esp, 4);
            if m.test8(m.c.eax as u8) {
                m.w16(at(0x41), m.c.esi.wrapping_add(6), 1)?;
                m.c.esi = m.pop(at(0x47))?;
                m.w32(at(0x48), m.c.edi.wrapping_add(side.field), m.c.ebx)?;
                return finish(m, &side, 0x4b);
            }
            m.c.eax = m.r32(at(0x50), m.c.esi)?;
            m.push(at(0x52), 1)?;
            m.c.ecx = m.c.esi;
            m.call_slot(at(0x56), m.c.eax, 0, at(0x58))
        }
        _ => store(m, &side),
    }
}

/// Releases the entity held before, if any.
fn detach(m: &mut M, side: &Entity) -> Step {
    let at = |offset: u32| side.entry + offset;
    m.c.ecx = m.r32(at(0x18), m.c.edi.wrapping_add(side.field))?;
    if !m.test(m.c.ecx) {
        m.w32(at(0x59), m.c.edi.wrapping_add(side.field), m.c.ebx)?;
        return finish(m, side, 0x5c);
    }
    m.push(at(0x1f), m.c.esi)?;
    m.push(at(0x20), m.c.edi)?;
    m.call(at(0x21), ENTITY_REMOVE_CONSTRAINT, at(0x26))
}

fn store(m: &mut M, side: &Entity) -> Step {
    m.c.esi = m.pop(side.entry + 0x58)?;
    m.w32(side.entry + 0x59, m.c.edi.wrapping_add(side.field), m.c.ebx)?;
    finish(m, side, 0x5c)
}

/// `pop edi; pop ebx; ret 4`, the first at `offset`.
fn finish(m: &mut M, side: &Entity, offset: u32) -> Step {
    let pc = side.entry + offset;
    m.c.edi = m.pop(pc)?;
    m.c.ebx = m.pop(pc + 1)?;
    m.ret(pc + 2, 4)
}

/// `setMaxFrictionTorque`. With a world, the constraint is taken out and put
/// back around the change so its Jacobian sizes follow.
pub(super) fn set_max_friction_torque(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_2b80 => {
            m.c.esp = m.sub(m.c.esp, 0x10);
            m.push(0x31_2b83, m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.eax = m.r32(0x31_2b86, m.c.esi.wrapping_add(0x14))?;
            if !m.test(m.c.eax) {
                m.c.ecx = m.stack(0x31_2bd2, 0x18)?;
                m.w32(0x31_2bd6, m.c.esi.wrapping_add(0x94), m.c.ecx)?;
                return torque_return(m, 0x31_2bdc);
            }
            m.c.eax = m.r32(0x31_2b8d, m.c.esi)?;
            m.c.ecx = m.sp(4);
            m.push(0x31_2b93, m.c.ecx)?;
            m.c.ecx = m.c.esi;
            m.call_slot(0x31_2b96, m.c.eax, 0x28, 0x31_2b99)
        }
        0x31_2b99 => {
            m.c.ecx = m.r32(pc, m.c.esi.wrapping_add(0x14))?;
            m.c.edx = m.r32(0x31_2b9c, m.c.ecx)?;
            m.c.eax = m.sp(4);
            m.push(0x31_2ba2, m.c.eax)?;
            m.push(0x31_2ba3, m.c.esi)?;
            m.call_slot(0x31_2ba4, m.c.edx, 0xc, 0x31_2ba7)
        }
        0x31_2ba7 => {
            m.c.ecx = m.stack(pc, 0x18)?;
            m.c.edx = m.r32(0x31_2bab, m.c.esi)?;
            m.c.eax = m.sp(4);
            m.w32(0x31_2bb1, m.c.esi.wrapping_add(0x94), m.c.ecx)?;
            m.push(0x31_2bb7, m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call_slot(0x31_2bba, m.c.edx, 0x28, 0x31_2bbd)
        }
        0x31_2bbd => {
            m.c.ecx = m.r32(pc, m.c.esi.wrapping_add(0x14))?;
            m.c.edx = m.r32(0x31_2bc0, m.c.ecx)?;
            m.c.eax = m.sp(4);
            m.push(0x31_2bc6, m.c.eax)?;
            m.push(0x31_2bc7, m.c.esi)?;
            m.call_slot(0x31_2bc8, m.c.edx, 8, 0x31_2bcb)
        }
        _ => torque_return(m, 0x31_2bcb),
    }
}

/// `pop esi; add esp, 10h; ret 4`, the first at `pc`.
fn torque_return(m: &mut M, pc: u32) -> Step {
    m.c.esi = m.pop(pc)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.ret(pc + 4, 4)
}
