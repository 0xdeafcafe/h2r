//! `d6a70`, the shield-depleted step the depletion `d6800` ends with, as a
//! typed kernel (docs/rewrites/sim-bridge/lifted-to-rust-map.md, slice K). Read at its
//! address with `h2 disasm`; the object is in `edi`, there is no stack
//! argument and it answers whatever `ba7f0` leaves in `eax`.
//!
//! Unless the body's flag bit 3 ([`flags::SHIELD_EFFECT`]) is already set:
//! when the object has damage information (`d5b60`) and a positive shield
//! vitality (`+e8`) the recharge effect (`176780`) starts, with the
//! information's effect (`+b0`) and the owner word `[0x467420]` in `ebx`;
//! then the shield's running sum (`+f4`) is cleared, the flag set, and the
//! shield effect (`ba7f0`) started.

use std::future::Future;

use crate::damage_update::{DamageBody, flags};

/// The state the kernel reads and writes, and the callees it makes.
pub trait ShieldHost {
    /// The body's damage fields.
    fn body(&self) -> DamageBody;
    fn set_shield_sum(&mut self, v: f32);
    fn set_flags(&mut self, v: u16);
    /// `d5b60(object)`: the damage information's address, 0 for none (the
    /// Rust leaf, [`leaves::info`](super::leaves::info)).
    fn info(&mut self) -> u32;
    /// The information's word at `+b0`.
    fn info_effect(&self, info: u32) -> u32;
    /// The word at `[0x467420]`.
    fn owner(&self) -> u32;
    /// `176780(edx: object, ebx: owner, xmm0: 0; effect, 0, 0, 0)`.
    fn recharge_effect(&mut self, effect: u32, owner: u32) -> impl Future<Output = ()> + Send;
    /// `ba7f0(object, -1, 2, -1)`: its `eax`.
    fn shield_effect(&mut self) -> impl Future<Output = u32> + Send;
}

/// `d6a70 (object: edi) -> eax`. `slot` is the object's index (`edi &
/// ffff`): the function leaves its times 3 in `eax` above the low byte
/// when it ends at the flag test, and the flags' byte shifted right 3 in
/// it.
pub async fn shield_depleted<H: ShieldHost>(host: &mut H, slot: u32) -> u32 {
    let body = host.body();
    let flag_byte = (body.flags() & 0xff) as u8;
    if flag_byte >> 3 & 1 != 0 {
        return slot.wrapping_mul(3) & !0xff | u32::from(flag_byte >> 3);
    }
    let info = host.info();
    if info != 0 && body.shield_vitality() > 0.0 {
        let effect = host.info_effect(info);
        let owner = host.owner();
        host.recharge_effect(effect, owner).await;
    }
    host.set_shield_sum(0.0);
    host.set_flags(body.flags() | flags::SHIELD_EFFECT);
    host.shield_effect().await
}

#[cfg(test)]
mod tests;
