//! The VR bench: tune how a weapon is held while seeing the body that holds
//! it, with no test cycle (docs/apps/studio/game-view.md, "VR bench").
//!
//! * A weapon from `content/vr/grips` is given to the player (`sim.give`).
//! * The mirror camera is a third-person `render.view` that follows the
//!   player's unit, front-left at 2.5 m, so the screen shows the body and the
//!   hands on the gun. Off sends `{reset: true}`.
//! * The motion is the live headset, a replayed recording (`vr.replay`, with
//!   a speed) or none.
//! * The hold is a few numbers of the VR tuning (the support hand's reach,
//!   the shoulder, the aim filter), sent live as the whole tuning
//!   (`vr.tuning.set`, merged over the tuning the game held), and saved into
//!   `content/vr/tuning.vr.yaml` with every other line and comment kept.
//! * Each weapon class keeps two hold sets, A and B, and one is in force;
//!   Better, Same or Worse is a verdict on the one in force against the other,
//!   appended as a line of `content/vr/bench/verdicts.jsonl`.
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_proto::RpcError;
use agent_proto_vr::{VrReplayParams, method};
use scenario_edit::geometry::Vec3;
use serde_json::{Value, json};
use workspace::vr_tuning::{Pacing, Tuning};

use super::Play;
use super::camera::Pose;
use super::link::Purpose;
use crate::app::App;
use crate::app::vr_desk::{TuningDesk, dials};

/// The mirror camera's distance from the player, metres, and the height of
/// its eye and of what it looks at. A world unit is 10 ft.
pub const MIRROR_M: f32 = 2.5;
const WORLD_M: f32 = 3.048;
const MIRROR_EYE_M: f32 = 1.5;
const MIRROR_LOOK_M: f32 = 1.1;
/// How far left of the player's facing the camera stands, degrees.
const MIRROR_LEFT_DEG: f32 = 35.0;
const MIRROR_FOV: f32 = 70.0;
/// The most often a following camera is sent.
const MIRROR_EVERY: Duration = Duration::from_millis(50);

/// Where the mirror camera stands round the player: the orbit the VR
/// editor's body view turns. `distance_m` is along the ground, `height_m`
/// the eye's height; it looks at the chest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    /// Degrees left of where the player faces.
    pub azimuth_deg: f32,
    pub distance_m: f32,
    pub height_m: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self { azimuth_deg: MIRROR_LEFT_DEG, distance_m: MIRROR_M, height_m: MIRROR_EYE_M }
    }
}

/// A change to some of an [`Orbit`]'s numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OrbitPatch {
    pub azimuth_deg: Option<f32>,
    pub distance_m: Option<f32>,
    pub height_m: Option<f32>,
}

impl Orbit {
    pub const DISTANCE: (f32, f32) = (0.8, 8.0);
    pub const HEIGHT: (f32, f32) = (0.2, 3.0);

    /// This orbit with `p` applied: the azimuth wraps to -180..180, the
    /// distance and height are held to what the view can show.
    pub fn patched(mut self, p: &OrbitPatch) -> Self {
        if let Some(a) = p.azimuth_deg.filter(|a| a.is_finite()) {
            self.azimuth_deg = (a + 180.0).rem_euclid(360.0) - 180.0;
        }
        if let Some(d) = p.distance_m.filter(|d| d.is_finite()) {
            self.distance_m = d.clamp(Self::DISTANCE.0, Self::DISTANCE.1);
        }
        if let Some(h) = p.height_m.filter(|h| h.is_finite()) {
            self.height_m = h.clamp(Self::HEIGHT.0, Self::HEIGHT.1);
        }
        self
    }

    pub fn json(&self) -> Value {
        json!({
            "azimuth_deg": round(self.azimuth_deg),
            "distance_m": round(self.distance_m),
            "height_m": round(self.height_m),
        })
    }
}

/// The player `sim.give` gives to.
const PLAYER: &str = "player.0";

/// How a weapon is held, as far as the tuning goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    OneHand,
    TwoHand,
    Shoulder,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Self::OneHand => "one_hand",
            Self::TwoHand => "two_hand",
            Self::Shoulder => "shoulder",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::OneHand, Self::TwoHand, Self::Shoulder].into_iter().find(|c| c.name() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    A,
    B,
}

impl Slot {
    pub fn name(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "a" => Some(Self::A),
            "b" => Some(Self::B),
            _ => None,
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Better,
    Same,
    Worse,
}

impl Choice {
    pub fn name(self) -> &'static str {
        match self {
            Self::Better => "better",
            Self::Same => "same",
            Self::Worse => "worse",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Better, Self::Same, Self::Worse].into_iter().find(|c| c.name() == s)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceMode {
    #[default]
    Live,
    Replay,
    None,
}

impl SourceMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Replay => "replay",
            Self::None => "none",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Live, Self::Replay, Self::None].into_iter().find(|m| m.name() == s)
    }
}

/// The numbers a hold is: the support hand's reach (full hold within `in`,
/// none beyond `out`, metres), the shoulder in the head's levelled frame
/// (forward, out, up, metres in world units of 10 ft) and the aim filter (the
/// slow cutoff in Hz, the cutoff's rise with speed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    pub support_in_m: f32,
    pub support_out_m: f32,
    pub shoulder: [f32; 3],
    pub damping_cutoff_hz: f32,
    pub damping_beta: f32,
}

/// A change to some of a hold's numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HoldPatch {
    pub support_in_m: Option<f32>,
    pub support_out_m: Option<f32>,
    pub shoulder: Option<[f32; 3]>,
    pub damping_cutoff_hz: Option<f32>,
    pub damping_beta: Option<f32>,
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 1e5).round() / 1e5
}

impl Hold {
    /// What the tuning (`vr.tuning`'s `tuning`) holds.
    pub fn of(tuning: &Value) -> Option<Self> {
        let f = |s: &str, k: &str| tuning[s][k].as_f64().map(|v| v as f32);
        let shoulder = tuning["arm_ik"]["shoulder_in_head"].as_array()?;
        let [a, b, c] = [0, 1, 2].map(|i| shoulder.get(i).and_then(Value::as_f64).map(|v| v as f32));
        Some(Self {
            support_in_m: f("hand_aim", "fore_grip_in_m")?,
            support_out_m: f("hand_aim", "fore_grip_out_m")?,
            shoulder: [a?, b?, c?],
            damping_cutoff_hz: f("hand_aim", "min_cutoff")?,
            damping_beta: f("hand_aim", "beta")?,
        })
    }

    pub fn patched(mut self, p: &HoldPatch) -> Self {
        self.support_in_m = p.support_in_m.unwrap_or(self.support_in_m);
        self.support_out_m = p.support_out_m.unwrap_or(self.support_out_m);
        self.shoulder = p.shoulder.unwrap_or(self.shoulder);
        self.damping_cutoff_hz = p.damping_cutoff_hz.unwrap_or(self.damping_cutoff_hz);
        self.damping_beta = p.damping_beta.unwrap_or(self.damping_beta);
        self
    }

    pub fn check(&self) -> Result<(), String> {
        let all = [self.support_in_m, self.support_out_m, self.damping_cutoff_hz, self.damping_beta]
            .into_iter()
            .chain(self.shoulder);
        if !all.into_iter().all(f32::is_finite) {
            return Err("every hold value is a finite number".into());
        }
        if self.support_in_m < 0.0 || self.support_out_m < self.support_in_m {
            return Err("support_in_m is 0 or more and support_out_m is at least support_in_m".into());
        }
        if self.damping_cutoff_hz <= 0.0 || self.damping_beta < 0.0 {
            return Err("damping_cutoff_hz is above 0 and damping_beta is 0 or more".into());
        }
        Ok(())
    }

    /// `tuning` with this hold written into it.
    pub fn write(&self, tuning: &mut Value) {
        tuning["hand_aim"]["fore_grip_in_m"] = json!(self.support_in_m);
        tuning["hand_aim"]["fore_grip_out_m"] = json!(self.support_out_m);
        tuning["hand_aim"]["min_cutoff"] = json!(self.damping_cutoff_hz);
        tuning["hand_aim"]["beta"] = json!(self.damping_beta);
        tuning["arm_ik"]["shoulder_in_head"] = json!(self.shoulder);
    }

    /// The edits `workspace::vr_tuning::set_fields` makes to the item.
    pub fn edits(&self) -> Vec<(&'static str, &'static str, String)> {
        let s = self.shoulder;
        vec![
            ("hand_aim", "fore_grip_in_m", format!("{}", self.support_in_m)),
            ("hand_aim", "fore_grip_out_m", format!("{}", self.support_out_m)),
            ("hand_aim", "min_cutoff", format!("{}", self.damping_cutoff_hz)),
            ("hand_aim", "beta", format!("{}", self.damping_beta)),
            ("arm_ik", "shoulder_in_head", format!("[{}, {}, {}]", s[0], s[1], s[2])),
        ]
    }

    pub fn json(&self) -> Value {
        json!({
            "support_in_m": round(self.support_in_m),
            "support_out_m": round(self.support_out_m),
            "shoulder": self.shoulder.map(round),
            "damping_cutoff_hz": round(self.damping_cutoff_hz),
            "damping_beta": round(self.damping_beta),
        })
    }
}

/// The two sets a class keeps and the one in force.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pair {
    pub a: Hold,
    pub b: Hold,
    pub active: Slot,
}

impl Pair {
    pub fn get(&self, slot: Slot) -> Hold {
        match slot {
            Slot::A => self.a,
            Slot::B => self.b,
        }
    }

    fn set(&mut self, slot: Slot, hold: Hold) {
        match slot {
            Slot::A => self.a = hold,
            Slot::B => self.b = hold,
        }
    }
}

/// A weapon of `content/vr/grips`.
#[derive(Clone, Debug, PartialEq)]
pub struct Weapon {
    /// The item's file name: `shotgun`.
    pub name: String,
    /// The full `weap` tag path.
    pub tag: String,
    pub class: Class,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ab {
    /// The other set comes into force.
    Toggle,
    Show(Slot),
    Copy { from: Slot, to: Slot },
}

/// What the bench is asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum BenchOp {
    /// `sim.give` a weapon of the list by name or tag path.
    Give(String),
    Mirror(bool),
    /// Move the mirror camera round the player (the VR editor's orbit).
    Orbit(OrbitPatch),
    Source {
        mode: SourceMode,
        file: Option<String>,
        speed: Option<f64>,
    },
    Play {
        file: Option<String>,
        speed: Option<f64>,
    },
    Stop,
    /// Change a set (the one in force, or `slot`) of a class (the
    /// equipped weapon's, or `class`) and send it.
    Hold {
        class: Option<Class>,
        slot: Option<Slot>,
        patch: HoldPatch,
    },
    Save,
    /// The stream's pacing, in the game with the hold in force.
    Pacing(Pacing),
    /// Values of the tuning by section and key, laid over the game's own;
    /// `controls` is one value, with no key.
    Tuning(Vec<(String, String, Value)>),
    Ab(Ab),
    Verdict {
        choice: Choice,
        note: Option<String>,
    },
}

/// The bench's state.
#[derive(Default)]
pub struct State {
    /// The `content/vr` directory; found upward from the working directory
    /// the first time it is needed.
    pub root: Option<PathBuf>,
    loaded: bool,
    pub weapons: Vec<Weapon>,
    pub equipped: Option<Weapon>,
    /// The tuning the game held when first read (`vr.tuning`).
    base: Option<Value>,
    pub sets: HashMap<Class, Pair>,
    pub mirror: bool,
    /// Where the mirror camera stands round the player.
    pub orbit: Orbit,
    mirror_sent: Option<(Vec3, f32)>,
    mirror_at: Option<Instant>,
    pub source: SourceMode,
    pub file: Option<String>,
    pub speed: f64,
    pub playing: bool,
    /// A `vr.tuning.set` is in flight, and a newer hold waits behind it.
    hold_sent: bool,
    hold_due: bool,
    /// Waiting for `vr.tuning` before the first hold is sent.
    reading: bool,
    /// A change or an A/B step asked for before the tuning was read.
    pending_patch: Option<(Class, Option<Slot>, HoldPatch)>,
    pending_ab: Option<Ab>,
    /// The pacing to send with every hold, once one was asked for; the
    /// tuning's own before.
    pacing: Option<Pacing>,
    /// The rest of the tuning that was changed on the VR page.
    laid: Vec<(String, String, Value)>,
    /// What the game goes by, as far as it said.
    pub(super) pacing_in_force: Option<Pacing>,
    /// Why the game last refused the tuning, until it is told.
    pub(super) refused: Option<String>,
    /// A read nobody asked for by hand: its failure is no error.
    quiet: bool,
    pub line: String,
    pub error: bool,
    /// The verdicts file; `root`'s `bench/verdicts.jsonl` unless set.
    pub verdicts: Option<PathBuf>,
}

/// Apply the same comfort choices as the file reader. A pacing or hold
/// edit also sends this whole document, even with no dial changes.
fn comfort_base(mut base: Value) -> Option<Value> {
    Hold::of(&base)?;
    let saved: Tuning = serde_json::from_value(base.clone()).ok()?;
    let now = dials::fixed(saved);
    if now != saved {
        for (section, key, value) in (TuningDesk { now, saved }).changed() {
            base[section.as_str()][key.as_str()] = value;
        }
    }
    Some(base)
}

#[cfg(test)]
#[test]
fn a_trial_or_pacing_edit_keeps_the_games_own_centre() {
    let mut game = Tuning::default();
    game.stream.inset_ppd = 27.0;
    game.hand_aim.walk_by = workspace::vr_tuning::WalkBy::Hand;
    game.own_body.enabled = false;
    game.arm_ik.enabled = false;
    let mut state = State {
        base: comfort_base(json!(game)),
        pacing: Some(Pacing { max_mbps: 40, ..Pacing::default() }),
        ..Default::default()
    };
    assert_eq!(state.centre(), Some(dials::Centre::Inset(27.0)));
    let sent = state.with_edits();
    assert_eq!(sent["pacing"]["max_mbps"], 40);
    assert_eq!(sent["stream"], json!(game.stream));
    assert_eq!(sent["hand_aim"]["walk_by"], "head");
    assert_eq!(sent["own_body"]["enabled"], true);
    assert_eq!(sent["arm_ik"]["enabled"], true);

    state.laid = vec![
        ("stream".into(), "inset_ppd".into(), json!(18.0)),
        ("stream".into(), "periphery_ppd".into(), json!(4.0)),
    ];
    let sent = state.with_edits();
    assert_eq!(sent["stream"]["inset_ppd"], 27.0);
    assert_eq!(sent["stream"]["periphery_ppd"], 4.0);
    let warp = Tuning::parse("stream:\n  foveation: warp\n").unwrap();
    state.base = comfort_base(json!(warp));
    assert_eq!(state.centre(), Some(dials::Centre::Warp));
    assert_eq!(state.with_edits()["stream"], json!(warp.stream));
}

impl State {
    /// Retain the game's own projection for the entire session, including
    /// a saved-vs-edited trial. Only an inset eye can edit its edges.
    pub(super) fn centre(&self) -> Option<dials::Centre> {
        let stream = &self.base.as_ref()?["stream"];
        if stream["foveation"] == "warp" {
            return Some(dials::Centre::Warp);
        }
        stream["inset_ppd"].as_f64().map(|ppd| dials::Centre::Inset(ppd as f32))
    }

    fn with_edits(&self) -> Value {
        let mut tuning = self.base.clone().unwrap_or_default();
        for (section, key, value) in &self.laid {
            if section == "stream" && (key != "periphery_ppd" || self.centre() == Some(dials::Centre::Warp)) {
                continue;
            }
            if key.is_empty() {
                tuning[section.as_str()] = value.clone();
            } else {
                tuning[section.as_str()][key.as_str()] = value.clone();
            }
        }
        if let Some(pacing) = self.pacing {
            tuning["pacing"] = json!(pacing);
        }
        tuning
    }

    fn say(&mut self, line: impl Into<String>, error: bool) {
        self.line = line.into();
        self.error = error;
    }

    pub(super) fn root(&mut self) -> Option<&Path> {
        if self.root.is_none() {
            let here = std::env::current_dir().ok()?;
            self.root = here
                .ancestors()
                .map(|d| d.join("content/vr"))
                .find(|d| d.join("tuning.vr.yaml").is_file());
        }
        self.root.as_deref()
    }

    fn verdicts_path(&mut self) -> Option<PathBuf> {
        self.verdicts.clone().or_else(|| self.root().map(|r| r.join("bench/verdicts.jsonl")))
    }

    /// The class holds are for: the equipped weapon's, one hand before any.
    pub fn class(&self) -> Class {
        self.equipped.as_ref().map_or(Class::OneHand, |w| w.class)
    }

    fn pair(&mut self, class: Class) -> Option<&mut Pair> {
        let base = Hold::of(self.base.as_ref()?)?;
        Some(self.sets.entry(class).or_insert(Pair { a: base, b: base, active: Slot::A }))
    }

    /// The class in force and its two sets, once the game's tuning is read.
    pub fn current(&self) -> Option<(Class, Pair)> {
        let class = self.class();
        self.sets.get(&class).map(|p| (class, *p))
    }

    /// For `game.status` and `vr.bench.status`.
    pub fn view(&self) -> Value {
        let class = self.class();
        let pair = self.sets.get(&class);
        json!({
            "root": self.root,
            "weapons": self.weapons.iter().map(|w| json!({"name": w.name, "tag": w.tag, "class": w.class.name()})).collect::<Vec<_>>(),
            "equipped": self.equipped.as_ref().map(|w| json!({"name": w.name, "tag": w.tag, "class": w.class.name()})),
            "mirror": self.mirror,
            "orbit": self.orbit.json(),
            "source": {"mode": self.source.name(), "file": self.file, "speed": self.speed, "playing": self.playing},
            "tuning_read": self.base.is_some(),
            "class": class.name(),
            "active": pair.map(|p| p.active.name()),
            "a": pair.map(|p| p.a.json()),
            "b": pair.map(|p| p.b.json()),
            "in_force": pair.map(|p| p.get(p.active).json()),
            "verdicts": self.verdicts.clone().or_else(|| self.root.as_ref().map(|r| r.join("bench/verdicts.jsonl"))),
            "line": self.line,
            "error": self.error,
        })
    }
}

/// The weapons of `root`'s `grips`, by name.
pub fn read_weapons(root: &Path) -> Vec<Weapon> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir(root.join("grips")) else { return out };
    for entry in dir.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".grip.yaml")) else {
            continue;
        };
        let Some(doc) = std::fs::read_to_string(&path).ok().and_then(|t| workspace::vr_grip::parse(&t).ok()) else {
            continue;
        };
        let class = match doc.grip.support {
            Some(s) if s.shoulder.is_some() => Class::Shoulder,
            Some(_) => Class::TwoHand,
            None => Class::OneHand,
        };
        out.push(Weapon { name: name.to_owned(), tag: doc.weapon, class });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The mirror camera for a player's unit at `pos` (world units) facing
/// `yaw` (radians): [`MIRROR_M`] away, front-left, looking at the body.
pub fn mirror_pose(pos: Vec3, yaw: f32) -> Pose {
    orbit_pose(pos, yaw, &Orbit::default())
}

/// The camera on `orbit` round a player's unit at `pos` (world units)
/// facing `yaw` (radians), looking at the chest.
pub fn orbit_pose(pos: Vec3, yaw: f32, orbit: &Orbit) -> Pose {
    let d = orbit.distance_m / WORLD_M;
    let a = yaw + orbit.azimuth_deg.to_radians();
    let eye = [pos[0] + d * a.cos(), pos[1] + d * a.sin(), pos[2] + orbit.height_m / WORLD_M];
    let look = [pos[0], pos[1], pos[2] + MIRROR_LOOK_M / WORLD_M];
    let (dx, dy, dz) = (look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]);
    Pose { eye, yaw: dy.atan2(dx), pitch: dz.atan2(dx.hypot(dy)), fov: MIRROR_FOV }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Play {
    fn bench_blocked(&self, name: &str) -> Option<String> {
        if !self.is_paired() {
            return Some("not paired".into());
        }
        self.require_method(name).err()
    }

    fn bench_fail(&mut self, app: &mut App, why: impl Into<String>) {
        let why = format!("VR bench: {}", why.into());
        app.error(why.clone());
        self.bench.say(why, true);
    }

    /// Once a frame: the weapon list the first time, the camera that
    /// follows the player, and the forgetting when the session is gone.
    pub(super) fn bench_tick(&mut self, app: &mut App, now: Instant) {
        if !self.bench.loaded {
            self.bench.loaded = true;
            self.bench.speed = 1.0;
            if let Some(root) = self.bench.root().map(Path::to_owned) {
                self.bench.weapons = read_weapons(&root);
            }
        }
        if !self.is_paired() {
            let b = &mut self.bench;
            (b.base, b.mirror, b.mirror_sent, b.playing) = (None, false, None, false);
            (b.hold_sent, b.hold_due, b.reading, b.equipped) = (false, false, false, None);
            (b.pacing, b.pacing_in_force, b.refused, b.quiet) = (None, None, None, false);
            b.laid.clear();
            b.sets.clear();
            return;
        }
        if !self.bench.mirror || !self.has_method(agent_proto_render::method::RENDER_VIEW) {
            return;
        }
        if self.bench.mirror_at.is_some_and(|t| now < t + MIRROR_EVERY) {
            return;
        }
        let Some((player, unit)) = app.pairing.player() else { return };
        let horizontal = |v: [f32; 3]| v[0].hypot(v[1]) > 1e-3;
        let face = if horizontal(player.aim) { player.aim } else { unit.forward };
        let (pos, yaw) = (unit.position, face[1].atan2(face[0]));
        if let Some((p, y)) = self.bench.mirror_sent
            && (0..3).all(|i| (p[i] - pos[i]).abs() < 1e-3)
            && (y - yaw).abs() < 0.01
        {
            return;
        }
        self.bench.mirror_sent = Some((pos, yaw));
        self.bench.mirror_at = Some(now);
        self.call(agent_proto_render::method::RENDER_VIEW, orbit_pose(pos, yaw, &self.bench.orbit).params(), Purpose::Control("camera"));
    }

    /// One bench operation.
    pub(super) fn bench_request(&mut self, app: &mut App, op: BenchOp) {
        match op {
            BenchOp::Give(name) => self.bench_give(app, &name),
            BenchOp::Mirror(on) => {
                if on {
                    if let Some(why) = self.bench_blocked(agent_proto_render::method::RENDER_VIEW) {
                        return self.bench_fail(app, why);
                    }
                    self.bench.mirror = true;
                    self.bench.mirror_sent = None;
                    self.bench.mirror_at = None;
                    self.bench.say("Mirror camera on: 2.5 m, front-left of the player", false);
                } else {
                    self.bench.mirror = false;
                    self.bench.mirror_sent = None;
                    if self.is_paired() && self.has_method(agent_proto_render::method::RENDER_VIEW) {
                        self.call(agent_proto_render::method::RENDER_VIEW, json!({"reset": true}), Purpose::Control("camera"));
                    }
                    self.bench.say("Mirror camera off: the game's own view", false);
                }
            }
            BenchOp::Orbit(patch) => {
                self.bench.orbit = self.bench.orbit.patched(&patch);
                // The next tick sends the new stand.
                self.bench.mirror_sent = None;
                self.bench.mirror_at = None;
                let o = self.bench.orbit;
                self.bench.say(
                    format!("Orbit: {:.0} deg, {:.1} m away, {:.1} m up", o.azimuth_deg, o.distance_m, o.height_m),
                    false,
                );
            }
            BenchOp::Source { mode, file, speed } => {
                if mode != SourceMode::Replay && self.bench.playing {
                    self.bench_stop(app);
                }
                self.bench.source = mode;
                if file.is_some() {
                    self.bench.file = file;
                }
                if let Some(s) = speed {
                    self.bench.speed = s.clamp(0.1, 8.0);
                }
                self.bench.say(format!("Motion source: {}", mode.name()), false);
            }
            BenchOp::Play { file, speed } => {
                let Some(file) = file.or_else(|| self.bench.file.clone()).or_else(|| self.vr.picked.clone()) else {
                    return self.bench_fail(app, "name a recording to play (vr.recordings lists them)");
                };
                if let Some(why) = self.bench_blocked(method::VR_REPLAY) {
                    return self.bench_fail(app, why);
                }
                let speed = speed.unwrap_or(self.bench.speed).clamp(0.1, 8.0);
                self.bench.source = SourceMode::Replay;
                self.bench.file = Some(file.clone());
                self.bench.speed = speed;
                let params = VrReplayParams { file, speed: Some(speed), ..Default::default() };
                self.call(method::VR_REPLAY, json!(params), Purpose::Bench("replay"));
            }
            BenchOp::Stop => self.bench_stop(app),
            BenchOp::Hold { class, slot, patch } => self.bench_hold(app, class, slot, patch),
            BenchOp::Save => self.bench_save(app),
            BenchOp::Pacing(pacing) => {
                self.bench.pacing = Some(pacing);
                self.bench_send(app);
            }
            BenchOp::Tuning(laid) => {
                self.bench.laid = laid;
                self.bench_send(app);
            }
            BenchOp::Ab(ab) => self.bench_ab(app, ab),
            BenchOp::Verdict { choice, note } => self.bench_verdict(app, choice, note),
        }
    }

    fn bench_stop(&mut self, app: &mut App) {
        if let Some(why) = self.bench_blocked(method::VR_REPLAY_STOP) {
            return self.bench_fail(app, why);
        }
        self.call(method::VR_REPLAY_STOP, Value::Null, Purpose::Bench("replay-stop"));
    }

    fn bench_give(&mut self, app: &mut App, name: &str) {
        let known = self
            .bench
            .weapons
            .iter()
            .find(|w| w.name == name || w.tag.eq_ignore_ascii_case(name))
            .cloned();
        let weapon = known.unwrap_or_else(|| Weapon { name: name.to_owned(), tag: name.to_owned(), class: Class::OneHand });
        if let Some(why) = self.bench_blocked(agent_proto::sim::method::GIVE) {
            return self.bench_fail(app, why);
        }
        let params = json!({"player": PLAYER, "weapon": weapon.tag});
        self.bench.equipped = Some(weapon);
        self.call(agent_proto::sim::method::GIVE, params, Purpose::Bench("give"));
    }

    /// Reads the game's tuning, once; its answer seeds the sets.
    fn bench_read(&mut self, app: &mut App) {
        if let Some(why) = self.bench_blocked(method::VR_TUNING_SET).or_else(|| self.bench_blocked(method::VR_TUNING)) {
            return self.bench_fail(app, why);
        }
        if !self.bench.reading {
            self.bench.reading = true;
            self.call(method::VR_TUNING, Value::Null, Purpose::Bench("tuning"));
        }
    }

    /// Reads the tuning so a page can show it.
    pub(super) fn bench_read_quietly(&mut self) {
        if self.bench.base.is_none() && !self.bench.reading {
            (self.bench.reading, self.bench.quiet) = (true, true);
            self.call(method::VR_TUNING, Value::Null, Purpose::Bench("tuning"));
        }
    }

    /// Reads the tuning the first time, then sends the hold in force.
    fn bench_send(&mut self, app: &mut App) {
        if self.bench.base.is_none() {
            self.bench.hold_due = true;
            return self.bench_read(app);
        }
        if let Some(why) = self.bench_blocked(method::VR_TUNING_SET) {
            return self.bench_fail(app, why);
        }
        if self.bench.hold_sent {
            self.bench.hold_due = true;
            return;
        }
        let class = self.bench.class();
        let Some(pair) = self.bench.pair(class).copied() else { return };
        let hold = pair.get(pair.active);
        if let Err(why) = hold.check() {
            return self.bench_fail(app, why);
        }
        let mut tuning = self.bench.with_edits();
        hold.write(&mut tuning);
        self.bench.hold_sent = true;
        self.bench.hold_due = false;
        self.call(method::VR_TUNING_SET, json!({"tuning": tuning}), Purpose::Bench("hold"));
    }

    fn bench_hold(&mut self, app: &mut App, class: Option<Class>, slot: Option<Slot>, patch: HoldPatch) {
        let class = class.unwrap_or_else(|| self.bench.class());
        if self.bench.base.is_none() {
            // The first read seeds the sets; this change is applied after it.
            self.bench.pending_patch = Some((class, slot, patch));
            return self.bench_read(app);
        }
        let current = self.bench.class();
        let Some(pair) = self.bench.pair(class) else { return };
        let slot = slot.unwrap_or(pair.active);
        let next = pair.get(slot).patched(&patch);
        if let Err(why) = next.check() {
            return self.bench_fail(app, why);
        }
        pair.set(slot, next);
        let in_force = pair.active == slot;
        if class == current && in_force {
            self.bench_send(app);
        }
    }

    fn bench_ab(&mut self, app: &mut App, ab: Ab) {
        if self.bench.base.is_none() {
            self.bench.pending_ab = Some(ab);
            return self.bench_read(app);
        }
        let class = self.bench.class();
        let Some(pair) = self.bench.pair(class) else { return };
        let mut copied = None;
        match ab {
            Ab::Toggle => pair.active = pair.active.other(),
            Ab::Show(slot) => pair.active = slot,
            Ab::Copy { from, to } => {
                let hold = pair.get(from);
                pair.set(to, hold);
                copied = Some((from, to, pair.active == to));
            }
        }
        match copied {
            Some((from, to, false)) => self.bench.say(format!("Set {} copied to {}", from.name(), to.name()), false),
            _ => self.bench_send(app),
        }
    }

    fn bench_save(&mut self, app: &mut App) {
        let class = self.bench.class();
        let Some(pair) = self.bench.pair(class).copied() else {
            return self.bench_fail(app, "nothing to save: no hold has been read from the game yet");
        };
        let Some(root) = self.bench.root().map(Path::to_owned) else {
            return self.bench_fail(app, "content/vr/tuning.vr.yaml is not found from the working directory");
        };
        let path = root.join("tuning.vr.yaml");
        let hold = pair.get(pair.active);
        let saved = std::fs::read_to_string(&path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|text| workspace::vr_tuning::set_fields(&text, &hold.edits()))
            .and_then(|text| std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display())));
        match saved {
            Ok(()) => {
                app.info(format!("VR bench saved to {}", path.display()));
                self.bench.say(format!("Saved set {} of {} to {}", pair.active.name(), class.name(), path.display()), false);
            }
            Err(why) => self.bench_fail(app, why),
        }
    }

    fn bench_verdict(&mut self, app: &mut App, choice: Choice, note: Option<String>) {
        let class = self.bench.class();
        let Some(pair) = self.bench.pair(class).copied() else {
            return self.bench_fail(app, "no hold to judge: read the tuning first (vr.bench.hold)");
        };
        let Some(path) = self.bench.verdicts_path() else {
            return self.bench_fail(app, "content/vr is not found from the working directory");
        };
        let weapon = self.bench.equipped.as_ref().map(|w| w.name.clone());
        let recording = (self.bench.source == SourceMode::Replay).then(|| self.bench.file.clone()).flatten();
        let mut event = json!({
            "weapon": weapon, "class": class.name(),
            "a": pair.a.json(), "b": pair.b.json(), "active": pair.active.name(),
            "choice": choice.name(), "recording": recording, "t": now_ms(),
        });
        if let Some(note) = note {
            event["note"] = json!(note);
        }
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::OpenOptions::new().create(true).append(true).open(&path))
            .and_then(|mut f| writeln!(f, "{event}"));
        match written {
            Ok(()) => self.bench.say(format!("Verdict {} on set {}", choice.name(), pair.active.name()), false),
            Err(e) => self.bench_fail(app, format!("{}: {e}", path.display())),
        }
    }

    /// The game's answer to a bench call.
    pub(super) fn bench_answer(&mut self, app: &mut App, what: &'static str, result: Result<Value, RpcError>) {
        if matches!(what, "hold" | "tuning") {
            self.bench.hold_sent = false;
            self.bench.reading &= what != "tuning";
        }
        let quiet = what == "tuning" && std::mem::take(&mut self.bench.quiet);
        let reply = match result {
            Ok(v) => v,
            Err(e) => {
                if matches!(what, "hold" | "tuning") {
                    self.bench.refused = Some(e.message.clone());
                }
                let asked = self.bench.hold_due || self.bench.pending_patch.is_some() || self.bench.pending_ab.is_some();
                if quiet && !asked {
                    return;
                }
                if what == "give" {
                    self.bench.equipped = None;
                }
                if what == "tuning" {
                    self.bench.hold_due = false;
                    self.bench.pending_patch = None;
                    self.bench.pending_ab = None;
                }
                return self.bench_fail(app, format!("{what}: {}", e.message));
            }
        };
        match what {
            "give" => {
                let name = self.bench.equipped.as_ref().map(|w| w.name.clone()).unwrap_or_default();
                self.bench.say(format!("Gave {name} to the player"), false);
                self.bench_send(app);
            }
            "tuning" => {
                self.bench.base = reply.get("tuning").cloned().and_then(comfort_base);
                if self.bench.base.is_none() {
                    return self.bench_fail(app, "the game's tuning does not read");
                }
                let pacing = self.bench.base.as_ref().map(|b| b["pacing"].clone());
                self.bench.pacing_in_force = pacing.and_then(|p| serde_json::from_value(p).ok());
                // The set of the class in hand is there to show from now on.
                let class = self.bench.class();
                self.bench.pair(class);
                if let Some((class, slot, patch)) = self.bench.pending_patch.take() {
                    self.bench_hold(app, Some(class), slot, patch);
                }
                if let Some(ab) = self.bench.pending_ab.take() {
                    self.bench_ab(app, ab);
                }
                if self.bench.hold_due {
                    self.bench_send(app);
                }
            }
            "hold" => {
                self.bench.pacing_in_force = self.bench.pacing.or(self.bench.pacing_in_force);
                self.bench.say("Hold in force", false);
                if self.bench.hold_due {
                    self.bench_send(app);
                }
            }
            "replay" => {
                self.bench.playing = true;
                let (file, samples, span) = (&reply["file"], &reply["samples"], &reply["span_s"]);
                self.bench.say(format!("Replaying {file}: {samples} samples, {span} s at x{}", reply["speed"]), false);
            }
            "replay-stop" => {
                self.bench.playing = false;
                self.bench.say(format!("Replay stopped; aim error mean {} deg", reply["aim"]["mean_deg"]), false);
            }
            _ => {}
        }
    }
}
