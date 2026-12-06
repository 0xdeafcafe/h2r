//! The movement seam (docs/dev/multi-game.md, "Seams"): a game other than
//! Halo 2 moves a biped or vehicle through a [`MovementStep`] it registers
//! at startup, and the engine's one dispatch ([`crate::movement::route`])
//! asks the registry. The engine names no game here: a step says which
//! [`MovementModel`] key it serves and claims a definition by the format
//! the loaded map's table records for it (rule 5, by content).

use std::sync::{Arc, Mutex};

use sim_tags::formats::TagFormat;

use crate::movement::{Claim, Kind, MovementModel};

/// What a step did this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The step moved the object: Halo 2's update does not run.
    Ran,
    /// The step is not ported: a named gap the caller logs before Halo 2's
    /// update runs.
    Unported(&'static str),
}

/// A game's movement for the objects whose definitions it claims.
pub trait MovementStep: Send + Sync {
    /// The sandbox key this step runs under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
    /// Whether the step moves objects of `kind`; a kind it does not serve
    /// runs Halo 2's update with no gap.
    fn serves(&self, kind: Kind) -> bool;
    /// Whether a definition in `format` carries this game's data.
    fn claims(&self, format: TagFormat) -> bool;
    /// One tick of `object`.
    fn step(&self, kind: Kind, object: u32) -> Step;
}

/// The registered steps, one per model key.
#[derive(Clone, Default)]
pub struct MovementSteps(Vec<Arc<dyn MovementStep>>);

impl MovementSteps {
    /// Registers `step`, replacing an earlier step for the same model.
    pub fn register(&mut self, step: Arc<dyn MovementStep>) {
        self.0.retain(|s| s.model() != step.model());
        self.0.push(step);
    }

    /// The step `model` runs under, if one is registered.
    pub fn for_model(&self, model: MovementModel) -> Option<&dyn MovementStep> {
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

    /// One tick of `object` under `model`'s step; an unregistered model
    /// answers an unported step.
    pub fn step(&self, model: MovementModel, kind: Kind, object: u32) -> Step {
        match self.for_model(model) {
            Some(s) => s.step(kind, object),
            None => Step::Unported("no movement step is registered for the model"),
        }
    }
}

static REGISTERED: Mutex<Option<Arc<MovementSteps>>> = Mutex::new(None);

/// The process's registry, which the composition root fills at startup
/// ([`register`]); the hosts' default `movement_steps`.
pub fn registered() -> Arc<MovementSteps> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn MovementStep>) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let mut steps = g.as_deref().cloned().unwrap_or_default();
    steps.register(step);
    *g = Some(Arc::new(steps));
}

/// The step's answer: whether it ran. An unported step logs its gap and
/// answers `false`, and the caller runs Halo 2's update.
pub(crate) fn ran(step: Step, model: MovementModel, kind: &str, definition: u32) -> bool {
    match step {
        Step::Ran => true,
        Step::Unported(why) => {
            logging::gap!(false, "{model} {kind} (definition {definition:#010x}): {why}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(MovementModel, Step);

    impl MovementStep for Fake {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn step(&self, _: Kind, _: u32) -> Step {
            self.1
        }
    }

    #[test]
    fn the_registry_claims_by_model_kind_and_format() {
        let mut steps = MovementSteps::default();
        let m = MovementModel::Halo3;
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::NoStep);
        steps.register(Arc::new(Fake(m, Step::Ran)));
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::Has);
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo2), Claim::Lacks);
        assert_eq!(steps.claim(m, Kind::Vehicle, TagFormat::Halo3), Claim::NotServed);
        assert_eq!(steps.claim(MovementModel::Halo1, Kind::Biped, TagFormat::Halo3), Claim::NoStep);
    }

    #[test]
    fn a_second_step_for_a_model_replaces_the_first() {
        let mut steps = MovementSteps::default();
        let m = MovementModel::Halo3;
        steps.register(Arc::new(Fake(m, Step::Unported("first"))));
        steps.register(Arc::new(Fake(m, Step::Ran)));
        assert_eq!(steps.step(m, Kind::Biped, 1), Step::Ran);
        assert!(matches!(steps.step(MovementModel::Halo1, Kind::Biped, 1), Step::Unported(_)));
    }
}
