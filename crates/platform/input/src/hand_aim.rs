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
//!    hand by the caller; the hit distance is low-passed in 1/d and floored
//!    at [`MIN_DISTANCE`] so a gun poked at a wall does not cross the eyes;
//! 4. the yaw and pitch are the direction from the shot's origin (the
//!    unit's eye) to that point, so retail's own muzzle turn lands the shot
//!    where the hand points.
//!
//! The left stick's rotation (head heading minus aim heading) and the
//! zeroed right stick reach the headset pad through [`set_pad`] and
//! [`pad_adjust`].

use std::f32::consts::{PI, TAU};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Metres in a world unit at scale 1 (3.048 m); the scale in force is
/// `frame_types::world_scale`.
pub const WORLD_UNIT_M: f32 = frame_types::world_scale::BASE_UNIT_M;

/// The nearest the convergence point stands, world units.
pub const MIN_DISTANCE: f32 = 0.5;

/// Low-pass time of the convergence's 1/d, seconds.
const CONVERGE_TAU: f32 = 0.08;

/// A game yaw change this large that we did not write is a reseed (a
/// teleport, a respawn, a scripted turn); smaller ones (aim assist's pull,
/// the unit's turn limits) are the game nudging the aim and are overwritten
/// by the next write, never turned into the rig, or the view would drift.
pub const ABSORB_EPS: f32 = 0.35;

/// The right stick's dead zone (the rest is rescaled to 0..1) and the turn
/// rate at full deflection, radians a second.
const TURN_DEAD: f32 = 0.15;
const TURN_RATE: f32 = 2.1;
/// After a deflection ends (the stick centred or crossed past centre), a
/// push the other way turns nothing until this long (seconds) has passed,
/// so the flick of a release never turns the view back.
pub const TURN_GRACE: f32 = 0.125;
/// A deflection that falls by less than this between two ticks is steady.
const TURN_EPS: f32 = 1e-3;

/// The right stick as a turn rate. The rate follows the deflection now, with
/// no momentum; while the deflection falls it is cut in proportion to how
/// far it has fallen from where the fall began; a push the other way turns
/// nothing until [`TURN_GRACE`] has passed since the stick last pushed the
/// first way. Time is the tick's `dt`, so the turn does not depend on the
/// tick rate.
#[derive(Clone, Copy, Debug, Default)]
struct StickTurn {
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
        let mag = (rx.abs() - TURN_DEAD).max(0.0) / (1.0 - TURN_DEAD);
        let side = if mag > 0.0 { rx.signum() } else { 0.0 };
        let m = side * mag;
        let prev = std::mem::replace(&mut self.prev, m);
        if side == 0.0 || (self.dir != 0.0 && side != self.dir) {
            self.quiet = (self.quiet + dt).min(10.0);
            if side == 0.0 || self.quiet < TURN_GRACE {
                // Centred, or held: the other way is not turned yet.
                if side != 0.0 {
                    self.prev = 0.0;
                }
                return 0.0;
            }
        }
        self.dir = side;
        self.quiet = 0.0;
        let falling = prev != 0.0 && prev.signum() == side && mag < prev.abs() - TURN_EPS;
        let factor = if falling {
            mag / self.peak.max(mag)
        } else {
            self.peak = mag;
            1.0
        };
        // Stick right turns right: the game's yaw falls.
        -m * TURN_RATE * factor * dt
    }
}

/// One Euro filter on one number (Casiez et al.): a low cutoff when slow,
/// rising with speed so a quick flick is not lagged.
#[derive(Clone, Copy, Debug, Default)]
struct OneEuro {
    x: Option<f32>,
    dx: f32,
}

impl OneEuro {
    pub const MIN_CUTOFF: f32 = 2.0;
    const BETA: f32 = 0.6;
    const D_CUTOFF: f32 = 1.0;

    fn alpha(cutoff: f32, dt: f32) -> f32 {
        let tau = 1.0 / (TAU * cutoff);
        1.0 / (1.0 + tau / dt)
    }

    /// One sample through the filter with the slow cutoff `min_cutoff` (Hz).
    fn apply_with(&mut self, v: f32, dt: f32, min_cutoff: f32) -> f32 {
        let Some(prev) = self.x else {
            self.x = Some(v);
            self.dx = 0.0;
            return v;
        };
        let dt = dt.max(1e-4);
        let raw = (v - prev) / dt;
        self.dx += Self::alpha(Self::D_CUTOFF, dt) * (raw - self.dx);
        let cutoff = min_cutoff + Self::BETA * self.dx.abs();
        let out = prev + Self::alpha(cutoff, dt) * (v - prev);
        self.x = Some(out);
        out
    }
}

/// While the weapon is zoomed the hand's angular gain is the reciprocal of
/// the zoom magnification, held between these (docs/extensions/game/
/// vr-head-look.md, "Zoomed aim"): 4x moves the aim a quarter as far as the
/// hand, never more than half and never less than a sixth.
pub const ZOOM_GAIN_MAX: f32 = 0.5;
pub const ZOOM_GAIN_MIN: f32 = 1.0 / 6.0;
/// The One Euro slow cutoff while zoomed, as a fraction of its unzoomed
/// value: a steadier aim for the narrower view.
pub const ZOOM_CUTOFF_SCALE: f32 = 0.4;
/// Seconds the aim's offset from the hand (the gain's leftovers) takes to
/// fall by 1/e once the weapon is unzoomed: the aim returns to the hand
/// without a jump.
pub const ZOOM_RELEASE_TAU: f32 = 0.4;

/// The hand's angular gain at zoom magnification `zoom`: 1 unzoomed (a
/// magnification of 1 or less, or not a number), else `1 / zoom` held to
/// `[ZOOM_GAIN_MIN, ZOOM_GAIN_MAX]`.
pub fn zoom_gain(zoom: f32) -> f32 {
    if !zoom.is_finite() || zoom <= 1.0 {
        return 1.0;
    }
    (1.0 / zoom).clamp(ZOOM_GAIN_MIN, ZOOM_GAIN_MAX)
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
    /// Seconds between the rig the headset was shown and now: the pose in
    /// `head_q` was taken under the rig yaw this long ago (the round trip).
    /// The head's offset is measured against that yaw, not the newest.
    pub pose_lag: f32,
    /// The rig yaw the picture on the headset's display was drawn under
    /// ([`shown_rig`]); the head's offset is measured against it. `None`
    /// (no echo yet) falls back to `pose_lag`.
    pub shown_rig: Option<f32>,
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
    dir: [OneEuro; 3],
    /// The hand's last (azimuth, elevation) in LOCAL, for the zoom's gain.
    last: Option<(f32, f32)>,
    /// The aim minus the hand (azimuth, elevation): what a zoomed gain
    /// below 1 has left behind, decaying once unzoomed.
    offset: (f32, f32),
    stick: StickTurn,
    /// The heading the left stick walks along, relative to the rig: the
    /// head's, held inside [`WALK_DEADBAND_DEG`].
    walk: Option<f32>,
    /// The seated turn toward the head.
    head: HeadTurn,
    /// The rig after each recent tick, oldest first: `(seconds ago, rig)`.
    history: Vec<(f32, f32)>,
}

/// The walk heading follows the head only once the head has turned more
/// than this from it, and then trails it by this much: small head motions
/// never swing the walking direction (less sway, less nausea).
pub const WALK_DEADBAND_DEG: f32 = 5.0;

/// Seated turning: once the head is turned more than this from the rig's
/// forward, the rig turns toward the head until the head is back inside
/// [`HEAD_TURN_STOP_DEG`], so a player who looks down a hall and keeps it in
/// view ends facing their real-world forward and, in game, down the hall.
pub const HEAD_TURN_START_DEG: f32 = 30.0;
/// The rig stops turning once the head is this close to its forward.
pub const HEAD_TURN_STOP_DEG: f32 = 5.0;
/// The rig's turn rate per radian of head turn (1/s).
pub const HEAD_TURN_GAIN: f32 = 1.5;
/// The fastest the rig turns from the head (degrees a second).
pub const HEAD_TURN_MAX_DEG_S: f32 = 90.0;

/// The seated turn toward the head, with the same rule as [`StickTurn`]: the
/// rate follows the offset; once the offset starts to shrink the rate is cut
/// in proportion to how far it has fallen from where the fall began; a turn
/// never crosses zero, and when the offset changes sign the rig stops dead
/// and holds [`TURN_GRACE`] before any turn the other way. Time is the
/// tick's `dt`, so the turn does not depend on the tick rate.
///
/// The offset it is given is the head's against the rig yaw the pose was
/// taken under ([`HandAim::step`]), so the turn the headset has not yet seen
/// is already taken off it.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeadTurn {
    /// Whether the rig is turning (past start, not yet inside stop).
    turning: bool,
    /// Last tick's offset (signed, radians).
    prev: f32,
    /// The offset's size when the current fall began.
    peak: f32,
    /// The side (-1, 0, +1) the turn runs toward.
    dir: f32,
    /// Seconds still to hold after the offset crossed zero.
    hold: f32,
    /// The turn this rig made last tick (size), which shrank the offset by
    /// itself; only a shrink beyond it is the head coming back.
    last: f32,
}

impl HeadTurn {
    /// The rig's turn this tick (radians, +left) toward a head `off`
    /// radians off the rig's forward.
    pub fn step(&mut self, off: f32, dt: f32) -> f32 {
        if !off.is_finite() {
            return 0.0;
        }
        let side = off.signum();
        let mag = off.abs();
        let prev = std::mem::replace(&mut self.prev, off);
        if self.dir != 0.0 && side != self.dir {
            // Crossed zero: stop dead, then hold before the other way.
            self.turning = false;
            self.dir = 0.0;
            self.hold = TURN_GRACE;
            self.last = 0.0;
        }
        if self.hold > 0.0 {
            self.hold = (self.hold - dt).max(0.0);
            return 0.0;
        }
        if mag > HEAD_TURN_START_DEG.to_radians() {
            if !self.turning {
                self.peak = mag;
            }
            self.turning = true;
            self.dir = side;
        } else if mag < HEAD_TURN_STOP_DEG.to_radians() {
            self.turning = false;
            self.dir = 0.0;
        }
        if !self.turning {
            self.last = 0.0;
            return 0.0;
        }
        let falling = prev != 0.0 && prev.signum() == side && mag < prev.abs() - self.last - TURN_EPS;
        let factor = if falling {
            mag / self.peak.max(mag)
        } else {
            self.peak = mag;
            1.0
        };
        let rate = (HEAD_TURN_GAIN * mag).min(HEAD_TURN_MAX_DEG_S.to_radians()) * factor;
        self.last = (rate * dt).min(mag);
        side * self.last
    }
}

/// How many pictures' rig yaws are kept: about two seconds at 72 fps, far
/// beyond the round trip.
const FRAME_RIGS: usize = 144;

/// The rig yaw each stereo picture was drawn under, by frame id, and the
/// frame id the headset last said it is displaying.
#[derive(Debug, Default)]
pub struct FrameRigs {
    rigs: std::collections::VecDeque<(u64, f32)>,
    shown: Option<u64>,
}

impl FrameRigs {
    /// Notes the rig yaw picture `frame` is drawn under. Ids rise within a
    /// stream; one that does not (a new stream) forgets the older ones.
    pub fn record(&mut self, frame: u64, rig: f32) {
        if !rig.is_finite() {
            return;
        }
        if self.rigs.back().is_some_and(|(last, _)| frame <= *last) {
            self.rigs.clear();
            self.shown = None;
        }
        if self.rigs.len() == FRAME_RIGS {
            self.rigs.pop_front();
        }
        self.rigs.push_back((frame, rig));
    }

    /// Notes the picture the headset echoes as on display (`None`: no echo).
    pub fn show(&mut self, frame: Option<u64>) {
        self.shown = frame;
    }

    /// The rig yaw of picture `frame`, if still kept.
    pub fn rig_of(&self, frame: u64) -> Option<f32> {
        self.rigs.iter().rev().find(|(f, _)| *f == frame).map(|(_, r)| *r)
    }

    /// The rig yaw of the picture the headset echoed; `None` with no echo
    /// or a picture no longer (or never) kept.
    pub fn shown_rig(&self) -> Option<f32> {
        self.shown.and_then(|f| self.rig_of(f))
    }
}

static FRAMES: std::sync::Mutex<FrameRigs> =
    std::sync::Mutex::new(FrameRigs { rigs: std::collections::VecDeque::new(), shown: None });

fn frames() -> std::sync::MutexGuard<'static, FrameRigs> {
    FRAMES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The stream drew picture `frame` under rig yaw `rig`.
pub fn note_frame_rig(frame: u64, rig: f32) {
    frames().record(frame, rig);
}

/// A pose post echoed `frame` as the picture on display.
pub fn note_shown(frame: Option<u64>) {
    frames().show(frame);
}

/// The rig yaw of the picture the headset is displaying, from the newest echo.
pub fn shown_rig() -> Option<f32> {
    frames().shown_rig()
}

/// How far back the rig's history reaches, seconds.
const RIG_HISTORY_S: f32 = 1.0;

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
            if change.abs() > ABSORB_EPS {
                rig += change;
            }
        }
        rig += self.stick.step(f.rx, dt);
        if let Some(h) = head_heading(f.head_q) {
            // The head is local to the rig it was shown; the rig has turned
            // since by what the headset has not seen yet: that is not left
            // to turn.
            let unseen = match f.shown_rig.filter(|r| r.is_finite()) {
                Some(shown) => wrap(rig - shown),
                None => self.unseen_turn(rig, f.pose_lag),
            };
            let d = self.head.step(wrap(h - unseen), dt);
            rig += d;
            // The walk heading stays put in the world while the rig turns.
            if let Some(w) = self.walk.as_mut() {
                *w = wrap(*w - d);
            }
        }
        rig = rig.rem_euclid(TAU);
        self.rig = Some(rig);
        self.record_rig(rig, dt);

        let fwd = rotate(f.aim_q, [0.0, 0.0, -1.0]);
        let gain = zoom_gain(f.zoom);
        let cutoff = OneEuro::MIN_CUTOFF * if gain < 1.0 { ZOOM_CUTOFF_SCALE } else { 1.0 };
        let hand = [
            self.dir[0].apply_with(fwd[0], dt, cutoff),
            self.dir[1].apply_with(fwd[1], dt, cutoff),
            self.dir[2].apply_with(fwd[2], dt, cutoff),
        ];
        let local = self.zoomed_aim(hand, gain, dt);
        let dir = norm(to_world(rig, local)).unwrap_or_else(|| norm(to_world(rig, fwd)).unwrap_or([1.0, 0.0, 0.0]));
        let origin = add(f.camera, scale(to_world(rig, f.aim_p), 1.0 / frame_types::world_scale::unit_m()));

        let hit = trace(origin, dir).filter(|d| d.is_finite() && *d > 0.0);
        let want = 1.0 / hit.unwrap_or(f.reach).clamp(MIN_DISTANCE, f.reach.max(MIN_DISTANCE));
        let inv = match self.inv {
            None => want,
            Some(prev) => prev + (1.0 - (-dt / CONVERGE_TAU).exp()) * (want - prev),
        };
        self.inv = Some(inv);
        let distance = 1.0 / inv.max(1e-6);

        let point = add(origin, scale(dir, distance));
        let (yaw, pitch) = angles(f.eye, point);
        self.written = yaw.rem_euclid(TAU);

        let walk = head_heading(f.head_q).map(|h| walk_heading(self.walk, h, WALK_DEADBAND_DEG.to_radians()));
        if walk.is_some() {
            self.walk = walk;
        }
        let rotate = self.walk.map_or(0.0, |h| wrap(rig + h - self.written));
        Output { yaw, pitch, rig, rotate, distance }
    }

    /// Ages the rig history by `dt` and adds `rig`.
    fn record_rig(&mut self, rig: f32, dt: f32) {
        for e in &mut self.history {
            e.0 += dt;
        }
        self.history.retain(|e| e.0 <= RIG_HISTORY_S);
        self.history.push((0.0, rig));
    }

    /// The turn of the rig (+left) since the rig yaw `lag` seconds ago, the
    /// one the pose was taken under; 0 with no history.
    fn unseen_turn(&self, rig: f32, lag: f32) -> f32 {
        if !lag.is_finite() || lag <= 0.0 {
            return 0.0;
        }
        // The newest rig at least `lag` old (else the oldest we have).
        let under = self.history.iter().rev().find(|e| e.0 >= lag).or_else(|| self.history.first());
        under.map_or(0.0, |e| wrap(rig - e.1))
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
                let k = (-dt / ZOOM_RELEASE_TAU).exp();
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
            pose_lag: 0.0,
            shown_rig: None,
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
        assert_eq!(zoom_gain(1.5), ZOOM_GAIN_MAX, "a mild zoom still holds at a half");
        assert_eq!(zoom_gain(2.0), 0.5);
        assert!(close(zoom_gain(3.0), 1.0 / 3.0));
        assert!(close(zoom_gain(4.0), 0.25));
        assert!(close(zoom_gain(6.0), 1.0 / 6.0));
        assert_eq!(zoom_gain(10.0), ZOOM_GAIN_MIN, "never under a sixth");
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
        assert!(close(wrap(a.rig - base), -TURN_RATE * DT), "{}", a.rig - base);
        let b = go(&mut h, &mut f, |_, _| None);
        assert!(close(wrap(b.rig - a.rig), -TURN_RATE * DT), "held: the same rate, no momentum");
        f.rx = 0.1;
        let c = go(&mut h, &mut f, |_, _| None);
        assert!(close(c.rig, b.rig), "inside the dead zone");
    }

    #[test]
    fn a_steady_push_turns_at_the_rate_of_the_deflection() {
        let mut t = StickTurn::default();
        let full = turns(&mut t, &[1.0; 30], DT);
        assert!(full.iter().all(|d| close(*d, -TURN_RATE * DT)), "{full:?}");
        let mut t = StickTurn::default();
        // 0.575 is half deflection once the dead zone is gone.
        let half = turns(&mut t, &[0.575; 10], DT);
        assert!(half.iter().all(|d| close(*d, -0.5 * TURN_RATE * DT)), "{half:?}");
        let mut t = StickTurn::default();
        let left = turns(&mut t, &[-1.0; 3], DT);
        assert!(left.iter().all(|d| close(*d, TURN_RATE * DT)), "{left:?}");
    }

    #[test]
    fn a_falling_deflection_slows_at_once_in_proportion() {
        let mut t = StickTurn::default();
        turns(&mut t, &[1.0; 5], DT);
        // Pulled back to half: the first falling tick is already half of the
        // stick's own rate.
        let a = t.step(0.575, DT);
        assert!(close(a, -0.5 * 0.5 * TURN_RATE * DT), "{a}");
        // Still falling, to a quarter of the peak.
        let b = t.step(0.3625, DT);
        assert!(close(b, -0.25 * 0.25 * TURN_RATE * DT), "{b}");
        // Held there the stick's own rate returns.
        let c = t.step(0.3625, DT);
        assert!(close(c, -0.25 * TURN_RATE * DT), "{c}");
        // Pushed out again: back to the stick.
        let d = t.step(1.0, DT);
        assert!(close(d, -TURN_RATE * DT), "{d}");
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
        assert!(held as f32 * DT > 0.09 && held as f32 * DT <= TURN_GRACE + DT, "{held}");
        assert!(across[held..].iter().all(|d| close(*d, TURN_RATE * DT)), "{across:?}");
        // The same the other way round.
        let mut t = StickTurn::default();
        turns(&mut t, &[-1.0; 5], DT);
        let back = turns(&mut t, &[1.0; 8], DT);
        assert_eq!(back.iter().take_while(|d| **d == 0.0).count(), held);
        assert!(back[held..].iter().all(|d| close(*d, -TURN_RATE * DT)));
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
        assert!(close(t.step(-1.0, DT), TURN_RATE * DT));
        // Pushing the same way again is never held.
        let mut t = StickTurn::default();
        turns(&mut t, &[1.0; 3], DT);
        turns(&mut t, &[0.0], DT);
        assert!(close(t.step(1.0, DT), -TURN_RATE * DT), "same side, straight after centre");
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
        assert!(close(near.distance, MIN_DISTANCE), "floored: {}", near.distance);
        let mut h = HandAim::new();
        let mut f = f;
        go(&mut h, &mut f, |_, _| Some(10.0));
        let one = go(&mut h, &mut f, |_, _| Some(1.0));
        assert!(one.distance > 1.0 && one.distance < 10.0, "eases in: {}", one.distance);
        let miss = HandAim::new().step(&f, |_, _| None);
        assert!(close(miss.distance, f.reach), "a miss converges at the reach");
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

    const D: fn(f32) -> f32 = f32::to_radians;

    /// The rig turned toward a head held `view` radians off rig 0, in a loop
    /// at `hz` ticks a second where the headset sees the rig `lag` seconds
    /// late (the offset is taken against that older rig yaw). Returns the
    /// largest overshoot past `view` and the rig at the end.
    fn follow(view: f32, hz: f32, lag: f32, secs: f32) -> (f32, f32) {
        let dt = 1.0 / hz;
        let (mut rig, mut t, mut over) = (0.0f32, HeadTurn::default(), 0.0f32);
        let mut hist: Vec<f32> = Vec::new();
        for _ in 0..(secs * hz) as usize {
            let back = (lag * hz).round() as usize;
            let seen = if back > 0 && hist.len() >= back { hist[hist.len() - back] } else { 0.0 };
            // The player looks at world `view`; the headset, still showing
            // the rig `seen`, reports the head at view - seen. The offset
            // from the rig as it is: take off what the rig has turned since.
            let reported = view - seen;
            let off = reported - (rig - seen);
            rig += t.step(off, dt);
            hist.push(rig);
            over = over.max(rig - view);
        }
        (over, rig)
    }

    #[test]
    fn a_steady_look_past_thirty_turns_toward_the_head_and_stops_inside_five() {
        let mut t = HeadTurn::default();
        assert_eq!(t.step(D(29.0), 0.1), 0.0, "inside the start: no turn");
        let left = t.step(D(40.0), 0.1);
        assert!((left - 1.5 * D(40.0) * 0.1).abs() < 1e-5, "rate follows the offset: {left}");
        let (over, rig) = follow(D(60.0), 30.0, 0.0, 30.0);
        assert!(over <= 0.0 && D(60.0) - rig < D(5.0), "rig {rig}");
        let mut t = HeadTurn::default();
        assert!(t.step(D(-40.0), 0.1) < 0.0);
        let mut t = HeadTurn::default();
        assert!((t.step(D(170.0), 1.0).abs() - D(90.0)).abs() < 1e-5, "capped");
    }

    #[test]
    fn a_shrinking_offset_slows_the_turn_in_proportion() {
        let mut t = HeadTurn::default();
        t.step(D(60.0), 0.1);
        let part = t.step(D(30.0), 0.1);
        assert!((part - 1.5 * D(30.0) * 0.1 * 0.5).abs() < 1e-5, "{part}");
    }

    #[test]
    fn looking_back_reverses_after_the_grace_and_never_crosses_zero() {
        let mut t = HeadTurn::default();
        t.step(D(50.0), 1.0 / 30.0);
        // The head swings to the other side past thirty: dead stop first.
        let mut ticks = 0;
        loop {
            let d = t.step(D(-50.0), 1.0 / 30.0);
            if d != 0.0 {
                assert!(d < 0.0);
                break;
            }
            ticks += 1;
            assert!(ticks < 60);
        }
        assert!(ticks as f32 / 30.0 >= TURN_GRACE - 1.0 / 30.0, "held {ticks} ticks");
        // A step never goes past the offset.
        let mut t = HeadTurn::default();
        assert!(t.step(D(31.0), 100.0) <= D(31.0));
    }

    #[test]
    fn a_stale_pose_cannot_overshoot() {
        for lag in [0.1, 0.15, 0.2] {
            for hz in [30.0, 60.0] {
                let (over, rig) = follow(D(70.0), hz, lag, 30.0);
                assert!(over <= 1e-4, "lag {lag} hz {hz}: overshoot {over}");
                assert!(D(70.0) - rig < D(5.0), "lag {lag} hz {hz}: rig {rig}");
            }
        }
    }

    #[test]
    fn the_turn_does_not_depend_on_the_tick_rate() {
        let at = |hz: f32| {
            let (mut t, mut rig) = (HeadTurn::default(), 0.0f32);
            for _ in 0..hz as usize {
                rig += t.step(D(60.0) - rig, 1.0 / hz);
            }
            rig
        };
        let (a, b) = (at(30.0), at(120.0));
        assert!((a - b).abs() < D(2.0), "{a} vs {b}");
    }

    #[test]
    fn the_unseen_turn_is_taken_off_the_head_offset() {
        let mut h = HandAim::new();
        let mut f = frame();
        f.pose_lag = 0.1;
        let a = D(50.0) / 2.0;
        f.head_q = [0.0, a.sin(), 0.0, a.cos()];
        // The pose says 50 left; the rig has turned 40 of that since the rig
        // the headset saw: 10 are left, inside the start.
        h.history = vec![(0.2, 0.0), (0.1, 0.0)];
        h.rig = Some(D(40.0));
        h.written = f.game_yaw;
        let out = h.step(&Frame { game_yaw: h.written, ..f }, |_, _| None);
        assert!(close(out.rig, D(40.0)), "no further turn: {}", out.rig);
    }

    #[test]
    fn the_rig_of_the_shown_frame_replaces_the_lag_guess() {
        let a = D(50.0) / 2.0;
        let mut f = frame();
        f.head_q = [0.0, a.sin(), 0.0, a.cos()];
        let run = |shown_rig: Option<f32>, pose_lag: f32| {
            let mut h = HandAim::new();
            h.history = vec![(0.2, 0.0), (0.1, 0.0)];
            h.rig = Some(D(40.0));
            h.written = f.game_yaw;
            h.step(&Frame { shown_rig, pose_lag, ..f }, |_, _| None).rig
        };
        // The headset shows the rig at 0: 40 of the 50 are unseen, 10 left.
        assert!(close(run(Some(0.0), 0.0), D(40.0)), "the echoed rig holds the turn");
        // The echo wins over a lag that says otherwise.
        assert!(close(run(Some(0.0), 0.0), run(Some(0.0), 0.1)));
        // Shown at the rig as it is: all 50 are the head's, the rig turns.
        assert!(run(Some(D(40.0)), 0.1) > D(40.0));
        // No echo: the lag guess decides, with the history.
        assert!(close(run(None, 0.1), D(40.0)));
        assert!(run(None, 0.0) > D(40.0), "no lag, no history used");
    }

    #[test]
    fn frame_rigs_look_up_by_frame_id_and_fall_back_without_an_echo() {
        let mut r = FrameRigs::default();
        assert_eq!(r.shown_rig(), None, "no echo");
        r.record(10, 0.5);
        r.record(11, 0.7);
        r.show(Some(10));
        assert_eq!(r.shown_rig(), Some(0.5));
        r.show(Some(11));
        assert_eq!(r.shown_rig(), Some(0.7));
        r.show(Some(99));
        assert_eq!(r.shown_rig(), None, "a frame never drawn");
        r.record(12, f32::NAN);
        assert_eq!(r.rig_of(12), None, "a non-finite rig is not kept");
        // The oldest go first.
        for i in 0..FRAME_RIGS as u64 + 5 {
            r.record(100 + i, i as f32);
        }
        assert_eq!(r.rig_of(100), None);
        assert_eq!(r.rig_of(100 + FRAME_RIGS as u64 + 4), Some(FRAME_RIGS as f32 + 4.0));
        // Ids that go back are a new stream.
        r.record(1, 2.0);
        assert_eq!(r.rig_of(100 + FRAME_RIGS as u64 + 4), None);
        assert_eq!(r.rig_of(1), Some(2.0));
        assert_eq!(r.shown_rig(), None);
    }

    #[test]
    fn the_walk_heading_holds_inside_five_degrees_and_trails_past_it() {
        let band = WALK_DEADBAND_DEG.to_radians();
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
