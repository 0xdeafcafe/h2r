//! Construction records, the constructors that read them and the query block.

use super::*;
use crate::shape_math::{self, M};

/// `push esi; push edi; edi = record; push edi; esi = this`, then the base
/// class fills its part.
fn base_record(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, base: u32) -> Step {
    push_at(cpu, mem, entry, cpu.esi)?;
    push_at(cpu, mem, entry + 1, cpu.edi)?;
    cpu.edi = stack(cpu, mem, entry + 2, 0xc)?;
    push_at(cpu, mem, entry + 6, cpu.edi)?;
    cpu.esi = cpu.ecx;
    call(cpu, mem, entry + 9, base, entry + 0xe)
}

/// `pop edi; pop esi; ret 4`.
fn record_return(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Step {
    cpu.edi = pop_at(cpu, mem, pc)?;
    cpu.esi = pop_at(cpu, mem, pc + 1)?;
    ret(cpu, mem, pc + 2, 4)
}

pub(super) fn tree_info(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_f5b0 {
        return base_record(cpu, mem, pc, 0x2f_c4e0);
    }
    cpu.eax = read(cpu, mem, pc, cpu.esi.wrapping_add(0x10))?;
    write(cpu, mem, 0x2d_f5c1, cpu.edi.wrapping_add(8), cpu.eax)?;
    record_return(cpu, mem, 0x2d_f5c4)
}

pub(super) fn bounding_info(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2f_e170 {
        return base_record(cpu, mem, pc, 0x2d_f210);
    }
    cpu.eax = read(cpu, mem, pc, cpu.esi.wrapping_add(0xc))?;
    write(cpu, mem, 0x2f_e181, cpu.edi.wrapping_add(4), cpu.eax)?;
    cpu.ecx = read(cpu, mem, 0x2f_e184, cpu.esi.wrapping_add(0x10))?;
    write(cpu, mem, 0x2f_e187, cpu.edi.wrapping_add(8), cpu.ecx)?;
    record_return(cpu, mem, 0x2f_e18a)
}

pub(super) fn transform_info(m: &mut M, pc: u32) -> shape_math::Step {
    if pc == 0x2d_e810 {
        return Ok(base_record(m.c, m.g, pc, 0x2d_f210)?);
    }
    m.c.eax = read(m.c, m.g, pc, m.c.esi.wrapping_add(0xc))?;
    write(m.c, m.g, 0x2d_e821, m.c.edi.wrapping_add(4), m.c.eax)?;
    for (row, load) in [0x2d_e824, 0x2d_e82c, 0x2d_e834, 0x2d_e83c]
        .into_iter()
        .enumerate()
    {
        let offset = 0x10 * (row as u32 + 1);
        m.load_ps(load, 0, m.c.esi.wrapping_add(offset))?;
        m.store_ps(load + 4, 0, m.c.edi.wrapping_add(offset))?;
    }
    Ok(record_return(m.c, m.g, 0x2d_e844)?)
}

/// A transform shape over the child with no rotation or translation.
pub(super) fn transform_identity(m: &mut M, pc: u32) -> shape_math::Step {
    push_at(m.c, m.g, pc, m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.c.eax = m.c.ecx;
    m.c.ecx = read(m.c, m.g, 0x2d_e895, m.c.ebp.wrapping_add(8))?;
    let shape = m.c.eax;
    write(m.c, m.g, 0x2d_e898, shape.wrapping_add(0xc), m.c.ecx)?;
    set_word(m.c, m.g, 0x2d_e89b, shape.wrapping_add(6), 1)?;
    write(m.c, m.g, 0x2d_e8a1, shape.wrapping_add(8), 0)?;
    write(m.c, m.g, 0x2d_e8a8, shape, TRANSFORM_VTABLE)?;
    m.c.xmm[0] = [0; 16];
    m.store_ps(0x2d_e8b1, 0, shape.wrapping_add(0x10))?;
    m.store_ps(0x2d_e8b5, 0, shape.wrapping_add(0x20))?;
    m.store_ps(0x2d_e8b9, 0, shape.wrapping_add(0x30))?;
    m.c.ecx = 1.0f32.to_bits();
    write(m.c, m.g, 0x2d_e8c2, shape.wrapping_add(0x10), m.c.ecx)?;
    write(m.c, m.g, 0x2d_e8c5, shape.wrapping_add(0x24), m.c.ecx)?;
    write(m.c, m.g, 0x2d_e8c8, shape.wrapping_add(0x38), m.c.ecx)?;
    m.store_ps(0x2d_e8cb, 0, shape.wrapping_add(0x40))?;
    m.c.ecx = read(m.c, m.g, 0x2d_e8cf, shape.wrapping_add(0xc))?;
    m.c.esp &= !0xf;
    logic_flags(m.c, m.c.esp);
    step_word(m.c, m.g, 0x2d_e8d5, m.c.ecx.wrapping_add(6), true)?;
    Ok(unframe(m.c, m.g, 0x2d_e8d9, 4)?)
}

/// A transform shape from a record: the user word, the child and the four
/// vectors.
pub(super) fn transform_construct(m: &mut M, _: u32) -> shape_math::Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = stack(m.c, m.g, 0x2d_ec72, 4)?;
    let shape = m.c.eax;
    write(m.c, m.g, 0x2d_ec76, shape, BASE_VTABLE)?;
    set_word(m.c, m.g, 0x2d_ec7c, shape.wrapping_add(6), 1)?;
    m.c.edx = read(m.c, m.g, 0x2d_ec82, m.c.ecx)?;
    write(m.c, m.g, 0x2d_ec84, shape.wrapping_add(8), m.c.edx)?;
    write(m.c, m.g, 0x2d_ec87, shape, TRANSFORM_VTABLE)?;
    for (row, load) in [0x2d_ec8d, 0x2d_ec95, 0x2d_ec9d, 0x2d_eca5]
        .into_iter()
        .enumerate()
    {
        let offset = 0x10 * (row as u32 + 1);
        m.load_ps(load, 0, m.c.ecx.wrapping_add(offset))?;
        m.store_ps(load + 4, 0, shape.wrapping_add(offset))?;
    }
    m.c.ecx = read(m.c, m.g, 0x2d_ecad, m.c.ecx.wrapping_add(4))?;
    write(m.c, m.g, 0x2d_ecb0, shape.wrapping_add(0xc), m.c.ecx)?;
    step_word(m.c, m.g, 0x2d_ecb3, m.c.ecx.wrapping_add(6), true)?;
    Ok(ret(m.c, m.g, 0x2d_ecb7, 4)?)
}

/// Clear the query block's filter word.
pub(super) fn reset_query(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    write(cpu, mem, 0x2d_f672, cpu.eax.wrapping_add(0x44), 0)?;
    ret(cpu, mem, 0x2d_f679, 0)
}

/// The tree record's base, with no child yet.
pub(super) fn tree_record(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2f_c500 {
        push_at(cpu, mem, pc, cpu.esi)?;
        cpu.esi = cpu.ecx;
        return call(cpu, mem, 0x2f_c503, 0x2d_f1e0, 0x2f_c508);
    }
    write(cpu, mem, pc, cpu.esi.wrapping_add(4), 0)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2f_c511)?;
    ret(cpu, mem, 0x2f_c512, 0)
}

/// A bounding-volume shape from a record, taking a reference to the bounding
/// shape and to the child.
pub(super) fn bounding_construct(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    cpu.ecx = stack(cpu, mem, 0x2f_e202, 4)?;
    let shape = cpu.eax;
    write(cpu, mem, 0x2f_e206, shape, BASE_VTABLE)?;
    set_word(cpu, mem, 0x2f_e20c, shape.wrapping_add(6), 1)?;
    cpu.edx = read(cpu, mem, 0x2f_e212, cpu.ecx)?;
    write(cpu, mem, 0x2f_e214, shape.wrapping_add(8), cpu.edx)?;
    write(cpu, mem, 0x2f_e217, shape, BOUNDING_VTABLE)?;
    cpu.edx = read(cpu, mem, 0x2f_e21d, cpu.ecx.wrapping_add(4))?;
    write(cpu, mem, 0x2f_e220, shape.wrapping_add(0xc), cpu.edx)?;
    cpu.ecx = read(cpu, mem, 0x2f_e223, cpu.ecx.wrapping_add(8))?;
    write(cpu, mem, 0x2f_e226, shape.wrapping_add(0x10), cpu.ecx)?;
    step_word(cpu, mem, 0x2f_e229, cpu.ecx.wrapping_add(6), true)?;
    cpu.ecx = read(cpu, mem, 0x2f_e22d, shape.wrapping_add(0xc))?;
    step_word(cpu, mem, 0x2f_e230, cpu.ecx.wrapping_add(6), true)?;
    ret(cpu, mem, 0x2f_e234, 4)
}
