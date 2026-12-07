//! Halo 3's weapon trigger loop and heat latch as a native sim system
//! (docs/games/h3/weapon-sim.md, slice 4), the step `sim-objects` branches to
//! for a weapon whose definition is in Halo 3's format and whose match enables
//! it ([`sim_objects::weapon_steps`]).
//!
//! | Module | Holds |
//! |---|---|
//! | [`def`] | the numbers read from the `weap` tag: Halo 2's trigger fields and the `·h3` sidecar |
//! | [`state`] | the weapon's state and its saved layout: the trigger records, the charge amount, the autofire counters |
//! | [`trigger`] | the trigger loop `0x820fe428` and its callees: the arms, the charge ramp, the discharge |
//! | [`heat`] | the type-7 overheat latch |
//! | [`melee`] | the melee blow a strike lands, and the clang |
//!
//! [`Halo3Weapon`] is the [`WeaponStep`] the crate registers
//! ([`crate::register`]).

use sim_objects::movement::MovementModel;
use sim_objects::weapon_steps::{
    BarrelNow, HeatRule, LungeIn, MeleeIn, MeleeOut, TriggerOut, TriggerTick, Unported, WeaponStep, WeaponStepHost,
};
use sim_tags::formats::TagFormat;

pub mod def;
pub mod heat;
pub mod melee;
pub mod state;
pub mod trigger;

#[cfg(test)]
mod melee_tests;
#[cfg(test)]
mod tests;

pub use def::WeaponDef;
pub use state::{TriggerRec, WeaponState};

/// The step's gap when the host has no `weap` record for the weapon.
pub const NO_WEAPON: Unported = "the host holds no weap record for the weapon";
/// The step's gap when the host has no `H3` store.
pub const NO_STORE: Unported = "the host holds no H3 store";

/// Halo 3's weapons: the trigger loop and the heat latch. The match's model
/// is Halo 3's (the sandbox's weapons axis is the movement key until a
/// separate axis exists, decision 1).
pub struct Halo3Weapon;

impl WeaponStep for Halo3Weapon {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn triggers(&self, weapon: u32, tick: &TriggerTick, host: &mut dyn WeaponStepHost) -> Result<TriggerOut, Unported> {
        let weap = host.weapon(weapon).ok_or(NO_WEAPON)?;
        let def = WeaponDef::read(&weap)?;
        if def.triggers.is_empty() {
            return Ok(TriggerOut::default());
        }
        let store = host
            .store(crate::store::KIND)
            .and_then(|s| s.as_any_mut())
            .and_then(|a| a.downcast_mut::<crate::H3Store>())
            .ok_or(NO_STORE)?;
        let state = store.weapon_mut(weapon, def.triggers.len());
        // The loop runs on a copy: an unported arm leaves the state as it was.
        let mut next = state.clone();
        let out = trigger::run(&def, &mut next, tick)?;
        *state = next;
        // The HUD's charge meter reads it ([`sim_objects::hud_aux`]).
        sim_objects::hud_aux::publish_charge(weapon, state.charge);
        Ok(out)
    }

    fn heat(&self, weapon: u32, barrels: &[BarrelNow], host: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
        let weap = host.weapon(weapon).ok_or(NO_WEAPON)?;
        let def = WeaponDef::read(&weap)?;
        Ok(heat::rule(def.kind, &def.heat_per_round, barrels))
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
