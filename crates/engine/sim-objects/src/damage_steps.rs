//! The damage aftermath seam (docs/dev/multi-game.md, "Seams";
//! docs/games/h3/bipeds.md, "Shields and damage"): Halo 2's damage instance
//! (`damage::instance`) takes every hit with Halo 2's own shield and body
//! damage (`d9110`, `d8cb0`) on the numbers the converter wrote, and a game
//! adds what a hit leaves on its own bipeds that Halo 2 has no code for,
//! through a [`DamageStep`] it registers at startup. A game with nothing
//! after the hit (Halo 1's, Halo 2's) registers [`Entry::Off`]. The instance
//! routes a biped victim through the shared router ([`crate::bridge`],
//! `unit.hit_aftermath`) by the match's [`MovementModel`] and the model word
//! of the victim's definition: no game arm.
//!
//! The shield and body maths, the recharge and the amount are Halo 2's for
//! every game: a game's numbers reach them as Halo 2's fields, never as a
//! second copy of the maths.

use std::sync::Arc;

use sim_tags::TagBytes;

use crate::bridge::{Entry, Global, Registry};
use crate::movement::{Kind, MovementModel};

/// Why a step did not run: a named gap the host logs.
pub type Unported = &'static str;

/// What a hit leaves behind once Halo 2's shield and body damage have taken
/// it, as plain data the host reads from the victim, the damage record and
/// the game's options: a game's step turns it into the victim's own state
/// (Halo 3's player movement stun and `biped_stun`; the impulse is Halo 2's,
/// which runs as it does).
#[derive(Clone, Debug, PartialEq)]
pub struct Aftermath {
    /// The victim's handle.
    pub victim: u32,
    /// The damage definition's data address (the `jpt!`).
    pub damage: u32,
    /// The victim definition's data address (the `bipd`).
    pub definition: u32,
    /// The record's scale (its share times its multiplier, `+0x54`, `+0x5c`).
    pub scale: f32,
    /// The victim has a player.
    pub player: bool,
    /// The game's mode byte (1 campaign, 2 multiplayer).
    pub game_mode: u8,
}

/// What an aftermath step reaches beyond the hit: the game's store in the
/// host's world and the shared random stream.
pub trait AftermathHost {
    /// The game's store of section `kind` in the host's world.
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store>;
    /// The shared random stream's word, and its setter.
    fn seed(&mut self) -> u32;
    fn set_seed(&mut self, seed: u32);
}

/// What a game adds to a hit on the victims whose definitions carry its data.
pub trait DamageStep: Send + Sync {
    /// The model word this step is registered under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
    /// Whether the step follows hits on objects of `kind`; a kind it does
    /// not serve takes Halo 2's damage with nothing after it.
    fn serves(&self, kind: Kind) -> bool;
    /// What the hit leaves behind once Halo 2's shield and body damage have
    /// taken it.
    fn aftermath(&self, tags: &dyn TagBytes, hit: &Aftermath, host: &mut dyn AftermathHost) -> Result<(), Unported>;
}

/// The registered entries, one per model word ([`crate::bridge::Registry`]).
pub type DamageSteps = Registry<dyn DamageStep>;

impl Registry<dyn DamageStep> {
    /// Registers `step` under its model word, replacing an earlier entry.
    pub fn register(&mut self, step: Arc<dyn DamageStep>) {
        self.insert(step.model(), Entry::Step(step));
    }
}

static REGISTERED: Global<dyn DamageStep> = Global::new();

/// The process's registry, which the composition root fills at startup
/// ([`register`], [`register_entry`]); the hosts' default.
pub fn registered() -> Arc<DamageSteps> {
    REGISTERED.get()
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn DamageStep>) {
    REGISTERED.insert(step.model(), Entry::Step(step));
}

/// Registers `model`'s entry other than a step ([`Entry::Off`]: nothing
/// after the hit) in the process's registry.
pub fn register_entry(model: MovementModel, entry: Entry<dyn DamageStep>) {
    REGISTERED.insert(model, entry);
}

/// A step that serves bipeds and leaves nothing, for the dispatch tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    pub(crate) struct Fake {
        pub(crate) model: MovementModel,
    }

    impl DamageStep for Fake {
        fn model(&self) -> MovementModel {
            self.model
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn aftermath(&self, _: &dyn TagBytes, _: &Aftermath, _: &mut dyn AftermathHost) -> Result<(), Unported> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;
    use crate::bridge::{Capability, Route};

    #[test]
    fn the_hit_aftermath_routes_by_the_shared_table() {
        crate::bridge::check_table::<dyn DamageStep>(Capability::UnitHitAftermath, || {
            Arc::new(Fake { model: MovementModel::Halo1 })
        });
    }

    #[test]
    fn a_game_with_nothing_after_the_hit_answers_off() {
        let mut steps = DamageSteps::default();
        steps.insert(MovementModel::Halo2, Entry::Off);
        steps.insert(MovementModel::Halo1, Entry::Off);
        steps.register(Arc::new(Fake { model: MovementModel::Halo3 }));
        let (h1, h2, h3) = (MovementModel::Halo1, MovementModel::Halo2, MovementModel::Halo3);
        for (want, data) in [(h2, h2), (h1, h1), (h1, h2), (h2, h1)] {
            assert!(matches!(steps.route(want, data), Route::Off), "{want} {data}");
        }
        assert!(matches!(steps.route(h3, h3), Route::Step(m, _) if m == h3));
        // Halo 3's victim under Halo 2's match is a gap; Halo 2's victim
        // under Halo 3's has nothing after the hit.
        assert!(matches!(steps.route(h2, h3), Route::Gap(_)));
        assert!(matches!(steps.route(h3, h2), Route::Off));
    }
}
