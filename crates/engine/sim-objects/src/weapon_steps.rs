//! The weapon seam (docs/dev/multi-game.md, "Seams"; docs/games/h3/weapons.md,
//! "What Halo 2's update does not do"): a game other than Halo 2 adds a
//! rule to Halo 2's weapon update where Halo 2 has no field for it, through
//! a [`WeaponStep`] it registers at startup. Halo 2's update
//! ([`crate::weapon`]) runs every weapon: its trigger loop, barrels, heat and
//! charge read the converted tag's Halo 2 fields. It asks the registry only
//! for the few rules a step adds, for a weapon the shared router
//! ([`crate::bridge`], `weapon.fire`) gives a step: its definition's model
//! word and the match's model are the step's ([`step_for`]). The engine names
//! no game here: a step is registered under its [`MovementModel`] word, and
//! Halo 2's update is the native entry ([`crate::native`]).
//!
//! | Question | Asked by | Default (no step) |
//! |---|---|---|
//! | [`WeaponStep::heat`]: is the overheat deferred, is the hold bit cleared | `weapon/state.rs` `heat`, at the heat limit | Halo 2's rule |
//! | [`WeaponStep::charge`]: does a charge trigger need a fresh press, fire its first barrel while charging | `weapon/triggers.rs`, the charge arm and state 1 | Halo 2's arm |
//! | [`WeaponStep::melee`], [`WeaponStep::lunge`]: the blow, the clang, the dash | the melee hook | Halo 2's blow and lunge |

use std::sync::Arc;

use sim_tags::generated::Weap;
use sim_world::Store;

use crate::bridge::{self, Capability, Entry, Registry, Route, Why};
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

/// A game's weapon behaviour for the weapons whose definitions carry its data.
pub trait WeaponStep: Send + Sync {
    /// The model word this step is registered under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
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

/// The registered entries, one per model word, and the games whose
/// triggers cancel a repeat on release.
#[derive(Clone, Default)]
pub struct WeaponSteps {
    steps: Registry<dyn WeaponStep>,
    release_cancels_repeat: Vec<MovementModel>,
}

impl WeaponSteps {
    /// Registers `step` under its model word, replacing an earlier entry.
    pub fn register(&mut self, step: Arc<dyn WeaponStep>) {
        self.steps.insert(step.model(), Entry::Step(step));
    }

    /// Sets `model`'s entry other than a step ([`Entry::Native`]: the
    /// engine's weapon update; [`Entry::Host`]: the native entry's).
    pub fn insert(&mut self, model: MovementModel, entry: Entry<dyn WeaponStep>) {
        self.steps.insert(model, entry);
    }

    /// A game whose source triggers' automatic repeat depends on the
    /// current input even under another gameplay model: a weapon whose
    /// data is in `data` keeps the rule.
    pub fn cancel_repeat_on_release(&mut self, data: MovementModel) {
        if !self.release_cancels_repeat.contains(&data) {
            self.release_cancels_repeat.push(data);
        }
    }

    pub(crate) fn cancels_repeat(&self, data: MovementModel) -> bool {
        self.release_cancels_repeat.contains(&data)
    }

    /// The entries the router reads.
    pub fn routes(&self) -> &Registry<dyn WeaponStep> {
        &self.steps
    }

    /// `model`'s own step, if it registered one.
    pub fn step(&self, model: MovementModel) -> Option<&dyn WeaponStep> {
        self.steps.step(model)
    }

    /// Whether any game registered a step of its own.
    pub fn has_steps(&self) -> bool {
        self.steps.has_steps()
    }
}

/// The step a weapon of `definition` (its full datum) whose data is in
/// `data` takes under the match's `model` (decision 1 of
/// docs/games/h3/weapon-sim.md, the shared router, `weapon.fire`): the data
/// and the model must both be the game's. Halo 2's update is the native
/// entry (`None`); another game's weapon is a named gap, then Halo 2's.
pub fn step_for(
    steps: &WeaponSteps,
    model: MovementModel,
    data: MovementModel,
    definition: u32,
) -> Option<(MovementModel, &dyn WeaponStep)> {
    match bridge::route_data(&steps.steps, Capability::WeaponFire, model, data, definition) {
        Route::Step(m, s) => Some((m, s)),
        // A named gap (a test run panics on it, `H2_GAPS=panic`).
        Route::Gap(m) if m.why == Why::Refused => logging::gap!(
            None,
            "{model} weapon (definition {definition:#010x}): the weapon has another game's data and the match's movement model does not enable it"
        ),
        Route::Native(_) | Route::Off | Route::Gap(_) => None,
    }
}

static REGISTERED: crate::bridge::Published<WeaponSteps> = crate::bridge::Published::new();

/// The process's registry, which the composition root fills at startup
/// ([`register`], [`register_entry`]); the hosts' default `weapon_steps`.
pub fn registered() -> Arc<WeaponSteps> {
    REGISTERED.load().clone()
}

fn update(f: impl FnOnce(&mut WeaponSteps)) {
    REGISTERED.update(f);
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn WeaponStep>) {
    update(|s| s.register(step));
}

/// Registers `model`'s entry other than a step in the process's registry.
pub fn register_entry(model: MovementModel, entry: Entry<dyn WeaponStep>) {
    update(|s| s.insert(model, entry));
}

/// Register a trigger release rule for the weapons whose data is in
/// `data`, without opting into a gameplay model's heat, charge or melee
/// simulation.
pub fn register_release_cancels_repeat(data: MovementModel) {
    update(|s| s.cancel_repeat_on_release(data));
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
        fn heat(&self, _: u32, _: &[BarrelNow], _: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
            Err("fake")
        }
    }

    #[test]
    fn weapons_route_by_the_shared_table() {
        bridge::check_table::<dyn WeaponStep>(Capability::WeaponFire, || Arc::new(Fake(MovementModel::Halo1)));
    }

    #[test]
    fn a_weapons_data_needs_the_model_that_enables_it() {
        use MovementModel::{Halo1, Halo2, Halo3};
        let mut steps = WeaponSteps::default();
        steps.insert(Halo2, Entry::Native);
        steps.insert(Halo1, Entry::Host);
        steps.register(Arc::new(Fake(Halo3)));
        assert_eq!(step_for(&steps, Halo3, Halo3, 1).map(|(m, _)| m), Some(Halo3));
        assert!(matches!(steps.routes().route(Halo2, Halo3), bridge::Route::Gap(m) if m.why == bridge::Why::Refused));
        assert!(matches!(steps.routes().route(Halo1, Halo3), bridge::Route::Gap(_)));
        assert!(matches!(steps.routes().route(Halo3, Halo2), bridge::Route::Gap(_)), "Halo 2's weapon under Halo 3's match");
        for (want, data) in [(Halo2, Halo2), (Halo1, Halo1), (Halo1, Halo2), (Halo2, Halo1)] {
            assert!(matches!(steps.routes().route(want, data), bridge::Route::Native(Halo2)), "{want} {data}");
        }
    }

    #[test]
    fn a_second_step_for_a_model_replaces_the_first() {
        let mut steps = WeaponSteps::default();
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        assert_eq!(steps.routes().steps().count(), 1);
        let step = steps.step(MovementModel::Halo3).unwrap();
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
        }
        assert_eq!(Bare.heat(1, &[], &mut NoHost), Ok(HeatRule::default()));
        assert_eq!(Bare.charge(1, 0, &mut NoHost), Ok(ChargeRule::default()));
    }
}
