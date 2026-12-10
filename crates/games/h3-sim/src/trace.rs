//! What the Halo 3 movement step saw and chose on its last tick, per biped,
//! for `probe.move`'s `store.h3` (docs/extensions/agent/agent-api.md,
//! "probe"). It is read out only: it is not saved, not hashed, and nothing
//! reads it back.

use sim_objects::steps::Motion;

use crate::ground::{self, Numbers};
use crate::state::Mode;
use crate::Step;

/// The branch the step took on its last tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Branch {
    /// No tick yet.
    #[default]
    None,
    /// The ground mode ran.
    Ground,
    /// The airborne mode ran.
    Airborne,
    /// The step answered unported: Halo 2's movement ran the tick.
    Unported,
}

/// One biped's last tick of the step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepTrace {
    pub branch: Branch,
    /// Why the step was unported (empty otherwise).
    pub reason: &'static str,
    /// The root motion sampled for the tick, per animation frame
    /// (forward, left, up).
    pub root_motion: [f32; 3],
    /// The unit's throttle (forward, left, up) the step read.
    pub throttle: [f32; 3],
    /// The animation's wanted motion per second (the root motion times 30
    /// times the speed scale).
    pub animation_velocity: [f32; 3],
    /// The speed scale the step chose.
    pub speed_scale: f32,
    /// The velocity the ground solve wanted, when the ground mode ran on
    /// ground it ports.
    pub desired_velocity: Option<[f32; 3]>,
    /// The velocity read and the one left.
    pub velocity_before: [f32; 3],
    pub velocity_after: [f32; 3],
    /// Whether the step held a ground normal when it finished.
    pub ground_normal: Option<[f32; 3]>,
}

/// The trace of a tick: `before` the motion the step read, `after` what it
/// left (`before` again when it did not run), the step's `answer`, the
/// object's `mode` after it and the `bipd` numbers.
pub fn of(before: &Motion, after: &Motion, answer: Option<Step>, mode: Option<Mode>, n: &Numbers) -> StepTrace {
    let (branch, reason) = match answer {
        Some(Step::Ran) => (if mode == Some(Mode::Airborne) { Branch::Airborne } else { Branch::Ground }, ""),
        Some(Step::Unported(why)) => (Branch::Unported, why),
        None => (Branch::Unported, "the store holds no state for the biped"),
    };
    let desired_velocity = match (branch, after.ground_normal) {
        (Branch::Ground, Some(normal)) => ground::desired(n, before, normal),
        _ => None,
    };
    StepTrace {
        branch,
        reason,
        root_motion: before.root_motion,
        throttle: before.throttle,
        animation_velocity: ground::animation_velocity(before),
        speed_scale: ground::speed_scale(before),
        desired_velocity,
        velocity_before: before.velocity,
        velocity_after: after.velocity,
        ground_normal: after.ground_normal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers() -> Numbers {
        Numbers {
            crouch_transition_velocity: 5.0,
            downhill_velocity_scale: 1.5,
            uphill_velocity_scale: 0.5,
            downhill_falloff: -0.707,
            uphill_falloff: 0.707,
            uphill_cutoff: 0.766,
            adhesion_scale: 0.0,
        }
    }

    fn walking() -> Motion {
        Motion { player: true, forward: [0.0, 1.0, 0.0], root_motion: [0.075, 0.0, 0.0], throttle: [1.0, 0.0, 0.0], ..Motion::default() }
    }

    #[test]
    fn a_ground_step_traces_the_velocity_it_wanted_and_the_speed_it_chose() {
        let before = walking();
        let after = Motion { ground_normal: Some([0.0, 0.0, 1.0]), ..before };
        let t = of(&before, &after, Some(Step::Ran), Some(Mode::Ground), &numbers());
        assert_eq!(t.branch, Branch::Ground);
        assert_eq!(t.root_motion, [0.075, 0.0, 0.0]);
        assert_eq!(t.throttle, [1.0, 0.0, 0.0]);
        // Default motion: full speed 1, no stun: a scale of 1 (the retail
        // multiplier 1 less one adds nothing).
        assert!((t.speed_scale - 1.0).abs() < 1e-6, "{}", t.speed_scale);
        let want = t.desired_velocity.expect("flat ground is ported");
        assert!((want[1] - 2.25).abs() < 1e-4 && want[0].abs() < 1e-6, "{want:?}");
    }

    #[test]
    fn an_unported_step_traces_its_reason_and_wants_nothing() {
        let m = walking();
        let t = of(&m, &m, Some(Step::Unported("why not")), Some(Mode::Ground), &numbers());
        assert_eq!((t.branch, t.reason, t.desired_velocity), (Branch::Unported, "why not", None));
        let t = of(&m, &m, None, None, &numbers());
        assert_eq!(t.branch, Branch::Unported);
    }

    #[test]
    fn an_airborne_step_names_its_branch() {
        let m = walking();
        let t = of(&m, &m, Some(Step::Ran), Some(Mode::Airborne), &numbers());
        assert_eq!((t.branch, t.desired_velocity), (Branch::Airborne, None));
    }
}
