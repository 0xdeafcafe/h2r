//! Guest boundaries for compressed payloads ([`sim_net::payload`]).
//!
//! Retail borrows a work buffer from the resource cache and fails when the
//! cache is absent. The Rust code needs no such buffer, so it has no such
//! failure.

#[cfg(test)]
mod tests;

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_net::payload::Payload;

/// `pack(source, target, &size, capacity, level)`, with the source length in EDI.
pub(super) fn pack(entry: u32, cpu: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let [source, target, size, capacity, level] = arguments(entry, cpu, g)?;
    let data = bytes(g, source, cpu.edi)?;
    let packed = Payload::pack(&data, level, capacity as usize);
    if let Some(packed) = &packed {
        g.write_bytes(target, packed, 1)?;
        g.set_u32(size, packed.len() as u32)?;
    }
    finish(cpu, g, packed.is_some(), 20)
}

/// `unpack(source, length, target, &size)`.
pub(super) fn unpack(entry: u32, cpu: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let [source, length, target, size] = arguments(entry, cpu, g)?;
    let packed = bytes(g, source, length)?;
    let data = Payload::new(&packed).unpack();
    if let Ok(data) = &data {
        g.write_bytes(target, data, 1)?;
        g.set_u32(size, data.len() as u32)?;
    }
    finish(cpu, g, data.is_ok(), 16)
}

fn arguments<const N: usize>(entry: u32, cpu: &mut CpuAbi, g: &Guest) -> Result<[u32; N], GuestFault> {
    cpu.eip = entry;
    let mut words = [0; N];
    for (word, at) in words.iter_mut().zip((4u32..).step_by(4)) {
        *word = g.u32(cpu.esp.wrapping_add(at))?;
    }
    Ok(words)
}

fn bytes(g: &Guest, at: u32, length: u32) -> Result<Vec<u8>, GuestFault> {
    let mut bytes = vec![0; length as usize];
    g.read_bytes(at, &mut bytes, 1)?;
    Ok(bytes)
}

/// Returns whether it worked in AL.
fn finish(cpu: &mut CpuAbi, g: &mut Guest, ok: bool, pops: u32) -> Result<TransferAbi, GuestFault> {
    cpu.eax = cpu.eax & !0xff | u32::from(ok);
    guest_callback::ret(g, cpu, pops)
}
