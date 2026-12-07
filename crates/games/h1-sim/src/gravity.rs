//! Halo 1's gravity for the `halo1\` objects Halo 2's update moves
//! (docs/games/h1/physics.md, "Gravity"): projectiles, items, dropped
//! weapons, and a biped while its Halo 1 step is not running.
//!
//! The vehicle and biped steps apply Halo 1's constant themselves
//! ([`GRAVITY`]). Every other Halo 1 routine that pulls an object down reads
//! the same cell: the projectile's gravity is `-(GRAVITY * proj +0x1cc)` a
//! tick (`0xc1d20`, `0x161a38`), and the item update subtracts it once a
//! tick (`0xc5347`, **S**: the routine's owner is not named). Halo 2's update
//! takes the world's gravity, world units a second squared, from the
//! physics constants (`[[0x51e9c4]]`, set from `[0x004455d8]` at `0x1eb584`).
//! So a Halo 1 object falls at Halo 1's gravity under Halo 2's update when
//! that gravity is scaled by [`factor`]: Halo 1's a second squared over
//! Halo 2's standard. The scale is registered with `sim-objects`' gravity
//! seam ([`register`]) and claims a definition by its format
//! (`TagFormat::Halo1`) under the `halo1` movement model. The game
//! variant's gravity scale of the world's carries through.

use std::sync::Arc;

use sim_objects::gravity::{self, GravityScale};
use sim_objects::movement::MovementModel;
use sim_tags::formats::TagFormat;

pub use crate::physics::GRAVITY;

/// Halo 1's ticks a second: its per-tick words (speeds, [`GRAVITY`]) are
/// per second times this, per second squared times its square.
pub const TICKS_PER_SECOND: f64 = 30.0;

/// Halo 2's standard gravity, world units a second squared: the image's
/// `[0x004455d8]` (4.1712594), which `0x1eb584`..`0x1eb592` store as the
/// physics constants' first float and `0x1eb5b9` publishes at `[0x51e9c4]`.
pub const HALO2_GRAVITY: f32 = f32::from_bits(0x4085_7af5);

/// Halo 1's gravity in world units a second squared: [`GRAVITY`] (per tick
/// squared) times 900.
pub fn per_second() -> f32 {
    (f64::from(GRAVITY) * TICKS_PER_SECOND * TICKS_PER_SECOND) as f32
}

/// The factor on Halo 2's world gravity that gives Halo 1's: Halo 1's a
/// second squared over [`HALO2_GRAVITY`] (0.7692308, ten thirteenths to
/// seven places).
pub fn factor() -> f32 {
    (f64::from(GRAVITY) * TICKS_PER_SECOND * TICKS_PER_SECOND / f64::from(HALO2_GRAVITY)) as f32
}

/// Halo 1's gravity scale on the gravity seam.
pub struct Halo1Gravity;

impl GravityScale for Halo1Gravity {
    fn name(&self) -> &'static str {
        "halo1"
    }

    fn model(&self) -> MovementModel {
        MovementModel::Halo1
    }

    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo1
    }

    fn factor(&self) -> f32 {
        factor()
    }
}

/// Registers [`Halo1Gravity`] in the process's gravity registry (the
/// composition root, through [`crate::register`]).
pub fn register() {
    gravity::register(Arc::new(Halo1Gravity));
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_objects::gravity::GravityScales;

    #[test]
    fn halo_1s_gravity_a_second_squared_is_the_cell_times_900() {
        assert_eq!(GRAVITY.to_bits(), 0x3b69_a5c8);
        assert!((per_second() - 3.208_661).abs() < 1e-5, "{}", per_second());
    }

    #[test]
    fn the_factor_takes_halo_2s_standard_gravity_to_halo_1s() {
        assert!((HALO2_GRAVITY - 4.171_259_4).abs() < 1e-6, "{HALO2_GRAVITY}");
        assert!((factor() - 10.0 / 13.0).abs() < 1e-6, "{}", factor());
        let g = sim_objects::gravity::apply(HALO2_GRAVITY, factor());
        assert!((g - per_second()).abs() < 1e-5, "{g}");
    }

    #[test]
    fn a_projectile_under_the_factor_falls_as_halo_1s() {
        // Halo 1 (`0xc1d20`): a tick takes GRAVITY * scale off the speed
        // per tick, so 30 GRAVITY * scale off the speed a second. Halo 2's
        // step takes scale * g * t, t one tick's seconds.
        let scale = 1.0f32;
        let halo1 = f64::from(GRAVITY * scale) * TICKS_PER_SECOND;
        let halo2 = f64::from(scale * HALO2_GRAVITY * factor()) / TICKS_PER_SECOND;
        assert!((halo1 - halo2).abs() < 1e-6, "{halo1} {halo2}");
    }

    #[test]
    fn the_scale_claims_halo_1_tags_under_halo_1_movement() {
        let mut s = GravityScales::default();
        s.register(Arc::new(Halo1Gravity));
        assert_eq!(s.factor(MovementModel::Halo1, TagFormat::Halo1), factor());
        assert_eq!(s.factor(MovementModel::Halo2, TagFormat::Halo1), 1.0);
        assert_eq!(s.factor(MovementModel::Halo1, TagFormat::Halo2), 1.0);
        assert_eq!(s.factor(MovementModel::Halo1, TagFormat::Halo3), 1.0);
    }
}
