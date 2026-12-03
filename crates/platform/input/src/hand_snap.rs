//! Hand aim's soft snap (docs/extensions/game/vr-head-look.md, "Soft
//! snap"): near an enemy the aim the game uses eases toward it, like a
//! spring, and lets go smoothly when the hand moves away.
//!
//! The candidate is the shot assist's own target (retail picks it by the
//! weapon's autoaim angle and range); this module only decides how far the
//! written yaw and pitch lean toward it. The pull is measured from the raw
//! hand aim, never from the leaned aim, so leaning does not tighten the pull
//! (no feedback). Everything is constants here.

/// Half-angle of the cone the pull acts in, degrees.
pub const CONE_DEG: f32 = 4.0;
/// Time constant of the critically damped spring, seconds.
pub const TIME_CONSTANT: f32 = 0.08;
/// The longest step integrated at once, seconds.
const MAX_DT: f32 = 0.25;

/// The pull weight at `angle` radians off the target: 1 at the centre,
/// falling by smoothstep to 0 at the cone's edge, 0 beyond it. Continuous.
pub fn pull(angle: f32) -> f32 {
    let cone = CONE_DEG.to_radians();
    if !angle.is_finite() || angle >= cone {
        return 0.0;
    }
    let s = 1.0 - angle.max(0.0) / cone;
    s * s * (3.0 - 2.0 * s)
}

/// The angle between two facings `(yaw, pitch)`, radians.
pub fn angle_between(a: (f32, f32), b: (f32, f32)) -> f32 {
    let dir = |(y, p): (f32, f32)| [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()];
    let (u, v) = (dir(a), dir(b));
    (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0).acos()
}

/// One hand's spring: the lean (yaw, pitch) added to the hand's own aim.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SoftSnap {
    x: [f32; 2],
    v: [f32; 2],
}

impl SoftSnap {
    pub fn new() -> Self {
        Self::default()
    }

    /// The lean now, `(yaw, pitch)` radians.
    pub fn lean(&self) -> (f32, f32) {
        (self.x[0], self.x[1])
    }

    /// Forget the lean (hand aim ended).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// One tick. `raw` is the hand's own `(yaw, pitch)`, `target` the
    /// candidate's `(yaw, pitch)` from the same eye. Returns the lean to add
    /// to `raw`.
    pub fn step(&mut self, dt: f32, raw: (f32, f32), target: Option<(f32, f32)>) -> (f32, f32) {
        let dt = if dt.is_finite() { dt.clamp(0.0, MAX_DT) } else { 0.0 };
        let want = match target {
            Some(t) if raw.0.is_finite() && raw.1.is_finite() && t.0.is_finite() && t.1.is_finite() => {
                let w = pull(angle_between(raw, t));
                [crate::hand_aim::wrap(t.0 - raw.0) * w, (t.1 - raw.1) * w]
            }
            _ => [0.0; 2],
        };
        let w = 1.0 / TIME_CONSTANT;
        let k = (-w * dt).exp();
        for i in 0..2 {
            // Exact critically damped step toward the constant `want[i]`.
            let e = self.x[i] - want[i];
            let b = self.v[i] + w * e;
            self.x[i] = want[i] + (e + b * dt) * k;
            self.v[i] = (self.v[i] - w * b * dt) * k;
        }
        self.lean()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 30.0;

    #[test]
    fn the_pull_is_zero_outside_the_cone_and_one_at_the_centre() {
        let cone = CONE_DEG.to_radians();
        assert_eq!(pull(cone), 0.0);
        assert_eq!(pull(cone * 2.0), 0.0);
        assert_eq!(pull(f32::NAN), 0.0);
        assert!((pull(0.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_pull_rises_toward_the_centre_and_is_continuous_at_the_edge() {
        let cone = CONE_DEG.to_radians();
        let mut prev = 0.0;
        for i in (0..=100).rev() {
            let w = pull(cone * i as f32 / 100.0);
            assert!(w >= prev - 1e-6, "monotone toward the centre");
            assert!(w - prev < 0.05, "no jump between steps: {prev} -> {w}");
            prev = w;
        }
        assert!(pull(cone * 0.999) < 1e-3, "no step at the edge");
    }

    #[test]
    fn the_spring_settles_on_the_pull_without_overshoot() {
        let mut s = SoftSnap::new();
        let raw = (0.0, 0.0);
        let off = 1.0f32.to_radians();
        let target = Some((off, 0.0));
        let goal = off * pull(off);
        let mut prev = 0.0;
        for _ in 0..90 {
            let (y, p) = s.step(DT, raw, target);
            assert!(y >= prev - 1e-7 && y <= goal + 1e-6, "monotone, never past the goal: {y} vs {goal}");
            assert_eq!(p, 0.0);
            prev = y;
        }
        assert!((prev - goal).abs() < goal * 0.01, "settled: {prev} vs {goal}");
    }

    #[test]
    fn the_spring_is_not_a_hard_jump() {
        let mut s = SoftSnap::new();
        let first = s.step(DT, (0.0, 0.0), Some((0.5f32.to_radians(), 0.0))).0;
        assert!(first > 0.0 && first < 0.5f32.to_radians() * 0.5, "one tick covers part of the way: {first}");
    }

    #[test]
    fn the_release_is_smooth_and_never_crosses_zero() {
        let mut s = SoftSnap::new();
        let target = Some((1.0f32.to_radians(), 0.0));
        for _ in 0..60 {
            s.step(DT, (0.0, 0.0), target);
        }
        let held = s.lean().0;
        assert!(held > 0.0);
        // The hand moves out of the cone: the lean decays.
        let far = Some((20.0f32.to_radians(), 0.0));
        let mut prev = held;
        for _ in 0..90 {
            let y = s.step(DT, (0.0, 0.0), far).0;
            assert!(y <= prev + 1e-7 && y >= -1e-7, "decays, no overshoot: {prev} -> {y}");
            assert!(prev - y < held * 0.5, "no jump");
            prev = y;
        }
        assert!(prev < held * 0.01);
    }

    #[test]
    fn no_target_leaves_the_aim_alone_and_each_hand_has_its_own_spring() {
        let mut right = SoftSnap::new();
        let mut left = SoftSnap::new();
        right.step(DT, (0.0, 0.0), Some((0.02, 0.0)));
        assert_eq!(left.step(DT, (0.0, 0.0), None), (0.0, 0.0));
        assert!(right.lean().0 > 0.0);
        right.reset();
        assert_eq!(right.lean(), (0.0, 0.0));
    }
}
