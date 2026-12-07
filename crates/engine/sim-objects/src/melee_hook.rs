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
use crate::weapon_steps::{Blow, MeleeIn, Route, WeaponStepHost, WeaponSteps, ran};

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

    #[test]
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

    #[test]
    fn an_unported_step_leaves_halo_2s_code_to_run() {
        let steps = registry(Err("no melee data"));
        assert_eq!(run(&steps, MovementModel::Halo3, TagFormat::Halo3), Hook::Halo2);
    }

    #[test]
    fn the_swap_writes_only_what_differs() {
        assert_eq!(swap((1, 2), PLAYER), None);
        assert_eq!(swap((9, 2), PLAYER), Some((1, 2)));
        assert_eq!(swap((1, 9), PLAYER), Some((1, 2)));
    }
}
