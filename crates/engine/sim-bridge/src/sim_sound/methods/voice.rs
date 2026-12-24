//! The sound manager's platform mix.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

const TAGS: u32 = 0x004e_3b44;
const GLOBALS: u32 = 0x004e_034c;
const SOUND_GLOBALS: u32 = 0x004e_6380;

/// `0x125df0()`: the globals' default platform mix.
pub(super) fn reset_platform_sound_mix(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = m.u32(GLOBALS)?;
    c.ecx = m.u32(c.eax.wrapping_add(0xc0))?;
    c.eax = if c.ecx != 0 {
        m.u32(c.eax.wrapping_add(0xc4))?
    } else {
        0
    };
    c.eax = m.u32(c.eax.wrapping_add(0x14))?;
    sub_flags(c, c.eax, u32::MAX, 32);
    if c.eax == u32::MAX {
        return m.ret(c, 0);
    }
    c.ecx = m.u32(TAGS)?;
    c.eax &= 0xffff;
    let saved = c.esi;
    push(c, m, saved)?;
    c.eax = shl(c, c.eax, 4);
    c.esi = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
    c.edx = c.esi.wrapping_add(0x28);
    let argument = c.edx;
    push(c, m, argument)?;
    c.ecx = c.esi.wrapping_add(0x20);
    c.edx = c.esi.wrapping_add(0x18);
    m.call(c, 0x0021_f6d0, 0x0012_5e33)
}

pub(super) fn reset_platform_sound_mix_resume(
    c: &mut CpuAbi,
    m: &mut Guest,
    _: u32,
) -> Result<TransferAbi, GuestFault> {
    c.ecx = m.u32(c.esi.wrapping_add(0x48))?;
    c.eax = m.u32(SOUND_GLOBALS)?;
    m.set_u32(c.eax.wrapping_add(0x1ec), c.ecx)?;
    c.edx = m.u32(c.esi.wrapping_add(0x4c))?;
    m.set_u32(c.eax.wrapping_add(0x1f0), c.edx)?;
    c.ecx = m.u32(c.esi.wrapping_add(0x50))?;
    m.set_u32(c.eax.wrapping_add(0x1f4), c.ecx)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}
