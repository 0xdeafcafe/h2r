//! The damage seam (docs/dev/multi-game.md, "Seams"; docs/rewrites/h3-bipeds.md,
//! "Shields and damage"): a game other than Halo 2 splits a hit between a
//! victim's shield and body, and recharges them, through a [`DamageStep`] it
//! registers at startup. Halo 2's instance kernel (`damage::instance`) and
//! damage update (`damage_update::update`) ask the registry for a biped the
//! match's [`MovementModel`] and the victim's format claim. The engine names
//! no game here: a step says which model it serves and claims a definition
//! by the format the loaded map's table records for it, as
//! [`crate::steps::MovementStep`] does.
//!
//! The values cross as plain data. The victim's fractions and stun timers
//! are the body's own Halo 2 fields (shield `+f0`, body vitality `+ec`,
//! stuns `+104`, `+106`); the numbers the game reads from its tags come from
//! the tag bytes the host holds, at the addresses the strike names.

use std::sync::{Arc, Mutex};

use sim_tags::TagBytes;
use sim_tags::formats::TagFormat;

use crate::movement::{Claim, Kind, MovementModel};

/// The victim's state a step reads and returns: the shield and the body as
/// fractions of their maxima, and the two stun timers in ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vitals {
    pub body: f32,
    pub shield: f32,
    pub body_stun: u16,
    pub shield_stun: u16,
}

/// What scales a hit or a recharge beyond the tags: the player traits a
/// rules script sets and the difficulty by team. A neutral scale is `1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scales {
    /// The damage resistance trait: damage is divided by it.
    pub resistance: f32,
    /// The shield recharge trait.
    pub recharge_rate: f32,
    /// The difficulty scale of the shield's maximum.
    pub shield: f32,
    /// The difficulty scale of the body's maximum.
    pub body: f32,
    /// The difficulty scale of the shield's recharge.
    pub recharge: f32,
}

impl Default for Scales {
    fn default() -> Self {
        Scales { resistance: 1.0, recharge_rate: 1.0, shield: 1.0, body: 1.0, recharge: 1.0 }
    }
}

/// One hit on one victim in the chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    /// The damage definition's data address (the `jpt!`).
    pub damage: u32,
    /// The victim's damage information's data address (`hlmt`
    /// `new_damage_info`, what Halo 2's `d5b60` answers).
    pub info: u32,
    /// The amount the instance carries to this victim (`frame +1c`).
    pub amount: f32,
    /// Whether the shield takes this hit (Halo 2's gates are the caller's).
    pub hits_shield: bool,
    /// Whether the body takes what the shield does not stop.
    pub hits_body: bool,
    /// The body cannot die from this hit.
    pub cannot_die: bool,
    /// The body's material name (a string id) the damage table is read for.
    pub body_armour: u32,
    /// Ticks per second.
    pub ticks: f32,
    pub scales: Scales,
}

/// What a hit did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Applied {
    pub vitals: Vitals,
    /// The fraction of the shield the hit took.
    pub shield_removed: f32,
    /// The fraction of the body the hit took.
    pub body_removed: f32,
    /// The shield went empty with this hit.
    pub shield_depleted: bool,
    /// The body is spent: the object is to die.
    pub killed: bool,
}

/// One tick of recharge for one victim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    /// The victim's damage information's data address.
    pub info: u32,
    /// The tick's length in seconds.
    pub dt: f32,
    pub scales: Scales,
    /// The stun timers hold this tick (the game's pause of them): they do
    /// not count down.
    pub stun_holds: bool,
}

/// Where a recharge is this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Nothing to do: at its ceiling.
    Idle,
    /// Counting its stun down.
    Stunned,
    /// Gaining.
    Charging,
    /// Reached its ceiling this tick.
    Done,
}

/// What a tick of recharge did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recharged {
    pub vitals: Vitals,
    pub shield: Phase,
    pub body: Phase,
}

/// Why a step did not run: a named gap the caller logs before Halo 2's
/// maths runs.
pub type Unported = &'static str;

/// A game's shield and body maths for the victims whose definitions it
/// claims.
pub trait DamageStep: Send + Sync {
    /// The sandbox key this step runs under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
    /// Whether the step takes hits on objects of `kind`; a kind it does not
    /// serve runs Halo 2's maths with no gap.
    fn serves(&self, kind: Kind) -> bool;
    /// Whether a definition in `format` carries this game's data.
    fn claims(&self, format: TagFormat) -> bool;
    /// The hit: shield, then body.
    fn apply(&self, tags: &dyn TagBytes, strike: &Strike, vitals: Vitals) -> Result<Applied, Unported>;
    /// One tick of stun countdown and recharge.
    fn recharge(&self, tags: &dyn TagBytes, tick: &Tick, vitals: Vitals) -> Result<Recharged, Unported>;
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

/// What a victim's maths runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Branch {
    /// Halo 2's.
    Halo2,
    /// The model's registered step.
    Step(MovementModel),
    /// The victim lacks the model's data: a named gap
    /// ([`crate::movement::note_gap`]), and Halo 2's maths runs.
    Gap(MovementModel),
}

/// The dispatch: Halo 1 and Halo 2 matches run Halo 2's maths; any other
/// model runs its step for a claimed victim, and Halo 2's, after a gap, for
/// a victim of a kind it serves that lacks its data.
pub fn branch(model: MovementModel, claim: Claim) -> Branch {
    match (model, claim) {
        (MovementModel::Halo1 | MovementModel::Halo2, _) => Branch::Halo2,
        (model, Claim::Has) => Branch::Step(model),
        (_, Claim::NotServed) => Branch::Halo2,
        (model, Claim::Lacks | Claim::NoStep) => Branch::Gap(model),
    }
}

/// A step's answer, or `None` after logging the gap that sends the caller
/// to Halo 2's maths.
pub(crate) fn ran<T>(answer: Result<T, Unported>, model: MovementModel, definition: u32) -> Option<T> {
    match answer {
        Ok(v) => Some(v),
        Err(why) => logging::gap!(None, "{model} damage (definition {definition:#010x}): {why}"),
    }
}

/// A step that answers a fixed hit, for the dispatch tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    /// No tag bytes at all: the fake step reads none.
    pub(crate) struct NoTags;

    impl TagBytes for NoTags {
        fn tag_count(&self) -> u32 {
            0
        }
        fn locate(&self, _: u16) -> Result<Option<sim_tags::TagLoc>, sim_tags::Fault> {
            Ok(None)
        }
        fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), sim_tags::Fault> {
            Err(sim_tags::Fault::Read { at, len: buf.len() as u32 })
        }
    }

    pub(crate) struct Fake {
        pub(crate) model: MovementModel,
        pub(crate) applied: Applied,
        /// The phases a recharge answers (the vitals are `applied`'s).
        pub(crate) shield: Phase,
        pub(crate) body: Phase,
    }

    impl Fake {
        /// A hit that did nothing.
        pub(crate) const NO_HIT: Applied = Applied {
            vitals: Vitals { body: 0.0, shield: 0.0, body_stun: 0, shield_stun: 0 },
            shield_removed: 0.0,
            body_removed: 0.0,
            shield_depleted: false,
            killed: false,
        };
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
        fn apply(&self, _: &dyn TagBytes, _: &Strike, _: Vitals) -> Result<Applied, Unported> {
            Ok(self.applied)
        }
        fn recharge(&self, _: &dyn TagBytes, _: &Tick, _: Vitals) -> Result<Recharged, Unported> {
            Ok(Recharged { vitals: self.applied.vitals, shield: self.shield, body: self.body })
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
        let fake = Fake { model: m, applied: Fake::NO_HIT, shield: Phase::Idle, body: Phase::Idle };
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::NoStep);
        steps.register(Arc::new(fake));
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
