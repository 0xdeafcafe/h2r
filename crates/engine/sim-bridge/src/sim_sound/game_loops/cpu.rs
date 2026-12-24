//! The shared instruction effects, with the globals and the epilogue only the
//! loops use.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

pub(super) use crate::sim_sound::callback_abi::cpu::*;

pub(super) const TAGS: u32 = 0x004e_3b44;
pub(super) const LOOPING: u32 = 0x004e_d28c;
pub(super) const OBJECTS: u32 = 0x004e_0300;
/// `0x18d1c0(owner)`: the looping sound a script's tag plays.
pub(super) const SOUND_INDEX: u32 = 0x0018_d1c0;

/// `pop edi, esi, ebp, ebx; add esp, frame; ret cleanup`.
pub(super) fn epilogue(c: &mut CpuAbi, m: &mut Guest, frame: u32, cleanup: u32) -> Result<TransferAbi, GuestFault> {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, frame);
    m.ret(c, cleanup)
}
