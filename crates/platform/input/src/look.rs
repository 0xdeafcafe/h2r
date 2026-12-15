//! Relative look motion (mouse counts, trackpad travel), held until the
//! guest has read a state carrying it, then turned into look one of two
//! ways. See `docs/platform/input/input.md`, "Keyboard and mouse".
//!
//! * **Direct** (mouse look, when a consumer is installed: [`direct`]):
//!   counts become a turn in radians ([`direct_turn`]), which rides with
//!   the pad read (`InputManager::take_look`) and is added to the player's
//!   facing by the game's look sink (`game_core::mouse_look`). No
//!   deadzone, curve, turn-rate ceiling or acceleration.
//! * **Stick** (the Steam Controller's right trackpad, and mouse look with
//!   no consumer): a deflection proportional to the motion's speed over
//!   the guest's read interval, `delta * k * (1/60 s) / interval`, the
//!   interval counted as at least [`LOOK_FRAME`]. Halo treats the stick
//!   as a turn rate.
//!
//! Motion left unread for over [`STALE_MOTION`] is dropped rather than
//! delivered late as a flick.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use timeline::host_clock::Instant;

/// The read interval at which `delta * k` is the deflection.
pub const LOOK_FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// Motion older than this, with no guest read in between, is dropped.
pub const STALE_MOTION: Duration = Duration::from_secs(1);

/// A direct look turn: radians, `[right, up]` (+x turns right, +y looks
/// up), as the pad read carries it. `[0.0, 0.0]` is no turn.
pub type Turn = [f32; 2];

/// The turn rate, in degrees a second, that a full stick deflection
/// stands for when mouse sensitivity (stick deflection per count per
/// [`LOOK_FRAME`]) becomes an angle per count: at sensitivity `s` a count
/// turns `s * STICK_RATE_DEG / 60` degrees (0.12 at the default 0.04).
pub const STICK_RATE_DEG: f64 = 180.0;

/// Radians a mouse count turns at `sensitivity`, both axes alike.
/// Nonsense or a negative sensitivity turns nothing.
pub fn radians_per_count(sensitivity: f64) -> f64 {
    if !(sensitivity.is_finite() && sensitivity > 0.0) {
        return 0.0;
    }
    (sensitivity * STICK_RATE_DEG / 60.0).to_radians()
}

/// Mouse counts `delta` (screen space, +y down) as a direct turn: a fixed
/// angle per count ([`radians_per_count`]), whatever the speed. Mouse up
/// looks up unless `invert_y`. The turn is divided by the zoom
/// `magnification` (1 unzoomed; below 1 or nonsense counts as 1), so a
/// count moves a scoped view as far on screen as an unzoomed one.
pub fn direct_turn(delta: (f64, f64), sensitivity: f64, invert_y: bool, magnification: f32) -> Turn {
    let (dx, dy) = delta;
    // No motion is the zero turn exactly (not -0.0), so a log records none.
    if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
        return [0.0; 2];
    }
    let zoom = f64::from(magnification);
    let zoom = if zoom.is_finite() && zoom >= 1.0 { zoom } else { 1.0 };
    let k = radians_per_count(sensitivity) / zoom;
    let up = if invert_y { dy } else { -dy };
    [(dx * k) as f32, (up * k) as f32]
}

/// A game look sink is installed: mouse look goes direct
/// (`game_core::mouse_look::install_sink`).
static DIRECT: AtomicBool = AtomicBool::new(false);

/// Says whether a look sink takes direct turns from the pad reads.
pub fn set_direct(on: bool) {
    DIRECT.store(on, Ordering::Relaxed);
}

/// Whether mouse look goes direct (a look sink is installed); else it
/// stays on the right stick.
pub fn direct() -> bool {
    DIRECT.load(Ordering::Relaxed)
}

/// `turn` as the bits a pad read, a log and a tape carry.
pub fn turn_bits(turn: Turn) -> [u32; 2] {
    turn.map(f32::to_bits)
}

/// The turn `bits` carries.
pub fn turn_from_bits(bits: [u32; 2]) -> Turn {
    bits.map(f32::from_bits)
}

/// Motion the guest has not read yet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LookMotion {
    /// Unread motion, screen space (+y down).
    delta: (f64, f64),
    /// The part of `delta` in the newest reported state.
    sampled: (f64, f64),
    /// When the current read interval began: the last guest read, or the
    /// first motion after none was pending.
    since: Option<Instant>,
}

impl LookMotion {
    /// Adds motion at `now` (screen space, +y down). Non-finite motion is
    /// ignored; motion after a stale interval starts a new one.
    pub fn add(&mut self, now: Instant, dx: f64, dy: f64) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        if self
            .since
            .is_none_or(|t| now.saturating_duration_since(t) > STALE_MOTION)
        {
            self.clear();
            self.since = Some(now);
        }
        self.delta.0 += dx;
        self.delta.1 += dy;
    }

    /// The deflection for the state about to be reported: unread motion
    /// times `k` (deflection per unit per [`LOOK_FRAME`]) over the read
    /// interval, +y up (motion up looks up) unless `invert_y`. Unclamped:
    /// the caller scales the stick back to the unit circle, keeping a fast
    /// flick's direction. Remembers what it reported for [`read`](Self::read).
    pub fn stick(&mut self, now: Instant, k: f64, invert_y: bool) -> (f64, f64) {
        self.sampled = self.delta;
        if self.delta == (0.0, 0.0) {
            return (0.0, 0.0);
        }
        let sign = if invert_y { 1.0 } else { -1.0 };
        let interval = self
            .since
            .map_or(LOOK_FRAME, |t| now.saturating_duration_since(t))
            .max(LOOK_FRAME);
        let k = k * LOOK_FRAME.as_secs_f64() / interval.as_secs_f64();
        (self.delta.0 * k, sign * self.delta.1 * k)
    }

    /// The unread motion, in counts, for the state about to be reported
    /// as a direct turn. Like [`stick`](Self::stick), it remembers what it
    /// reported for [`read`](Self::read).
    pub fn sample(&mut self) -> (f64, f64) {
        self.sampled = self.delta;
        self.delta
    }

    /// The guest read the newest state: spend the motion it carried and
    /// start the next read interval.
    pub fn read(&mut self, now: Instant) {
        self.delta.0 -= self.sampled.0;
        self.delta.1 -= self.sampled.1;
        self.sampled = (0.0, 0.0);
        self.since = Some(now);
    }

    /// Drops everything pending.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Unread motion.
    pub fn pending(&self) -> (f64, f64) {
        self.delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_until_read_then_spent() {
        let t0 = Instant::now();
        let mut m = LookMotion::default();
        m.add(t0, 5.0, -10.0);
        assert_eq!(m.stick(t0, 0.04, false), (5.0 * 0.04, 10.0 * 0.04));
        assert_eq!(m.stick(t0, 0.04, false), (5.0 * 0.04, 10.0 * 0.04));
        m.read(t0);
        assert_eq!(m.stick(t0, 0.04, false), (0.0, 0.0));
        assert_eq!(m.pending(), (0.0, 0.0));
    }

    #[test]
    fn a_longer_read_interval_lowers_the_rate() {
        let t0 = Instant::now();
        let mut m = LookMotion::default();
        m.read(t0);
        m.add(t0, 6.0, 0.0);
        let at = t0 + LOOK_FRAME * 2;
        let (x, _) = m.stick(at, 0.1, false);
        assert!((x - 0.3).abs() < 1e-9, "{x}");
        let (_, y) = {
            let mut i = LookMotion::default();
            i.add(t0, 0.0, 1.0);
            i.stick(t0, 1.0, true)
        };
        assert_eq!(y, 1.0, "inverted: down looks down");
    }

    #[test]
    fn a_direct_turn_is_a_fixed_angle_per_count() {
        // The default 0.04: 0.04 * 180 / 60 = 0.12 degrees a count.
        let per = radians_per_count(0.04).to_degrees();
        assert!((per - 0.12).abs() < 1e-12, "{per}");
        let [x, y] = direct_turn((10.0, 0.0), 0.04, false, 1.0);
        assert!((f64::from(x).to_degrees() - 1.2).abs() < 1e-5, "{x}");
        assert_eq!(y, 0.0);
        // No deadzone: a single count turns.
        assert!(direct_turn((1.0, 0.0), 0.04, false, 1.0)[0] > 0.0);
        // No curve, ceiling or acceleration: 1000 counts turn 1000 times
        // what one does, however fast they came.
        let one = f64::from(direct_turn((1.0, 0.0), 0.04, false, 1.0)[0]);
        let many = f64::from(direct_turn((1000.0, 0.0), 0.04, false, 1.0)[0]);
        assert!((many / one - 1000.0).abs() < 1e-3, "{}", many / one);
        // Sensitivity scales it.
        let double = f64::from(direct_turn((1.0, 0.0), 0.08, false, 1.0)[0]);
        assert!((double / one - 2.0).abs() < 1e-6);
    }

    #[test]
    fn a_direct_turn_keeps_direction_inversion_and_zoom() {
        // Right and up (screen +y is down).
        let [x, y] = direct_turn((3.0, -4.0), 0.04, false, 1.0);
        assert!(x > 0.0 && y > 0.0);
        assert!((f64::from(y) / f64::from(x) - 4.0 / 3.0).abs() < 1e-6);
        let [_, y] = direct_turn((0.0, -4.0), 0.04, true, 1.0);
        assert!(y < 0.0, "inverted: mouse up looks down");
        let [unzoomed, _] = direct_turn((8.0, 0.0), 0.04, false, 1.0);
        let [zoomed, _] = direct_turn((8.0, 0.0), 0.04, false, 2.0);
        assert!((zoomed * 2.0 - unzoomed).abs() < 1e-7, "a 2x zoom halves the turn");
        assert_eq!(direct_turn((8.0, 0.0), 0.04, false, f32::NAN), direct_turn((8.0, 0.0), 0.04, false, 1.0));
        assert_eq!(direct_turn((8.0, 0.0), 0.04, false, 0.5), direct_turn((8.0, 0.0), 0.04, false, 1.0));
        assert_eq!(direct_turn((f64::NAN, 1.0), 0.04, false, 1.0), [0.0; 2]);
        assert_eq!(direct_turn((5.0, 1.0), 0.0, false, 1.0), [0.0; 2]);
        assert_eq!(direct_turn((5.0, 1.0), -1.0, false, 1.0), [0.0; 2]);
    }

    #[test]
    fn turn_bits_round_trip_exactly() {
        let t: Turn = [0.123_456_79, -1.0e-7];
        assert_eq!(turn_from_bits(turn_bits(t)), t);
        assert_eq!(turn_bits([0.0; 2]), [0, 0]);
    }

    #[test]
    fn a_sample_is_spent_by_the_read_like_a_stick() {
        let t0 = Instant::now();
        let mut m = LookMotion::default();
        m.add(t0, 5.0, -2.0);
        assert_eq!(m.sample(), (5.0, -2.0));
        m.add(t0, 1.0, 0.0); // after the sample, before the read
        m.read(t0);
        assert_eq!(m.pending(), (1.0, 0.0));
    }

    #[test]
    fn stale_motion_is_dropped_and_bad_motion_ignored() {
        let t0 = Instant::now();
        let mut m = LookMotion::default();
        m.add(t0, 100.0, 0.0);
        m.add(t0 + STALE_MOTION * 2, 1.0, 0.0);
        assert_eq!(m.pending(), (1.0, 0.0));
        m.add(t0, f64::NAN, 3.0);
        assert_eq!(m.pending(), (1.0, 0.0));
    }
}
