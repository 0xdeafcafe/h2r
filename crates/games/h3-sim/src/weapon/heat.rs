//! The overheat latch of weapon type 7, the Spartan laser
//! (`0x820fe428`, the heat block before the trigger loop;
//! docs/rewrites/h3-weapons.md, "The heat latch").
//!
//! At or over the heat limit, Halo 3 defers the overheat, and the cooling,
//! while a barrel that generates heat is inside its burst: a barrel whose
//! state byte is 1 or whose burst counter is not 0, with
//! `heat_generated_per_round` over 0. The latch is for type 7 only. A type 3
//! or 7 weapon whose hold bit is set has it cleared when the overheat starts.

use sim_objects::weapon_steps::{BarrelNow, HeatRule};

use super::def::kind;

/// The overheat rule for a weapon of `weapon_kind` with its barrels' heat
/// per round.
pub fn rule(weapon_kind: u16, heat_per_round: &[f32], barrels: &[BarrelNow]) -> HeatRule {
    let latched = weapon_kind == kind::SPLASER
        && barrels.iter().zip(heat_per_round).any(|(b, heat)| (b.state == 1 || b.burst != 0) && *heat > 0.0);
    HeatRule { latched, clears_hold: weapon_kind == kind::PLASMA_PISTOL || weapon_kind == kind::SPLASER }
}
