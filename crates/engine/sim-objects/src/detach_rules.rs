//! The turret detach seam (docs/dev/multi-game.md, "Seams"; docs/games/h3/vehicles.md,
//! "Detaching a turret"): a game whose placed turrets can be torn off and
//! carried registers a [`DetachRule`] at startup. Halo 2 has no detach, so
//! with nothing registered a held action on a turret is only the seat
//! prompt. The engine names no game: a rule is registered under its
//! [`MovementModel`] word, and each turret routes by its own data's word
//! through the shared router ([`crate::bridge`], `vehicle.detach`); a game
//! whose turrets never detach answers [`Entry::Off`].
//!
//! The values cross as plain data: the turret's definition path as the
//! store names it and the rounds its gun holds. The caller (the game layer
//! that watches a player's held action) deletes the turret vehicle and
//! gives the player the weapon the answer names, with the rounds it names.

use std::sync::{Arc, Mutex};

use crate::bridge::{self, Capability, Entry, Global, Registry, Route};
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

/// A game's detach rule for the turrets whose definitions carry its data.
pub trait DetachRule: Send + Sync {
    /// The model word the game registers under ([`MovementModel::word`]);
    /// a second rule for the same word replaces the first.
    fn model(&self) -> MovementModel;
    /// Ticks the action must be held on a turret before it detaches.
    fn hold_ticks(&self) -> u16;
    /// The weapon a held action on the turret vehicle whose definition path
    /// is `vehicle` tears off, holding `ammo`; `None` when that turret does
    /// not detach.
    fn detach(&self, vehicle: &str, ammo: Ammo) -> Option<Detach>;
}

/// The registered entries, one per model word: a game with no detach
/// (Halo 1's, Halo 2's) answers [`Entry::Off`].
pub type DetachRules = Registry<dyn DetachRule>;

impl Registry<dyn DetachRule> {
    /// Registers `rule` under its model word, replacing an earlier entry.
    pub fn register(&mut self, rule: Arc<dyn DetachRule>) {
        self.insert(rule.model(), Entry::Step(rule));
    }

    /// The rule for a turret definition `datum` whose data is in `data`
    /// (the shared router, `vehicle.detach`: each turret by its own data's
    /// word). A definition with no bridge is a named gap and has none.
    pub fn rule(&self, data: MovementModel, datum: u32) -> Option<&dyn DetachRule> {
        match bridge::route_data(self, Capability::VehicleDetach, data, data, datum) {
            Route::Step(_, r) => Some(r),
            Route::Native(_) | Route::Off | Route::Gap(_) => None,
        }
    }
}

static REGISTERED: Global<dyn DetachRule> = Global::new();

/// The process's registry, which the composition root fills at startup
/// ([`register`], [`register_entry`]).
pub fn registered() -> Arc<DetachRules> {
    REGISTERED.get()
}

/// Registers `rule` in the process's registry.
pub fn register(rule: Arc<dyn DetachRule>) {
    REGISTERED.insert(rule.model(), Entry::Step(rule));
}

/// Registers `model`'s entry other than a rule ([`Entry::Off`]: its
/// turrets do not detach).
pub fn register_entry(model: MovementModel, entry: Entry<dyn DetachRule>) {
    REGISTERED.insert(model, entry);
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
    use MovementModel::{Halo1, Halo2, Halo3};

    struct Fake(MovementModel, &'static str);

    impl DetachRule for Fake {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn hold_ticks(&self) -> u16 {
            30
        }
        fn detach(&self, _: &str, ammo: Ammo) -> Option<Detach> {
            Some(Detach { weapon: self.1.into(), ammo })
        }
    }

    #[test]
    fn turret_detach_routes_by_the_shared_table() {
        bridge::check_table::<dyn DetachRule>(Capability::VehicleDetach, || Arc::new(Fake(Halo1, "a")));
    }

    #[test]
    fn the_registry_answers_by_the_data_and_a_second_rule_for_a_model_replaces_the_first() {
        let mut all = DetachRules::default();
        assert!(all.rule(Halo3, 1).is_none(), "nothing registered: a gap");
        all.insert(Halo1, Entry::Off);
        all.insert(Halo2, Entry::Off);
        all.register(Arc::new(Fake(Halo3, "a")));
        all.register(Arc::new(Fake(Halo3, "b")));
        let r = all.rule(Halo3, 1).expect("routed");
        assert_eq!(r.detach("x", Ammo::default()).unwrap().weapon, "b");
        assert!(all.rule(Halo2, 1).is_none());
        assert!(all.rule(Halo1, 1).is_none());
    }
}
