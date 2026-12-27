//! Guest boundaries for section sizes and bitmap scans.

#[cfg(test)]
mod tests;

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_core::lowest_set_bit::lowest_set_index;
use sim_core::section_size::{SectionHeader, mapped_size};

// Each handler receives its own entry as `entry`. `eip` follows the retail
// instruction offsets so that a fault reports the access that failed.

pub(super) fn section_size(
    entry: u32,
    cpu: &mut CpuAbi,
    g: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.eip = entry;
    let header = g.u32(cpu.esp.wrapping_add(4))?;
    cpu.eax = header;
    cpu.eip = entry.wrapping_add(4);
    let virtual_size = g.u32(header.wrapping_add(8))?;
    cpu.eax = mapped_size(SectionHeader { virtual_size });
    cpu.eip = entry.wrapping_add(7);
    guest_callback::ret(g, cpu, 4)
}

pub(super) fn lowest_set_bit(
    entry: u32,
    cpu: &mut CpuAbi,
    g: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let index = lowest_set_index(cpu.ecx);
    // BSF leaves EAX alone for an empty word and defines only ZF.
    cpu.eax = index.unwrap_or(cpu.eax);
    let zero = if index.is_none() { 0x40 } else { 0 };
    cpu.eflags = (cpu.eflags & !0x8d5) | zero;
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x40;
    cpu.eip = entry.wrapping_add(3);
    guest_callback::ret(g, cpu, 0)
}
