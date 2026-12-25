//! Queries handed on to the tree, the child or the MOPP walk.

use super::*;

/// The transform shape's box: compose the transforms, then ask the child.
pub(super) fn transform_bounds(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_e850 => {
            frame(cpu, mem, pc, 0x4c)?;
            push_at(cpu, mem, 0x2d_e859, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x2d_e85c, cpu.ebp.wrapping_add(8))?;
            cpu.eax = cpu.esi.wrapping_add(0x10);
            push_at(cpu, mem, 0x2d_e862, cpu.eax)?;
            push_at(cpu, mem, 0x2d_e863, cpu.ecx)?;
            cpu.ecx = cpu.esp.wrapping_add(0x18);
            call(cpu, mem, 0x2d_e868, 0x2d_a450, 0x2d_e86d)
        }
        0x2d_e86d => {
            cpu.eax = read(cpu, mem, pc, cpu.ebp.wrapping_add(0x10))?;
            cpu.ecx = read(cpu, mem, 0x2d_e870, cpu.esi.wrapping_add(0xc))?;
            cpu.edx = read(cpu, mem, 0x2d_e873, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_e875, cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x2d_e876, cpu.ebp.wrapping_add(0xc))?;
            push_at(cpu, mem, 0x2d_e879, cpu.eax)?;
            cpu.eax = cpu.esp.wrapping_add(0x18);
            push_at(cpu, mem, 0x2d_e87e, cpu.eax)?;
            virtual_call(cpu, mem, 0x2d_e87f, cpu.edx, 0x18, 0x2d_e882)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x2d_e882)?;
            unframe(cpu, mem, 0x2d_e883, 0xc)
        }
    }
}

pub(super) fn query_sphere(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2d_f5e0 {
        return unframe(cpu, mem, 0x2d_f5fe, 8);
    }
    frame(cpu, mem, pc, 0x20)?;
    cpu.eax = read(cpu, mem, 0x2d_f5e9, cpu.ebp.wrapping_add(0xc))?;
    cpu.edx = read(cpu, mem, 0x2d_f5ec, cpu.ebp.wrapping_add(8))?;
    push_at(cpu, mem, 0x2d_f5ef, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2d_f5f0, cpu.ecx.wrapping_add(0x10))?;
    push_at(cpu, mem, 0x2d_f5f3, cpu.edx)?;
    push_at(cpu, mem, 0x2d_f5f4, cpu.eax)?;
    cpu.ecx = cpu.esp.wrapping_add(0xc);
    call(cpu, mem, 0x2d_f5f9, 0x30_08d0, 0x2d_f5fe)
}

pub(super) fn query_obb(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2d_f610 {
        return unframe(cpu, mem, 0x2d_f636, 0x10);
    }
    frame(cpu, mem, pc, 0x40)?;
    cpu.eax = read(cpu, mem, 0x2d_f619, cpu.ebp.wrapping_add(0x14))?;
    cpu.edx = read(cpu, mem, 0x2d_f61c, cpu.ebp.wrapping_add(0x10))?;
    push_at(cpu, mem, 0x2d_f61f, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2d_f620, cpu.ebp.wrapping_add(0xc))?;
    push_at(cpu, mem, 0x2d_f623, cpu.edx)?;
    cpu.edx = read(cpu, mem, 0x2d_f624, cpu.ebp.wrapping_add(8))?;
    push_at(cpu, mem, 0x2d_f627, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2d_f628, cpu.ecx.wrapping_add(0x10))?;
    push_at(cpu, mem, 0x2d_f62b, cpu.edx)?;
    push_at(cpu, mem, 0x2d_f62c, cpu.eax)?;
    cpu.ecx = cpu.esp.wrapping_add(0x14);
    call(cpu, mem, 0x2d_f631, 0x2f_ff90, 0x2d_f636)
}

pub(super) fn query_aabb(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2d_f640 {
        return unframe(cpu, mem, 0x2d_f65e, 8);
    }
    frame(cpu, mem, pc, 0x40)?;
    cpu.eax = read(cpu, mem, 0x2d_f649, cpu.ebp.wrapping_add(0xc))?;
    cpu.edx = read(cpu, mem, 0x2d_f64c, cpu.ebp.wrapping_add(8))?;
    push_at(cpu, mem, 0x2d_f64f, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2d_f650, cpu.ecx.wrapping_add(0x10))?;
    push_at(cpu, mem, 0x2d_f653, cpu.edx)?;
    push_at(cpu, mem, 0x2d_f654, cpu.eax)?;
    cpu.ecx = cpu.esp.wrapping_add(0xc);
    call(cpu, mem, 0x2d_f659, 0x30_0150, 0x2d_f65e)
}

/// `frame`, then a query block built at `esp + 10h` of a 7Ch-byte area.
fn tree_query(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Step {
    frame(cpu, mem, entry, 0x7c)?;
    push_at(cpu, mem, entry + 9, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = cpu.esp.wrapping_add(0x10);
    call(cpu, mem, entry + 0x10, 0x2d_f670, entry + 0x15)
}

pub(super) fn tree_cast_ray(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_f6e0 => tree_query(cpu, mem, pc),
        0x2d_f6f5 => {
            cpu.eax = read(cpu, mem, pc, cpu.ebp.wrapping_add(0x10))?;
            cpu.ecx = read(cpu, mem, 0x2d_f6f8, cpu.ebp.wrapping_add(0xc))?;
            cpu.edx = read(cpu, mem, 0x2d_f6fb, cpu.esi.wrapping_add(0x10))?;
            push_at(cpu, mem, 0x2d_f6fe, cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x2d_f6ff, cpu.esi.wrapping_add(0xc))?;
            cpu.esi = read(cpu, mem, 0x2d_f702, cpu.ebp.wrapping_add(8))?;
            push_at(cpu, mem, 0x2d_f705, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_f706, cpu.edx)?;
            push_at(cpu, mem, 0x2d_f707, cpu.eax)?;
            push_at(cpu, mem, 0x2d_f708, cpu.esi)?;
            cpu.ecx = cpu.esp.wrapping_add(0x24);
            call(cpu, mem, 0x2d_f70d, 0x30_1720, 0x2d_f712)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.esi = pop_at(cpu, mem, 0x2d_f714)?;
            unframe(cpu, mem, 0x2d_f715, 0xc)
        }
    }
}

pub(super) fn tree_cast_collect(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_f720 => tree_query(cpu, mem, pc),
        0x2d_f735 => {
            cpu.eax = read(cpu, mem, pc, cpu.ebp.wrapping_add(0x10))?;
            cpu.ecx = read(cpu, mem, 0x2d_f738, cpu.ebp.wrapping_add(0xc))?;
            cpu.edx = read(cpu, mem, 0x2d_f73b, cpu.ebp.wrapping_add(8))?;
            push_at(cpu, mem, 0x2d_f73e, cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x2d_f73f, cpu.esi.wrapping_add(0x10))?;
            push_at(cpu, mem, 0x2d_f742, cpu.ecx)?;
            cpu.ecx = read(cpu, mem, 0x2d_f743, cpu.esi.wrapping_add(0xc))?;
            push_at(cpu, mem, 0x2d_f746, cpu.edx)?;
            push_at(cpu, mem, 0x2d_f747, cpu.eax)?;
            push_at(cpu, mem, 0x2d_f748, cpu.ecx)?;
            cpu.ecx = cpu.esp.wrapping_add(0x24);
            call(cpu, mem, 0x2d_f74d, 0x30_1800, 0x2d_f752)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x2d_f752)?;
            unframe(cpu, mem, 0x2d_f753, 0xc)
        }
    }
}

/// The bounding-volume shape's ray: its child's `+20h` with the same
/// arguments, returning the result pointer.
pub(super) fn bounding_cast_ray(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2f_e1a0 {
        cpu.eax = cpu.esi;
        cpu.esi = pop_at(cpu, mem, 0x2f_e1ba)?;
        return ret(cpu, mem, 0x2f_e1bb, 0xc);
    }
    cpu.edx = stack(cpu, mem, pc, 0xc)?;
    cpu.ecx = read(cpu, mem, 0x2f_e1a4, cpu.ecx.wrapping_add(0x10))?;
    cpu.eax = read(cpu, mem, 0x2f_e1a7, cpu.ecx)?;
    push_at(cpu, mem, 0x2f_e1a9, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x2f_e1aa, 8)?;
    push_at(cpu, mem, 0x2f_e1ae, cpu.edx)?;
    cpu.edx = stack(cpu, mem, 0x2f_e1af, 0x10)?;
    push_at(cpu, mem, 0x2f_e1b3, cpu.edx)?;
    push_at(cpu, mem, 0x2f_e1b4, cpu.esi)?;
    virtual_call(cpu, mem, 0x2f_e1b5, cpu.eax, 0x20, 0x2f_e1b8)
}

/// Cast with a collector: the child's `+24h`, given a record on the stack of
/// the child and the outer record's two words and address.
pub(super) fn bounding_cast_collect(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2f_e1c0 {
        drop_frame(cpu);
        return ret(cpu, mem, 0x2f_e1f8, 0xc);
    }
    sub_flags(cpu, cpu.esp, 0x10, 32);
    cpu.esp = cpu.esp.wrapping_sub(0x10);
    cpu.eax = stack(cpu, mem, 0x2f_e1c3, 0x18)?;
    cpu.edx = read(cpu, mem, 0x2f_e1c7, cpu.eax.wrapping_add(8))?;
    write(cpu, mem, 0x2f_e1ca, cpu.esp.wrapping_add(8), cpu.edx)?;
    cpu.edx = read(cpu, mem, 0x2f_e1ce, cpu.ecx.wrapping_add(0x10))?;
    write(cpu, mem, 0x2f_e1d1, cpu.esp.wrapping_add(0xc), cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2f_e1d5, cpu.eax.wrapping_add(4))?;
    write(cpu, mem, 0x2f_e1d8, cpu.esp, cpu.edx)?;
    cpu.ecx = cpu.edx;
    cpu.edx = stack(cpu, mem, 0x2f_e1dd, 0x1c)?;
    push_at(cpu, mem, 0x2f_e1e1, cpu.edx)?;
    cpu.edx = cpu.esp.wrapping_add(4);
    push_at(cpu, mem, 0x2f_e1e6, cpu.edx)?;
    cpu.edx = stack(cpu, mem, 0x2f_e1e7, 0x1c)?;
    write(cpu, mem, 0x2f_e1eb, cpu.esp.wrapping_add(0xc), cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2f_e1ef, cpu.ecx)?;
    push_at(cpu, mem, 0x2f_e1f1, cpu.edx)?;
    virtual_call(cpu, mem, 0x2f_e1f2, cpu.eax, 0x24, 0x2f_e1f5)
}
