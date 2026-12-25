//! Handing memory back to the allocator: an 8-byte-element array, a deleted
//! world object and the two sized objects the unwind handlers free.

use super::*;

/// Frees the heap storage of `{data, size, capacity}` in ECX.
pub(super) fn element_array(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30_d130 {
        cpu.edx = cpu.ecx;
        cpu.eax = read(cpu, mem, 0x30_d132, cpu.edx.wrapping_add(8))?;
        test(cpu, cpu.eax);
        if (cpu.eax as i32) < 0 {
            return ret(cpu, mem, 0x30_d154, 0);
        }
        cpu.ecx = read(cpu, mem, 0x30_d139, MEMORY)?;
        push_at(cpu, mem, 0x30_d13f, cpu.esi)?;
        cpu.esi = read(cpu, mem, 0x30_d140, cpu.ecx)?;
        cpu.eax = and(cpu, cpu.eax, CAPACITY_MASK);
        push_at(cpu, mem, 0x30_d147, 0x12)?;
        cpu.eax = shl(cpu, cpu.eax, 3);
        push_at(cpu, mem, 0x30_d14c, cpu.eax)?;
        cpu.eax = read(cpu, mem, 0x30_d14d, cpu.edx)?;
        push_at(cpu, mem, 0x30_d14f, cpu.eax)?;
        return virtual_call(cpu, mem, 0x30_d150, cpu.esi, 0x14, 0x30_d153);
    }
    cpu.esi = pop_at(cpu, mem, 0x30_d153)?;
    ret(cpu, mem, 0x30_d154, 0)
}

/// Destructs the object, then frees it when the argument's low bit is set.
pub(super) fn delete_object(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_d250 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, 0x30_d253, DESTRUCT_OBJECT, 0x30_d258)
        }
        0x30_d258 => {
            let flags = byte(cpu, mem, pc, cpu.esp.wrapping_add(8))?;
            if test_byte(cpu, flags & 1) {
                cpu.edx = word(cpu, mem, 0x30_d25f, cpu.esi.wrapping_add(4))?.into();
                cpu.ecx = read(cpu, mem, 0x30_d263, MEMORY)?;
                cpu.eax = read(cpu, mem, 0x30_d269, cpu.ecx)?;
                push_at(cpu, mem, 0x30_d26b, 0x22)?;
                push_at(cpu, mem, 0x30_d26d, cpu.edx)?;
                push_at(cpu, mem, 0x30_d26e, cpu.esi)?;
                return virtual_call(cpu, mem, 0x30_d26f, cpu.eax, 0x14, 0x30_d272);
            }
            deleted(cpu, mem)
        }
        _ => deleted(cpu, mem),
    }
}

fn deleted(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x30_d274)?;
    ret(cpu, mem, 0x30_d275, 4)
}

/// Frees the argument, whose size is its word at `+4`, under `class`.
fn free_sized(pc: u32, entry: u32, class: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == entry {
        cpu.eax = stack(cpu, mem, entry, 4)?;
        cpu.ecx = read(cpu, mem, entry + 4, MEMORY)?;
        cpu.edx = read(cpu, mem, entry + 0xa, cpu.ecx)?;
        push_at(cpu, mem, entry + 0xc, cpu.esi)?;
        cpu.esi = word(cpu, mem, entry + 0xd, cpu.eax.wrapping_add(4))?.into();
        push_at(cpu, mem, entry + 0x11, class)?;
        push_at(cpu, mem, entry + 0x13, cpu.esi)?;
        push_at(cpu, mem, entry + 0x14, cpu.eax)?;
        return virtual_call(cpu, mem, entry + 0x15, cpu.edx, 0x14, entry + 0x18);
    }
    cpu.esi = pop_at(cpu, mem, entry + 0x18)?;
    ret(cpu, mem, entry + 0x19, 0)
}

pub(super) fn small_info(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    free_sized(pc, 0x31_1120, 0x2a, cpu, mem)
}

pub(super) fn small_object(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    free_sized(pc, 0x31_8950, 0x1d, cpu, mem)
}
