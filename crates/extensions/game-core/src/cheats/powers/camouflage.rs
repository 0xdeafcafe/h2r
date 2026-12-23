//! Active camouflage on or off: the first local user's unit, at the original's level.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::handle::DatumHandle;

use super::user;
use crate::cheats::Outcome;

/// `unit_set_active_camo` (`0x11a830`): EAX the unit, XMM1 the fade time in seconds, the stack
/// the on flag (`ret 4`). On, it sets the unit's camouflage flag and its level, one over the
/// time (the script command `unit_set_active_camo` evaluates to it); off, it clears the flag and
/// sets the same level (`unit_active_camouflage_disable`, `0xd0e00`); both tell the simulation.
pub(super) const SET_ACTIVE_CAMO: u32 = 0x0011_a830;

/// The fade time that sets the level the original's cheat sets, on or off: it passes a full level
/// (`1.0`) that the unit keeps at a quarter, and one over four seconds is the same quarter.
pub(super) const FADE_SECONDS: f32 = 4.0;

/// The call that switches `unit`'s camouflage `on` or off.
pub(super) fn set(unit: DatumHandle, on: bool) -> GuestCall {
    GuestCall::new(SET_ACTIVE_CAMO)
        .eax(unit.raw())
        .xmm1(FADE_SECONDS.to_bits().into())
        .args([u32::from(on)])
}

/// Switches the first active user's unit's camouflage `on` or off; nothing, with the reason, when
/// there is no such unit.
pub(super) async fn run(cx: &Cx, on: bool) -> Result<Outcome, EntryError> {
    let (_, unit) = match cx.read(user::first_unit)? {
        Ok(found) => found,
        Err(why) => return Ok(Outcome::nothing(why)),
    };
    cx.call(set(unit, on)).await?;
    Ok(Outcome::Done)
}
