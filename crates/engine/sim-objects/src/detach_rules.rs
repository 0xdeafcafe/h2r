//! The turret detach seam (docs/dev/multi-game.md, "Seams"; docs/games/h3/vehicles.md,
//! "Detaching a turret"): a game whose placed turrets can be torn off and
//! carried registers a [`DetachRule`] at startup. Halo 2 has no detach, so
//! with nothing registered a held action on a turret is only the seat
//! prompt. The engine names no game: a rule says which [`MovementModel`]
//! key it serves and claims definitions by their format (rule 5, by
//! content), the way the vehicle behaviours do
//! ([`crate::vehicle_behaviour`]).
//!
//! The values cross as plain data: the turret's definition path as the
//! store names it and the rounds its gun holds. The caller (the game layer
//! that watches a player's held action) deletes the turret vehicle and
//! gives the player the weapon the answer names, with the rounds it names.

use std::sync::{Arc, Mutex};

use sim_tags::formats::TagFormat;

use crate::movement::MovementModel;

/// The turret's gun, as the caller reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ammo {
    /// Rounds in the magazine.
    pub loaded: u16,
    /// Rounds in reserve.
    pub reserve: u16,
}

/// What a detach gives the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detach {
    /// The `weap` tag path, as the store names it.
    pub weapon: String,
    /// The rounds the new weapon starts with: the turret's.
    pub ammo: Ammo,
}

/// A game's detach rule for the turrets whose definitions it claims.
pub trait DetachRule: Send + Sync {
    /// The sandbox key the game registers under ([`MovementModel::word`]);
    /// a second rule for the same key replaces the first.
    fn model(&self) -> MovementModel;
    /// Whether a definition in `format` carries this game's data.
    fn claims(&self, format: TagFormat) -> bool;
    /// Ticks the action must be held on a turret before it detaches.
    fn hold_ticks(&self) -> u16;
    /// The weapon a held action on the turret vehicle whose definition path
    /// is `vehicle` tears off, holding `ammo`; `None` when that turret does
    /// not detach.
    fn detach(&self, vehicle: &str, ammo: Ammo) -> Option<Detach>;
}

/// The registered rules, one per model key.
#[derive(Clone, Default)]
pub struct DetachRules(Vec<Arc<dyn DetachRule>>);

impl DetachRules {
    /// Registers `rule`, replacing an earlier one for the same model.
    pub fn register(&mut self, rule: Arc<dyn DetachRule>) {
        self.0.retain(|r| r.model() != rule.model());
        self.0.push(rule);
    }

    /// The rule that claims a definition in `format`, if any.
    pub fn claiming(&self, format: TagFormat) -> Option<&dyn DetachRule> {
        self.0.iter().find(|r| r.claims(format)).map(|r| &**r)
    }
}

static REGISTERED: Mutex<Option<Arc<DetachRules>>> = Mutex::new(None);

/// The process's registry, which the composition root fills at startup
/// ([`register`]).
pub fn registered() -> Arc<DetachRules> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Registers `rule` in the process's registry.
pub fn register(rule: Arc<dyn DetachRule>) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = g.as_deref().cloned().unwrap_or_default();
    all.register(rule);
    *g = Some(Arc::new(all));
}

/// The loaded map's tag path of a definition's full salted datum, given by
/// the host that holds the map's tag index.
pub type PathOf = fn(u32) -> Option<String>;

static PATHS: Mutex<Option<PathOf>> = Mutex::new(None);

/// Sets where the seams that run outside a unit host (the players' seam
/// holding a seated exit back, [`crate::unit_update::detach::suppress_exit`])
/// read a definition's path.
pub fn set_paths(f: PathOf) {
    *PATHS.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// The path of the definition `datum`, if a source is set and the map names it.
pub fn path_of(datum: u32) -> Option<String> {
    let f = (*PATHS.lock().unwrap_or_else(|e| e.into_inner()))?;
    f(datum)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(MovementModel, TagFormat, &'static str);

    impl DetachRule for Fake {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == self.1
        }
        fn hold_ticks(&self) -> u16 {
            30
        }
        fn detach(&self, _: &str, ammo: Ammo) -> Option<Detach> {
            Some(Detach { weapon: self.2.into(), ammo })
        }
    }

    #[test]
    fn the_registry_answers_by_format_and_a_second_rule_for_a_model_replaces_the_first() {
        let mut all = DetachRules::default();
        assert!(all.claiming(TagFormat::Halo3).is_none());
        all.register(Arc::new(Fake(MovementModel::Halo3, TagFormat::Halo3, "a")));
        all.register(Arc::new(Fake(MovementModel::Halo3, TagFormat::Halo3, "b")));
        let r = all.claiming(TagFormat::Halo3).expect("claimed");
        assert_eq!(r.detach("x", Ammo::default()).unwrap().weapon, "b");
        assert!(all.claiming(TagFormat::Halo2).is_none());
        assert!(all.claiming(TagFormat::Halo1).is_none());
    }
}
