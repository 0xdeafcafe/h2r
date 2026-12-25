//! Status, marks and seeking.

use super::{method, reader, returned_bool, vcall};
use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

type Step = Result<TransferAbi, GuestFault>;

/// The shared tail of the `hkBool` queries: stores `value` through the out
/// argument at `[esp + 8]`. `base` is the first instruction of the tail.
fn return_bool(cpu: &mut CpuAbi, mem: &mut Guest, base: u32, value: bool) -> Step {
    cpu.eax = stack(cpu, mem, base, 8)?;
    if !value {
        logic_flags(cpu, 0);
    }
    cpu.ecx = cpu.ecx & !0xff | u32::from(value);
    set_byte(cpu, mem, base + 6, cpu.eax, value.into())?;
    cpu.ecx = pop_at(cpu, mem, base + 8)?;
    ret(cpu, mem, base + 9, 4)
}

/// True while bytes are buffered, else whatever the inner stream says.
pub(super) fn is_ok(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_9a20 {
        push_at(cpu, mem, pc, cpu.ecx)?;
        cpu.eax = read(cpu, mem, 0x2d_9a21, cpu.ecx.wrapping_add(reader::CURRENT))?;
        let end = read(cpu, mem, 0x2d_9a24, cpu.ecx.wrapping_add(reader::END))?;
        sub_flags(cpu, cpu.eax, end, 32);
        if cpu.eax != end {
            return return_bool(cpu, mem, 0x2d_9a47, true);
        }
        cpu.ecx = read(cpu, mem, 0x2d_9a29, cpu.ecx.wrapping_add(reader::INNER))?;
        cpu.edx = read(cpu, mem, 0x2d_9a2c, cpu.ecx)?;
        cpu.eax = cpu.esp.wrapping_add(3);
        push_at(cpu, mem, 0x2d_9a32, cpu.eax)?;
        return vcall(cpu, mem, 0x2d_9a33, cpu.edx, method::IS_OK, 0x2d_9a36);
    }
    if returned_bool(cpu, mem, 0x2d_9a36)? {
        return_bool(cpu, mem, 0x2d_9a47, true)
    } else {
        return_bool(cpu, mem, 0x2d_9a3b, false)
    }
}

/// A mark needs a buffer capacity.
pub(super) fn mark_supported(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, pc, cpu.ecx.wrapping_add(reader::CAPACITY))?;
    logic_flags(cpu, cpu.eax);
    let supported = u8::from(cpu.eax != 0);
    cpu.eax = stack(cpu, mem, 0x2d_9a65, 4)?;
    cpu.ecx = cpu.ecx & !0xff | u32::from(supported);
    set_byte(cpu, mem, 0x2d_9a6c, cpu.eax, supported)?;
    ret(cpu, mem, 0x2d_9a6e, 4)
}

/// Marks the position; 1 when the limit exceeds the capacity.
pub(super) fn set_mark(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, pc, cpu.ecx.wrapping_add(reader::CURRENT))?;
    push_at(cpu, mem, 0x2d_9a83, cpu.esi)?;
    cpu.esi = read(cpu, mem, 0x2d_9a84, cpu.ecx.wrapping_add(reader::CAPACITY))?;
    let mark = cpu.ecx.wrapping_add(reader::MARK);
    write(cpu, mem, 0x2d_9a87, mark, cpu.eax)?;
    cpu.eax = stack(cpu, mem, 0x2d_9a8a, 8)?;
    cpu.edx = zero(cpu);
    sub_flags(cpu, cpu.eax, cpu.esi, 32);
    cpu.edx = u32::from(cpu.eax as i32 > cpu.esi as i32);
    let limit = cpu.ecx.wrapping_add(reader::MARK_LIMIT);
    write(cpu, mem, 0x2d_9a95, limit, cpu.eax)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_9a98)?;
    cpu.eax = cpu.edx;
    ret(cpu, mem, 0x2d_9a9b, 4)
}

/// Returns to the mark; 1 when there is none.
pub(super) fn rewind(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, pc, cpu.ecx.wrapping_add(reader::MARK))?;
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        cpu.eax = 1;
        return ret(cpu, mem, 0x2d_9ab2, 0);
    }
    let current = cpu.ecx.wrapping_add(reader::CURRENT);
    write(cpu, mem, 0x2d_9aa7, current, cpu.eax)?;
    cpu.eax = zero(cpu);
    ret(cpu, mem, 0x2d_9aac, 0)
}

/// False without an inner stream, else its answer.
pub(super) fn seek_tell_supported(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_9ac0 {
        push_at(cpu, mem, pc, cpu.ecx)?;
        cpu.eax = read(cpu, mem, 0x2d_9ac1, cpu.ecx.wrapping_add(reader::INNER))?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax == 0 {
            return return_bool(cpu, mem, 0x2d_9ae5, false);
        }
        cpu.ecx = cpu.eax;
        cpu.eax = read(cpu, mem, 0x2d_9aca, cpu.ecx)?;
        cpu.edx = cpu.esp.wrapping_add(3);
        push_at(cpu, mem, 0x2d_9ad0, cpu.edx)?;
        let table = cpu.eax;
        return vcall(
            cpu,
            mem,
            0x2d_9ad1,
            table,
            method::SEEK_TELL_SUPPORTED,
            0x2d_9ad4,
        );
    }
    if returned_bool(cpu, mem, 0x2d_9ad4)? {
        return_bool(cpu, mem, 0x2d_9ad9, true)
    } else {
        return_bool(cpu, mem, 0x2d_9ae5, false)
    }
}

/// Empties the buffer, drops the mark and tail-calls the inner `seek`.
pub(super) fn seek(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    let this = cpu.ecx;
    write(cpu, mem, pc + 3, this.wrapping_add(reader::MARK), cpu.eax)?;
    write(
        cpu,
        mem,
        pc + 6,
        this.wrapping_add(reader::MARK_LIMIT),
        cpu.eax,
    )?;
    cpu.eax = zero(cpu);
    write(cpu, mem, pc + 0xb, this.wrapping_add(reader::CURRENT), 0)?;
    write(cpu, mem, pc + 0xe, this.wrapping_add(reader::END), 0)?;
    cpu.ecx = read(cpu, mem, pc + 0x11, this.wrapping_add(reader::INNER))?;
    cpu.eax = read(cpu, mem, pc + 0x14, cpu.ecx)?;
    let target = read(cpu, mem, pc + 0x16, cpu.eax.wrapping_add(method::SEEK))?;
    cpu.eip = target;
    Ok(TransferAbi::jump(target))
}

/// The inner position less the bytes still buffered, or -1.
pub(super) fn tell(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2d_9b20 {
        cpu.edx = read(cpu, mem, pc, cpu.ecx.wrapping_add(reader::CURRENT))?;
        push_at(cpu, mem, 0x2d_9b23, cpu.esi)?;
        cpu.esi = read(cpu, mem, 0x2d_9b24, cpu.ecx.wrapping_add(reader::END))?;
        cpu.ecx = read(cpu, mem, 0x2d_9b27, cpu.ecx.wrapping_add(reader::INNER))?;
        cpu.eax = read(cpu, mem, 0x2d_9b2a, cpu.ecx)?;
        sub_flags(cpu, cpu.esi, cpu.edx, 32);
        cpu.esi = cpu.esi.wrapping_sub(cpu.edx);
        let table = cpu.eax;
        return vcall(cpu, mem, 0x2d_9b2e, table, method::TELL, 0x2d_9b31);
    }
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        cpu.eax = u32::MAX;
        logic_flags(cpu, cpu.eax);
        cpu.esi = pop_at(cpu, mem, 0x2d_9b3c)?;
        return ret(cpu, mem, 0x2d_9b3d, 0);
    }
    sub_flags(cpu, cpu.eax, cpu.esi, 32);
    cpu.eax = cpu.eax.wrapping_sub(cpu.esi);
    cpu.esi = pop_at(cpu, mem, 0x2d_9b37)?;
    ret(cpu, mem, 0x2d_9b38, 0)
}
