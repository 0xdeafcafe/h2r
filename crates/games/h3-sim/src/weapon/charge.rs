//! Spew-charge (Halo 3 trigger behaviour 6, the Spartan laser) on Halo 2's
//! charge arm (docs/games/h3/weapons.md, "What Halo 2's update does not
//! do"). The converter writes the trigger as Halo 2's charge (3), whose
//! charging time, charged time, overcharged action and barrels are the
//! same fields; Halo 3's arm (`0x820fe428`) adds two things Halo 2's lacks:
//!
//! | Halo 3 | [`ChargeRule`] field |
//! |---|---|
//! | idle: a charge begins only with the fresh-press bit (bit 0), set on a release and cleared when the charge begins | `fresh_press` |
//! | state 1, held: the first barrel (the tracer) is requested every tick | `spew_while_charging` |
//!
//! The behaviour is read from the trigger's sidecar element (`h3_triggers`,
//! `behavior_h3`); every other behaviour answers Halo 2's arm.

use sim_objects::weapon_steps::{ChargeRule, Unported};
use sim_tags::generated::Weap;

/// Halo 3's spew-charge trigger behaviour.
pub const SPEW_CHARGE: u16 = 6;

/// The gap when the weapon's triggers have no sidecar elements (a `weap`
/// without the Halo 3 extension).
pub const NO_SIDECAR: Unported = "the weapon has no Halo 3 trigger block";

/// The rule for trigger `trigger` of `weap`.
pub fn rule(weap: &Weap, trigger: u16) -> Result<ChargeRule, Unported> {
    if weap.h3_triggers.len() != weap.triggers.len() {
        return Err(NO_SIDECAR);
    }
    let spew_charge = weap.h3_triggers.get(usize::from(trigger)).is_some_and(|t| t.behavior_h3 == SPEW_CHARGE);
    Ok(ChargeRule { fresh_press: spew_charge, spew_while_charging: spew_charge })
}
