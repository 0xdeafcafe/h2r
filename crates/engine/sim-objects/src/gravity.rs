//! The gravity seam (docs/dev/multi-game.md, "Seams"; docs/games/h1/physics.md,
//! "Gravity"): a game whose objects fall at their own gravity under Halo 2's
//! update registers a [`GravityScale`] at startup, and the places Halo 2's
//! native update applies the world's gravity scale it for an object the
//! shared router ([`crate::bridge`], `object.gravity`) gives the scale.
//!
//! | Where Halo 2 applies gravity | Here |
//! |---|---|
//! | the projectile step's flight (`f8eb0`, the physics constants' gravity `[[51e9c4]]` times the definition's scale) | [`crate::projectile_step`] |
//! | the item update's fall (`10b593..10b5ce`, the vector `4687bc` times the step and `[[51e9c4]]`) | [`crate::item`] |
//! | the biped's character physics (`1e55d0`, whose callee `1ec690` reads `[[51e9c4]]` at `1ece19`) | [`crate::biped::movement_step`], for the one guest call |
//!
//! The world's gravity stays the host's: the game variant's and a skull's
//! scale of it carry through, and the factor multiplies what they leave.
//! A Havok body (a dropped weapon, a crate) falls by Havok's world gravity,
//! which this seam does not reach.
//!
//! The engine names no game: a scale is registered under its model word;
//! the world's gravity is the native entry (Halo 2's, [`crate::native`]), a
//! host's objects fall by it, and an object with no bridge is a named gap
//! that falls at the world's gravity.

use std::sync::Arc;

use crate::bridge::{self, Capability, Entry, Global, Registry, Route};
use crate::movement::{self, MovementModel};

/// A game's gravity for its objects that Halo 2's update moves.
pub trait GravityScale: Send + Sync {
    /// The model word the scale is registered under.
    fn model(&self) -> MovementModel;
    /// The factor on the world's gravity for such an object.
    fn factor(&self) -> f32;
}

/// The registered entries, one per model word.
pub type GravityScales = Registry<dyn GravityScale>;

impl Registry<dyn GravityScale> {
    /// Registers `scale` under its model word, replacing an earlier entry.
    pub fn register(&mut self, scale: Arc<dyn GravityScale>) {
        self.insert(scale.model(), Entry::Step(scale));
    }

    /// The factor for an object whose data is in `data` under the match's
    /// `model`: the scale's when the router gives it one, else 1 (a gap is
    /// noted for `datum`).
    pub fn factor(&self, model: MovementModel, data: MovementModel, datum: u32) -> f32 {
        match bridge::route_data(self, Capability::Gravity, model, data, datum) {
            Route::Step(_, s) => s.factor(),
            Route::Native(_) | Route::Off | Route::Gap(_) => 1.0,
        }
    }
}

static REGISTRY: Global<dyn GravityScale> = Global::new();

/// Registers a game's scale in the process's registry (the composition
/// root, once at startup).
pub fn register(scale: Arc<dyn GravityScale>) {
    REGISTRY.insert(scale.model(), Entry::Step(scale));
}

/// Registers `model`'s entry other than a scale ([`Entry::Native`]: the
/// world's gravity; [`Entry::Host`]: the native entry's).
pub fn register_entry(model: MovementModel, entry: Entry<dyn GravityScale>) {
    REGISTRY.insert(model, entry);
}

/// The process's registry.
pub fn registered() -> Arc<GravityScales> {
    REGISTRY.get()
}

/// The factor on the world's gravity for an object of `definition` (the
/// full salted datum) under the match's model ([`GravityScales::factor`]).
pub fn factor(definition: u32) -> f32 {
    let data = bridge::model_of(Capability::Gravity, definition);
    REGISTRY.load().factor(movement::model(), data, definition)
}

/// `world` times `factor`; `world` itself, to the bit, when the factor
/// is 1.
pub fn apply(world: f32, factor: f32) -> f32 {
    if factor == 1.0 { world } else { world * factor }
}

/// The gravity an object of `definition` falls at when the world's is
/// `world` ([`factor`], [`apply`]).
pub fn scaled(world: f32, definition: u32) -> f32 {
    apply(world, factor(definition))
}

#[cfg(test)]
mod tests {
    use super::*;
    use MovementModel::{Halo1, Halo2, Halo3};

    struct Scale(MovementModel, f32);

    impl GravityScale for Scale {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn factor(&self) -> f32 {
            self.1
        }
    }

    #[test]
    fn gravity_routes_by_the_shared_table() {
        bridge::check_table::<dyn GravityScale>(Capability::Gravity, || Arc::new(Scale(Halo1, 0.5)));
    }

    /// Halo 2's world gravity native, Halo 1's scale, Halo 3 a host.
    fn all() -> GravityScales {
        let mut s = GravityScales::default();
        s.insert(Halo2, Entry::Native);
        s.register(Arc::new(Scale(Halo1, 0.5)));
        s.insert(Halo3, Entry::Host);
        s
    }

    #[test]
    fn a_scale_applies_only_to_its_data_under_its_model() {
        let s = all();
        assert_eq!(s.factor(Halo1, Halo1, 1), 0.5);
        assert_eq!(s.factor(Halo2, Halo1, 1), 1.0, "another model: a gap");
        assert_eq!(s.factor(Halo1, Halo3, 1), 1.0, "another game's data: a gap");
        assert_eq!(s.factor(Halo2, Halo2, 1), 1.0, "Halo 2's world gravity");
        assert_eq!(s.factor(Halo3, Halo3, 1), 1.0, "a host falls by the world's");
        assert_eq!(s.factor(Halo3, Halo2, 1), 1.0, "a host and the native word meet");
    }

    #[test]
    fn a_second_registration_of_a_model_replaces_the_first() {
        let mut s = all();
        s.register(Arc::new(Scale(Halo1, 0.25)));
        assert_eq!(s.factor(Halo1, Halo1, 1), 0.25);
    }

    #[test]
    fn a_factor_of_one_leaves_the_world_gravity_bit_for_bit() {
        for g in [4.1712594f32, 0.0, -2.0, f32::NAN] {
            assert_eq!(apply(g, 1.0).to_bits(), g.to_bits());
        }
        assert_eq!(apply(4.0, 0.5), 2.0);
    }

    #[test]
    fn a_halo_2_definition_takes_the_world_gravity() {
        // No format table holds the datum, so it is Halo 2's.
        assert_eq!(factor(0xe001_0001), 1.0);
    }
}
