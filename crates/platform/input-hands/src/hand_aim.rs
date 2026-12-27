//! Hand aim's pure part (docs/extensions/game/vr-head-look.md, "Hand aim";
//! design `hand-aim-design.md` section 6): the right hand's aim ray becomes
//! the player's yaw and pitch, the right stick turns a rig heading, and the
//! left stick moves along the head.
//!
//! Frames. Poses are OpenXR LOCAL (x right, y up, -z forward, metres). The
//! **rig** is a heading `rig` (radians, the game's own sense: +yaw turns
//! left, `atan2(forward.y, forward.x)`); the world sees LOCAL through a
//! levelled camera at the retail camera's position facing `rig`:
//! `world = camera + (right * x + up * y - forward * z) / 3.048`
//! (`native_render::immersive::eye_camera`'s map).
//!
//! One tick ([`HandAim::step`]):
//!
//! 1. changes of the game's yaw that this module did not write (a teleport,
//!    a lunge, a biped reseed, a mouse) turn the rig by the same amount;
//! 2. the right stick turns the rig at a rate ([`StickTurn`]);
//! 3. the hand's aim direction is smoothed (One Euro) and cast from the
//!    hand by the caller; a hit is the aim point exactly (a sharp jump of it
//!    eases over a frame or two), a miss is low-passed in 1/d, and the
//!    distance is floored at `min_distance` so a gun poked at a wall does not
//!    cross the eyes;
//! 4. the yaw and pitch are the direction from the shot's origin (the
//!    unit's eye) to that point, so retail's own muzzle turn lands the shot
//!    where the hand points.
//!
//! The left stick's rotation (head heading minus aim heading) and the
//! zeroed right stick reach the headset pad through [`set_pad`] and
//! [`pad_adjust`].

use std::f32::consts::{PI, TAU};
use std::sync::Mutex;
use std::time::{Duration};
use timeline::host_clock::Instant;

/// Metres in a world unit at scale 1 (3.048 m); the scale in force is
/// `frame_types::world_scale`.
pub const WORLD_UNIT_M: f32 = frame_types::world_scale::BASE_UNIT_M;

/// The hand-aim feel in force (`content/vr`, docs/extensions/game/vr-head-look.md,
/// "Tuning is content"): the defaults are the values this file held as constants.
fn tune() -> vr_tuning::HandAim {
    vr_tuning::get().hand_aim
}

/// How far the stick goes for a turn by steps, and how near its middle it
/// comes back before the next one.
const STEP_AT: f32 = 0.5;
const STEP_AGAIN: f32 = 0.25;

/// The right stick as a turn rate. The rate follows the deflection now, with
/// no momentum; while the deflection falls it is cut in proportion to how
/// far it has fallen from where the fall began; a push the other way turns
/// nothing until `turn_grace` has passed since the stick last pushed the
/// first way. Time is the tick's `dt`, so the turn does not depend on the
/// tick rate. With `turn_step_deg` a push turns by that much at once instead,
/// and again after the stick has come back.
#[derive(Clone, Copy, Debug, Default)]
struct StickTurn {
    /// A push has turned a step, and the stick has not come back since.
    stepped: bool,
    /// Last tick's shaped deflection (-1..1, dead zone removed).
    prev: f32,
    /// The deflection when the current fall began.
    peak: f32,
    /// The side (-1, 0, +1) the stick last pushed.
    dir: f32,
    /// Seconds since the stick last pushed `dir`.
    quiet: f32,
}

impl StickTurn {
    /// The rig's turn this tick (radians, +left) from stick x `rx`.
    fn step(&mut self, rx: f32, dt: f32) -> f32 {
        let rx = if rx.is_finite() { rx.clamp(-1.0, 1.0) } else { 0.0 };
        let step = tune().turn_step_deg.to_radians();
        if step > 0.0 {
            let turns = rx.abs() >= STEP_AT && !self.stepped;
            self.stepped = turns || self.stepped && rx.abs() > STEP_AGAIN;
            return if turns { -rx.signum() * step } else { 0.0 };
        }
        let mag = (rx.abs() - tune().turn_dead).max(0.0) / (1.0 - tune().turn_dead);
        let side = if mag > 0.0 { rx.signum() } else { 0.0 };
        let m = side * mag;
        let prev = std::mem::replace(&mut self.prev, m);
        if side == 0.0 || (self.dir != 0.0 && side != self.dir) {
            self.quiet = (self.quiet + dt).min(10.0);
            if side == 0.0 || self.quiet < tune().turn_grace {
                // Centred, or held: the other way is not turned yet.
                if side != 0.0 {
                    self.prev = 0.0;
                }
                return 0.0;
            }
        }
        self.dir = side;
        self.quiet = 0.0;
        let falling = prev != 0.0 && prev.signum() == side && mag < prev.abs() - tune().turn_eps;
        let factor = if falling {
            mag / self.peak.max(mag)
        } else {
            self.peak = mag;
            1.0
        };
        // Stick right turns right: the game's yaw falls.
        -m * tune().turn_rate * factor * dt
    }
}

/// The aim direction's filter: a One Euro filter (Casiez et al.) on the unit
/// vector, with one cutoff for all three components, so the smoothing does not
/// depend on which way the hand points. The cutoff is `min_cutoff` while the
/// hand is still and rises with its angular speed, so a deliberate turn passes
/// almost whole and only a tremor is smoothed. The speed is the larger of the
/// hand's own this tick and its smoothed value: a turn that starts is not
/// lagged by the smoothing, and one that stops lets the cutoff fall at the
/// speed's own rate.
///
/// Each tick moves the output a fraction `1 - exp(-2 pi cutoff dt)` toward the
/// input, the exact step of a first-order low-pass, so the output never passes
/// the input (no overshoot, no spring back) and the same motion sampled at a
/// different tick rate gives the same curve.
#[derive(Clone, Copy, Debug, Default)]
struct DirFilter {
    out: Option<[f32; 3]>,
    /// The last input, for its speed.
    raw: [f32; 3],
    /// The smoothed angular speed, radians a second.
    speed: f32,
}

impl DirFilter {
    fn alpha(cutoff: f32, dt: f32) -> f32 {
        1.0 - (-TAU * cutoff * dt).exp()
    }

    /// One unit direction through the filter with the slow cutoff `min_cutoff` (Hz).
    fn apply_with(&mut self, v: [f32; 3], dt: f32, min_cutoff: f32) -> [f32; 3] {
        let Some(prev) = self.out else {
            *self = Self { out: Some(v), raw: v, speed: 0.0 };
            return v;
        };
        let dt = dt.max(1e-4);
        let d = sub(v, self.raw);
        // The chord of unit vectors is the turn, to second order.
        let raw_speed = d.iter().map(|x| x * x).sum::<f32>().sqrt() / dt;
        self.raw = v;
        self.speed += Self::alpha(tune().d_cutoff, dt) * (raw_speed - self.speed);
        let cutoff = min_cutoff + tune().beta * self.speed.max(raw_speed);
        let a = Self::alpha(cutoff, dt);
        let out = [0, 1, 2].map(|i| prev[i] + a * (v[i] - prev[i]));
        self.out = Some(out);
        out
    }
}

/// The hand's angular gain at zoom magnification `zoom`: 1 unzoomed (a
/// magnification of 1 or less, or not a number), else `1 / zoom` held to
/// `[ZOOM_GAIN_MIN, ZOOM_GAIN_MAX]`.
pub fn zoom_gain(zoom: f32) -> f32 {
    if !zoom.is_finite() || zoom <= 1.0 {
        return 1.0;
    }
    (1.0 / zoom).clamp(tune().zoom_gain_min, tune().zoom_gain_max)
}

/// What a tick reads.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Seconds since the last tick.
    pub dt: f32,
    /// The game's yaw now (`E+0x10`).
    pub game_yaw: f32,
    /// The right hand's aim pose in LOCAL: orientation `[x, y, z, w]`, metres.
    pub aim_q: [f32; 4],
    pub aim_p: [f32; 3],
    /// The head's orientation in LOCAL.
    pub head_q: [f32; 4],
    /// The retail camera's position and the shot's origin (the unit's eye),
    /// world units.
    pub camera: [f32; 3],
    pub eye: [f32; 3],
    /// How far the hand's ray reaches, world units.
    pub reach: f32,
    /// The right stick's x, +1 right.
    pub rx: f32,
    /// The weapon's zoom magnification; 1 (or less) unzoomed.
    pub zoom: f32,
}

/// What a tick decides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Output {
    /// The game's yaw and pitch to write (yaw not yet wrapped; pitch not
    /// yet clamped to the unit's limits).
    pub yaw: f32,
    pub pitch: f32,
    /// The rig heading after the tick.
    pub rig: f32,
    /// The left stick's rotation: head heading minus aim heading.
    pub rotate: f32,
    /// The convergence distance used, world units.
    pub distance: f32,
}

/// Hand aim's state while it is live.
#[derive(Clone, Debug, Default)]
pub struct HandAim {
    rig: Option<f32>,
    written: f32,
    inv: Option<f32>,
    dir: DirFilter,
    /// The hand's last (azimuth, elevation) in LOCAL, for the zoom's gain.
    last: Option<(f32, f32)>,
    /// The aim minus the hand (azimuth, elevation): what a zoomed gain
    /// below 1 has left behind, decaying once unzoomed.
    offset: (f32, f32),
    stick: StickTurn,
    /// The heading the left stick walks along, relative to the rig: the
    /// head's, held inside `walk_deadband_deg`.
    walk: Option<f32>,
}

/// `walk` dragged by `head` with a dead band of `band` radians either side.
pub fn walk_heading(walk: Option<f32>, head: f32, band: f32) -> f32 {
    let Some(w) = walk else { return head };
    let off = wrap(head - w);
    if off.abs() <= band { w } else { wrap(head - band * off.signum()) }
}

impl HandAim {
    pub fn new() -> Self {
        Self::default()
    }

    /// The rig heading, or `None` while not live.
    pub fn rig(&self) -> Option<f32> {
        self.rig
    }

    /// Hand aim ends (vehicle, chase camera, cinematic, hands gone): the
    /// next [`step`](Self::step) reseeds the rig from the game's yaw.
    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// One tick. `trace` casts the hand's ray `(origin, direction)` in the
    /// world and gives the first hit's distance (`None` for a miss).
    pub fn step(&mut self, f: &Frame, trace: impl FnOnce([f32; 3], [f32; 3]) -> Option<f32>) -> Output {
        let dt = f.dt.clamp(1e-3, 0.25);
        let seeded = self.rig.is_some();
        let mut rig = self.rig.unwrap_or(f.game_yaw);
        if seeded {
            let change = wrap(f.game_yaw - self.written);
            if change.abs() > tune().absorb_eps {
                rig += change;
            }
        }
        rig += self.stick.step(f.rx, dt);
        rig = rig.rem_euclid(TAU);
        self.rig = Some(rig);

        let fwd = rotate(f.aim_q, [0.0, 0.0, -1.0]);
        let gain = zoom_gain(f.zoom);
        let cutoff = tune().min_cutoff * if gain < 1.0 { tune().zoom_cutoff_scale } else { 1.0 };
        let hand = self.dir.apply_with(fwd, dt, cutoff);
        let local = self.zoomed_aim(hand, gain, dt);
        let dir = norm(to_world(rig, local)).unwrap_or_else(|| norm(to_world(rig, fwd)).unwrap_or([1.0, 0.0, 0.0]));
        let origin = add(f.camera, scale(to_world(rig, f.aim_p), 1.0 / frame_types::world_scale::unit_m()));

        let hit = trace(origin, dir).filter(|d| d.is_finite() && *d > 0.0);
        let want = 1.0 / hit.unwrap_or(f.reach).clamp(tune().min_distance, f.reach.max(tune().min_distance));
        // A hit is the aim point itself: the shot from the eye then passes
        // through the exact point the hand ray hits, at any range, and a steady
        // wall is never lagged. Only a sharp jump of the hit (more than
        // `jump_ratio` either way) eases over a frame or two (`jump_tau`), and a
        // miss (sky, beyond reach) is low-passed in 1/d as before.
        let inv = match (self.inv, hit) {
            (None, _) => want,
            (Some(prev), Some(_)) => {
                let ratio = want / prev.max(1e-6);
                if (1.0 / tune().jump_ratio..=tune().jump_ratio).contains(&ratio) {
                    want
                } else {
                    prev + (1.0 - (-dt / tune().jump_tau).exp()) * (want - prev)
                }
            }
            (Some(prev), None) => prev + (1.0 - (-dt / tune().converge_tau).exp()) * (want - prev),
        };
        self.inv = Some(inv);
        let distance = 1.0 / inv.max(1e-6);

        let point = add(origin, scale(dir, distance));
        let (yaw, pitch) = angles(f.eye, point);
        self.written = yaw.rem_euclid(TAU);

        let walk = head_heading(f.head_q).map(|h| walk_heading(self.walk, h, tune().walk_deadband_deg.to_radians()));
        if walk.is_some() {
            self.walk = walk;
        }
        // The game walks along its own yaw, which is the hand's.
        let by_head = tune().walk_by == vr_tuning::WalkBy::Head;
        let rotate = self.walk.filter(|_| by_head).map_or(0.0, |h| wrap(rig + h - self.written));
        Output { yaw, pitch, rig, rotate, distance }
    }

    /// The hand's smoothed direction `hand` (LOCAL) as the aim: the hand's
    /// own turn since the last tick counts `gain` times, so entering zoom
    /// keeps the aim where it was and the hand moves it less. Unzoomed the
    /// leftover offset decays to nothing, so leaving zoom does not jump.
    fn zoomed_aim(&mut self, hand: [f32; 3], gain: f32, dt: f32) -> [f32; 3] {
        let Some(at) = local_angles(hand) else { return hand };
        if let Some(prev) = self.last {
            if gain < 1.0 {
                let (da, de) = (wrap(at.0 - prev.0), at.1 - prev.1);
                self.offset.0 -= (1.0 - gain) * da;
                self.offset.1 -= (1.0 - gain) * de;
            } else {
                let k = (-dt / tune().zoom_release_tau).exp();
                self.offset = (self.offset.0 * k, self.offset.1 * k);
            }
        }
        self.last = Some(at);
        if self.offset == (0.0, 0.0) {
            return hand;
        }
        from_local_angles(at.0 + self.offset.0, (at.1 + self.offset.1).clamp(-1.5, 1.5))
    }
}

/// The azimuth (+right) and elevation (+up) of a LOCAL direction
/// (x right, y up, -z forward); `None` for a degenerate one.
fn local_angles(d: [f32; 3]) -> Option<(f32, f32)> {
    let d = norm(d)?;
    Some((d[0].atan2(-d[2]), d[1].clamp(-1.0, 1.0).asin()))
}

fn from_local_angles(az: f32, el: f32) -> [f32; 3] {
    [el.cos() * az.sin(), el.sin(), -el.cos() * az.cos()]
}

/// `a` wrapped to `[-pi, pi)`.
pub fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

/// The yaw (+left, from +x) and pitch (+up) of the direction from `eye` to
/// `point`; a point on the eye keeps straight ahead.
pub fn angles(eye: [f32; 3], point: [f32; 3]) -> (f32, f32) {
    let Some(d) = norm(sub(point, eye)) else { return (0.0, 0.0) };
    (d[1].atan2(d[0]), d[2].clamp(-1.0, 1.0).asin())
}

/// The head's heading relative to the rig (+left, 0 along the rig's
/// forward): from its forward, or from its up when it looks straight up or
/// down. `None` for an unusable orientation.
pub fn head_heading(q: [f32; 4]) -> Option<f32> {
    let f = rotate(q, [0.0, 0.0, -1.0]);
    let (x, z) = if f[0].hypot(f[2]) > 0.2 {
        (f[0], f[2])
    } else {
        // Looking up: the head's up points back; down: forward.
        let u = rotate(q, [0.0, 1.0, 0.0]);
        let s = if f[1] > 0.0 { -1.0 } else { 1.0 };
        (u[0] * s, u[2] * s)
    };
    let h = (-x).atan2(-z);
    h.is_finite().then_some(h)
}

/// The stick `(x right, y forward)` turned by `delta` (+left): the same
/// push, seen from a heading `delta` to the left.
pub fn rotate_stick(x: f32, y: f32, delta: f32) -> (f32, f32) {
    let (s, c) = delta.sin_cos();
    let (fwd, left) = (y, -x);
    let (f2, l2) = (fwd * c - left * s, fwd * s + left * c);
    (-l2, f2)
}

/// LOCAL vector `v` in the world through a rig heading.
pub fn to_world(rig: f32, v: [f32; 3]) -> [f32; 3] {
    let (s, c) = rig.sin_cos();
    let (f, r) = ([c, s, 0.0], [s, -c, 0.0]);
    [r[0] * v[0] - f[0] * v[2], r[1] * v[0] - f[1] * v[2], v[1]]
}

/// The right hand's gun frame in the world through the rig heading `rig`:
/// the grip's offset from the retail camera (world units, the placement
/// [`HandAim::step`] casts its ray from) and the aim pose's forward and up
/// axes. What the first-person gun is moved to
/// (`native_render::hand_pose`).
pub fn gun_frame(rig: f32, grip_p: [f32; 3], aim_q: [f32; 4]) -> ([f32; 3], [f32; 3], [f32; 3]) {
    gun_frame_at_scale(rig, grip_p, aim_q, frame_types::world_scale::unit_m())
}

/// Converts a controller in LOCAL metres to the same world units as the eyes.
pub fn gun_frame_at_scale(rig: f32, grip_p: [f32; 3], aim_q: [f32; 4], metres_per_unit: f32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let offset = scale(to_world(rig, grip_p), 1.0 / metres_per_unit);
    let forward = to_world(rig, rotate(aim_q, [0.0, 0.0, -1.0]));
    let up = to_world(rig, rotate(aim_q, [0.0, 1.0, 0.0]));
    (offset, forward, up)
}

pub(crate) fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let n = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    let q = if n > 1e-6 { q.map(|x| x / n) } else { [0.0, 0.0, 0.0, 1.0] };
    let u = [q[0], q[1], q[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let t = cross(u, v).map(|x| 2.0 * x);
    let c = cross(u, t);
    [v[0] + q[3] * t[0] + c[0], v[1] + q[3] * t[1] + c[1], v[2] + q[3] * t[2] + c[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|v| v * s)
}
fn norm(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = a.iter().map(|v| v * v).sum::<f32>().sqrt();
    (l.is_finite() && l > 1e-9).then(|| a.map(|v| v / l))
}

/// What the headset pad does while hand aim is live.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadAdjust {
    /// Rotation of the left stick (head heading minus aim heading).
    pub rotate: f32,
}

/// How long a [`set_pad`] holds: a glue that stops leaves the pad plain.
pub const PAD_HELD_FOR: Duration = Duration::from_millis(250);

static PAD: Mutex<Option<(PadAdjust, Instant)>> = Mutex::new(None);

/// Hand aim is live: the pad's left stick turns by `adjust.rotate` and its
/// right stick reads centred, until [`PAD_HELD_FOR`] passes. `None` ends it.
pub fn set_pad(adjust: Option<PadAdjust>, now: Instant) {
    *PAD.lock().unwrap_or_else(|e| e.into_inner()) = adjust.map(|a| (a, now));
}

/// The live adjustment at `now`.
pub fn pad_adjust(now: Instant) -> Option<PadAdjust> {
    fresh(*PAD.lock().unwrap_or_else(|e| e.into_inner()), now)
}

fn fresh(entry: Option<(PadAdjust, Instant)>, now: Instant) -> Option<PadAdjust> {
    entry.filter(|(_, at)| now.saturating_duration_since(*at) <= PAD_HELD_FOR).map(|(a, _)| a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

    #[test]
    fn the_gun_frame_is_where_the_hand_ray_starts_and_points() {
        let mut h = HandAim::new();
        let f = frame();
        let mut seen = None;
        let out = h.step(&f, |origin, dir| {
            seen = Some((origin, dir));
            None
        });
        let (origin, dir) = seen.unwrap();
        let (offset, forward, up) = gun_frame(out.rig, f.aim_p, f.aim_q);
        for i in 0..3 {
            assert!((f.camera[i] + offset[i] - origin[i]).abs() < 1e-5, "the gun is at the ray's start");
            assert!((forward[i] - dir[i]).abs() < 1e-3, "and points along it");
        }
        assert!((up[2] - 1.0).abs() < 1e-5, "an upright hand is upright in the world");
        // Turned by the rig: the forward axis follows the heading.
        let (_, turned, _) = gun_frame(std::f32::consts::FRAC_PI_2, f.aim_p, f.aim_q);
        assert!((turned[1] - 1.0).abs() < 1e-5, "{turned:?}");
    }

    fn frame() -> Frame {
        Frame {
            dt: 1.0 / 30.0,
            game_yaw: 0.0,
            aim_q: ID,
            aim_p: [0.2, -0.3, -0.3],
            head_q: ID,
            camera: [10.0, 20.0, 1.5],
            eye: [10.0, 20.0, 1.5],
            reach: 50.0,
            rx: 0.0,
            zoom: 1.0,
        }
    }

    /// A step whose yaw the game then holds, as it does after our write.
    fn go(h: &mut HandAim, f: &mut Frame, trace: impl FnOnce([f32; 3], [f32; 3]) -> Option<f32>) -> Output {
        let out = h.step(f, trace);
        f.game_yaw = out.yaw.rem_euclid(TAU);
        out
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    /// A hand orientation turned `deg` degrees left about up.
    fn turned(deg: f32) -> [f32; 4] {
        let h = deg.to_radians() * 0.5;
        [0.0, h.sin(), 0.0, h.cos()]
    }

    /// The hand at the origin of its rig (no parallax), looking `deg` left.
    fn at(deg: f32, zoom: f32) -> Frame {
        Frame { aim_q: turned(deg), aim_p: [0.0; 3], zoom, ..frame() }
    }

    /// Holds the hand `deg` left for a second and gives the yaw it settles at.
    fn settle(h: &mut HandAim, deg: f32, zoom: f32) -> f32 {
        let mut f = at(deg, zoom);
        let mut out = go(h, &mut f, |_, _| None);
        for _ in 0..120 {
            out = go(h, &mut f, |_, _| None);
        }
        out.yaw
    }

    #[test]
    fn the_gain_is_one_over_the_magnification_between_a_half_and_a_sixth() {
        assert_eq!(zoom_gain(1.0), 1.0);
        assert_eq!(zoom_gain(0.5), 1.0);
        assert_eq!(zoom_gain(f32::NAN), 1.0);
        assert_eq!(zoom_gain(1.5), tune().zoom_gain_max, "a mild zoom still holds at a half");
        assert_eq!(zoom_gain(2.0), 0.5);
        assert!(close(zoom_gain(3.0), 1.0 / 3.0));
        assert!(close(zoom_gain(4.0), 0.25));
        assert!(close(zoom_gain(6.0), 1.0 / 6.0));
        assert_eq!(zoom_gain(10.0), tune().zoom_gain_min, "never under a sixth");
    }

    /// Entering zoom keeps the aim where it was; turning the hand then
    /// moves it by the gain of the turn.
    #[test]
    fn a_zoomed_hand_moves_the_aim_by_the_gain() {
        for zoom in [2.0, 3.0, 4.0, 6.0, 12.0] {
            let mut h = HandAim::new();
            let start = settle(&mut h, 0.0, zoom);
            let end = settle(&mut h, 6.0, zoom);
            let moved = wrap(end - start).to_degrees();
            let want = 6.0 * zoom_gain(zoom);
            assert!((moved - want).abs() < 0.05, "x{zoom}: moved {moved} want {want}");
        }
        let mut h = HandAim::new();
        let start = settle(&mut h, 0.0, 1.0);
        let moved = wrap(settle(&mut h, 6.0, 1.0) - start).to_degrees();
        assert!((moved - 6.0).abs() < 0.05, "unzoomed the aim is the hand: {moved}");
    }

    /// The hand sweeps steadily through entering and leaving a zoom: the
    /// aim never steps (the entering tick moves it by the gain of the hand's
    /// tick, the leaving ones by at most the catch-up rate) and ends on the
    /// hand.
    #[test]
    fn the_aim_is_continuous_entering_and_leaving_zoom() {
        let mut h = HandAim::new();
        let mut f = at(0.0, 1.0);
        let mut yaw = go(&mut h, &mut f, |_, _| None).yaw;
        let step = 0.5f32;
        let mut worst = 0.0f32;
        let mut entering = 0.0;
        for tick in 1..=300 {
            let zoom = if (60..160).contains(&tick) { 4.0 } else { 1.0 };
            let hand = if tick <= 200 { step * tick as f32 } else { step * 200.0 };
            f = Frame { aim_q: turned(hand), zoom, game_yaw: f.game_yaw, ..f };
            let out = go(&mut h, &mut f, |_, _| None);
            let d = wrap(out.yaw - yaw).to_degrees();
            if tick == 60 {
                entering = d;
            }
            worst = worst.max(d.abs());
            yaw = out.yaw;
        }
        assert!(entering < step * 0.5, "the entering tick moves the aim by the gain, not a jump: {entering}");
        assert!(worst < 5.0, "no tick steps the aim: {worst}");
        let hand = step * 200.0;
        assert!(wrap(yaw).to_degrees() - hand < 0.2 && hand - wrap(yaw).to_degrees() < 0.2, "ends on the hand: {}", yaw.to_degrees());
    }

    /// The zoomed filter's slow cutoff is lower, so a held jitter passes
    /// less of itself into the aim.
    #[test]
    fn a_zoomed_aim_is_smoother() {
        let jitter = |zoom: f32| {
            let mut h = HandAim::new();
            let mut f = at(0.0, zoom);
            go(&mut h, &mut f, |_, _| None);
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for tick in 0..120 {
                let a = if tick % 2 == 0 { 0.4 } else { -0.4 };
                f = Frame { aim_q: turned(a), zoom, game_yaw: f.game_yaw, ..f };
                let out = go(&mut h, &mut f, |_, _| None);
                if tick > 60 {
                    lo = lo.min(out.yaw);
                    hi = hi.max(out.yaw);
                }
            }
            hi - lo
        };
        assert!(jitter(4.0) < jitter(1.0) * 0.5 * 0.99, "{} vs {}", jitter(4.0), jitter(1.0));
    }

    /// The yaw (degrees) the aim writes at each tick of `hz` while the hand's
    /// angle (degrees left) follows `angle(seconds)`, over `secs`. The first
    /// entry is the seeding tick.
    fn drive(hz: f32, secs: f32, angle: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut h = HandAim::new();
        let mut f = Frame { dt: 1.0 / hz, aim_p: [0.0; 3], ..frame() };
        (0..=(secs * hz).round() as usize)
            .map(|k| {
                f.aim_q = turned(angle(k as f32 / hz));
                wrap(go(&mut h, &mut f, |_, _| None).yaw).to_degrees()
            })
            .collect()
    }

    /// A step of the hand is followed at once and never passed: the aim rises
    /// to it without overshoot or a spring back, and a tremor-sized step is
    /// only part followed in a tick.
    #[test]
    fn the_filter_follows_a_step_without_overshoot() {
        for deg in [20.0f32, -20.0, 0.3, -0.3] {
            let yaw = drive(30.0, 3.0, |t| if t < 0.5 { 0.0 } else { deg });
            assert!(yaw[..15].iter().all(|y| y.abs() < 1e-3), "still before the step");
            let after = &yaw[15..];
            let sign = deg.signum();
            assert!(after.iter().all(|y| y * sign <= deg.abs() + 1e-3), "{deg}: never past the hand: {after:?}");
            assert!(after.windows(2).all(|w| (w[1] - w[0]) * sign >= -1e-4), "{deg}: no spring back: {after:?}");
            assert!((after.last().unwrap() - deg).abs() < 1e-2, "{deg}: ends on the hand");
        }
        let flick = drive(30.0, 1.0, |t| if t < 0.5 { 0.0 } else { 20.0 });
        assert!(flick[15] > 18.0, "a flick is not lagged: {}", flick[15]);
        let tremor = drive(30.0, 1.0, |t| if t < 0.5 { 0.0 } else { 0.3 });
        assert!(tremor[15] < 0.15, "a tremor is smoothed: {}", tremor[15]);
    }

    /// A steady deliberate turn runs close behind the hand, and when it stops
    /// the aim stops on the hand's angle: no overshoot.
    #[test]
    fn a_steady_turn_is_not_lagged_and_stops_on_the_hand() {
        let hand = |t: f32| 90.0 * t.min(1.0);
        let yaw = drive(30.0, 3.0, hand);
        for k in [12usize, 18, 24, 30] {
            let lag = hand(k as f32 / 30.0) - yaw[k];
            assert!((0.0..2.0).contains(&lag), "tick {k}: {lag} degrees behind");
        }
        assert!(yaw.iter().all(|y| *y <= 90.0 + 1e-3), "never past where the hand stopped");
        assert!((yaw.last().unwrap() - 90.0).abs() < 1e-2);
    }

    /// The same slow motion sampled at 30, 60 and 120 Hz gives the same aim,
    /// and the filter's step is a true first-order step: two half ticks are
    /// one whole one.
    #[test]
    fn the_filter_does_not_depend_on_the_tick_rate() {
        for cutoff in [0.8f32, 2.0, 9.0] {
            let whole = DirFilter::alpha(cutoff, 1.0 / 30.0);
            let halves = 1.0 - (1.0 - DirFilter::alpha(cutoff, 1.0 / 60.0)).powi(2);
            assert!((whole - halves).abs() < 1e-6, "{cutoff} Hz: {whole} vs {halves}");
        }
        let wobble = |t: f32| 0.2 * (TAU * t).sin();
        let at_three_seconds = |hz: f32| *drive(hz, 3.0, wobble).last().unwrap();
        let base = at_three_seconds(120.0);
        for hz in [30.0, 60.0] {
            let y = at_three_seconds(hz);
            assert!((y - base).abs() < 0.04, "{hz} Hz: {y} vs {base}");
        }
        let swing = |hz: f32| drive(hz, 3.0, wobble).iter().fold(0.0f32, |m, y| m.max(y.abs()));
        assert!((swing(30.0) - swing(120.0)).abs() < 0.04, "{} vs {}", swing(30.0), swing(120.0));
    }

    /// The ray's origin is the camera plus the hand's offset in metres over
    /// the metres a world unit is: a larger world scale moves it less.
    #[test]
    fn the_hand_offset_in_world_units_follows_the_world_scale() {
        use frame_types::world_scale;
        let _g = world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let origin_at = |s: f32| {
            world_scale::set(s);
            let mut h = HandAim::new();
            let mut f = frame();
            let mut origin = [0.0; 3];
            go(&mut h, &mut f, |o, _| {
                origin = o;
                Some(4.0)
            });
            origin
        };
        let (one, two) = (origin_at(1.0), origin_at(2.0));
        world_scale::set(1.0);
        let off = |o: [f32; 3]| (o[0] - 10.0).hypot(o[1] - 20.0).hypot(o[2] - 1.5);
        assert!(off(one) > 1e-3);
        assert!(close(off(two) * 2.0, off(one)), "{} {}", off(two), off(one));
    }

    #[test]
    fn the_games_eye_ray_passes_through_the_hands_hit() {
        let mut h = HandAim::new();
        let mut f = frame();
        let mut hit = None;
        let mut out = None;
        // Settle the 1/d low-pass on a wall 4 units away.
        for _ in 0..60 {
            out = Some(go(&mut h, &mut f, |o, d| {
                hit = Some(add(o, scale(d, 4.0)));
                Some(4.0)
            }));
        }
        let (out, hit) = (out.unwrap(), hit.unwrap());
        assert!(close(out.distance, 4.0));
        // The eye ray along (yaw, pitch) reaches the hit's direction.
        let d = [out.pitch.cos() * out.yaw.cos(), out.pitch.cos() * out.yaw.sin(), out.pitch.sin()];
        let want = norm(sub(hit, f.eye)).unwrap();
        assert!((0..3).all(|i| close(d[i], want[i])), "{d:?} vs {want:?}");
    }

    #[test]
    fn a_hand_pointing_forward_with_no_offset_aims_along_the_rig() {
        let mut h = HandAim::new();
        let mut f = frame();
        f.aim_p = [0.0; 3];
        f.game_yaw = 1.0;
        let out = h.step(&f, |_, _| None);
        assert!(close(out.rig, 1.0), "seeded from the game's yaw");
        assert!(close(out.yaw.rem_euclid(TAU), 1.0) && close(out.pitch, 0.0), "{out:?}");
    }

    #[test]
    fn a_hand_raised_aims_up_and_a_hand_left_aims_left() {
        let mut h = HandAim::new();
        let mut f = frame();
        f.aim_p = [0.0; 3];
        // Pitch up 30 degrees about x.
        let a = 30f32.to_radians() / 2.0;
        f.aim_q = [a.sin(), 0.0, 0.0, a.cos()];
        let out = h.step(&f, |_, _| None);
        assert!(close(out.pitch, 30f32.to_radians()), "{}", out.pitch);
        // Turn left 40 degrees about y (XR +y rotation turns -z toward -x).
        let mut h = HandAim::new();
        let a = 40f32.to_radians() / 2.0;
        f.aim_q = [0.0, a.sin(), 0.0, a.cos()];
        let out = h.step(&f, |_, _| None);
        assert!(close(wrap(out.yaw), 40f32.to_radians()), "{}", out.yaw);
    }

    #[test]
    fn a_change_of_yaw_we_did_not_write_turns_the_rig_by_it() {
        let mut h = HandAim::new();
        let mut f = frame();
        f.game_yaw = 0.5;
        let a = h.step(&f, |_, _| None);
        // We wrote a.yaw; the game then reseeds 0.7 further.
        f.game_yaw = a.yaw.rem_euclid(TAU) + 0.7;
        let b = h.step(&f, |_, _| None);
        assert!(close(wrap(b.rig - a.rig), 0.7), "{} -> {}", a.rig, b.rig);
        // And our own write is not a reseed.
        f.game_yaw = b.yaw.rem_euclid(TAU);
        let c = h.step(&f, |_, _| None);
        assert!(close(c.rig, b.rig));
    }

    /// Every tick of `rx` at `dt`, the turns.
    fn turns(t: &mut StickTurn, rx: &[f32], dt: f32) -> Vec<f32> {
        rx.iter().map(|&x| t.step(x, dt)).collect()
    }

    const DT: f32 = 1.0 / 30.0;

    #[test]
    fn a_stick_turn_goes_with_the_stick_and_right_turns_right() {
        let mut h = HandAim::new();
        let mut f = frame();
        let base = go(&mut h, &mut f, |_, _| None).rig;
        f.rx = 1.0;
        let a = go(&mut h, &mut f, |_, _| None);
        assert!(close(wrap(a.rig - base), -tune().turn_rate * DT), "{}", a.rig - base);
        let b = go(&mut h, &mut f, |_, _| None);
        assert!(close(wrap(b.rig - a.rig), -tune().turn_rate * DT), "held: the same rate, no momentum");
        f.rx = 0.1;
        let c = go(&mut h, &mut f, |_, _| None);
        assert!(close(c.rig, b.rig), "inside the dead zone");
    }

    #[test]
    fn a_steady_push_turns_at_the_rate_of_the_deflection() {
        let mut t = StickTurn::default();
        let full = turns(&mut t, &[1.0; 30], DT);
        assert!(full.iter().all(|d| close(*d, -tune().turn_rate * DT)), "{full:?}");
        let mut t = StickTurn::default();
        // 0.575 is half deflection once the dead zone is gone.
        let half = turns(&mut t, &[0.575; 10], DT);
        assert!(half.iter().all(|d| close(*d, -0.5 * tune().turn_rate * DT)), "{half:?}");
        let mut t = StickTurn::default();
        let left = turns(&mut t, &[-1.0; 3], DT);
        assert!(left.iter().all(|d| close(*d, tune().turn_rate * DT)), "{left:?}");
    }

    #[test]
    fn a_falling_deflection_slows_at_once_in_proportion() {
        let mut t = StickTurn::default();
        turns(&mut t, &[1.0; 5], DT);
        // Pulled back to half: the first falling tick is already half of the
        // stick's own rate.
        let a = t.step(0.575, DT);
        assert!(close(a, -0.5 * 0.5 * tune().turn_rate * DT), "{a}");
        // Still falling, to a quarter of the peak.
        let b = t.step(0.3625, DT);
        assert!(close(b, -0.25 * 0.25 * tune().turn_rate * DT), "{b}");
        // Held there the stick's own rate returns.
        let c = t.step(0.3625, DT);
        assert!(close(c, -0.25 * tune().turn_rate * DT), "{c}");
        // Pushed out again: back to the stick.
        let d = t.step(1.0, DT);
        assert!(close(d, -tune().turn_rate * DT), "{d}");
        // No tick of an easing back ever turns the other way.
        let mut t = StickTurn::default();
        let all = turns(&mut t, &[1.0, 0.9, 0.7, 0.5, 0.3, 0.2, 0.1, 0.0], DT);
        assert!(all.iter().all(|d| *d <= 0.0), "{all:?}");
    }

    #[test]
    fn past_centre_the_turn_stops_dead_and_holds_the_grace_before_reversing() {
        let mut t = StickTurn::default();
        turns(&mut t, &[1.0; 5], DT);
        // The stick goes straight across: nothing for the grace window, then
        // the other way at the stick's rate.
        let across = turns(&mut t, &[-1.0; 8], DT);
        let held = across.iter().take_while(|d| **d == 0.0).count();
        assert!((3..=4).contains(&held), "{across:?}");
        assert!(held as f32 * DT > 0.09 && held as f32 * DT <= tune().turn_grace + DT, "{held}");
        assert!(across[held..].iter().all(|d| close(*d, tune().turn_rate * DT)), "{across:?}");
        // The same the other way round.
        let mut t = StickTurn::default();
        turns(&mut t, &[-1.0; 5], DT);
        let back = turns(&mut t, &[1.0; 8], DT);
        assert_eq!(back.iter().take_while(|d| **d == 0.0).count(), held);
        assert!(back[held..].iter().all(|d| close(*d, -tune().turn_rate * DT)));
    }

    #[test]
    fn a_release_flick_never_turns_you_back() {
        // Right, then a release that rebounds half way left for two ticks,
        // then centre.
        let mut t = StickTurn::default();
        turns(&mut t, &[1.0; 10], DT);
        let flick = turns(&mut t, &[0.0, -0.5, -0.5, 0.0, 0.0], DT);
        assert!(flick.iter().all(|d| *d == 0.0), "{flick:?}");
        // The same flick straight from full deflection, no centre tick.
        let mut t = StickTurn::default();
        turns(&mut t, &[1.0; 10], DT);
        let flick = turns(&mut t, &[-0.5, -0.5, -0.5, 0.0], DT);
        assert!(flick.iter().all(|d| *d == 0.0), "{flick:?}");
        // After a rest a deliberate push the other way turns at once.
        let mut t = StickTurn::default();
        turns(&mut t, &[1.0; 10], DT);
        turns(&mut t, &[0.0; 6], DT);
        assert!(close(t.step(-1.0, DT), tune().turn_rate * DT));
        // Pushing the same way again is never held.
        let mut t = StickTurn::default();
        turns(&mut t, &[1.0; 3], DT);
        turns(&mut t, &[0.0], DT);
        assert!(close(t.step(1.0, DT), -tune().turn_rate * DT), "same side, straight after centre");
    }

    #[test]
    fn the_stick_turn_does_not_depend_on_the_tick_rate() {
        // One second of full push, 0.3 s of a pull back to half, then a
        // reversal: the same angle (within a tick) at 30, 60 and 120 ticks a
        // second, and the grace the same length.
        let run = |hz: usize| {
            let dt = 1.0 / hz as f32;
            let mut t = StickTurn::default();
            let mut sum = 0.0;
            let mut held = 0.0;
            for _ in 0..hz {
                sum += t.step(1.0, dt);
            }
            for _ in 0..(hz * 3 / 10) {
                sum += t.step(0.575, dt);
            }
            for _ in 0..(hz / 2) {
                let d = t.step(-1.0, dt);
                if d == 0.0 {
                    held += dt;
                }
                sum += d;
            }
            (sum, held)
        };
        let (a, ha) = run(30);
        for hz in [60, 120] {
            let (b, hb) = run(hz);
            assert!((a - b).abs() < 0.08, "{hz} Hz: {a} vs {b}");
            assert!((ha - hb).abs() <= 1.0 / 30.0 + 1e-3, "{hz} Hz grace {ha} vs {hb}");
            assert!((0.1..=0.15).contains(&hb), "{hb}");
        }
    }

    #[test]
    fn the_convergence_is_floored_and_low_passed_in_inverse_distance() {
        let mut h = HandAim::new();
        let f = frame();
        let near = h.step(&f, |_, _| Some(0.01));
        assert!(close(near.distance, tune().min_distance), "floored: {}", near.distance);
        let mut h = HandAim::new();
        let mut f = f;
        go(&mut h, &mut f, |_, _| Some(10.0));
        let one = go(&mut h, &mut f, |_, _| Some(1.0));
        assert!(one.distance > 1.0 && one.distance < 10.0, "eases in: {}", one.distance);
        let miss = HandAim::new().step(&f, |_, _| None);
        assert!(close(miss.distance, f.reach), "a miss converges at the reach");
    }

    /// The shot from the eye (the camera, off the hand) passes through the
    /// point the hand ray hits, at any range, even right after the hit jumped
    /// from another distance.
    #[test]
    fn the_shot_from_the_camera_hits_where_the_hand_ray_hits_at_any_range() {
        let unit = frame_types::world_scale::unit_m();
        for metres in [1.0f32, 10.0, 100.0] {
            let wall = metres / unit;
            let mut h = HandAim::new();
            let mut f = Frame { aim_p: [0.3, -0.4, -0.35], ..frame() };
            let plane = f.camera[0] + wall;
            let near = f.camera[0] + 3.0;
            go(&mut h, &mut f, |o, d| Some((near - o[0]) / d[0]));
            // A jump of the hit beyond `jump_ratio` eases over a frame or two
            // (the 3 -> 0.2 unit jump at 1 m); a steady wall is then exact.
            let (mut seen, mut out) = (None, None);
            for _ in 0..4 {
                out = Some(go(&mut h, &mut f, |o, d| {
                    let t = (plane - o[0]) / d[0];
                    seen = Some([0, 1, 2].map(|i| o[i] + d[i] * t));
                    Some(t)
                }));
            }
            let out = out.unwrap();
            let hit = seen.unwrap();
            let (sy, cy) = out.yaw.sin_cos();
            let (sp, cp) = out.pitch.sin_cos();
            let shot = [cp * cy, cp * sy, sp];
            let t = (plane - f.eye[0]) / shot[0];
            let at = [0, 1, 2].map(|i| f.eye[i] + shot[i] * t);
            let miss = (0..3).map(|i| (at[i] - hit[i]).powi(2)).sum::<f32>().sqrt();
            assert!(miss <= 0.01 * wall, "{metres} m: the shot lands {miss} units from the hand ray's hit");
        }
    }

    #[test]
    fn pitch_is_the_raw_direction_for_the_caller_to_clamp() {
        let mut h = HandAim::new();
        let mut f = frame();
        f.aim_p = [0.0; 3];
        let a = 80f32.to_radians() / 2.0;
        f.aim_q = [a.sin(), 0.0, 0.0, a.cos()];
        let out = h.step(&f, |_, _| None);
        assert!(close(out.pitch, 80f32.to_radians()));
    }

    #[test]
    fn the_left_stick_turns_with_the_head_heading() {
        // Head looking where the aim does: no change.
        assert_eq!(rotate_stick(0.0, 1.0, 0.0), (0.0, 1.0));
        // Head 90 degrees left of the aim: pushing forward moves left of the aim.
        let (x, y) = rotate_stick(0.0, 1.0, PI / 2.0);
        assert!(close(x, -1.0) && close(y, 0.0), "{x} {y}");
        // Head 90 left, push right: moves forward of the aim.
        let (x, y) = rotate_stick(1.0, 0.0, PI / 2.0);
        assert!(close(x, 0.0) && close(y, 1.0), "{x} {y}");
        // Length is kept.
        let (x, y) = rotate_stick(0.6, 0.8, 1.234);
        assert!(close(x.hypot(y), 1.0));
    }

    #[test]
    fn a_small_yaw_nudge_from_the_game_never_turns_the_rig() {
        let mut h = HandAim::new();
        let f = Frame { game_yaw: 0.0, ..frame() };
        let first = h.step(&f, |_, _| Some(10.0));
        // Aim assist pulls the game's yaw 3 degrees off what was written.
        let nudged = Frame { game_yaw: first.yaw + 3f32.to_radians(), ..frame() };
        let next = h.step(&nudged, |_, _| Some(10.0));
        assert!(close(next.rig, first.rig), "rig {} vs {}", next.rig, first.rig);
        // A teleport's 90 degrees is absorbed.
        let turned = Frame { game_yaw: next.yaw + 90f32.to_radians(), ..frame() };
        let after = h.step(&turned, |_, _| Some(10.0));
        assert!((wrap(after.rig - next.rig) - 90f32.to_radians()).abs() < 1e-3);
    }

    #[test]
    fn a_head_held_ninety_left_never_turns_the_rig_and_the_walk_follows_it() {
        let mut h = HandAim::new();
        let mut f = frame();
        let a = 90f32.to_radians() / 2.0;
        f.head_q = [0.0, a.sin(), 0.0, a.cos()];
        let first = h.step(&f, |_, _| None);
        let mut last = first;
        for _ in 0..300 {
            f.game_yaw = last.yaw;
            last = h.step(&f, |_, _| None);
            assert!(close(last.rig, first.rig), "the rig turned: {} vs {}", last.rig, first.rig);
        }
        // The move direction is the head's, the view is not.
        assert!((last.rotate - 90f32.to_radians()).abs() < 0.01, "{}", last.rotate);
        // The stick alone still turns it.
        f.rx = 1.0;
        for _ in 0..30 {
            f.game_yaw = last.yaw;
            last = h.step(&f, |_, _| None);
        }
        assert!(wrap(first.rig - last.rig) > 0.5, "stick turned right: {} vs {}", last.rig, first.rig);
    }

    #[test]
    fn the_walk_heading_holds_inside_five_degrees_and_trails_past_it() {
        let band = tune().walk_deadband_deg.to_radians();
        let d = |x: f32| x.to_radians();
        assert!(close(walk_heading(None, d(20.0), band), d(20.0)), "seeded from the head");
        assert!(close(walk_heading(Some(0.0), d(4.0), band), 0.0), "inside the band: held");
        assert!(close(walk_heading(Some(0.0), d(-4.9), band), 0.0));
        assert!(close(walk_heading(Some(0.0), d(30.0), band), d(25.0)), "past it: trails by 5");
        assert!(close(walk_heading(Some(0.0), d(-30.0), band), d(-25.0)));
    }

    #[test]
    fn the_head_heading_is_its_yaw_and_survives_looking_down() {
        assert!(close(head_heading(ID).unwrap(), 0.0));
        let a = 50f32.to_radians() / 2.0;
        assert!(close(head_heading([0.0, a.sin(), 0.0, a.cos()]).unwrap(), 50f32.to_radians()));
        // Looking straight down with the head's top toward forward.
        let a = -PI / 4.0;
        let down = [a.sin(), 0.0, 0.0, a.cos()];
        assert!(close(head_heading(down).unwrap(), 0.0), "{:?}", head_heading(down));
    }

    #[test]
    fn the_output_rotation_is_head_minus_aim() {
        let mut h = HandAim::new();
        let mut f = frame();
        f.aim_p = [0.0; 3];
        let a = 25f32.to_radians() / 2.0;
        f.head_q = [0.0, a.sin(), 0.0, a.cos()];
        let out = h.step(&f, |_, _| None);
        // The hand points along the rig, the head 25 degrees left of it.
        assert!(close(out.rotate, 25f32.to_radians()), "{}", out.rotate);
    }

    #[test]
    fn stopping_reseeds_and_the_pad_adjust_expires() {
        let mut h = HandAim::new();
        let mut f = frame();
        h.step(&f, |_, _| None);
        assert!(h.rig().is_some());
        h.stop();
        assert!(h.rig().is_none());
        f.game_yaw = 2.0;
        assert!(close(h.step(&f, |_, _| None).rig, 2.0));
        let t = Instant::now();
        let held = Some((PadAdjust { rotate: 0.5 }, t));
        assert!(fresh(held, t + Duration::from_millis(100)).is_some());
        assert!(fresh(held, t + Duration::from_millis(400)).is_none(), "a stopped glue leaves the pad plain");
    }
}
