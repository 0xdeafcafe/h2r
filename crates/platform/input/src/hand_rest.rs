//! Hands at rest (docs/extensions/game/vr-head-look.md, "Hands at rest"): the
//! owner lets a controller hang or sit in a lap, and hand aim would throw the
//! gun and the shot about with it. A hand is **at rest** once it has been
//! still, below the waist and not raised to aim, for `rest.dwell_s`; while it
//! is, hand aim lets go (the gun is held in retail's own lowered pose and the
//! head aims the reticle), and the hand leaves rest the moment it moves to
//! aim: it rises above the waist line, turns fast, or moves fast.
//!
//! Poses are OpenXR LOCAL (y up, metres); the waist line is `rest.waist_below_head_m`
//! under the head. The numbers are `frame_types::vr_tuning::Rest`.

use frame_types::vr_tuning::{self, Rest};

/// What one tick reads of the hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Seconds since the last sample.
    pub dt: f32,
    /// The grip's position and the head's, LOCAL.
    pub grip: [f32; 3],
    pub head: [f32; 3],
    /// The grip's linear velocity (m/s) and angular velocity (rad/s).
    pub v: [f32; 3],
    pub w: [f32; 3],
}

fn len(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

/// The blend weight after `dt` seconds: toward 1 while `resting`, toward 0
/// otherwise, over `blend_s` for the whole range.
pub fn blend_step(blend: f32, resting: bool, dt: f32, blend_s: f32) -> f32 {
    let step = if blend_s > 0.0 { dt / blend_s } else { 1.0 };
    (blend + if resting { step } else { -step }).clamp(0.0, 1.0)
}

/// The rest state machine for one hand.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HandRest {
    /// Seconds the hand has been still, low and not raised, short of rest.
    quiet: f32,
    resting: bool,
}

impl HandRest {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the hand is at rest now.
    pub fn at_rest(&self) -> bool {
        self.resting
    }

    /// The hand is gone (not tracked, a gate shut): not at rest.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// One tick: whether the hand is at rest after it.
    pub fn step(&mut self, s: &Sample) -> bool {
        self.step_with(s, &vr_tuning::get().rest)
    }

    /// [`step`](Self::step) over explicit numbers.
    pub fn step_with(&mut self, s: &Sample, t: &Rest) -> bool {
        let finite = s.dt.is_finite() && s.grip.iter().chain(&s.head).chain(&s.v).chain(&s.w).all(|v| v.is_finite());
        if !finite {
            self.reset();
            return false;
        }
        let waist = s.head[1] - t.waist_below_head_m;
        let low = s.grip[1] <= waist;
        let raised = s.grip[1] > waist + t.raise_above_waist_m;
        let speed = len(s.v);
        let turn = len(s.w).to_degrees();
        if self.resting {
            // Leaves at once: no dwell the other way.
            if raised || turn > t.raise_dps || speed > t.leave_mps {
                self.reset();
            }
            return self.resting;
        }
        let still = speed < t.still_mps && turn < t.still_dps;
        if still && low && !raised {
            self.quiet += s.dt.max(0.0);
            if self.quiet >= t.dwell_s {
                self.resting = true;
            }
        } else {
            self.quiet = 0.0;
        }
        self.resting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TUNING: Rest = Rest {
        dwell_s: 0.5,
        still_mps: 0.08,
        still_dps: 12.0,
        raise_dps: 40.0,
        raise_above_waist_m: 0.10,
        waist_below_head_m: 0.60,
        leave_mps: 0.2,
        blend_s: 0.15,
    };

    /// Head at 1.6 m: the waist line is 1.0 m.
    fn sample(grip_y: f32, speed: f32, turn_dps: f32) -> Sample {
        Sample { dt: 0.125, grip: [0.2, grip_y, -0.1], head: [0.0, 1.6, 0.0], v: [speed, 0.0, 0.0], w: [0.0, turn_dps.to_radians(), 0.0] }
    }

    fn run(r: &mut HandRest, s: Sample, ticks: usize) -> bool {
        (0..ticks).fold(false, |_, _| r.step_with(&s, &TUNING))
    }

    #[test]
    fn a_still_low_hand_rests_after_the_dwell_and_not_before() {
        let mut r = HandRest::new();
        assert!(!run(&mut r, sample(0.8, 0.0, 0.0), 3), "0.375 s is short of 0.5");
        assert!(run(&mut r, sample(0.8, 0.0, 0.0), 1), "0.5 s");
        assert!(r.at_rest());
    }

    #[test]
    fn a_hand_that_moves_or_rises_during_the_dwell_starts_it_again() {
        let mut r = HandRest::new();
        run(&mut r, sample(0.8, 0.0, 0.0), 3);
        assert!(!run(&mut r, sample(0.8, 0.15, 0.0), 1), "moving is not still");
        assert!(!run(&mut r, sample(0.8, 0.0, 0.0), 3), "the dwell counts again from zero");
        run(&mut r, sample(0.8, 0.0, 0.0), 1);
        assert!(r.at_rest());
        let mut r = HandRest::new();
        assert!(!run(&mut r, sample(1.3, 0.0, 0.0), 20), "a hand above the waist is aiming, however still");
        assert!(!run(&mut r, sample(1.05, 0.0, 0.0), 20), "above the waist line, short of the margin: not low, so not rest");
        assert!(!run(&mut r, sample(0.8, 0.0, 30.0), 20), "turning is not still");
    }

    #[test]
    fn rest_ends_as_soon_as_the_hand_moves_to_aim() {
        for (name, s) in [
            ("raised", sample(1.2, 0.0, 0.0)),
            ("turned", sample(0.8, 0.0, 60.0)),
            ("swung", sample(0.8, 0.5, 0.0)),
        ] {
            let mut r = HandRest::new();
            assert!(run(&mut r, sample(0.8, 0.0, 0.0), 5));
            assert!(!r.step_with(&s, &TUNING), "{name}: one tick is enough");
            assert!(!r.at_rest(), "{name}");
            assert!(!run(&mut r, sample(0.8, 0.0, 0.0), 3), "{name}: rest needs the dwell again");
        }
    }

    #[test]
    fn the_blend_takes_the_tuned_time_each_way_and_holds_at_its_ends() {
        let mut b = 0.0;
        for _ in 0..4 {
            b = blend_step(b, true, 0.0375, 0.15);
        }
        assert!((b - 1.0).abs() < 1e-5, "{b}");
        assert_eq!(blend_step(b, true, 0.1, 0.15), 1.0);
        let half = blend_step(1.0, false, 0.075, 0.15);
        assert!((half - 0.5).abs() < 1e-5);
        assert_eq!(blend_step(0.0, false, 0.1, 0.15), 0.0);
        assert_eq!(blend_step(0.0, true, 0.1, 0.0), 1.0, "no time is at once");
    }

    #[test]
    fn a_tremor_inside_rest_does_not_end_it() {
        let mut r = HandRest::new();
        assert!(run(&mut r, sample(0.8, 0.0, 0.0), 5));
        assert!(r.step_with(&sample(0.8, 0.15, 20.0), &TUNING), "above still, under leave and raise");
    }

    #[test]
    fn a_pose_that_is_not_a_number_is_no_rest() {
        let mut r = HandRest::new();
        assert!(run(&mut r, sample(0.8, 0.0, 0.0), 5));
        assert!(!r.step_with(&sample(f32::NAN, 0.0, 0.0), &TUNING));
        assert!(!r.at_rest());
    }
}
