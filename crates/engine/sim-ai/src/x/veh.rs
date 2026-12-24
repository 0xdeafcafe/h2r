//! `x::veh`: vehicles.

use crate::cx::AiCx;
use crate::entry::Reg;

use super::call;

/// `f0f90` (`eax` a vehicle object): whether its definition's flag bit 7 (`+0x1ec`) is set.
pub async fn vehicle_causes_collision_damage(cx: &mut AiCx<'_>, object: u32) -> bool {
    call(cx, 0xf0f90, &[(Reg::Eax, object)], &[]).await.eax as u8 != 0
}
