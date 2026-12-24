//! `x::weap`: weapons (`0x101....`), as the AI calls them.

use super::{Word, call, call_mem};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// `101a10` (`ebx` a weapon, stack 0 a float): sets the weapon's rate from `v`.
pub async fn weapon_set_current_amount(cx: &mut AiCx<'_>, weapon: impl Word, v: f32) {
    call(cx, 0x101a10, &[(Reg::Ebx, weapon.word())], &[v.to_bits()]).await;
}

/// `1018b0` (stack 0 a weapon, stack 1 a pointer to one word per trigger, read and clamped in
/// place): sets the weapon's rounds from `value`. The lane's call passes one word; a weapon with
/// more triggers reads past it, which the host's block keeps at zero.
pub async fn weapon_set_total_rounds(cx: &mut AiCx<'_>, weapon: impl Word, value: &mut u16) {
    let mut mem = [Some(Mem::new(Slot::Stack(1), &[u32::from(*value)])), None];
    call_mem(cx, 0x1018b0, &[], &[weapon.word()], &mut mem).await;
    *value = mem[0].as_ref().expect("the block comes back").words[0] as u16;
}
