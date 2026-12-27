//! Making and destroying the transform and tree shapes.

use super::*;
use super::mopp_reference_count::MoppReferenceCount;

/// Drop the child, destroying it at zero, then destroy the base shape.
pub(super) fn destroy_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_e7b0 => {
            enter_frame(cpu, mem, pc, TRANSFORM_HANDLER)?;
            push_at(cpu, mem, 0x2d_e7c6, cpu.esi)?;
            cpu.esi = cpu.ecx;
            write(cpu, mem, 0x2d_e7c9, cpu.esp.wrapping_add(4), cpu.esi)?;
            write(cpu, mem, 0x2d_e7cd, cpu.esi, TRANSFORM_VTABLE)?;
            cpu.ecx = read(cpu, mem, 0x2d_e7d3, cpu.esi.wrapping_add(0xc))?;
            let count = cpu.ecx.wrapping_add(6);
            step_word(cpu, mem, 0x2d_e7d6, count, false)?;
            let left = word(cpu, mem, 0x2d_e7da, count)?;
            sub_flags(cpu, left.into(), 0, 16);
            write(cpu, mem, 0x2d_e7df, cpu.esp.wrapping_add(0x10), 0)?;
            if left != 0 {
                return destroy_base(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x2d_e7e9, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_e7eb, 1)?;
            virtual_call(cpu, mem, 0x2d_e7ed, cpu.eax, 0, 0x2d_e7ef)
        }
        0x2d_e7ef => destroy_base(cpu, mem),
        _ => {
            cpu.ecx = stack(cpu, mem, pc, 8)?;
            cpu.esi = pop_at(cpu, mem, 0x2d_e802)?;
            write(cpu, mem, 0x2d_e803, cpu.fs_base, cpu.ecx)?;
            drop_frame(cpu);
            ret(cpu, mem, 0x2d_e80d, 0)
        }
    }
}

fn destroy_base(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = cpu.esi;
    write(cpu, mem, 0x2d_e7f1, cpu.esp.wrapping_add(0x10), u32::MAX)?;
    call(cpu, mem, 0x2d_e7f9, 0x0d_c370, 0x2d_e7fe)
}

/// Allocates 50h bytes and builds a transform shape from the record; null
/// when the allocation fails.
pub(super) fn create_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_f4c0 => {
            enter_frame(cpu, mem, pc, CREATE_HANDLER)?;
            cpu.ecx = read(cpu, mem, 0x2d_f4d6, MEMORY)?;
            cpu.eax = read(cpu, mem, 0x2d_f4dc, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_f4de, 0x22)?;
            push_at(cpu, mem, 0x2d_f4e0, 0x50)?;
            virtual_call(cpu, mem, 0x2d_f4e2, cpu.eax, 0x10, 0x2d_f4e5)
        }
        0x2d_f4e5 => {
            write(cpu, mem, pc, cpu.esp, cpu.eax)?;
            let made = test(cpu, cpu.eax);
            write(cpu, mem, 0x2d_f4ea, cpu.esp.wrapping_add(0xc), 0)?;
            if !made {
                cpu.ecx = stack(cpu, mem, 0x2d_f50f, 4)?;
                cpu.eax = zero(cpu);
                write(cpu, mem, 0x2d_f515, cpu.fs_base, cpu.ecx)?;
                drop_frame(cpu);
                return ret(cpu, mem, 0x2d_f51f, 0);
            }
            cpu.ecx = stack(cpu, mem, 0x2d_f4f4, 0x14)?;
            push_at(cpu, mem, 0x2d_f4f8, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x2d_f4fb, 0x2d_ec70, 0x2d_f500)
        }
        _ => {
            cpu.ecx = stack(cpu, mem, pc, 4)?;
            write(cpu, mem, 0x2d_f504, cpu.fs_base, cpu.ecx)?;
            drop_frame(cpu);
            ret(cpu, mem, 0x2d_f50e, 0)
        }
    }
}

/// Destroy the tree base, then the collection base.
pub(super) fn destroy_tree(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_f680 => {
            enter_frame(cpu, mem, pc, TREE_HANDLER)?;
            push_at(cpu, mem, 0x2d_f696, cpu.esi)?;
            cpu.esi = cpu.ecx;
            write(cpu, mem, 0x2d_f699, cpu.esp.wrapping_add(4), cpu.esi)?;
            write(cpu, mem, 0x2d_f69d, cpu.esi, TREE_VTABLE)?;
            cpu.ecx = read(cpu, mem, 0x2d_f6a3, cpu.esi.wrapping_add(0x10))?;
            write(cpu, mem, 0x2d_f6a6, cpu.esp.wrapping_add(0x10), 0)?;
            call(cpu, mem, 0x2d_f6ae, 0x30_09c0, 0x2d_f6b3)
        }
        0x2d_f6b3 => {
            cpu.ecx = cpu.esi;
            write(cpu, mem, 0x2d_f6b5, cpu.esp.wrapping_add(0x10), u32::MAX)?;
            call(cpu, mem, 0x2d_f6bd, 0x1e_b350, 0x2d_f6c2)
        }
        _ => {
            cpu.ecx = stack(cpu, mem, pc, 8)?;
            cpu.esi = pop_at(cpu, mem, 0x2d_f6c6)?;
            write(cpu, mem, 0x2d_f6c7, cpu.fs_base, cpu.ecx)?;
            drop_frame(cpu);
            ret(cpu, mem, 0x2d_f6d1, 0)
        }
    }
}

/// A tree shape over a child collection and a tree.
pub(super) fn construct_tree(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    enter_frame(cpu, mem, pc, TREE_HANDLER)?;
    cpu.eax = stack(cpu, mem, 0x2d_f776, 0x14)?;
    push_at(cpu, mem, 0x2d_f77a, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = zero(cpu);
    set_word(cpu, mem, 0x2d_f77f, cpu.esi.wrapping_add(6), 1)?;
    write(cpu, mem, 0x2d_f785, cpu.esi.wrapping_add(8), cpu.ecx)?;
    write(cpu, mem, 0x2d_f788, cpu.esi, TREE_BASE_VTABLE)?;
    write(cpu, mem, 0x2d_f78e, cpu.esi.wrapping_add(0xc), cpu.eax)?;
    step_word(cpu, mem, 0x2d_f791, cpu.eax.wrapping_add(6), true)?;
    write(cpu, mem, 0x2d_f795, cpu.esp.wrapping_add(4), cpu.esi)?;
    write(cpu, mem, 0x2d_f799, cpu.esp.wrapping_add(0x10), cpu.ecx)?;
    let code = stack(cpu, mem, 0x2d_f79d, 0x1c)?;
    cpu.ecx = code;
    write(cpu, mem, 0x2d_f7a1, cpu.esi, TREE_VTABLE)?;
    write(cpu, mem, 0x2d_f7a7, cpu.esi.wrapping_add(0x10), cpu.ecx)?;
    constructed(cpu, mem, code, pc + 0x4f, 8)
}

/// The same, from a construction record.
pub(super) fn construct_tree_record(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    enter_frame(cpu, mem, pc, TREE_HANDLER)?;
    push_at(cpu, mem, 0x2d_f7e6, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = stack(cpu, mem, 0x2d_f7e9, 0x18)?;
    write(cpu, mem, 0x2d_f7ed, cpu.esi, BASE_VTABLE)?;
    set_word(cpu, mem, 0x2d_f7f3, cpu.esi.wrapping_add(6), 1)?;
    cpu.eax = read(cpu, mem, 0x2d_f7f9, cpu.ecx)?;
    write(cpu, mem, 0x2d_f7fb, cpu.esi.wrapping_add(8), cpu.eax)?;
    write(cpu, mem, 0x2d_f7fe, cpu.esi, TREE_BASE_VTABLE)?;
    cpu.eax = read(cpu, mem, 0x2d_f804, cpu.ecx.wrapping_add(4))?;
    write(cpu, mem, 0x2d_f807, cpu.esi.wrapping_add(0xc), cpu.eax)?;
    step_word(cpu, mem, 0x2d_f80a, cpu.eax.wrapping_add(6), true)?;
    write(cpu, mem, 0x2d_f80e, cpu.esp.wrapping_add(4), cpu.esi)?;
    write(cpu, mem, 0x2d_f812, cpu.esi, TREE_VTABLE)?;
    let code = read(cpu, mem, 0x2d_f818, cpu.ecx.wrapping_add(8))?;
    cpu.ecx = code;
    write(cpu, mem, 0x2d_f81b, cpu.esp.wrapping_add(0x10), 0)?;
    write(cpu, mem, 0x2d_f823, cpu.esi.wrapping_add(0x10), cpu.ecx)?;
    constructed(cpu, mem, code, pc + 0x5b, 4)
}

/// Retain the MOPP program, then unlink and return the tree shape.
fn constructed(cpu: &mut CpuAbi, mem: &mut Guest, code: u32, pc: u32, pops: u32) -> Step {
    let count_addr = code.wrapping_add(0x24);
    let count = MoppReferenceCount(mem.u32(count_addr)?);
    mem.set_u32(count_addr, count.retain().0)?;

    cpu.ecx = stack(cpu, mem, pc, 8)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, pc + 6)?;
    write(cpu, mem, pc + 7, cpu.fs_base, cpu.ecx)?;
    drop_frame(cpu);
    ret(cpu, mem, pc + 0x11, pops)
}
