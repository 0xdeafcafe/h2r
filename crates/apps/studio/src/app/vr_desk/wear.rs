//! The headset that is not there (docs/apps/studio/design/vr.md, "Look"):
//! where somebody stands in the open level, which way the head is turned and
//! where the hands are, and from that the two eyes, the gun, the menu's panel
//! and the HUD. Everything goes by the tuning, as it does in the game, so a
//! change to it shows at once. Plain arithmetic: no game, no renderer.
//!
//! Places of the rig are `[ahead, left, up]` in metres from where the head
//! was when the view was centred, along the way the body faces.

use std::f32::consts::{PI, TAU};

use level_view::wire::Eye;
use vr_grip::VrGripDoc;
use workspace::vr_tuning::{Tuning, WalkBy};

/// A world unit is ten feet.
pub const M: f32 = 3.048;
/// How high a standing player's camera is, in world units.
const STANDS: f32 = crate::play::select::EYE_HEIGHT;
/// How fast the stand-in walks, in world units a second: its own number, about a run.
const WALKS: f32 = 2.25;
/// A push of the stick that is a step, and how near its middle it comes back
/// before the next, as `input_hands::hand_aim` has them.
const STEP_AT: f32 = 0.5;
const STEP_AGAIN: f32 = 0.25;
/// How far up or down a head looks.
const LOOKS: f32 = 1.55;
/// How far a hand is put from the head, in metres.
const ARM: f32 = 0.9;
/// How far a seated head is under a standing one, in metres.
pub const SITS_M: f32 = 0.45;
/// How much higher or lower a floor may be to be walked onto, in world units.
const STEP_UP: f32 = 0.2;
const FALLS: f32 = 40.0;

type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn by(a: V3, k: f32) -> V3 {
    a.map(|v| v * k)
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn long(a: V3) -> f32 {
    dot(a, a).sqrt()
}
fn unit(a: V3, or: V3) -> V3 {
    let l = long(a);
    if l > 1e-6 { by(a, 1.0 / l) } else { or }
}
/// Within half a turn.
fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

/// `v` turned about the unit `axis` by `a` radians.
fn turned(v: V3, axis: V3, a: f32) -> V3 {
    let (s, c) = a.sin_cos();
    add(add(by(v, c), by(cross(axis, v), s)), by(axis, dot(axis, v) * (1.0 - c)))
}

/// Forward, right and up of something that faces `yaw` and looks `pitch` up.
fn axes(yaw: f32, pitch: f32) -> [V3; 3] {
    let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
    let (forward, right) = ([cy * cp, sy * cp, sp], [sy, -cy, 0.0]);
    [forward, right, cross(right, forward)]
}

/// A hand: where it is, and which way it points from where the body faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    pub at: V3,
    pub yaw: f32,
    pub pitch: f32,
}

/// The left hand and the right.
const REST: [Hand; 2] = [Hand { at: [0.46, 0.1, -0.26], yaw: 0.0, pitch: 0.0 }, Hand { at: [0.3, -0.14, -0.28], yaw: 0.0, pitch: 0.0 }];

/// What stands in the picture, to be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Left,
    Right,
    Menu,
    Hud,
    Screen,
}

/// What of the menus shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    #[default]
    Nothing,
    Menu,
    Screen,
}

impl Shows {
    pub const ALL: [Shows; 3] = [Shows::Nothing, Shows::Menu, Shows::Screen];

    pub fn id(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Menu => "menu",
            Self::Screen => "cutscene",
        }
    }

    pub fn parse(id: &str) -> Option<Shows> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// What the stick and the keys ask, each -1 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sticks {
    pub ahead: f32,
    pub left: f32,
    /// To the right.
    pub turn: f32,
}

impl Sticks {
    pub fn still(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wear {
    /// Under the head, on the floor; `None` before it stood anywhere.
    pub feet: Option<V3>,
    /// Which level it stands in.
    pub world: u64,
    /// The way the body faces, in radians from the level's first axis.
    pub heading: f32,
    /// The head, from there.
    pub yaw: f32,
    pub pitch: f32,
    /// How far the head is over where it was centred, in metres.
    pub head_m: f32,
    pub hands: [Hand; 2],
    /// Both eyes are drawn, or the left one.
    pub both: bool,
    /// The HUD's place shows.
    pub hud: bool,
    pub shows: Shows,
    /// The way the panel stands, and how it comes round.
    panel: f32,
    away_s: f32,
    glides: Option<(f32, f32)>,
    /// The stick has stepped and has not come back.
    stepped: bool,
    /// The way walked, from where the body faces.
    walk: Option<f32>,
}

impl Default for Wear {
    fn default() -> Self {
        Self {
            feet: None,
            world: 0,
            heading: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            head_m: 0.0,
            hands: REST,
            both: true,
            hud: true,
            shows: Shows::Nothing,
            panel: 0.0,
            away_s: 0.0,
            glides: None,
            stepped: false,
            walk: None,
        }
    }
}

/// A gun in the hands: its root and its axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gun {
    pub root: V3,
    pub forward: V3,
    pub up: V3,
    /// How much of the left hand is on it, 0 to 1. `None` for a gun that has
    /// no place for one.
    pub left: Option<f32>,
}

impl Wear {
    /// Stand at `feet` of the level `world`, facing `heading`.
    pub fn stand(&mut self, world: u64, feet: V3, heading: f32) {
        (self.world, self.feet, self.heading) = (world, Some(feet), heading);
        (self.yaw, self.pitch, self.walk) = (0.0, 0.0, None);
        self.open_panel();
    }

    /// Where it stands in `world`, if it does.
    pub fn stands_in(&self, world: u64) -> bool {
        self.feet.is_some() && self.world == world
    }

    /// The Menu button held: ahead is where the head looks, and its height
    /// is a standing player's.
    pub fn centre(&mut self) {
        self.heading = wrap(self.heading + self.yaw);
        (self.yaw, self.head_m, self.walk) = (0.0, 0.0, None);
        self.open_panel();
    }

    pub fn sit(&mut self, on: bool) {
        self.head_m = if on { -SITS_M } else { 0.0 };
    }

    /// Hands as they are held to begin with.
    pub fn rest(&mut self) {
        self.hands = REST;
    }

    pub fn show(&mut self, what: Shows) {
        self.shows = what;
        self.open_panel();
    }

    fn open_panel(&mut self) {
        self.panel = wrap(self.heading + self.yaw);
        (self.away_s, self.glides) = (0.0, None);
    }

    pub fn look(&mut self, right: f32, up: f32) {
        self.yaw = wrap(self.yaw - right);
        self.pitch = (self.pitch + up).clamp(-LOOKS, LOOKS);
    }

    /// How far the whole rig is lifted, in metres (`head_pose_server`'s
    /// `eye_lift_for`).
    fn lift(&self, t: &Tuning) -> f32 {
        let e = &t.eye_height;
        (self.head_m + e.lift_m).clamp(-e.below_m, e.above_m) - self.head_m
    }

    /// Whether the head is held at the lowest or the highest the game lets
    /// it be.
    pub fn held_at(&self, t: &Tuning) -> Option<&'static str> {
        let (y, e) = (self.head_m + t.eye_height.lift_m, &t.eye_height);
        if y < -e.below_m {
            Some("As low as the game lets the eyes go")
        } else if y > e.above_m {
            Some("As high as the game lets the eyes go")
        } else {
            None
        }
    }

    /// `r` of the rig, in the level.
    fn place(&self, t: &Tuning, r: V3) -> V3 {
        let [f, right, _] = axes(self.heading, 0.0);
        let centred = add(self.feet.unwrap_or_default(), [0.0, 0.0, STANDS + (r[2] + self.lift(t)) / M]);
        add(centred, add(by(f, r[0] / M), by(right, -r[1] / M)))
    }

    pub fn head(&self, t: &Tuning) -> V3 {
        self.place(t, [0.0, 0.0, self.head_m])
    }

    /// How high the eyes are over the floor, in metres of the level.
    pub fn eyes_m(&self, t: &Tuning) -> f32 {
        STANDS * M + self.head_m + self.lift(t)
    }

    fn head_axes(&self) -> [V3; 3] {
        axes(self.heading + self.yaw, self.pitch)
    }

    /// The eyes that are drawn: the left first, or it alone.
    pub fn eyes(&self, t: &Tuning) -> Vec<Eye> {
        let ([forward, right, up], head) = (self.head_axes(), self.head(t));
        let [l, r, u, d] = t.bench.fov.map(f32::tan);
        let half = t.bench.ipd_m * 0.5 / M;
        let sides: &[f32] = if self.both { &[-1.0, 1.0] } else { &[-1.0] };
        sides.iter().map(|side| Eye { at: add(head, by(right, side * half)), forward, up, lens: [l, r, u, d] }).collect()
    }

    /// An eye's width for its height.
    pub fn shape(t: &Tuning) -> f32 {
        let [l, r, u, d] = t.bench.fov.map(f32::tan);
        ((r - l) / (u - d)).clamp(0.2, 5.0)
    }

    pub fn hand(&self, t: &Tuning, n: usize) -> V3 {
        self.place(t, self.hands[n].at)
    }

    /// Where the shoulder of a hand's arm is.
    pub fn shoulder(&self, t: &Tuning, n: usize) -> V3 {
        let ([f, right, _], head) = (axes(self.heading + self.yaw, 0.0), self.head(t));
        let [ahead, out, up] = t.arm_ik.shoulder_in_head;
        // World units of the head's own level frame.
        let out = if n == 0 { -out } else { out };
        add(add(head, by(f, ahead)), add(by(right, out), [0.0, 0.0, up]))
    }

    /// Move a hand by `by_world` of the level, no further than an arm.
    pub fn move_hand(&mut self, n: usize, by_world: V3) {
        let [f, right, _] = axes(self.heading, 0.0);
        let at = &mut self.hands[n].at;
        let to = [at[0] + dot(by_world, f) * M, at[1] - dot(by_world, right) * M, at[2] + by_world[2] * M];
        let far = long(to);
        *at = if far > ARM { by(to, ARM / far) } else { to };
    }

    pub fn turn_hand(&mut self, n: usize, right: f32, up: f32) {
        let hand = &mut self.hands[n];
        hand.yaw = wrap(hand.yaw - right);
        hand.pitch = (hand.pitch + up).clamp(-LOOKS, LOOKS);
    }

    /// The gun as the right hand holds it by `grip`, turned by the left hand
    /// as far as that one is on it.
    pub fn gun(&self, t: &Tuning, grip: &VrGripDoc) -> Gun {
        let hand = self.hands[1];
        let [forward, _, up] = axes(self.heading + hand.yaw, hand.pitch);
        let at = self.hand(t, 1);
        let roll = grip.barrel.roll_deg.to_radians();
        let mut gun = Gun { root: at, forward, up: turned(up, forward, roll), left: None };
        gun.root = sub(at, gun.of(grip.grip.p));
        let Some(support) = &grip.grip.support else { return gun };
        let palm = support.palm();
        let left = self.hand(t, 0);
        let (near, far) = (t.hand_aim.fore_grip_in_m / M, t.hand_aim.fore_grip_out_m / M);
        let off = long(sub(left, gun.at(palm)));
        let on = ((far - off) / (far - near).max(1e-6)).clamp(0.0, 1.0);
        gun.left = Some(on);
        let (from, to) = (unit(gun.of(sub(palm, grip.grip.p)), forward), unit(sub(left, at), forward));
        let axis = cross(from, to);
        let angle = long(axis).atan2(dot(from, to)) * on;
        if long(axis) > 1e-6 {
            let axis = unit(axis, up);
            (gun.forward, gun.up) = (turned(gun.forward, axis, angle), turned(gun.up, axis, angle));
            gun.root = sub(at, gun.of(grip.grip.p));
        }
        gun
    }

    /// The four corners of the menu's panel or the cutscene's screen, from
    /// the top left round.
    pub fn panel(&self, t: &Tuning) -> Option<[V3; 4]> {
        let m = &t.menu;
        let (away, wide, drop) = match self.shows {
            Shows::Nothing => return None,
            Shows::Menu => (m.distance_m, m.width_m, m.drop_m),
            Shows::Screen => (m.cinema_distance_m, m.cinema_width_m, 0.0),
        };
        let [f, right, _] = axes(self.panel, 0.0);
        let centre = add(add(self.head(t), by(f, away / M)), [0.0, 0.0, -drop / M]);
        Some(corners(centre, right, [0.0, 0.0, 1.0], [wide / M, wide / Self::shape(t) / M]))
    }

    /// Where the pointer comes from and where it meets the panel.
    pub fn laser(&self, t: &Tuning) -> Option<[V3; 2]> {
        let panel = self.panel(t).filter(|_| self.shows == Shows::Menu)?;
        let n = usize::from(!t.menu.dominant_left);
        let hand = self.hands[n];
        let [along, ..] = axes(self.heading + hand.yaw, hand.pitch);
        let from = self.hand(t, n);
        let normal = cross(sub(panel[1], panel[0]), sub(panel[3], panel[0]));
        let far = dot(sub(panel[0], from), normal) / dot(along, normal);
        let far = if far.is_finite() && far > 0.0 { far } else { 1.5 / M };
        Some([from, add(from, by(along, far))])
    }

    /// The four corners of the HUD's plane, which goes with the head.
    pub fn hud(&self, t: &Tuning) -> [V3; 4] {
        let ([f, right, up], h) = (self.head_axes(), &t.hud);
        corners(add(self.head(t), by(f, h.distance_m / M)), right, up, [h.width_m() / M, h.height_m() / M])
    }

    /// A moment of `dt` seconds with the sticks held so. `floor` is the
    /// floor's height under a place, no higher than it. Whether it moved.
    pub fn step(&mut self, t: &Tuning, sticks: Sticks, dt: f32, floor: impl Fn(V3) -> Option<f32>) -> bool {
        let before = *self;
        self.heading = wrap(self.heading + self.stick_turn(t, sticks.turn, dt));
        let face = match t.hand_aim.walk_by {
            WalkBy::Head => self.yaw,
            WalkBy::Hand => self.hands[1].yaw,
        };
        // The way walked is dragged along by the head, past a dead band.
        let band = t.hand_aim.walk_deadband_deg.to_radians();
        let walk = self.walk.map_or(face, |w| {
            let off = wrap(face - w);
            if off.abs() <= band { w } else { wrap(face - band * off.signum()) }
        });
        self.walk = Some(walk);
        if let Some(feet) = self.feet.filter(|_| sticks.ahead != 0.0 || sticks.left != 0.0) {
            let [f, right, _] = axes(self.heading + walk, 0.0);
            let way = add(by(f, sticks.ahead), by(right, -sticks.left));
            let way = by(way, 1.0 / long(way).max(1.0));
            let to = add(feet, by(way, WALKS * dt));
            let under = floor([to[0], to[1], feet[2] + STEP_UP]);
            // Off an edge it stands at the foot of it; with no floor at all
            // it stays where it is.
            if let Some(z) = under.filter(|z| feet[2] - z < FALLS) {
                self.feet = Some([to[0], to[1], z]);
            }
        }
        self.follow(t, dt);
        *self != before
    }

    fn stick_turn(&mut self, t: &Tuning, x: f32, dt: f32) -> f32 {
        let a = &t.hand_aim;
        let step = a.turn_step_deg.to_radians();
        if step > 0.0 {
            let turns = x.abs() >= STEP_AT && !self.stepped;
            self.stepped = turns || self.stepped && x.abs() > STEP_AGAIN;
            return if turns { -x.signum() * step } else { 0.0 };
        }
        let mag = (x.abs() - a.turn_dead).max(0.0) / (1.0 - a.turn_dead);
        -x.signum() * mag * a.turn_rate * dt
    }

    /// The panel comes round when it was out of view long enough.
    fn follow(&mut self, t: &Tuning, dt: f32) {
        if self.shows == Shows::Nothing {
            return;
        }
        let m = &t.menu;
        let face = wrap(self.heading + self.yaw);
        if let Some((from, s)) = self.glides {
            let s = s + dt / m.follow_glide_s;
            let ease = s.min(1.0) * s.min(1.0) * (3.0 - 2.0 * s.min(1.0));
            self.panel = wrap(from + wrap(face - from) * ease);
            self.glides = (s < 1.0).then_some((from, s));
            return;
        }
        let ([looks, ..], [stands, ..]) = (self.head_axes(), axes(self.panel, 0.0));
        let out = dot(looks, stands).clamp(-1.0, 1.0).acos() > m.follow_view_deg.to_radians();
        self.away_s = if out { self.away_s + dt } else { 0.0 };
        if self.away_s >= m.follow_delay_s {
            (self.away_s, self.glides) = (0.0, Some((self.panel, 0.0)));
        }
    }

    /// Something still goes on by itself: the picture is to be drawn again.
    pub fn moves(&self) -> bool {
        self.glides.is_some() || self.away_s > 0.0
    }

    /// The way walked, as a line on the floor ahead of the feet.
    pub fn way(&self, t: &Tuning) -> Option<[V3; 2]> {
        let feet = add(self.feet?, [0.0, 0.0, 0.01]);
        let face = self.walk.unwrap_or(match t.hand_aim.walk_by {
            WalkBy::Head => self.yaw,
            WalkBy::Hand => self.hands[1].yaw,
        });
        let [f, ..] = axes(self.heading + face, 0.0);
        Some([add(feet, by(f, 0.35)), add(feet, by(f, 1.2))])
    }
}

/// Across by `wide` and up by `high` round `centre`, from the top left round.
fn corners(centre: V3, right: V3, up: V3, [wide, high]: [f32; 2]) -> [V3; 4] {
    [[-0.5, 0.5], [0.5, 0.5], [0.5, -0.5], [-0.5, -0.5]].map(|[x, y]| add(centre, add(by(right, x * wide), by(up, y * high))))
}

impl Gun {
    /// A way of the gun's own frame, in the level.
    fn of(&self, v: V3) -> V3 {
        let left = cross(self.up, self.forward);
        add(by(self.forward, v[0]), add(by(left, v[1]), by(self.up, v[2])))
    }

    /// A place of the gun's own frame, in the level.
    pub fn at(&self, p: V3) -> V3 {
        add(self.root, self.of(p))
    }

    /// A place of the level, in the gun's own frame.
    pub fn on(&self, p: V3) -> V3 {
        let d = sub(p, self.root);
        [dot(d, self.forward), dot(d, cross(self.up, self.forward)), dot(d, self.up)]
    }
}

/// Where `p` is in what `eye` sees, 0 to 1 from the top left; `None` behind
/// it.
pub fn seen(eye: &Eye, p: V3) -> Option<[f32; 2]> {
    let d = sub(p, eye.at);
    let deep = dot(d, eye.forward);
    if deep < 0.01 {
        return None;
    }
    let ([l, r, u, b], right) = (eye.lens, cross(eye.forward, eye.up));
    let (x, y) = (dot(d, right) / deep, dot(d, eye.up) / deep);
    Some([(x - l) / (r - l), (u - y) / (u - b)])
}

/// How far a drag of `by_uv` over what `eye` sees moves something at `p`.
pub fn dragged(eye: &Eye, p: V3, by_uv: [f32; 2]) -> V3 {
    let ([l, r, u, b], right) = (eye.lens, cross(eye.forward, eye.up));
    let deep = dot(sub(p, eye.at), eye.forward).max(0.01);
    add(by(right, by_uv[0] * (r - l) * deep), by(eye.up, -by_uv[1] * (u - b) * deep))
}

#[cfg(test)]
#[path = "wear_tests.rs"]
mod tests;
