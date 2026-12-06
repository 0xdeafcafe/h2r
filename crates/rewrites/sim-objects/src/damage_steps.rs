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

/// The player's trait block (retail `820e9a90`, the player record's traits)
/// a unit's damage and recharge read in place of its definition's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraitBlock {
    /// `+0x14`: the body's recharge ceiling.
    pub recharge_fraction: f32,
    /// `+0x40`: the body's stun time in seconds.
    pub body_stun_time: f32,
    /// `+0x48`: the shield's stun time in seconds.
    pub shield_stun_time: f32,
    /// `+0x68`: the body's recharge velocity.
    pub health_recharge_velocity: f32,
    /// `+0x6c`: the shield's recharge velocity.
    pub shield_recharge_velocity: f32,
}

/// What scales a hit or a recharge beyond the tags, each as the engine
/// computes it for the victim. `None` and `1.0` are the neutral values: a
/// non-unit, a unit without a player and a match that is not game mode 2
/// have no trait, and a non-unit has no difficulty scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scales {
    /// The damage resistance trait of the victim's player (`82265cf8`).
    pub resistance: Option<f32>,
    /// The shield recharge trait of the victim's player (`82265e08`).
    pub recharge_rate: Option<f32>,
    /// The shield vitality trait of the victim's player (`821d74d8`): the
    /// shield's ceiling, in place of one.
    pub shield_cap: Option<f32>,
    /// The player's trait block, which replaces the definition's stun times
    /// and recharge numbers.
    pub block: Option<TraitBlock>,
    /// Difficulty kind 2 (`820ca4e0`): the shield's maximum.
    pub shield: f32,
    /// Difficulty kind 1: the body's maximum.
    pub body: f32,
    /// Difficulty kind 3: the recharge.
    pub recharge: f32,
    /// A match rule makes this object take no damage (`0x823394d0`, a
    /// vehicle in game mode 2 under the rule's bit).
    pub immune: bool,
}

impl Default for Scales {
    fn default() -> Self {
        Scales {
            resistance: None,
            recharge_rate: None,
            shield_cap: None,
            block: None,
            shield: 1.0,
            body: 1.0,
            recharge: 1.0,
            immune: false,
        }
    }
}

/// The damage section a hit landed in (`hlmt` `damage_sections`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// `vitality_percentage` (`+0x8`).
    pub vitality: f32,
    /// Flag bit 0, `absorbs_body_damage`: the body takes none of the hit.
    pub absorbs_body_damage: bool,
}

/// One hit on one victim in the chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    /// The damage definition's data address (the `jpt!`).
    pub damage: u32,
    /// The victim's damage information's data address (`hlmt`
    /// `new_damage_info`, what Halo 2's `d5b60` answers).
    pub info: u32,
    /// The definition's `h3_damage_flags` (the root of the `hlmt`, which
    /// the information's address does not reach).
    pub h3_flags: u32,
    /// The amount the instance carries to this victim (`frame +1c`).
    pub amount: f32,
    /// Whether the shield takes this hit (Halo 2's gates are the caller's).
    pub hits_shield: bool,
    /// Whether the body takes what the shield does not stop.
    pub hits_body: bool,
    /// The body cannot die from this hit: the object's flag (Halo 3's bit
    /// 16); the definition's own flag is read from the information.
    pub cannot_die: bool,
    /// The record's pass-through byte (Halo 3 `+0x69`): the shield does not
    /// take its share off the remainder.
    pub pass_through: bool,
    /// Object damage flag bit 5: the shield step leaves nothing for the
    /// body, and the shield is not touched.
    pub shield_locked: bool,
    /// Object damage flag bit 8: the shield passes the whole remainder and
    /// the body takes none.
    pub invulnerable: bool,
    /// Object damage flag bit 3: the shield's depletion was already
    /// handled, so a hit that finds it empty is not a new depletion.
    pub shield_down: bool,
    /// The record's flag `+4` bit 15: the body's kill check is skipped.
    pub no_kill: bool,
    /// The material the hit landed on (the record's `+0x80`), an index into
    /// the globals' materials; `-1` for none.
    pub material: i16,
    /// The record's flag `+4` bit 8: the body's damage table is not read.
    pub no_table: bool,
    /// The game variant's table choice: the table's second element.
    pub alt_table: bool,
    /// The section the hit landed in, when it landed in one.
    pub section: Option<Section>,
    /// Ticks per second.
    pub ticks: f32,
    pub scales: Scales,
}

/// What a hit did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Applied {
    pub vitals: Vitals,
    /// What the shield took, as a fraction of its maximum (`frame +20`).
    pub shield_removed: f32,
    /// What the hit asked of the body, as a fraction of its maximum
    /// (`frame +24`), before a section absorbed it.
    pub body_hit: f32,
    /// What the body lost, as a fraction of its maximum (`frame +28`).
    pub body_removed: f32,
    /// What is left of the amount (`frame +1c`).
    pub remaining: f32,
    /// The shield went empty with this hit.
    pub shield_depleted: bool,
    /// The depletion locks the shield's recharge (flag bit 4 to set).
    pub shield_lock: bool,
    /// The body is spent: the object is to die.
    pub killed: bool,
}

/// What a damage record carries into the amount (`0x8233a1f0`): the part
/// before the owner's and the difficulty's scales.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmountIn {
    /// The damage definition's data address (the `jpt!`).
    pub damage: u32,
    /// The record's share (`+0x54`).
    pub share: f32,
    /// The record's multiplier (`+0x5c`).
    pub multiplier: f32,
    /// The record's spike byte (`+0x68`): the definition's spike bump is
    /// added.
    pub bump: bool,
    /// The shared random stream's current word.
    pub seed: u32,
}

/// The amount and the stream's next word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmountOut {
    pub amount: f32,
    pub seed: u32,
}

/// One tick of recharge for one victim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    /// The victim's damage information's data address.
    pub info: u32,
    /// The definition's `h3_damage_flags`.
    pub h3_flags: u32,
    /// The tick's length in seconds.
    pub dt: f32,
    /// The ticks per second.
    pub ticks: f32,
    pub scales: Scales,
    /// The stun timers hold this tick (the game's pause of them): they do
    /// not count down.
    pub stun_holds: bool,
    /// The object is dead (flag bit 2).
    pub dead: bool,
    /// The shield's recharge is locked (flag bit 4).
    pub locked: bool,
    /// The overshield is charging (flag bit 5).
    pub overshield: bool,
    /// The shield is charging (flag bit 10).
    pub charging: bool,
    /// The body is regrowing (flag bit 9).
    pub body_charging: bool,
    /// Flag bit 11: a shield that reaches its ceiling while the stun timers
    /// hold stays charging.
    pub hold_charge: bool,
    /// The match is game mode 2: the shield above its ceiling decays.
    pub mode2: bool,
}

/// Where a recharge is this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Nothing to do.
    Idle,
    /// Counting its stun down.
    Stunned,
    /// Gaining, below its ceiling.
    Charging,
    /// Reached its ceiling this tick.
    Done,
    /// The overshield charges toward its cap (no replication).
    Overcharging,
    /// The overshield decays toward the ceiling.
    Draining,
}

/// What a tick of recharge did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recharged {
    pub vitals: Vitals,
    pub shield: Phase,
    pub body: Phase,
    /// The recharge effect starts this tick.
    pub recharge_effect: bool,
    /// The flag bits after the tick.
    pub overshield: bool,
    pub charging: bool,
    pub body_charging: bool,
}

/// Why a step did not run: a named gap the caller logs before Halo 2's
/// maths runs.
pub type Unported = &'static str;

/// What a hit leaves behind once its shield and body are settled, as plain
/// data the host reads from the victim, the damage record and the game's
/// options: a game's step turns it into the victim's own state (Halo 3's
/// player movement stun and `biped_stun`; the impulse is Halo 2's, which
/// runs as it does).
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
    /// The amount of a record (`0x8233a1f0`, up to the owner's and the
    /// difficulty's scales).
    fn amount(&self, _tags: &dyn TagBytes, _input: &AmountIn) -> Result<AmountOut, Unported> {
        Err("the step has no amount")
    }
    /// The hit: shield, then body.
    fn apply(&self, tags: &dyn TagBytes, strike: &Strike, vitals: Vitals) -> Result<Applied, Unported>;
    /// One tick of stun countdown and recharge.
    fn recharge(&self, tags: &dyn TagBytes, tick: &Tick, vitals: Vitals) -> Result<Recharged, Unported>;
    /// What the hit leaves behind once it is settled. A step with nothing to
    /// leave does nothing.
    fn aftermath(&self, _tags: &dyn TagBytes, _hit: &Aftermath, _host: &mut dyn AftermathHost) -> Result<(), Unported> {
        Ok(())
    }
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
            body_hit: 0.0,
            body_removed: 0.0,
            remaining: 0.0,
            shield_depleted: false,
            shield_lock: false,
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
            Ok(Recharged {
                vitals: self.applied.vitals,
                shield: self.shield,
                body: self.body,
                recharge_effect: self.shield == Phase::Charging,
                overshield: false,
                charging: self.shield == Phase::Charging,
                body_charging: self.body == Phase::Charging,
            })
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
