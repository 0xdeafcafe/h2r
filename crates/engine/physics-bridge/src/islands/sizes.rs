//! The island's running size totals: `+8` the largest constraint record,
//! `+0xc`, `+0x10` and `+0x18` the constraint sums, `+0x14` the motion sum.

use super::*;

/// Grows the island's totals by one constraint's sizes (argument two).
pub(super) fn add_constraint_sizes(
    _pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.edx = stack(cpu, mem, 0x31_5f60, 8)?;
    cpu.eax = read(cpu, mem, 0x31_5f64, cpu.edx)?;
    push_at(cpu, mem, 0x31_5f66, cpu.esi)?;
    let island = cpu.ecx;
    cpu.esi = read(cpu, mem, 0x31_5f67, island.wrapping_add(8))?;
    sub_flags(cpu, cpu.esi, cpu.eax, 32);
    if (cpu.esi as i32) > (cpu.eax as i32) {
        cpu.eax = cpu.esi;
    }
    write(cpu, mem, 0x31_5f70, island.wrapping_add(8), cpu.eax)?;
    cpu.esi = read(cpu, mem, 0x31_5f73, cpu.edx.wrapping_add(4))?;
    sub_flags(cpu, cpu.eax, cpu.esi, 32);
    if (cpu.eax as i32) <= (cpu.esi as i32) {
        cpu.eax = cpu.esi;
    }
    cpu.esi = read(cpu, mem, 0x31_5f7c, island.wrapping_add(0xc))?;
    write(cpu, mem, 0x31_5f7f, island.wrapping_add(8), cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x31_5f82, cpu.edx.wrapping_add(4))?;
    cpu.esi = add(cpu, cpu.esi, cpu.eax);
    write(cpu, mem, 0x31_5f87, island.wrapping_add(0xc), cpu.esi)?;
    cpu.eax = read(cpu, mem, 0x31_5f8a, cpu.edx.wrapping_add(8))?;
    cpu.esi = read(cpu, mem, 0x31_5f8d, island.wrapping_add(0x10))?;
    cpu.esi = add(cpu, cpu.esi, cpu.eax);
    cpu.eax = read(cpu, mem, 0x31_5f92, island.wrapping_add(0x18))?;
    write(cpu, mem, 0x31_5f95, island.wrapping_add(0x10), cpu.esi)?;
    cpu.edx = read(cpu, mem, 0x31_5f98, cpu.edx.wrapping_add(0xc))?;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    write(cpu, mem, 0x31_5f9d, island.wrapping_add(0x18), cpu.eax)?;
    cpu.esi = pop_at(cpu, mem, 0x31_5fa0)?;
    ret(cpu, mem, 0x31_5fa1, 8)
}

/// Takes one constraint's sizes back off the three sums.
pub(super) fn remove_constraint_sizes(
    _pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 0x31_5fb0, 8)?;
    cpu.edx = read(cpu, mem, 0x31_5fb4, cpu.eax.wrapping_add(4))?;
    push_at(cpu, mem, 0x31_5fb7, cpu.esi)?;
    let island = cpu.ecx;
    let total = read(cpu, mem, 0x31_5fb8, island.wrapping_add(0xc))?;
    write(
        cpu,
        mem,
        0x31_5fb8,
        island.wrapping_add(0xc),
        total.wrapping_sub(cpu.edx),
    )?;
    sub_flags(cpu, total, cpu.edx, 32);
    cpu.edx = read(cpu, mem, 0x31_5fbb, cpu.eax.wrapping_add(8))?;
    cpu.esi = read(cpu, mem, 0x31_5fbe, island.wrapping_add(0x10))?;
    cpu.esi = sub(cpu, cpu.esi, cpu.edx);
    cpu.edx = read(cpu, mem, 0x31_5fc3, island.wrapping_add(0x18))?;
    write(cpu, mem, 0x31_5fc6, island.wrapping_add(0x10), cpu.esi)?;
    cpu.eax = read(cpu, mem, 0x31_5fc9, cpu.eax.wrapping_add(0xc))?;
    cpu.edx = sub(cpu, cpu.edx, cpu.eax);
    write(cpu, mem, 0x31_5fce, island.wrapping_add(0x18), cpu.edx)?;
    cpu.esi = pop_at(cpu, mem, 0x31_5fd1)?;
    ret(cpu, mem, 0x31_5fd2, 8)
}

pub(super) fn add_motion_size(
    _pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    motion_size(0x31_5fe0, add, cpu, mem)
}

pub(super) fn remove_motion_size(
    _pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    motion_size(0x31_5ff0, sub, cpu, mem)
}

/// The two motion total methods share one instruction layout.
fn motion_size(
    entry: u32,
    apply: fn(&mut CpuAbi, u32, u32) -> u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.edx = read(cpu, mem, entry, cpu.ecx.wrapping_add(0x14))?;
    cpu.eax = stack(cpu, mem, entry + 3, 4)?;
    cpu.edx = apply(cpu, cpu.edx, cpu.eax);
    write(cpu, mem, entry + 9, cpu.ecx.wrapping_add(0x14), cpu.edx)?;
    ret(cpu, mem, entry + 0xc, 4)
}
