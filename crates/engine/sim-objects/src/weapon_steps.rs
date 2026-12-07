//! The weapon seam (docs/dev/multi-game.md, "Seams"; docs/games/h3/weapon-sim.md,
//! "The trigger arms" and "The heat latch"): a game other than Halo 2 runs a
//! weapon's trigger loop and decides its overheat latch through a
//! [`WeaponStep`] it registers at startup. Halo 2's weapon update
//! ([`crate::weapon`]) asks the registry for a weapon whose definition's
//! format a step claims and the match's model enables, and otherwise runs
//! its own loop unchanged. The engine names no game here: a step says which
//! [`MovementModel`] key it serves and claims a definition by the format the
//! loaded map's table records for it (rule 5, by content).
//!
//! The values cross as plain data, as in [`crate::damage_steps`]. The step
//! reads the weapon's tag through the host ([`WeaponStepHost::weapon`]) and
//! its own state through the host's store ([`WeaponStepHost::store`]); it
//! answers [`Cmd`]s, which the weapon update executes on the Halo 2 body
//! (the barrel request bits) or hands to the host (effects, unit events).
//!
//! | Question | Who answers |
//! |---|---|
//! | which barrels are ready to start, their states and burst counters | the weapon update, from the body ([`BarrelNow`]) |
//! | the inputs and whether the weapon is ready | the weapon update, from the frame ([`TriggerTick`]) |
//! | the trigger state, the countdowns, the charge amount | the step, in its own store |
//! | the request bits, the effects, the unit events | the step's commands ([`Cmd`]) |

use std::sync::{Arc, Mutex};

use sim_tags::formats::TagFormat;
use sim_tags::generated::Weap;
use sim_world::Store;

use crate::movement::MovementModel;

/// Why a step did not run: a named gap the caller logs before Halo 2's
/// update runs.
pub type Unported = &'static str;

/// One input pair of a trigger: pressed this tick, and held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pressed {
    pub down: bool,
    pub held: bool,
}

/// One barrel as the trigger loop reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarrelNow {
    /// The barrel's state byte (0 idle, 1 firing).
    pub state: u8,
    /// The barrel's burst counter (the halfword at `+6` of its record).
    pub burst: i16,
    /// Whether the barrel may start this tick (the can-start test).
    pub can_start: bool,
}

/// What a trigger loop reads from the weapon this tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriggerTick {
    /// The game's ticks per second.
    pub rate: i16,
    /// The three inputs: the two triggers and the melee input.
    pub inputs: [Pressed; 3],
    /// The weapon is not ready: its inputs read as released.
    pub not_ready: bool,
    /// The weapon's barrels, by index.
    pub barrels: Vec<BarrelNow>,
    /// The weapon is held by a unit.
    pub holder: bool,
    /// The weapon's flag that picks the second barrel for a latched zoom
    /// trigger.
    pub alt_barrel: bool,
    /// The weapon is overheated.
    pub overheated: bool,
    /// What the host knows that the body does not.
    pub facts: Facts,
    /// What the lock-on states read from the world; `None` when the host
    /// does not answer it (the step then names the lock-on gap and Halo 2's
    /// loop runs).
    pub lock: Option<LockFacts>,
}

/// An object a weapon may lock onto, as the lock-on code reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TargetNow {
    /// The handle names a live object (`0x820ac748` answers its data).
    pub exists: bool,
    /// Its object type is among the types a lock warns (type bits `0x1003`,
    /// read at the object's `+0x9a`): the target is told it is tracked or
    /// locked (`0x82322390`).
    pub notifiable: bool,
    /// Its flag word's bit 2 (`+0x114`) is set: the target is gone for the
    /// lock.
    pub dead: bool,
}

/// A target the lock code acquired: its handle, the model marker the lock
/// sits on, and the target's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    pub handle: u32,
    pub marker: u8,
    pub target: TargetNow,
}

/// What the lock-on states read from the world (`0x82351028`,
/// `0x82351120`, the object lookups of `0x820fe428`). Each is evaluated at
/// the tick's start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LockFacts {
    /// The holder is a player (the holder's `+0x17c` is not -1): only a
    /// player's weapon lock-on runs its states.
    pub player: bool,
    /// The weapon's lock was refreshed within the last second: the game
    /// time less the body's `+0x26c` is under the tick rate.
    pub fresh: bool,
    /// The target of the weapon's stored lock handle.
    pub current: TargetNow,
    /// `0x82351028` run on the holder `0x8234bb00` resolves (the latch arm
    /// of a tracking weapon).
    pub from_holder: Option<Lock>,
    /// `0x82351028` run on the owner unit `0x8234bac8` resolves (the lock
    /// hold state).
    pub from_owner: Option<Lock>,
}

/// What the live host knows that the weapon's body does not; a host
/// without it answers the default.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    /// The charge reads as none (the host's rule for a campaign unit).
    pub charge_blocked: bool,
    /// The owner's press count, a counter the unit's input adds to.
    pub presses: u8,
    /// The minimum hold of a spewing trigger, in seconds.
    pub min_hold_seconds: f32,
}

/// What the weapon update does after a step, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Request a shot of the barrel: its request bit is set.
    Request { barrel: i16 },
    /// Clear the barrel's latched bit (unless the barrel is firing).
    Unlatch { barrel: i16 },
    /// A charge began on the trigger: its charging effect and damage effect
    /// start and the holder is told.
    ChargeStarted { trigger: u16 },
    /// The charge completed: the weapon's charged state is requested
    /// (`7 + trigger`).
    ChargeDone { trigger: u16 },
    /// The trigger was reset: its effect ends.
    TriggerReset { trigger: u16 },
    /// The trigger discharged: its discharge effect and damage effect play.
    Discharged { trigger: u16 },
    /// An overcharged weapon explodes: its explosion effect and damage.
    Exploded,
    /// A unit event on the holder (`0xd` charged, `0` reset, `0xe` the
    /// overheat, `0xf` its end).
    UnitEvent(u16),
    /// The holder is told the weapon charges or stopped charging.
    HolderCharging(bool),
    /// A sword charge struck: a melee damage request for the holder's
    /// target.
    Strike { trigger: u16 },
    /// The owner unit's tracking indicator is switched on (`0x82324878(unit,
    /// 1)`); the host runs it when the body's `+0x161` is non-zero and
    /// `+0x16c` names the unit.
    TrackIndicator,
    /// The lock tells its target it is tracked (mode 2) or locked (mode 4):
    /// the target and its children get a warning timer (`0x82322390`).
    TargetWarn { handle: u32, mode: u8 },
}

/// What a trigger loop answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriggerOut {
    pub commands: Vec<Cmd>,
    /// The weapon wants its next update (the update's result byte).
    pub result: bool,
    /// Halo 2's view of each trigger's lock-on state, one `(state,
    /// countdown)` per trigger: 3, 5, 6 or 7 while the trigger tracks,
    /// acquires, holds a lock or waits, and 0 otherwise. The host writes it
    /// to the Halo 2 trigger record (body `+20c`, 12 bytes a trigger) that
    /// the unit's tracking indicator and the HUD's lock state read, since
    /// the step keeps its own records. Empty when the step has no
    /// lock-on states.
    pub mirror: Vec<(u8, i16)>,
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
    /// One tick of `weapon`'s trigger loop.
    fn triggers(&self, weapon: u32, tick: &TriggerTick, host: &mut dyn WeaponStepHost) -> Result<TriggerOut, Unported>;
    /// The overheat rule for `weapon` this tick.
    fn heat(&self, weapon: u32, barrels: &[BarrelNow], host: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported>;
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

/// What a weapon runs this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Halo 2's update.
    Halo2,
    /// The model's registered step; Halo 2's update runs when it is
    /// unported.
    Registered(MovementModel),
    /// The weapon has a game's data and the match's model does not enable
    /// it: a named gap, and Halo 2's update runs.
    Gap(MovementModel),
}

/// The registered steps, one per model key.
#[derive(Clone, Default)]
pub struct WeaponSteps(Vec<Arc<dyn WeaponStep>>);

impl WeaponSteps {
    /// Registers `step`, replacing an earlier step for the same model.
    pub fn register(&mut self, step: Arc<dyn WeaponStep>) {
        self.0.retain(|s| s.model() != step.model());
        self.0.push(step);
    }

    /// The step `model` runs under, if one is registered.
    pub fn for_model(&self, model: MovementModel) -> Option<&dyn WeaponStep> {
        self.0.iter().find(|s| s.model() == model).map(|s| &**s)
    }

    /// Whether any registered step claims a definition in `format`.
    pub fn claims_any(&self, format: TagFormat) -> bool {
        self.0.iter().any(|s| s.claims(format))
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

/// The ticks per second a tick of `dt` seconds is.
pub fn rate_of(dt: f32) -> i16 {
    if dt > 0.0 { (1.0 / dt).round() as i16 } else { 30 }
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
        fn triggers(&self, _: u32, _: &TriggerTick, _: &mut dyn WeaponStepHost) -> Result<TriggerOut, Unported> {
            Ok(TriggerOut::default())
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
        assert_eq!(steps.0.len(), 1);
        let step = steps.for_model(MovementModel::Halo3).unwrap();
        assert_eq!(step.heat(1, &[], &mut NoHost), Err("fake"));
        assert!(step.triggers(1, &TriggerTick::default(), &mut NoHost).is_ok());
    }

    #[test]
    fn a_step_without_a_melee_rule_answers_the_gap() {
        let step = Fake(MovementModel::Halo3);
        assert!(step.melee(1, &MeleeIn::default(), &mut NoHost).is_err());
        assert!(!Blow::NONE.is_set() && Blow { damage: 0, response: 0 }.is_set());
    }

    #[test]
    fn the_rate_is_the_tick_s_reciprocal() {
        assert_eq!(rate_of(1.0 / 30.0), 30);
        assert_eq!(rate_of(0.5), 2);
        assert_eq!(rate_of(0.0), 30);
    }
}
