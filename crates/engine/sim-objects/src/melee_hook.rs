//! What a unit's melee hit does when a game's weapon step runs the weapon
//! (docs/games/h3/weapon-sim.md, "Melee"). Halo 2's hit test (`0xcf3d0`,
//! `sim_bridge::sim_melee`) asks [`decide`] once per hit, at the point where
//! it has found its target; Halo 2's code then runs unchanged
//! ([`Hook::Halo2`]), with the step's blow in place of the damage it chose
//! ([`Hook::Blow`]), or lands nothing ([`Hook::Cancel`]: the weapon prevents
//! melee; [`Hook::Clang`]: this strike meets a clanging weapon's).
//!
//! The same routing as the trigger loop's ([`WeaponSteps::route`]): a weapon
//! takes the step when a registered step claims its definition's format and
//! the match's model enables it. Every other weapon, and every match with no
//! registered step, is [`Hook::Halo2`] and asks the host for nothing.

use sim_tags::formats::TagFormat;

use crate::movement::MovementModel;
use crate::weapon_steps::{Blow, LungeIn, MeleeIn, Route, WeaponStepHost, WeaponSteps, ran};

/// What Halo 2's melee hit does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    /// Halo 2's code runs unchanged.
    Halo2,
    /// Halo 2's code runs with this blow in place of the weapon's player
    /// blow.
    Blow(Blow),
    /// No hit lands: the weapon prevents melee.
    Cancel,
    /// No hit lands: the strike clangs against the struck unit's. `effect`
    /// is the clang effect to play (a tag datum), `None` when it names none.
    Clang { effect: Option<u32> },
}

/// A clang effect waiting to play: the effect (a tag datum), where the two
/// blows met and the direction between the units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingEffect {
    pub effect: u32,
    pub position: [f32; 3],
    pub forward: [f32; 3],
}

/// The most effects held between two weapon updates.
const PENDING_MAX: usize = 8;

/// The clang effects the hit test's hook has queued. The hook runs at an
/// instruction entry, which cannot make a guest call, so the next weapon
/// update plays them ([`take_effects`], `weapon::update`).
#[cfg(not(test))]
static PENDING: std::sync::Mutex<Vec<PendingEffect>> = std::sync::Mutex::new(Vec::new());

fn with_pending<R>(f: impl FnOnce(&mut Vec<PendingEffect>) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut PENDING.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        thread_local!(static LOCAL: std::cell::RefCell<Vec<PendingEffect>> = const { std::cell::RefCell::new(Vec::new()) });
        LOCAL.with(|s| f(&mut s.borrow_mut()))
    }
}

/// Queues a clang effect to play at the next weapon update; the oldest goes
/// when [`PENDING_MAX`] are waiting.
pub fn queue_effect(effect: PendingEffect) {
    with_pending(|p| {
        if p.len() >= PENDING_MAX {
            p.remove(0);
        }
        p.push(effect);
    });
}

/// The queued clang effects, in order, emptying the queue.
pub fn take_effects() -> Vec<PendingEffect> {
    with_pending(std::mem::take)
}

/// An area blow waiting to land: a blow whose damage effect has a radius (the
/// gravity hammer's) lands its `jpt!` as Halo 2's area damage (`0xd6c80`, the
/// call a grenade's burst makes) at the strike point, on everything in the
/// radius but the struck unit, which takes the direct hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingArea {
    /// The damage effect (a tag datum).
    pub damage: u32,
    /// The damage record's owner words (`+8`, `+0xc`, `+0x10`).
    pub owner: [u32; 3],
    /// The object the direct hit lands on, excepted from the area.
    pub except: u32,
    pub position: [f32; 3],
    pub direction: [f32; 3],
}

/// The most area blows held between two weapon updates.
const AREAS_MAX: usize = 8;

#[cfg(not(test))]
static AREAS: std::sync::Mutex<Vec<PendingArea>> = std::sync::Mutex::new(Vec::new());

fn with_areas<R>(f: impl FnOnce(&mut Vec<PendingArea>) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut AREAS.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        thread_local!(static LOCAL: std::cell::RefCell<Vec<PendingArea>> = const { std::cell::RefCell::new(Vec::new()) });
        LOCAL.with(|s| f(&mut s.borrow_mut()))
    }
}

/// Queues an area blow to land at the next weapon update; the oldest goes
/// when [`AREAS_MAX`] are waiting.
pub fn queue_area(area: PendingArea) {
    with_areas(|p| {
        if p.len() >= AREAS_MAX {
            p.remove(0);
        }
        p.push(area);
    });
}

/// The queued area blows, in order, emptying the queue.
pub fn take_areas() -> Vec<PendingArea> {
    with_areas(std::mem::take)
}

/// The decision for `weapon` (the object handle the step is asked about;
/// its definition is `definition`, in `format`) under the match's `model`.
pub fn decide(
    steps: &WeaponSteps,
    model: MovementModel,
    format: TagFormat,
    weapon: u32,
    definition: u32,
    strike: &MeleeIn,
    host: &mut dyn WeaponStepHost,
) -> Hook {
    let model = match steps.route(model, format) {
        Route::Halo2 => return Hook::Halo2,
        Route::Gap(model) => {
            let _ = logging::gap!(
                false,
                "{model} weapon (definition {definition:#010x}): the weapon has another game's data and the match's movement model does not enable it"
            );
            return Hook::Halo2;
        }
        Route::Registered(model) => model,
    };
    let Some(step) = steps.for_model(model) else {
        return Hook::Halo2;
    };
    match ran(step.melee(weapon, strike, host), model, definition) {
        None => Hook::Halo2,
        Some(out) => match out.clang {
            Some(effect) => Hook::Clang { effect: (effect != u32::MAX).then_some(effect) },
            None if out.blow.is_set() => Hook::Blow(out.blow),
            None => Hook::Cancel,
        },
    }
}

/// The velocity `weapon`'s step gives the striker toward its target, or
/// `None` when the weapon is not one a step runs, the step has no dash or
/// the weapon does not dash (Halo 2's lunge then runs as it is).
pub fn lunge(
    steps: &WeaponSteps,
    model: MovementModel,
    format: TagFormat,
    weapon: u32,
    definition: u32,
    strike: &LungeIn,
    host: &mut dyn WeaponStepHost,
) -> Option<[f32; 3]> {
    let Route::Registered(model) = steps.route(model, format) else { return None };
    let step = steps.for_model(model)?;
    ran(step.lunge(weapon, strike, host), model, definition).flatten()
}

/// The two datums to write over the hit's damage and response for `blow`,
/// or `None` when they already hold it (Halo 2's code then reads them as
/// they are).
pub fn swap(current: (u32, u32), blow: Blow) -> Option<(u32, u32)> {
    let want = (blow.damage, blow.response);
    (want != current).then_some(want)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weapon_steps::{BarrelNow, HeatRule, MeleeOut, NoHost, TriggerOut, TriggerTick, Unported, WeaponStep};
    use std::sync::Arc;

    const PLAYER: Blow = Blow { damage: 1, response: 2 };

    struct Fake(Result<MeleeOut, Unported>);

    impl WeaponStep for Fake {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn triggers(&self, _: u32, _: &TriggerTick, _: &mut dyn WeaponStepHost) -> Result<TriggerOut, Unported> {
            Ok(TriggerOut::default())
        }
        fn heat(&self, _: u32, _: &[BarrelNow], _: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
            Ok(HeatRule::default())
        }
        fn melee(&self, _: u32, _: &MeleeIn, _: &mut dyn WeaponStepHost) -> Result<MeleeOut, Unported> {
            self.0
        }
    }

    fn registry(answer: Result<MeleeOut, Unported>) -> WeaponSteps {
        let mut steps = WeaponSteps::default();
        steps.register(Arc::new(Fake(answer)));
        steps
    }

    fn run(steps: &WeaponSteps, model: MovementModel, format: TagFormat) -> Hook {
        decide(steps, model, format, 7, 0x2000_0001, &MeleeIn::default(), &mut NoHost)
    }

    #[test]
    fn a_queued_effect_is_taken_once_in_order() {
        let a = PendingEffect { effect: 1, position: [1.0, 2.0, 3.0], forward: [0.0, 0.0, 1.0] };
        let b = PendingEffect { effect: 2, ..a };
        queue_effect(a);
        queue_effect(b);
        assert_eq!(take_effects(), [a, b]);
        assert!(take_effects().is_empty());
    }

    #[test]
    fn a_queued_area_is_taken_once_and_the_queue_keeps_the_newest() {
        let a = PendingArea { damage: 1, owner: [0; 3], except: 9, position: [0.0; 3], direction: [0.0, 0.0, 1.0] };
        for damage in 0..(AREAS_MAX as u32 + 2) {
            queue_area(PendingArea { damage, ..a });
        }
        let taken = take_areas();
        assert_eq!(taken.len(), AREAS_MAX);
        assert_eq!(taken[0].damage, 2);
        assert!(take_areas().is_empty());
    }

    #[test]
    fn the_queue_keeps_the_newest_effects() {
        for effect in 0..(PENDING_MAX as u32 + 2) {
            queue_effect(PendingEffect { effect, position: [0.0; 3], forward: [0.0; 3] });
        }
        let taken = take_effects();
        assert_eq!(taken.len(), PENDING_MAX);
        assert_eq!(taken[0].effect, 2);
    }

    #[test]
    fn no_registered_step_is_halo_2_for_every_format() {
        let steps = WeaponSteps::default();
        for format in [TagFormat::Halo1, TagFormat::Halo2, TagFormat::Halo3] {
            assert_eq!(run(&steps, MovementModel::Halo3, format), Hook::Halo2);
        }
    }

    #[test]
    fn a_format_no_step_claims_is_halo_2() {
        let steps = registry(Ok(MeleeOut { blow: PLAYER, clang: None }));
        assert_eq!(run(&steps, MovementModel::Halo3, TagFormat::Halo2), Hook::Halo2);
    }

    /// A named gap (a test run panics on every gap, `H2_GAPS=panic`); outside
    /// tests Halo 2's melee runs.
    #[test]
    #[should_panic(expected = "the match's movement model does not enable it")]
    fn a_claimed_weapon_under_another_model_is_halo_2() {
        let steps = registry(Ok(MeleeOut { blow: PLAYER, clang: None }));
        assert_eq!(run(&steps, MovementModel::Halo2, TagFormat::Halo3), Hook::Halo2);
    }

    #[test]
    fn a_claimed_weapon_under_its_model_lands_the_steps_blow() {
        let steps = registry(Ok(MeleeOut { blow: PLAYER, clang: None }));
        assert_eq!(run(&steps, MovementModel::Halo3, TagFormat::Halo3), Hook::Blow(PLAYER));
    }

    #[test]
    fn a_clang_cancels_the_hit_and_names_its_effect() {
        let steps = registry(Ok(MeleeOut { blow: Blow::NONE, clang: Some(0x33) }));
        assert_eq!(run(&steps, MovementModel::Halo3, TagFormat::Halo3), Hook::Clang { effect: Some(0x33) });
        let none = registry(Ok(MeleeOut { blow: Blow::NONE, clang: Some(u32::MAX) }));
        assert_eq!(run(&none, MovementModel::Halo3, TagFormat::Halo3), Hook::Clang { effect: None });
    }

    #[test]
    fn a_prevented_melee_lands_nothing() {
        let steps = registry(Ok(MeleeOut { blow: Blow::NONE, clang: None }));
        assert_eq!(run(&steps, MovementModel::Halo3, TagFormat::Halo3), Hook::Cancel);
    }

    /// A named gap (`H2_GAPS=panic` in tests); outside tests Halo 2's code runs.
    #[test]
    #[should_panic(expected = "no melee data")]
    fn an_unported_step_leaves_halo_2s_code_to_run() {
        let steps = registry(Err("no melee data"));
        assert_eq!(run(&steps, MovementModel::Halo3, TagFormat::Halo3), Hook::Halo2);
    }

    struct Dasher(Option<[f32; 3]>);

    impl WeaponStep for Dasher {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn triggers(&self, _: u32, _: &TriggerTick, _: &mut dyn WeaponStepHost) -> Result<TriggerOut, Unported> {
            Ok(TriggerOut::default())
        }
        fn heat(&self, _: u32, _: &[BarrelNow], _: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
            Ok(HeatRule::default())
        }
        fn lunge(&self, _: u32, _: &LungeIn, _: &mut dyn WeaponStepHost) -> Result<Option<[f32; 3]>, Unported> {
            Ok(self.0)
        }
    }

    fn dash(steps: &WeaponSteps, model: MovementModel, format: TagFormat) -> Option<[f32; 3]> {
        lunge(steps, model, format, 7, 0x2000_0001, &LungeIn::default(), &mut NoHost)
    }

    #[test]
    fn a_claimed_weapon_under_its_model_takes_the_steps_dash() {
        let mut steps = WeaponSteps::default();
        steps.register(Arc::new(Dasher(Some([1.0, 0.0, 0.0]))));
        assert_eq!(dash(&steps, MovementModel::Halo3, TagFormat::Halo3), Some([1.0, 0.0, 0.0]));
    }

    #[test]
    fn other_weapons_and_models_and_a_step_without_a_dash_keep_halo_2s_lunge() {
        let mut steps = WeaponSteps::default();
        steps.register(Arc::new(Dasher(Some([1.0, 0.0, 0.0]))));
        assert_eq!(dash(&steps, MovementModel::Halo2, TagFormat::Halo3), None);
        assert_eq!(dash(&steps, MovementModel::Halo3, TagFormat::Halo2), None);
        assert_eq!(dash(&WeaponSteps::default(), MovementModel::Halo3, TagFormat::Halo3), None);
        // The default answer of a step with no dash rule.
        let plain = registry(Ok(MeleeOut { blow: PLAYER, clang: None }));
        assert_eq!(dash(&plain, MovementModel::Halo3, TagFormat::Halo3), None);
    }

    #[test]
    fn the_swap_writes_only_what_differs() {
        assert_eq!(swap((1, 2), PLAYER), None);
        assert_eq!(swap((9, 2), PLAYER), Some((1, 2)));
        assert_eq!(swap((1, 9), PLAYER), Some((1, 2)));
    }
}
