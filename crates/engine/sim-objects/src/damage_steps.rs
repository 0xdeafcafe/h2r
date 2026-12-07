//! The damage aftermath seam (docs/dev/multi-game.md, "Seams";
//! docs/games/h3/bipeds.md, "Shields and damage"): Halo 2's damage instance
//! (`damage::instance`) takes every hit with Halo 2's own shield and body
//! damage (`d9110`, `d8cb0`) on the numbers the converter wrote, and a game
//! other than Halo 2 adds what a hit leaves on its own bipeds that Halo 2 has
//! no code for, through a [`DamageStep`] it registers at startup. The instance
//! asks the registry for a biped by the match's [`MovementModel`] and the
//! victim's format claim. The engine names no game here: a step says which
//! model it serves and claims a definition by the format the loaded map's
//! table records for it, as [`crate::steps::MovementStep`] does.
//!
//! The shield and body maths, the recharge and the amount are Halo 2's for
//! every game: a game's numbers reach them as Halo 2's fields, never as a
//! second copy of the maths.

use std::sync::{Arc, Mutex};

use sim_tags::TagBytes;
use sim_tags::formats::TagFormat;

use crate::movement::{Claim, Kind, MovementModel};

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

/// What a game adds to a hit on the victims whose definitions it claims.
pub trait DamageStep: Send + Sync {
    /// The sandbox key this step runs under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
    /// Whether the step follows hits on objects of `kind`; a kind it does
    /// not serve takes Halo 2's damage with nothing after it.
    fn serves(&self, kind: Kind) -> bool;
    /// Whether a definition in `format` carries this game's data.
    fn claims(&self, format: TagFormat) -> bool;
    /// What the hit leaves behind once Halo 2's shield and body damage have
    /// taken it.
    fn aftermath(&self, tags: &dyn TagBytes, hit: &Aftermath, host: &mut dyn AftermathHost) -> Result<(), Unported>;
}

/// The registered steps, one per model key.
#[derive(Clone, Default)]
pub struct DamageSteps(Vec<Arc<dyn DamageStep>>);

impl DamageSteps {
    /// Registers `step`, replacing an earlier step for the same model.
    pub fn register(&mut self, step: Arc<dyn DamageStep>) {
        self.0.retain(|s| s.model() != step.model());
        self.0.push(step);
    }

    /// The step `model` runs under, if one is registered.
    pub fn for_model(&self, model: MovementModel) -> Option<&dyn DamageStep> {
        self.0.iter().find(|s| s.model() == model).map(|s| &**s)
    }

    /// What the registry says about a definition in `format`.
    pub fn claim(&self, model: MovementModel, kind: Kind, format: TagFormat) -> Claim {
        match self.for_model(model) {
            None => Claim::NoStep,
            Some(s) if !s.serves(kind) => Claim::NotServed,
            Some(s) if s.claims(format) => Claim::Has,
            Some(_) => Claim::Lacks,
        }
    }
}

static REGISTERED: Mutex<Option<Arc<DamageSteps>>> = Mutex::new(None);

/// The process's registry, which the composition root fills at startup
/// ([`register`]); the hosts' default.
pub fn registered() -> Arc<DamageSteps> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn DamageStep>) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let mut steps = g.as_deref().cloned().unwrap_or_default();
    steps.register(step);
    *g = Some(Arc::new(steps));
}

/// What follows a victim's hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Branch {
    /// Nothing: Halo 2's damage alone.
    Halo2,
    /// The model's registered step's aftermath.
    Step(MovementModel),
    /// The victim lacks the model's data: a named gap
    /// ([`crate::movement::note_gap`]), and nothing follows.
    Gap(MovementModel),
}

/// The dispatch: Halo 1 and Halo 2 matches add nothing; any other model runs
/// its step for a claimed victim, and notes a gap for a victim of a kind it
/// serves that lacks its data.
pub fn branch(model: MovementModel, claim: Claim) -> Branch {
    match (model, claim) {
        (MovementModel::Halo1 | MovementModel::Halo2, _) => Branch::Halo2,
        (model, Claim::Has) => Branch::Step(model),
        (_, Claim::NotServed) => Branch::Halo2,
        (model, Claim::Lacks | Claim::NoStep) => Branch::Gap(model),
    }
}

/// A step that claims Halo 3's bipeds and leaves nothing, for the dispatch
/// tests.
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
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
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

    #[test]
    fn the_registry_claims_by_model_kind_and_format() {
        let mut steps = DamageSteps::default();
        let m = MovementModel::Halo3;
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::NoStep);
        steps.register(Arc::new(Fake { model: m }));
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::Has);
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo2), Claim::Lacks);
        assert_eq!(steps.claim(m, Kind::Vehicle, TagFormat::Halo3), Claim::NotServed);
        assert_eq!(steps.claim(MovementModel::Halo1, Kind::Biped, TagFormat::Halo3), Claim::NoStep);
    }

    #[test]
    fn the_branch_follows_the_model_and_the_claim() {
        let m = MovementModel::Halo3;
        for claim in [Claim::NoStep, Claim::NotServed, Claim::Lacks, Claim::Has] {
            assert_eq!(branch(MovementModel::Halo2, claim), Branch::Halo2);
            assert_eq!(branch(MovementModel::Halo1, claim), Branch::Halo2);
        }
        assert_eq!(branch(m, Claim::Has), Branch::Step(m));
        assert_eq!(branch(m, Claim::NotServed), Branch::Halo2);
        assert_eq!(branch(m, Claim::Lacks), Branch::Gap(m));
        assert_eq!(branch(m, Claim::NoStep), Branch::Gap(m));
    }
}
