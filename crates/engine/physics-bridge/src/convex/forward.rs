//! Wrapper shapes forward their queries to an inner shape; the sweep shape
//! keeps it at `+30h` and the welder shape at `+0Ch`.

use crate::shape_math::{M, R, Step};

/// Where a wrapper keeps its inner shape.
pub(super) const SWEEP_CHILD: u32 = 0x30;
pub(super) const WELDER_CHILD: u32 = 0x0c;

/// `this = inner; jmp [vtable + slot]`, the whole of a forwarding method.
fn tail(m: &mut M, pc: u32, child: u32, slot: u32) -> Step {
    m.c.ecx = m.r32(pc, m.c.ecx.wrapping_add(child))?;
    m.c.eax = m.r32(pc + 3, m.c.ecx)?;
    let target = m.r32(pc + 5, m.c.eax.wrapping_add(slot))?;
    m.jump(pc + 5, target)
}

pub(super) fn first_vertex(m: &mut M, pc: u32) -> Step {
    tail(m, pc, SWEEP_CHILD, 0x38)
}

pub(super) fn sphere_info(m: &mut M, pc: u32) -> Step {
    tail(m, pc, SWEEP_CHILD, 0x28)
}

pub(super) fn spheres(m: &mut M, pc: u32) -> Step {
    tail(m, pc, SWEEP_CHILD, 0x2c)
}

pub(super) fn welder_slot(m: &mut M, pc: u32) -> Step {
    tail(m, pc, WELDER_CHILD, 0x18)
}

/// The inner shape's `+20h` ray cast on the same three arguments, returning
/// the result pointer.
fn cast_ray(m: &mut M, pc: u32, entry: u32, child: u32) -> Step {
    if pc != entry {
        m.c.eax = m.c.esi;
        m.c.esi = m.pop(entry + 0x1a)?;
        return m.ret(entry + 0x1b, 0xc);
    }
    m.c.edx = m.stack(entry, 0xc)?;
    m.c.ecx = m.r32(entry + 4, m.c.ecx.wrapping_add(child))?;
    m.c.eax = m.r32(entry + 7, m.c.ecx)?;
    m.push(entry + 9, m.c.esi)?;
    m.c.esi = m.stack(entry + 0xa, 8)?;
    m.push(entry + 0xe, m.c.edx)?;
    m.c.edx = m.stack(entry + 0xf, 0x10)?;
    m.push(entry + 0x13, m.c.edx)?;
    m.push(entry + 0x14, m.c.esi)?;
    let target = m.r32(entry + 0x15, m.c.eax.wrapping_add(0x20))?;
    m.call(entry + 0x15, target, entry + 0x18)
}

pub(super) fn sweep_cast_ray(m: &mut M, pc: u32) -> Step {
    cast_ray(m, pc, 0x2d_be90, SWEEP_CHILD)
}

pub(super) fn welder_cast_ray(m: &mut M, pc: u32) -> Step {
    cast_ray(m, pc, 0x2f_c080, WELDER_CHILD)
}

/// Cast with a collector: the inner shape's `+24h` method, given a record on
/// the stack of the inner shape and the outer record's two words and address.
fn cast_collect(m: &mut M, pc: u32, entry: u32, child: u32) -> Step {
    if pc != entry {
        m.c.esp = m.add(m.c.esp, 0x10);
        return m.ret(entry + 0x38, 0xc);
    }
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.eax = m.stack(entry + 3, 0x18)?;
    m.c.edx = m.r32(entry + 7, m.c.eax.wrapping_add(8))?;
    m.w32(entry + 0xa, m.sp(8), m.c.edx)?;
    m.c.edx = m.r32(entry + 0xe, m.c.ecx.wrapping_add(child))?;
    m.w32(entry + 0x11, m.sp(0xc), m.c.eax)?;
    m.c.eax = m.r32(entry + 0x15, m.c.eax.wrapping_add(4))?;
    m.w32(entry + 0x18, m.sp(0), m.c.edx)?;
    m.c.ecx = m.c.edx;
    m.c.edx = m.stack(entry + 0x1d, 0x1c)?;
    m.push(entry + 0x21, m.c.edx)?;
    m.c.edx = m.sp(4);
    m.push(entry + 0x26, m.c.edx)?;
    m.c.edx = m.stack(entry + 0x27, 0x1c)?;
    m.w32(entry + 0x2b, m.sp(0xc), m.c.eax)?;
    m.c.eax = m.r32(entry + 0x2f, m.c.ecx)?;
    m.push(entry + 0x31, m.c.edx)?;
    let target = m.r32(entry + 0x32, m.c.eax.wrapping_add(0x24))?;
    m.call(entry + 0x32, target, entry + 0x35)
}

pub(super) fn sweep_cast_collect(m: &mut M, pc: u32) -> Step {
    cast_collect(m, pc, 0x2d_beb0, SWEEP_CHILD)
}

pub(super) fn welder_cast_collect(m: &mut M, pc: u32) -> Step {
    cast_collect(m, pc, 0x2f_c0a0, WELDER_CHILD)
}

/// Fill the welder shape's construction record: the base record, then the
/// word at `+0Ch`.
pub(super) fn welder_record(m: &mut M, pc: u32) -> Step {
    if pc == 0x2f_c4e0 {
        base_record_call(m, pc)?;
        return m.call(0x2f_c4e9, 0x2d_f210, 0x2f_c4ee);
    }
    m.c.eax = m.r32(pc, m.c.esi.wrapping_add(0xc))?;
    m.w32(0x2f_c4f1, m.c.edi.wrapping_add(4), m.c.eax)?;
    m.c.edi = m.pop(0x2f_c4f4)?;
    m.c.esi = m.pop(0x2f_c4f5)?;
    m.ret(0x2f_c4f6, 4)
}

/// `push esi; push edi; edi = record; push edi; esi = this`, the head of the
/// methods that hand their record to the base class first.
pub(super) fn base_record_call(m: &mut M, pc: u32) -> R {
    m.push(pc, m.c.esi)?;
    m.push(pc + 1, m.c.edi)?;
    m.c.edi = m.stack(pc + 2, 0xc)?;
    m.push(pc + 6, m.c.edi)?;
    m.c.esi = m.c.ecx;
    Ok(())
}
