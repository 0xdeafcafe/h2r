//! The cheat commands that act once on the local player's own unit: teleport to camera and active
//! camouflage, on and off ([`Action::TeleportToCamera`], [`Action::ActiveCamouflage`],
//! [`Action::DisableCamouflage`]).
//!
//! The retail game keeps the original's cheat code out of the shipped image, so each command is
//! the original's recipe over the game's own helpers that retail still has:
//!
//! * [`teleport`]: the first local user's observer camera and that user's unit. If the camera is
//!   inside the map (its cluster is not none), the unit's ultimate parent (the vehicle it sits in,
//!   else the unit itself) is taken out of limbo if it is there and moved to the camera's point with
//!   the game's `object_set_position` ([`super::OBJECT_SET_POSITION`]), which reconnects it to the
//!   map and tells its physics;
//! * [`camouflage`]: the first local user's unit switched to active camouflage (or back) at the
//!   original's level, with the game's script entry for it (`unit_set_active_camo`), as the original's
//!   `cheat_active_camouflage(boolean)` does for the first active user.
//!
//! "First local user" is `players_first_active_user` (`0x14dde0`): the first of the four local users
//! the player globals map to a player ([`user`]).
//!
//! Where a command cannot act (the camera is outside the map, no user is playing, the player has
//! no unit) nothing is done and [`execute`] answers [`Outcome::Nothing`] with the reason, so the
//! command is never shown as a success; the caller has already checked the policy and that a game
//! is playing.

mod camouflage;
mod teleport;
mod user;

#[cfg(test)]
mod tests;

use guest_layout::entry::{Cx, EntryError};

use super::{Action, Outcome};

/// The guest calls the actions make.
pub(super) const GUEST_CALLS: &[u32] = &[teleport::SET_POSITION, camouflage::SET_ACTIVE_CAMO];

/// Runs `action` if it is one of ours: [`Action::TeleportToCamera`], [`Action::ActiveCamouflage`] or
/// [`Action::DisableCamouflage`].
/// The drops are another module's; for them this does nothing.
///
/// `scratch` is at least a vector's twelve bytes of guest memory the call may use. The answer is
/// [`Outcome::Done`] when the guest call ran, else [`Outcome::Nothing`] with why it did not.
pub(super) async fn execute(cx: &Cx, action: Action, scratch: u32) -> Result<Outcome, EntryError> {
    match action {
        Action::TeleportToCamera => teleport::run(cx, scratch).await,
        Action::ActiveCamouflage => camouflage::run(cx, true).await,
        Action::DisableCamouflage => camouflage::run(cx, false).await,
        Action::AllWeapons | Action::AllVehicles | Action::AllPowerups => Ok(Outcome::nothing("not a command of this module")),
    }
}
