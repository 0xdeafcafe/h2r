//! Hand aim's soft snap (docs/extensions/game/vr-head-look.md, "Soft
//! snap"): near an enemy the aim the game uses eases toward it, like a
//! spring, and lets go smoothly when the hand moves away.
//!
//! The candidate is the shot assist's own target (retail picks it by the
//! weapon's autoaim angle and range); this module only decides how far the
//! written yaw and pitch lean toward it. The pull is measured from the raw
//! hand aim, never from the leaned aim, so leaning does not tighten the pull
//! (no feedback). Everything is constants here.
//!
//! Inside the cone the hand's own motion is also eased (friction): the aim
//! follows the hand at [`FRICTION_GAIN`] at the centre, rising to 1 at the
//! edge, so the reticle lingers on a target the hand sweeps over. The part
//! of the hand's motion held back is a lag that relaxes with
//! [`FRICTION_RELAX`] and never exceeds the cone, so the aim never parts
//! far from the hand.

/// Half-angle of the cone the pull and the friction act in, degrees (4
/// before sticky aim).
pub const CONE_DEG: f32 = 6.0;
/// The pull's strength: the smoothstep weight is multiplied by this and held
/// at 1 (1.0 before, so the weight reached 1 only at the centre; now it
/// reaches 1 about a fifth of the way in).
pub const PULL_GAIN: f32 = 1.15;
/// How much of the hand's angular motion the aim follows at the cone's
/// centre; it rises by smoothstep to 1 at the edge.
pub const FRICTION_GAIN: f32 = 0.55;
/// Time constant with which the held-back motion (the lag) relaxes, seconds.
pub const FRICTION_RELAX: f32 = 0.3;
/// Time constant of the critically damped spring, seconds.
pub const TIME_CONSTANT: f32 = 0.08;
/// While the weapon is zoomed the cone is this many times wider and the
/// spring this many times quicker (docs/extensions/game/vr-head-look.md,
/// "Zoomed aim"): more aim assist, a soft lock.
pub const ZOOM_CONE_SCALE: f32 = 1.5;
pub const ZOOM_PULL_SCALE: f32 = 1.5;
/// The longest step integrated at once, seconds.
const MAX_DT: f32 = 0.25;

/// The smoothstep weight at `angle` radians off the target in a cone
/// `cone_scale` times `CONE_DEG`: 1 at the centre, 0 at the edge and beyond.
fn smooth(angle: f32, cone_scale: f32) -> f32 {
    let cone = CONE_DEG.to_radians() * cone_scale;
    if !angle.is_finite() || angle >= cone {
        return 0.0;
    }
    let s = 1.0 - angle.max(0.0) / cone;
    s * s * (3.0 - 2.0 * s)
}

/// The pull weight at `angle` radians off the target: `PULL_GAIN` times a
/// smoothstep that falls from 1 at the centre to 0 at the cone's edge, held
/// at 1; 0 beyond the edge. Continuous, never above 1.
pub fn pull(angle: f32) -> f32 {
    pull_in(angle, 1.0)
}

/// [`pull`] in a cone `cone_scale` times as wide.
pub fn pull_in(angle: f32, cone_scale: f32) -> f32 {
    (smooth(angle, cone_scale) * PULL_GAIN).min(1.0)
}

/// How much of the hand's motion the aim follows at `angle` radians off the
/// target: `FRICTION_GAIN` at the centre, rising by smoothstep to 1 at the
/// cone's edge and beyond. Continuous, in `[FRICTION_GAIN, 1]`.
pub fn friction_gain(angle: f32) -> f32 {
    friction_gain_in(angle, 1.0)
}

/// [`friction_gain`] in a cone `cone_scale` times as wide.
pub fn friction_gain_in(angle: f32, cone_scale: f32) -> f32 {
    1.0 - (1.0 - FRICTION_GAIN) * smooth(angle, cone_scale)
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
    /// The hand's motion the friction held back, added to the aim.
    lag: [f32; 2],
    /// The raw aim of the last tick.
    prev: Option<[f32; 2]>,
}

impl SoftSnap {
    pub fn new() -> Self {
        Self::default()
    }

    /// The lean now, `(yaw, pitch)` radians.
    pub fn lean(&self) -> (f32, f32) {
        (self.x[0] + self.lag[0], self.x[1] + self.lag[1])
    }

    /// Forget the lean (hand aim ended).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// One tick. `raw` is the hand's own `(yaw, pitch)`, `target` the
    /// candidate's `(yaw, pitch)` from the same eye. Returns the lean to add
    /// to `raw`.
    pub fn step(&mut self, dt: f32, raw: (f32, f32), target: Option<(f32, f32)>) -> (f32, f32) {
        self.step_zoomed(dt, raw, target, false)
    }

    /// [`step`](Self::step), with the zoomed cone and pull when `zoomed`.
    pub fn step_zoomed(&mut self, dt: f32, raw: (f32, f32), target: Option<(f32, f32)>, zoomed: bool) -> (f32, f32) {
        let (cone_scale, pull_scale) = if zoomed { (ZOOM_CONE_SCALE, ZOOM_PULL_SCALE) } else { (1.0, 1.0) };
        let dt = if dt.is_finite() { dt.clamp(0.0, MAX_DT) } else { 0.0 };
        let want = match target {
            Some(t) if raw.0.is_finite() && raw.1.is_finite() && t.0.is_finite() && t.1.is_finite() => {
                let w = pull_in(angle_between(raw, t), cone_scale);
                [crate::hand_aim::wrap(t.0 - raw.0) * w, (t.1 - raw.1) * w]
            }
            _ => [0.0; 2],
        };
        // Friction: while the raw aim is in the cone, the aim follows only
        // part of the hand's motion; the rest is the lag, which relaxes.
        let cur = [raw.0, raw.1];
        let finite = cur.iter().all(|v| v.is_finite());
        let gain = match target {
            Some(t) if finite && t.0.is_finite() && t.1.is_finite() => friction_gain_in(angle_between(raw, t), cone_scale),
            _ => 1.0,
        };
        let cone = CONE_DEG.to_radians() * cone_scale;
        let relax = (-dt / FRICTION_RELAX).exp();
        for i in 0..2 {
            let moved = match self.prev {
                Some(p) if finite => {
                    if i == 0 {
                        crate::hand_aim::wrap(cur[i] - p[i])
                    } else {
                        cur[i] - p[i]
                    }
                }
                _ => 0.0,
            };
            self.lag[i] = (self.lag[i] * relax - (1.0 - gain) * moved).clamp(-cone, cone);
        }
        self.prev = finite.then_some(cur);
        let w = pull_scale / TIME_CONSTANT;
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
    fn the_cone_is_six_degrees_and_the_pull_is_never_above_one() {
        assert_eq!(CONE_DEG, 6.0);
        for i in 0..=200 {
            let w = pull(CONE_DEG.to_radians() * i as f32 / 100.0);
            assert!((0.0..=1.0).contains(&w), "{w}");
        }
    }

    #[test]
    fn the_friction_gain_is_point_five_five_at_the_centre_and_one_at_the_edge() {
        let cone = CONE_DEG.to_radians();
        assert!((friction_gain(0.0) - 0.55).abs() < 1e-6);
        assert_eq!(friction_gain(cone), 1.0);
        assert_eq!(friction_gain(cone * 3.0), 1.0);
        assert_eq!(friction_gain(f32::NAN), 1.0);
        let mut prev = friction_gain(0.0);
        for i in 1..=300 {
            let g = friction_gain(cone * i as f32 / 200.0);
            assert!(g <= 1.0 && g >= 0.55 - 1e-6, "{g}");
            assert!(g >= prev - 1e-6 && g - prev < 0.02, "continuous and rising: {prev} -> {g}");
            prev = g;
        }
    }

    #[test]
    fn the_aim_follows_part_of_a_sweep_inside_the_cone_and_all_of_it_outside() {
        let target = Some((0.0, 0.0));
        let mut s = SoftSnap::new();
        s.step(DT, (-0.5f32.to_radians(), 0.0), target);
        let (a, _) = s.step(DT, (0.5f32.to_radians(), 0.0), target);
        assert!(a < -0.1f32.to_radians(), "held back: {a}");
        // Far from the target: no lag at all.
        let mut s = SoftSnap::new();
        let far = 30.0f32.to_radians();
        s.step(DT, (far, 0.0), target);
        assert_eq!(s.step(DT, (far + 0.1, 0.0), target).0, 0.0);
        // The lag relaxes once the hand rests.
        let mut s = SoftSnap::new();
        s.step(DT, (-0.5f32.to_radians(), 0.0), target);
        s.step(DT, (0.5f32.to_radians(), 0.0), target);
        let held = s.lean().0.abs();
        for _ in 0..120 {
            s.step(DT, (0.5f32.to_radians(), 0.0), None);
        }
        assert!(s.lean().0.abs() < held * 0.01);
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

    /// Zoomed, the cone is half again as wide (a target 5 degrees off is
    /// outside the plain 4 degree cone and inside the zoomed 6) and the
    /// spring quicker.
    #[test]
    fn zoomed_the_cone_is_wider_and_the_pull_quicker() {
        // Outside the plain cone (CONE_DEG), inside the zoomed one.
        let off = (CONE_DEG * (1.0 + ZOOM_CONE_SCALE) / 2.0).to_radians();
        assert_eq!(pull(off), 0.0);
        assert!(pull_in(off, ZOOM_CONE_SCALE) > 0.0);
        let lean = |zoomed: bool, angle: f32| {
            let mut s = SoftSnap::new();
            s.step_zoomed(DT, (0.0, 0.0), Some((angle, 0.0)), zoomed).0
        };
        assert_eq!(lean(false, off), 0.0);
        assert!(lean(true, off) > 0.0, "a soft lock where the plain cone has none");
        let near = 2.0f32.to_radians();
        assert!(lean(true, near) > lean(false, near), "the first tick leans further");
        // The pull stays continuous at the wider edge.
        let edge = CONE_DEG.to_radians() * ZOOM_CONE_SCALE;
        assert!(pull_in(edge * 0.999, ZOOM_CONE_SCALE) < 1e-3);
        assert_eq!(pull_in(edge, ZOOM_CONE_SCALE), 0.0);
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
