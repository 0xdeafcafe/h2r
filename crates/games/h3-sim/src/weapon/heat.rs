//! The overheat latch of weapon type 7, the Spartan laser
//! (`0x820fe428`, the heat block before the trigger loop;
//! docs/games/h3/weapons.md, "What Halo 2's update does not do").
//!
//! At or over the heat limit, Halo 3 defers the overheat, and the cooling,
//! while a barrel that generates heat is inside its burst: a barrel whose
//! state byte is 1 or whose burst counter is not 0, with
//! `heat_generated_per_round` over 0. The latch is for type 7 only. A type 3
//! or 7 weapon whose hold bit is set has it cleared when the overheat starts.
//! Halo 2's heat handling has neither: its type field has no type 7, so the
//! type is read from the extension's `h3_weapon_type`.

use sim_objects::weapon_steps::{BarrelNow, HeatRule};
use sim_tags::generated::Weap;

/// The weapon types the rule reads (Halo 3 `weap +0x406`).
pub mod kind {
    pub const PLASMA_PISTOL: u16 = 3;
    /// The Spartan laser.
    pub const SPLASER: u16 = 7;
}

/// The overheat rule for a weapon of `weapon_kind` with its barrels' heat
/// per round.
pub fn rule(weapon_kind: u16, heat_per_round: &[f32], barrels: &[BarrelNow]) -> HeatRule {
    let latched = weapon_kind == kind::SPLASER
        && barrels.iter().zip(heat_per_round).any(|(b, heat)| (b.state == 1 || b.burst != 0) && *heat > 0.0);
    HeatRule { latched, clears_hold: weapon_kind == kind::PLASMA_PISTOL || weapon_kind == kind::SPLASER }
}

/// [`rule`] over the converted tag: the extension's type and the barrels'
/// `heat_generated_per_round` (Halo 2's field of the same meaning).
pub fn of(weap: &Weap, barrels: &[BarrelNow]) -> HeatRule {
    let heat: Vec<f32> = weap.barrels.iter().map(|b| b.heat_generated_per_round).collect();
    rule(weap.h3_weapon_type, &heat, barrels)
}
