//! The headset's hands: both controllers' grip and aim poses, latched from
//! the immersive pose post (docs/extensions/game/vr-head-look.md, "Hands and
//! pad"; design `hand-aim-design.md` section 5).
//!
//! One process-wide slot, the newest sample and the instant it arrived. A
//! producer ([`set`]: the pose server, `vr.hands.set`) writes it; a reader
//! takes the sample as posted ([`current`]) or carried forward to a later
//! instant by its linear and angular velocity ([`at`], at most
//! [`MAX_EXTRAPOLATION`]). A producer silent for [`HELD_FOR`] has gone:
//! the hands read `None`, so nothing aims from a hand that is not there.
//!
//! Poses are in the recentred frame (the same `unorigin` the head takes,
//! `head_pose_server::recentred_hands`); the producer applies it before [`set`].
//! Quaternions are `[x, y, z, w]`, positions metres, `hands[0]` left.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration};
use timeline::host_clock::Instant;

/// How long the newest sample counts as live; the same window as the
/// head's (`head_pose_server::HELD_FOR`).
pub const HELD_FOR: Duration = Duration::from_secs(1);

/// The most a sample is carried forward: a longer age is a stall, and a
/// hand cannot be guessed that far.
pub const MAX_EXTRAPOLATION: Duration = Duration::from_millis(50);

/// `ok` bit 0: the position is valid.
pub const OK_POSITION: u8 = 1;
/// `ok` bit 1: the orientation is valid.
pub const OK_ORIENTATION: u8 = 2;

/// A rigid pose: orientation `q` and position `p`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub q: [f32; 4],
    pub p: [f32; 3],
}

/// One hand: grip and aim poses, the grip's linear velocity `v` (m/s) and
/// angular velocity `w` (rad/s) in the pose's frame, and the `ok` bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hand {
    pub grip: Pose,
    pub aim: Pose,
    #[serde(default)]
    pub v: [f32; 3],
    #[serde(default)]
    pub w: [f32; 3],
    #[serde(default)]
    pub ok: u8,
}

impl Pose {
    fn valid(&self) -> bool {
        self.q.iter().all(|v| v.is_finite())
            && self.q.iter().map(|v| v * v).sum::<f32>() > 1e-6
            && self.p.iter().all(|v| v.is_finite())
    }
}

impl Hand {
    /// A hand that is not tracked: `ok` 0 at the identity, no motion.
    pub fn untracked() -> Self {
        let still = Pose { q: [0.0, 0.0, 0.0, 1.0], p: [0.0; 3] };
        Self { grip: still, aim: still, ..Self::default() }
    }

    /// Whether every number is usable: finite, quaternions non-zero.
    pub fn valid(&self) -> bool {
        self.grip.valid()
            && self.aim.valid()
            && self.v.iter().all(|v| v.is_finite())
            && self.w.iter().all(|v| v.is_finite())
    }

    /// The hand `dt` seconds on: grip and aim positions move by `v dt`
    /// when the position is valid; their orientations turn by the angular
    /// velocity (`w` is in the pose's frame, so the turn multiplies on the
    /// left: `exp(w dt / 2) * q`) when the orientation is valid.
    pub fn extrapolated(&self, dt: f32) -> Hand {
        let mut out = *self;
        if self.ok & OK_POSITION != 0 {
            for pose in [&mut out.grip, &mut out.aim] {
                for i in 0..3 {
                    pose.p[i] += self.v[i] * dt;
                }
            }
        }
        if self.ok & OK_ORIENTATION != 0 {
            let turn = turn(self.w, dt);
            out.grip.q = quat_mul(turn, self.grip.q);
            out.aim.q = quat_mul(turn, self.aim.q);
        }
        out
    }
}

/// `exp(w dt / 2)`: the unit quaternion turning by `|w| dt` about `w`.
fn turn(w: [f32; 3], dt: f32) -> [f32; 4] {
    let speed = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    if speed * dt <= 1e-9 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let half = speed * dt * 0.5;
    let s = half.sin() / speed;
    [w[0] * s, w[1] * s, w[2] * s, half.cos()]
}

/// `a * b` for `[x, y, z, w]` quaternions, normalised.
fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    let q = [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ];
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if n <= 1e-9 { q } else { q.map(|v| v / n) }
}

/// The latched sample and when it arrived.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Latched {
    pub hands: [Hand; 2],
    pub at: Instant,
}

static SLOT: Mutex<Option<Latched>> = Mutex::new(None);

fn slot() -> std::sync::MutexGuard<'static, Option<Latched>> {
    SLOT.lock().unwrap_or_else(|e| e.into_inner())
}

/// A hand posted with `ok` 0 (no valid position or orientation) is
/// untracked whatever numbers it carries, so a tracked hand and an absent
/// one encode in one sample; a hand claiming a valid part keeps its numbers
/// and [`Hand::valid`] judges them.
pub fn untracked_if_absent(hand: Hand) -> Hand {
    if hand.ok & (OK_POSITION | OK_ORIENTATION) == 0 { Hand::untracked() } else { hand }
}

/// Latches `hands` as arriving now. Hands with an unusable number are
/// refused (`false`) and leave the slot as it was.
pub fn set(hands: [Hand; 2]) -> bool {
    set_at(hands, Instant::now())
}

/// [`set`] with the arrival instant given (tests, replays).
pub fn set_at(hands: [Hand; 2], at: Instant) -> bool {
    if !hands.iter().all(Hand::valid) {
        return false;
    }
    *slot() = Some(Latched { hands, at });
    true
}

/// The latched sample as posted, with its arrival; `None` before any, or
/// once the producer has been silent for [`HELD_FOR`].
pub fn latched(now: Instant) -> Option<Latched> {
    (*slot()).filter(|l| now.saturating_duration_since(l.at) <= HELD_FOR)
}

/// The newest hands as posted; `None` when silent.
pub fn current() -> Option<[Hand; 2]> {
    latched(Instant::now()).map(|l| l.hands)
}

/// The newest hands carried forward to `now` by their velocities, the age
/// capped at [`MAX_EXTRAPOLATION`]; `None` when silent.
pub fn at(now: Instant) -> Option<[Hand; 2]> {
    let l = latched(now)?;
    let dt = now.saturating_duration_since(l.at).min(MAX_EXTRAPOLATION).as_secs_f32();
    Some(l.hands.map(|h| h.extrapolated(dt)))
}

/// How old the newest sample is at `now`; `None` before any sample.
pub fn age(now: Instant) -> Option<Duration> {
    (*slot()).map(|l| now.saturating_duration_since(l.at))
}

/// Forgets the hands (the producer is gone).
pub fn clear() {
    *slot() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slot is process-wide; the tests take turns.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn hand(v: [f32; 3], w: [f32; 3]) -> Hand {
        let pose = Pose { q: [0.0, 0.0, 0.0, 1.0], p: [1.0, 1.0, -1.0] };
        Hand { grip: pose, aim: pose, v, w, ok: 3 }
    }

    #[test]
    fn extrapolation_moves_by_velocity_and_turns_by_angular_velocity() {
        let h = hand([1.0, 0.0, 0.0], [0.0, std::f32::consts::PI, 0.0]).extrapolated(0.5);
        assert!((h.grip.p[0] - 1.5).abs() < 1e-6 && (h.aim.p[0] - 1.5).abs() < 1e-6);
        // Half a turn per second about +Y for half a second: a quarter turn.
        let (s, c) = (std::f32::consts::FRAC_PI_4.sin(), std::f32::consts::FRAC_PI_4.cos());
        assert!((h.grip.q[1] - s).abs() < 1e-5 && (h.grip.q[3] - c).abs() < 1e-5, "{:?}", h.grip.q);
    }

    #[test]
    fn invalid_ok_bits_hold_that_part_still() {
        let mut h = hand([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        h.ok = OK_ORIENTATION;
        let out = h.extrapolated(1.0);
        assert_eq!(out.grip.p, h.grip.p, "position invalid: not moved");
        assert_ne!(out.grip.q, h.grip.q);
        h.ok = OK_POSITION;
        let out = h.extrapolated(1.0);
        assert_eq!(out.grip.q, h.grip.q, "orientation invalid: not turned");
        assert_ne!(out.grip.p, h.grip.p);
    }

    #[test]
    fn at_caps_the_age_and_current_goes_silent_after_held_for() {
        let _g = lock();
        clear();
        let t0 = Instant::now();
        assert!(at(t0).is_none(), "nothing before a sample");
        assert!(set_at([hand([1.0, 0.0, 0.0], [0.0; 3]); 2], t0));
        let near = at(t0 + Duration::from_millis(20)).unwrap();
        assert!((near[0].grip.p[0] - 1.02).abs() < 1e-5);
        let capped = at(t0 + Duration::from_millis(400)).unwrap();
        assert!((capped[1].grip.p[0] - 1.05).abs() < 1e-5, "capped at 50 ms");
        assert!(at(t0 + HELD_FOR + Duration::from_millis(1)).is_none(), "silent past 1 s");
        assert_eq!(latched(t0).unwrap().hands[0], hand([1.0, 0.0, 0.0], [0.0; 3]));
        clear();
        assert!(current().is_none());
    }

    #[test]
    fn an_absent_hand_encodes_beside_a_tracked_one() {
        let _g = lock();
        clear();
        let good = hand([0.0; 3], [0.0; 3]);
        let absent = Hand { ok: 0, ..Hand::default() };
        assert!(!absent.valid(), "zero quaternions as posted");
        assert!(set([untracked_if_absent(absent), good]));
        assert_eq!(current().unwrap()[0], Hand::untracked());
        let mut claims = absent;
        claims.ok = OK_POSITION;
        assert_eq!(untracked_if_absent(claims), claims, "a claimed part is judged, not replaced");
        clear();
    }

    #[test]
    fn unusable_hands_are_refused_and_keep_the_old_sample() {
        let _g = lock();
        clear();
        let good = hand([0.0; 3], [0.0; 3]);
        assert!(set([good, good]));
        let mut zero = good;
        zero.aim.q = [0.0; 4];
        let mut nan = good;
        nan.v[1] = f32::NAN;
        assert!(!set([good, zero]));
        assert!(!set([nan, good]));
        assert_eq!(current(), Some([good, good]));
        clear();
    }
}
