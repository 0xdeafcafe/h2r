//! The gravity seam (docs/dev/multi-game.md, "Seams"; docs/games/h1/physics.md,
//! "Gravity"): a game whose objects fall at their own gravity under Halo 2's
//! update registers a [`GravityScale`] at startup, and the places Halo 2's
//! native update applies the world's gravity scale it for an object whose
//! definition the scale claims.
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
//! The engine names no game: a scale says which [`MovementModel`] key it
//! serves and claims a definition by its format (rule 5, by content).

use std::sync::{Arc, RwLock};

use sim_tags::formats::{self, TagFormat};

use crate::movement::{self, MovementModel};

/// A game's gravity for its objects that Halo 2's update moves.
pub trait GravityScale: Send + Sync {
    /// Names the game in logs; a second registration of a name is ignored.
    fn name(&self) -> &'static str;
    /// The match's movement model the scale applies under.
    fn model(&self) -> MovementModel;
    /// Whether a definition in `format` is this game's.
    fn claims(&self, format: TagFormat) -> bool;
    /// The factor on the world's gravity for such an object.
    fn factor(&self) -> f32;
}

/// The registered scales, asked in order.
#[derive(Clone, Default)]
pub struct GravityScales(Vec<Arc<dyn GravityScale>>);

impl GravityScales {
    pub fn register(&mut self, scale: Arc<dyn GravityScale>) {
        if !self.0.iter().any(|s| s.name() == scale.name()) {
            self.0.push(scale);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The factor for a definition in `format` under `model`: the first
    /// scale serving `model` that claims `format`, else 1.
    pub fn factor(&self, model: MovementModel, format: TagFormat) -> f32 {
        self.0
            .iter()
            .find(|s| s.model() == model && s.claims(format))
            .map_or(1.0, |s| s.factor())
    }
}

static REGISTRY: RwLock<GravityScales> = RwLock::new(GravityScales(Vec::new()));

/// Registers a game's scale in the process's registry (the composition
/// root, once at startup).
pub fn register(scale: Arc<dyn GravityScale>) {
    REGISTRY.write().unwrap_or_else(|e| e.into_inner()).register(scale);
}

/// The factor on the world's gravity for an object of `definition` (the
/// full salted datum) under the match's model: 1 for a Halo 2 tag, and
/// for any tag no registered scale claims.
pub fn factor(definition: u32) -> f32 {
    let format = formats::of(definition);
    if format == TagFormat::Halo2 {
        return 1.0;
    }
    let scales = REGISTRY.read().unwrap_or_else(|e| e.into_inner());
    if scales.is_empty() {
        return 1.0;
    }
    scales.factor(movement::model(), format)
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

    struct Scale(&'static str, MovementModel, TagFormat, f32);

    impl GravityScale for Scale {
        fn name(&self) -> &'static str {
            self.0
        }
        fn model(&self) -> MovementModel {
            self.1
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == self.2
        }
        fn factor(&self) -> f32 {
            self.3
        }
    }

    #[test]
    fn a_scale_applies_only_to_its_format_under_its_model() {
        let mut s = GravityScales::default();
        s.register(Arc::new(Scale("a", MovementModel::Halo1, TagFormat::Halo1, 0.5)));
        assert_eq!(s.factor(MovementModel::Halo1, TagFormat::Halo1), 0.5);
        assert_eq!(s.factor(MovementModel::Halo2, TagFormat::Halo1), 1.0, "another model");
        assert_eq!(s.factor(MovementModel::Halo1, TagFormat::Halo3), 1.0, "another format");
        assert_eq!(s.factor(MovementModel::Halo1, TagFormat::Halo2), 1.0, "Halo 2's tags");
    }

    #[test]
    fn a_second_registration_of_a_name_is_ignored() {
        let mut s = GravityScales::default();
        s.register(Arc::new(Scale("a", MovementModel::Halo1, TagFormat::Halo1, 0.5)));
        s.register(Arc::new(Scale("a", MovementModel::Halo1, TagFormat::Halo1, 0.25)));
        assert_eq!(s.factor(MovementModel::Halo1, TagFormat::Halo1), 0.5);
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
