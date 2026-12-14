//! The weapon seam (docs/dev/multi-game.md, "Seams"; docs/games/h3/weapons.md,
//! "What Halo 2's update does not do"): a game other than Halo 2 adds a
//! rule to Halo 2's weapon update where Halo 2 has no field for it, through
//! a [`WeaponStep`] it registers at startup. Halo 2's update
//! ([`crate::weapon`]) runs every weapon: its trigger loop, barrels, heat and
//! charge read the converted tag's Halo 2 fields. It asks the registry only
//! for the few rules a step adds, for a weapon whose definition's format a
//! step claims and the match's model enables. The engine names no game here:
//! a step says which [`MovementModel`] key it serves and claims a definition
//! by the format the loaded map's table records for it (rule 5, by content).
//!
//! | Question | Asked by | Default (no step) |
//! |---|---|---|
//! | [`WeaponStep::heat`]: is the overheat deferred, is the hold bit cleared | `weapon/state.rs` `heat`, at the heat limit | Halo 2's rule |
//! | [`WeaponStep::charge`]: does a charge trigger need a fresh press, fire its first barrel while charging | `weapon/triggers.rs`, the charge arm and state 1 | Halo 2's arm |
//! | [`WeaponStep::melee`], [`WeaponStep::lunge`]: the blow, the clang, the dash | the melee hook | Halo 2's blow and lunge |

use std::sync::{Arc, Mutex};

use sim_tags::formats::TagFormat;
use sim_tags::generated::Weap;
use sim_world::Store;

use crate::movement::MovementModel;

/// Why a step did not run: a named gap the caller logs before Halo 2's
/// update runs.
pub type Unported = &'static str;

/// One barrel as the heat rule reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarrelNow {
    /// The barrel's state byte (0 idle, 1 firing).
    pub state: u8,
    /// The barrel's burst counter (the halfword at `+6` of its record).
    pub burst: i16,
}

/// The overheat rule a step adds to the weapon's heat handling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeatRule {
    /// While the heat is at or over its limit, the overheat is deferred and
    /// the weapon does not cool: a heat-generating barrel is in its burst.
    pub latched: bool,
    /// The weapon's hold bit is cleared when the overheat starts, as for
    /// Halo 2's plasma pistol.
    pub clears_hold: bool,
}

/// What a step adds to Halo 2's charge arm (behaviour 3) for one trigger.
/// The default is Halo 2's arm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChargeRule {
    /// A charge begins only on a fresh press: the trigger's bit 0 is set
    /// while it is released and cleared when the charge begins, as Halo 2's
    /// latch arm does, so a held trigger charges once.
    pub fresh_press: bool,
    /// While the charge counts down and the input is held, the first barrel
    /// is requested every tick (a tracer while charging).
    pub spew_while_charging: bool,
}

/// What a step may reach beyond its weapon handle; the host owns all of it.
/// A host that has none of it answers `None` and the step is unported (a
/// named gap) until the host is wired.
pub trait WeaponStepHost {
    /// The game's store of section `kind` in the host's world; a step
    /// downcasts it through [`Store::as_any_mut`].
    fn store(&mut self, kind: u16) -> Option<&mut dyn Store>;
    /// The `weap` record of `weapon`'s definition.
    fn weapon(&mut self, weapon: u32) -> Option<Arc<Weap>>;
}

/// A host with nothing behind it: every step is unported there.
pub struct NoHost;

impl WeaponStepHost for NoHost {
    fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
        None
    }
    fn weapon(&mut self, _: u32) -> Option<Arc<Weap>> {
        None
    }
}

/// A melee blow: the damage effect and the response effect the strike plays,
/// as the tag datums (`0xffffffff` for none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blow {
    pub damage: u32,
    pub response: u32,
}

impl Blow {
    /// No blow.
    pub const NONE: Blow = Blow { damage: u32::MAX, response: u32::MAX };

    /// Whether the blow names a damage effect.
    pub const fn is_set(&self) -> bool {
        self.damage != u32::MAX
    }
}

/// What a melee strike reads from the world (docs/games/h3/weapon-sim.md,
/// "Melee"): the facts Halo 2's melee start knows and the weapon's tag does
/// not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeleeIn {
    /// The strike began as a dash at a target.
    pub lunging: bool,
    /// The weapon has no rounds loaded.
    pub empty: bool,
    /// The struck target is a unit meleeing with a weapon of the same
    /// kind, its strike in progress (two swords meeting).
    pub struck_in_melee: bool,
    /// Which hit of the chain the strike is, 1 to 3; 0 when it is none of
    /// them (a plain or unknown kind).
    pub combo: u8,
}

/// What a melee strike's dash reads: where the struck target is and how the
/// striker moves, in world units and units a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LungeIn {
    /// The strike is a lunge's kind (the weapon's own dash), not a plain one.
    pub lunging: bool,
    /// The target's position less the striker's.
    pub offset: [f32; 3],
    /// The striker's velocity.
    pub velocity: [f32; 3],
}

/// What a melee strike does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeleeOut {
    /// The blow to apply; [`Blow::NONE`] when the weapon prevents melee or
    /// the strike clanged.
    pub blow: Blow,
    /// The two strikes cancel: the clang effect (a tag datum, `0xffffffff`
    /// for none) plays at the meeting point and neither blow lands.
    pub clang: Option<u32>,
}

/// A game's weapon behaviour for the weapons whose definitions it claims.
pub trait WeaponStep: Send + Sync {
    /// The sandbox key this step runs under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
    /// Whether a definition in `format` carries this game's data.
    fn claims(&self, format: TagFormat) -> bool;
    /// The overheat rule for `weapon` this tick, asked at the heat limit.
    /// A step without one answers Halo 2's.
    fn heat(&self, _weapon: u32, _barrels: &[BarrelNow], _host: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
        Ok(HeatRule::default())
    }
    /// What trigger `trigger` of `weapon` adds to Halo 2's charge arm. A
    /// step without one answers Halo 2's arm.
    fn charge(&self, _weapon: u32, _trigger: u16, _host: &mut dyn WeaponStepHost) -> Result<ChargeRule, Unported> {
        Ok(ChargeRule::default())
    }
    /// The blow `weapon`'s melee strike lands, or the clang that cancels
    /// it. A step without melee data answers the gap; the caller keeps
    /// Halo 2's `player_melee_damage`.
    fn melee(&self, _weapon: u32, _strike: &MeleeIn, _host: &mut dyn WeaponStepHost) -> Result<MeleeOut, Unported> {
        Err("the step has no melee rule")
    }
    /// The velocity the striker takes toward its target when the strike
    /// lands (a lunge or dash), `None` for no dash. A step without a dash
    /// answers `None` and the striker keeps Halo 2's lunge.
    fn lunge(&self, _weapon: u32, _strike: &LungeIn, _host: &mut dyn WeaponStepHost) -> Result<Option<[f32; 3]>, Unported> {
        Ok(None)
    }
}

/// Whose rules a weapon's update takes this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Halo 2's.
    Halo2,
    /// The model's registered step's; Halo 2's where it is unported.
    Registered(MovementModel),
    /// The weapon has a game's data and the match's model does not enable
    /// it: a named gap, and Halo 2's rules.
    Gap(MovementModel),
}

/// The registered steps, one per model key.
#[derive(Clone, Default)]
pub struct WeaponSteps {
    steps: Vec<Arc<dyn WeaponStep>>,
    release_cancels_repeat: Vec<TagFormat>,
}

impl WeaponSteps {
    /// Registers `step`, replacing an earlier step for the same model.
    pub fn register(&mut self, step: Arc<dyn WeaponStep>) {
        self.steps.retain(|s| s.model() != step.model());
        self.steps.push(step);
    }

    /// A source trigger whose automatic repeat depends on the current
    /// input even under another gameplay model.
    pub fn cancel_repeat_on_release(&mut self, format: TagFormat) {
        if !self.release_cancels_repeat.contains(&format) {
            self.release_cancels_repeat.push(format);
        }
    }

    pub(crate) fn cancels_repeat(&self, format: TagFormat) -> bool {
        self.release_cancels_repeat.contains(&format)
    }

    /// The step `model` runs under, if one is registered.
    pub fn for_model(&self, model: MovementModel) -> Option<&dyn WeaponStep> {
        self.steps.iter().find(|s| s.model() == model).map(|s| &**s)
    }

    /// Whether any registered step claims a definition in `format`.
    pub fn claims_any(&self, format: TagFormat) -> bool {
        self.steps.iter().any(|s| s.claims(format))
    }

    /// What a weapon in `format` runs under the match's `model` (decision 1
    /// of docs/games/h3/weapon-sim.md): the data and the model must both
    /// be the game's. An empty registry, or a definition no step claims, is
    /// Halo 2's with no gap.
    pub fn route(&self, model: MovementModel, format: TagFormat) -> Route {
        if !self.claims_any(format) {
            return Route::Halo2;
        }
        match self.for_model(model) {
            Some(s) if s.claims(format) => Route::Registered(model),
            _ => Route::Gap(model),
        }
    }
}

static REGISTERED: Mutex<Option<Arc<WeaponSteps>>> = Mutex::new(None);

/// The process's registry, which the composition root fills at startup
/// ([`register`]); the hosts' default `weapon_steps`.
pub fn registered() -> Arc<WeaponSteps> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn WeaponStep>) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let mut steps = g.as_deref().cloned().unwrap_or_default();
    steps.register(step);
    *g = Some(Arc::new(steps));
}

/// Register a trigger release rule without opting into a gameplay model's
/// heat, charge or melee simulation.
pub fn register_release_cancels_repeat(format: TagFormat) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    Arc::make_mut(g.get_or_insert_with(Arc::default)).cancel_repeat_on_release(format);
}

/// A step's answer: the value when it ran. An unported step logs its gap
/// and answers `None`, and the caller runs Halo 2's update.
pub(crate) fn ran<T>(answer: Result<T, Unported>, model: MovementModel, definition: u32) -> Option<T> {
    match answer {
        Ok(v) => Some(v),
        Err(why) => {
            crate::steps::note_unported(model, "weapon", why);
            logging::gap!(None, "{model} weapon (definition {definition:#010x}): {why}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(MovementModel);

    impl WeaponStep for Fake {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn heat(&self, _: u32, _: &[BarrelNow], _: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
            Err("fake")
        }
    }

    #[test]
    fn an_empty_registry_is_halo_2_for_every_format() {
        let steps = WeaponSteps::default();
        for model in [MovementModel::Halo1, MovementModel::Halo2, MovementModel::Halo3] {
            for format in [TagFormat::Halo1, TagFormat::Halo2, TagFormat::Halo3] {
                assert_eq!(steps.route(model, format), Route::Halo2);
            }
        }
    }

    #[test]
    fn a_claimed_format_needs_the_model_that_enables_it() {
        let mut steps = WeaponSteps::default();
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        assert_eq!(steps.route(MovementModel::Halo3, TagFormat::Halo3), Route::Registered(MovementModel::Halo3));
        assert_eq!(steps.route(MovementModel::Halo2, TagFormat::Halo3), Route::Gap(MovementModel::Halo2));
        assert_eq!(steps.route(MovementModel::Halo1, TagFormat::Halo3), Route::Gap(MovementModel::Halo1));
    }

    #[test]
    fn a_format_no_step_claims_is_halo_2_under_every_model() {
        let mut steps = WeaponSteps::default();
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        for model in [MovementModel::Halo1, MovementModel::Halo2, MovementModel::Halo3] {
            assert_eq!(steps.route(model, TagFormat::Halo2), Route::Halo2);
        }
    }

    #[test]
    fn a_second_step_for_a_model_replaces_the_first() {
        let mut steps = WeaponSteps::default();
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        assert_eq!(steps.steps.len(), 1);
        let step = steps.for_model(MovementModel::Halo3).unwrap();
        assert_eq!(step.heat(1, &[], &mut NoHost), Err("fake"));
        assert_eq!(step.charge(1, 0, &mut NoHost), Ok(ChargeRule::default()));
    }

    #[test]
    fn a_step_without_a_melee_rule_answers_the_gap() {
        let step = Fake(MovementModel::Halo3);
        assert!(step.melee(1, &MeleeIn::default(), &mut NoHost).is_err());
        assert!(!Blow::NONE.is_set() && Blow { damage: 0, response: 0 }.is_set());
    }

    #[test]
    fn a_step_without_rules_answers_halo_2_s() {
        struct Bare;
        impl WeaponStep for Bare {
            fn model(&self) -> MovementModel {
                MovementModel::Halo3
            }
            fn claims(&self, _: TagFormat) -> bool {
                true
            }
        }
        assert_eq!(Bare.heat(1, &[], &mut NoHost), Ok(HeatRule::default()));
        assert_eq!(Bare.charge(1, 0, &mut NoHost), Ok(ChargeRule::default()));
    }
}
