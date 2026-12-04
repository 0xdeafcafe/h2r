//! The headset's gestures: melee and reload from the hands' poses and
//! velocities, so the right controller's buttons stay free for combat
//! (docs/platform/input/input.md, "Headset controllers").
//!
//! Poses are in the recentred frame (`y` up, yaw undone), as
//! [`hands::Hand`](crate::hands::Hand) carries them. [`Gestures::step`] is
//! fed each admitted pose sample ([`crate::hand_admit`]) and says which gesture
//! just fired; the pad backend holds the matching retail button for
//! [`PULSE_TICKS`] game ticks.
//!
//! * Melee (Xbox B): either hand moves horizontally (a swing or thrust,
//!   forward or sideways) faster than [`MELEE_SPEED`] and covers
//!   [`MELEE_DISTANCE`] while it stays that fast; then [`MELEE_REFRACTORY`]
//!   passes before the next. Vertical motion does not count.
//! * Reload (Xbox X tap), either of:
//!   * the left grip pressed with the left hand within [`GRAB_DISTANCE`] of
//!     the right (grabbing the gun), on the press;
//!   * the right hand's aim pointing down past [`FLICK_DOWN_DEG`] and back
//!     above [`FLICK_UP_DEG`] below the horizon within [`FLICK_WITHIN`].

use std::time::Duration;

use crate::hands::{Hand, OK_ORIENTATION, OK_POSITION};

/// The hand's horizontal speed a swing or thrust must pass, m/s.
pub const MELEE_SPEED: f32 = 2.2;
/// The horizontal distance the hand covers while fast, m.
pub const MELEE_DISTANCE: f32 = 0.12;
/// The quiet time after a melee.
pub const MELEE_REFRACTORY: Duration = Duration::from_millis(500);
/// How near the left grip is to the right grip to grab the gun, m.
pub const GRAB_DISTANCE: f32 = 0.15;
/// The right aim's pitch below the horizon that counts as down, degrees.
pub const FLICK_DOWN_DEG: f32 = 60.0;
/// The pitch below the horizon it must come back above, degrees.
pub const FLICK_UP_DEG: f32 = 30.0;
/// The longest down-and-up of a flick.
pub const FLICK_WITHIN: Duration = Duration::from_millis(400);
/// How many game ticks the button is held for a fired gesture: the two
/// pad reads after the tick it fired on.
pub const PULSE_TICKS: u64 = 2;

/// What fired on one step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fired {
    pub melee: bool,
    pub reload: bool,
}

/// The detector's memory between samples.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gestures {
    /// Each hand's position where its current fast run began.
    run: [Option<[f32; 3]>; 2],
    last_melee: Option<Duration>,
    left_grip: bool,
    /// When the right aim crossed down, while it is down.
    flick_down: Option<Duration>,
}

impl Gestures {
    /// Forgets everything (the headset is gone).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// A new tracking origin invalidates motion episodes, but not grip
    /// levels or the melee refractory period.
    pub fn recentre(&mut self) {
        self.run = [None, None];
        self.flick_down = None;
    }

    /// One pose sample at `now`, the time since the session's tick 0 (tick
    /// time, never a clock: [`crate::hand_admit`]); `left_grip` is the left
    /// grip's pressed state.
    pub fn step(&mut self, hands: &[Hand; 2], left_grip: bool, now: Duration) -> Fired {
        self.step_masked(hands, left_grip, now, [false; 2])
    }

    /// [`step`](Self::step) with the hands in `owned` (left first) held by
    /// an interaction ([`crate::hand_command`]): an owned hand feeds no
    /// melee run, the owned right hand feeds no flick, and the owned left
    /// hand's grip fires no grab. Their history clears, so the hand
    /// rearms from neutral once it is released. The other hand keeps its
    /// gestures.
    pub fn step_masked(
        &mut self,
        hands: &[Hand; 2],
        left_grip: bool,
        now: Duration,
        owned: [bool; 2],
    ) -> Fired {
        let mut fired = Fired::default();

        let quiet = self.last_melee.is_none_or(|t| now.saturating_sub(t) >= MELEE_REFRACTORY);
        for (i, h) in hands.iter().enumerate() {
            let speed = (h.v[0] * h.v[0] + h.v[2] * h.v[2]).sqrt();
            if owned[i] || h.ok & OK_POSITION == 0 || speed < MELEE_SPEED {
                self.run[i] = None;
                continue;
            }
            let start = *self.run[i].get_or_insert(h.grip.p);
            let (dx, dz) = (h.grip.p[0] - start[0], h.grip.p[2] - start[2]);
            if (dx * dx + dz * dz).sqrt() >= MELEE_DISTANCE {
                self.run = [None, None];
                if quiet && !fired.melee {
                    fired.melee = true;
                    self.last_melee = Some(now);
                }
            }
        }

        let both = hands.iter().all(|h| h.ok & OK_POSITION != 0);
        let near = both && dist(hands[0].grip.p, hands[1].grip.p) < GRAB_DISTANCE;
        fired.reload |= left_grip && !self.left_grip && near && !owned[0];
        self.left_grip = left_grip;

        let right = &hands[1];
        if right.ok & OK_ORIENTATION != 0 && !owned[1] {
            let pitch = pitch_deg(right.aim.q);
            if pitch <= -FLICK_DOWN_DEG {
                self.flick_down.get_or_insert(now);
            } else if pitch >= -FLICK_UP_DEG {
                if let Some(t) = self.flick_down.take() {
                    fired.reload |= now.saturating_sub(t) <= FLICK_WITHIN;
                }
            }
        } else {
            self.flick_down = None;
        }
        fired
    }
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The pitch of the aim ray (-Z of the pose) above the horizon, degrees.
pub fn pitch_deg(q: [f32; 4]) -> f32 {
    let [x, y, z, w] = q;
    // The rotated -Z axis's y: -(2 (y z - w x)).
    let fwd_y = 2.0 * (w * x - y * z);
    fwd_y.clamp(-1.0, 1.0).asin().to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hands::Pose;

    const DT: f32 = 1.0 / 72.0;

    fn hand(p: [f32; 3], v: [f32; 3]) -> Hand {
        let at = Pose { q: [0.0, 0.0, 0.0, 1.0], p };
        Hand { grip: at, aim: at, v, w: [0.0; 3], ok: 3 }
    }

    /// An aim pitched `deg` above the horizon (rotation about +x).
    fn pitched(deg: f32) -> Hand {
        let half = deg.to_radians() / 2.0;
        let mut h = hand([0.3, -0.3, -0.3], [0.0; 3]);
        h.aim.q = [half.sin(), 0.0, 0.0, half.cos()];
        h
    }

    fn rest() -> [Hand; 2] {
        [hand([-0.3, -0.3, -0.3], [0.0; 3]), hand([0.3, -0.3, -0.3], [0.0; 3])]
    }

    /// The right hand moving along `dir` at `speed` for `secs`, from `t0`.
    fn sweep(g: &mut Gestures, t0: Duration, dir: [f32; 3], speed: f32, secs: f32) -> Fired {
        let mut any = Fired::default();
        let n = (secs / DT).ceil() as usize;
        for i in 0..=n {
            let t = i as f32 * DT;
            let p = [0.3 + dir[0] * speed * t, -0.3 + dir[1] * speed * t, -0.3 + dir[2] * speed * t];
            let mut hands = rest();
            hands[1] = hand(p, [dir[0] * speed, dir[1] * speed, dir[2] * speed]);
            let f = g.step(&hands, false, t0 + Duration::from_secs_f32(t));
            any.melee |= f.melee;
            any.reload |= f.reload;
        }
        any
    }

    #[test]
    fn a_thrust_forward_or_a_swing_sideways_is_melee() {
        let t0 = Duration::ZERO;
        assert!(sweep(&mut Gestures::default(), t0, [0.0, 0.0, -1.0], 3.0, 0.3).melee);
        assert!(sweep(&mut Gestures::default(), t0, [1.0, 0.0, 0.0], 3.0, 0.3).melee);
        // The left hand too.
        let mut g = Gestures::default();
        let mut hit = false;
        for i in 0..20 {
            let t = i as f32 * DT;
            let mut hands = rest();
            hands[0] = hand([-0.3, -0.3, -0.3 - 3.0 * t], [0.0, 0.0, -3.0]);
            hit |= g.step(&hands, false, t0 + Duration::from_secs_f32(t)).melee;
        }
        assert!(hit);
    }

    #[test]
    fn slow_motion_and_short_or_vertical_moves_are_not_melee() {
        let t0 = Duration::ZERO;
        assert!(!sweep(&mut Gestures::default(), t0, [0.0, 0.0, -1.0], 1.5, 1.0).melee, "slow");
        assert!(!sweep(&mut Gestures::default(), t0, [0.0, 0.0, -1.0], 3.0, 0.02).melee, "under 0.12 m");
        assert!(!sweep(&mut Gestures::default(), t0, [0.0, 1.0, 0.0], 3.0, 0.3).melee, "vertical");
    }

    #[test]
    fn an_ordinary_aiming_sweep_is_not_melee() {
        // Swinging the gun across the view at 1.2 m/s over half a metre.
        let t0 = Duration::ZERO;
        assert!(!sweep(&mut Gestures::default(), t0, [1.0, 0.0, 0.0], 1.2, 0.5).melee);
    }

    #[test]
    fn melee_waits_out_its_refractory_period() {
        let t0 = Duration::ZERO;
        let mut g = Gestures::default();
        assert!(sweep(&mut g, t0, [0.0, 0.0, -1.0], 3.0, 0.3).melee);
        assert!(!sweep(&mut g, t0 + Duration::from_millis(200), [0.0, 0.0, -1.0], 3.0, 0.2).melee, "within 0.5 s");
        assert!(sweep(&mut g, t0 + Duration::from_millis(900), [0.0, 0.0, -1.0], 3.0, 0.3).melee, "after it");
    }

    #[test]
    fn pressing_the_left_grip_at_the_gun_reloads_once() {
        let t0 = Duration::ZERO;
        let mut g = Gestures::default();
        let near = [hand([0.25, -0.3, -0.3], [0.0; 3]), hand([0.3, -0.3, -0.3], [0.0; 3])];
        assert!(!g.step(&near, false, t0).reload, "near without the grip");
        assert!(g.step(&near, true, t0 + Duration::from_millis(14)).reload, "the press");
        assert!(!g.step(&near, true, t0 + Duration::from_millis(28)).reload, "held: once");
        // Grip pressed far from the gun: nothing.
        let mut g = Gestures::default();
        assert!(!g.step(&rest(), true, t0).reload);
        assert!(!g.step(&near, true, t0 + Duration::from_millis(14)).reload,
                "moving a held grip to the gun is not a press");
        assert!(!g.step(&near, false, t0 + Duration::from_millis(28)).reload);
        assert!(g.step(&near, true, t0 + Duration::from_millis(42)).reload,
                "releasing and pressing at the gun rearms it");
    }

    fn flick(g: &mut Gestures, t0: Duration, down_ms: u64, back_ms: u64) -> bool {
        let mut hit = false;
        for (ms, deg) in [(0, 0.0), (down_ms, -70.0), (back_ms, 0.0)] {
            let mut hands = rest();
            hands[1] = pitched(deg);
            hit |= g.step(&hands, false, t0 + Duration::from_millis(ms)).reload;
        }
        hit
    }

    #[test]
    fn a_quick_flick_down_and_up_reloads_a_slow_one_does_not() {
        let t0 = Duration::ZERO;
        assert!(flick(&mut Gestures::default(), t0, 100, 300));
        assert!(!flick(&mut Gestures::default(), t0, 100, 700), "back after 0.6 s");
        // Aiming down to 45 degrees and up is ordinary.
        let mut g = Gestures::default();
        let mut hit = false;
        for (ms, deg) in [(0, 0.0), (100, -45.0), (200, 0.0)] {
            let mut hands = rest();
            hands[1] = pitched(deg);
            hit |= g.step(&hands, false, t0 + Duration::from_millis(ms)).reload;
        }
        assert!(!hit);
    }

    #[test]
    fn pitch_reads_the_aim_ray() {
        assert!(pitch_deg([0.0, 0.0, 0.0, 1.0]).abs() < 1e-3);
        assert!((pitch_deg(pitched(-70.0).aim.q) + 70.0).abs() < 0.01);
        assert!((pitch_deg(pitched(40.0).aim.q) - 40.0).abs() < 0.01);
    }
}
