//! Halo 3's weapon rules that Halo 2's weapon update has no field for
//! (docs/games/h3/weapons.md, "What Halo 2's update does not do"). Halo 2's
//! update fires a converted Halo 3 weapon from its Halo 2 fields (triggers,
//! barrels, rate of fire, error, heat, charge); this step answers only the
//! questions it asks a registered step ([`sim_objects::weapon_steps`]).
//!
//! | Module | Holds |
//! |---|---|
//! | [`heat`] | the type-7 overheat latch and the hold bit at the overheat |
//! | [`charge`] | spew-charge's fresh press and its first barrel while charging |
//! | [`melee`] | the melee blow a strike lands, and the clang |
//!
//! [`Halo3Weapon`] is the [`WeaponStep`] the crate registers
//! ([`crate::register`]).

use sim_objects::movement::MovementModel;
use sim_objects::weapon_steps::{
    BarrelNow, ChargeRule, HeatRule, LungeIn, MeleeIn, MeleeOut, Unported, WeaponStep, WeaponStepHost,
};
use sim_tags::formats::TagFormat;

pub mod charge;
pub mod heat;
pub mod melee;

#[cfg(test)]
mod melee_tests;
#[cfg(test)]
mod tests;

/// The step's gap when the host has no `weap` record for the weapon.
pub const NO_WEAPON: Unported = "the host holds no weap record for the weapon";

/// Halo 3's weapon rules. The match's model is Halo 3's (the sandbox's
/// weapons axis is the movement key until a separate axis exists): under
/// another model a Halo 3 weapon takes Halo 2's rules, named once as a gap.
pub struct Halo3Weapon;

impl WeaponStep for Halo3Weapon {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn heat(&self, weapon: u32, barrels: &[BarrelNow], host: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
        let weap = host.weapon(weapon).ok_or(NO_WEAPON)?;
        Ok(heat::of(&weap, barrels))
    }

    fn charge(&self, weapon: u32, trigger: u16, host: &mut dyn WeaponStepHost) -> Result<ChargeRule, Unported> {
        let weap = host.weapon(weapon).ok_or(NO_WEAPON)?;
        charge::rule(&weap, trigger)
    }

    fn melee(&self, weapon: u32, strike: &MeleeIn, host: &mut dyn WeaponStepHost) -> Result<MeleeOut, Unported> {
        let weap = host.weapon(weapon).ok_or(NO_WEAPON)?;
        Ok(melee::MeleeDef::read(&weap)?.strike(strike))
    }

    fn lunge(&self, weapon: u32, strike: &LungeIn, host: &mut dyn WeaponStepHost) -> Result<Option<[f32; 3]>, Unported> {
        let weap = host.weapon(weapon).ok_or(NO_WEAPON)?;
        // The extension's flags are only there on a converted Halo 3 `weap`.
        melee::MeleeDef::read(&weap)?;
        Ok(crate::dash::lunge(strike.offset, strike.velocity, strike.lunging, weap.h3_secondary_flags))
    }
}
