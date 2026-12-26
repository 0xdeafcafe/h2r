//! The Pose page (docs/apps/studio/pose-studio.md): one rigged character of
//! the map the Tags tool shows, its bones posed by hand, its mouth opened by
//! a slider or a sound's lip-sync curve, and the result drawn. The page
//! (`ui::pose`) and `pose.*` (`api::pose`) both call the functions
//! here, so they are one path.
//!
//! **The pose is a document.** Opening a character starts a one-frame base
//! animation document on its graph's skeleton ([`App::anim_new_pose`]);
//! every bone edit keys frame 0 of it through the animation editor's own
//! keying ([`key_values`], [`edit_range`]), so undo is the document's undo
//! and the picture is the document sampled on the character's model
//! ([`App::anim_doc_pose_mouth`]), with the mouth over it. A character
//! keeps its document while the page lives, so switching back finds the
//! pose as it was left.
//!
//! **Mirror.** Left and right bones are paired by a side word in their
//! names (`l`/`left` against `r`/`right`, [`opposite_name`]). A mirrored
//! bone takes its source's turn from rest, reflected across the model's
//! left-right plane (y = 0; Halo models face +x with +y to their left), on
//! its own rest ([`mirror_values`]); a bone with no side mirrors itself.
//!
//! **Presets** are named poses kept under the data root
//! (`studio/pose-presets.json`), bone by bone by name, so a preset made on
//! one character applies to another whose bones share the names.

use std::collections::HashMap;
use std::path::PathBuf;

use anim_edit::{Gesture, Node};
use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview;
use serde::{Deserialize, Serialize};
use tags::anim_keys::Kind;
use tags::anim_sample::{NodeDefault, hamilton};
use tags::object::Context;

use super::App;
use super::anim::{
    AnimError, FacePose, FaceWeight, PoseModel, RangeEdit, channel_value, edit_range, key_values, node_label,
    parent_of, tracks, tree_order,
};

/// The name of every pose document.
pub const DOC_NAME: &str = "pose";

/// Where presets are kept, under the data root.
pub const PRESETS_FILE: &str = "studio/pose-presets.json";

/// How much of the picture's half-height a framed character fills.
pub const FILL: f32 = 0.85;

/// The character on the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Character {
    /// The object tag posed (a biped, a vehicle...).
    pub object: TagId,
    pub name: String,
    /// Its group, four letters (`bipd`).
    pub group: String,
    /// The map it was opened on, as the Tags tool named it.
    pub map: Option<String>,
    /// The animation graph its model names.
    pub graph: TagId,
    /// The pose document.
    pub doc: u64,
    /// Its render model's rest pose: what an unkeyed bone shows.
    pub rest: Vec<NodeDefault>,
}

/// An object of the map the picker offers: its model names a graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterRow {
    pub object: TagId,
    pub name: String,
    pub group: String,
    pub graph: TagId,
}

/// A searchable list a dialog shows: open, its query and its rows.
pub struct Picker<T> {
    pub open: bool,
    pub query: String,
    pub rows: Option<Result<Vec<T>, String>>,
}

impl<T> Default for Picker<T> {
    fn default() -> Self {
        Self { open: false, query: String::new(), rows: None }
    }
}

/// One group of the character picker.
pub struct Group<'a> {
    pub label: &'static str,
    pub rows: Vec<&'a CharacterRow>,
}

/// A group's heading, by object group.
pub fn group_label(group: &str) -> &'static str {
    match group {
        "bipd" => "Bipeds",
        "vehi" => "Vehicles",
        "crea" => "Creatures",
        "weap" => "Weapons",
        "mach" => "Machines",
        "ctrl" => "Controls",
        "scen" => "Scenery",
        "bloc" => "Crates",
        _ => "Other objects",
    }
}

/// Every word of `query` (any case) is in the row's name or group.
fn matches(name: &str, group: &str, query: &str) -> bool {
    let hay = format!("{} {} {}", name.to_lowercase(), group, group_label(group).to_lowercase());
    query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

/// The rows that match `query`, by group (bipeds first), each by name.
pub fn grouped<'a>(rows: &'a [CharacterRow], query: &str) -> Vec<Group<'a>> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    let mut sorted: Vec<&CharacterRow> = rows.iter().filter(|r| matches(&r.name, &r.group, query)).collect();
    let rank = |g: &str| ["bipd", "crea", "vehi", "weap"].iter().position(|x| *x == g).unwrap_or(9);
    sorted.sort_by(|a, b| (rank(&a.group), group_label(&a.group), &a.name).cmp(&(rank(&b.group), group_label(&b.group), &b.name)));
    for row in sorted {
        let label = group_label(&row.group);
        match groups.last_mut() {
            Some(g) if g.label == label => g.rows.push(row),
            _ => groups.push(Group { label, rows: vec![row] }),
        }
    }
    groups
}

/// A camera angle the stage's buttons and `pose.render {view}` name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Angle {
    Front,
    Side,
    ThreeQuarter,
    Back,
}

impl Angle {
    pub const ALL: [Angle; 4] = [Angle::Front, Angle::Side, Angle::ThreeQuarter, Angle::Back];

    pub fn name(self) -> &'static str {
        match self {
            Angle::Front => "front",
            Angle::Side => "side",
            Angle::ThreeQuarter => "three_quarter",
            Angle::Back => "back",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Angle::Front => "Front",
            Angle::Side => "Side",
            Angle::ThreeQuarter => "3/4",
            Angle::Back => "Back",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == name)
    }

    /// The orbit: Halo models face +x, so the front view looks back along
    /// it and the side view from the character's left (+y).
    pub fn yaw_pitch(self) -> (f32, f32) {
        match self {
            Angle::Front => (0.0, 0.08),
            Angle::Side => (std::f32::consts::FRAC_PI_2, 0.08),
            Angle::ThreeQuarter => (std::f32::consts::FRAC_PI_4, 0.3),
            Angle::Back => (std::f32::consts::PI, 0.08),
        }
    }
}

/// The stage's orbit: angles, a zoom over the framed distance, a pan of the
/// target, and the bounds it frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    /// The distance over the framed one: below 1 is nearer.
    pub zoom: f32,
    /// The target's offset from the framed centre, model units.
    pub pan: [f32; 3],
    /// What is framed: the posed bounds when the character opened or F
    /// was last pressed, so the camera does not drift as bones move.
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

impl Default for View {
    fn default() -> Self {
        Self::angle(Angle::ThreeQuarter)
    }
}

impl View {
    pub fn angle(angle: Angle) -> Self {
        let (yaw, pitch) = angle.yaw_pitch();
        Self { yaw, pitch, zoom: 1.0, pan: [0.0; 3], bounds: None }
    }

    /// The angle named, keeping what is framed.
    pub fn turn_to(&mut self, angle: Angle) {
        (self.yaw, self.pitch) = angle.yaw_pitch();
    }

    /// Frame a ball of `radius` round `centre` (a bone, Shift+F): no zoom,
    /// no pan.
    pub fn frame_on(&mut self, centre: [f32; 3], radius: f32) {
        self.bounds = Some((centre.map(|c| c - radius), centre.map(|c| c + radius)));
        self.zoom = 1.0;
        self.pan = [0.0; 3];
    }

    /// The camera as it starts (`0`): the three-quarter view, framing what
    /// it framed.
    pub fn reset(&mut self) {
        let bounds = self.bounds;
        *self = View { bounds, ..View::default() };
    }

    /// Nearer or farther by `factor`, keeping the point `offset` points
    /// from the picture's centre (`height` points tall) under the pointer.
    pub fn zoom_toward(&mut self, camera: &Camera, factor: f32, offset: [f32; 2], height: f32) {
        let before = self.zoom;
        self.zoom_by(factor);
        let f = self.zoom / before;
        let units = 2.0 * camera.distance * (camera.fov_y * 0.5).tan() / height.max(1.0);
        let [_, right, up] = camera.basis();
        for k in 0..3 {
            self.pan[k] += (right[k] * offset[0] - up[k] * offset[1]) * units * (1.0 - f);
        }
    }

    /// Frame `bounds` again: no zoom, no pan.
    pub fn frame(&mut self, bounds: Option<([f32; 3], [f32; 3])>) {
        self.bounds = bounds.or(self.bounds);
        self.zoom = 1.0;
        self.pan = [0.0; 3];
    }

    /// The camera for a `size` picture of `model`, framing the view's
    /// bounds (the model's own when it has none).
    pub fn camera(&self, model: &PoseModel, size: [u32; 2]) -> Camera {
        let bounds = self.bounds.or(model.bounds).unwrap_or(([-0.5; 3], [0.5; 3]));
        let mut camera = preview::framing_fill(bounds, self.yaw, self.pitch, size, FILL);
        camera.distance = (camera.distance * self.zoom).max(1e-3);
        camera.target = std::array::from_fn(|k| camera.target[k] + self.pan[k]);
        camera
    }

    /// Orbit by a drag of `dx`, `dy` points: right turns the camera round
    /// to the left, down looks from higher.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.01;
        self.pitch = (self.pitch + dy * 0.01).clamp(-1.45, 1.45);
    }

    /// Nearer (`factor` below 1) or farther, within reason.
    pub fn zoom_by(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.zoom = (self.zoom * factor).clamp(0.05, 20.0);
        }
    }

    /// Slide the target across the view by `dx`, `dy` points of a
    /// `height` point picture seen by `camera`: the picture follows the
    /// pointer.
    pub fn pan_by(&mut self, camera: &Camera, dx: f32, dy: f32, height: f32) {
        let units = 2.0 * camera.distance * (camera.fov_y * 0.5).tan() / height.max(1.0);
        let [_, right, up] = camera.basis();
        for k in 0..3 {
            self.pan[k] += -right[k] * dx * units + up[k] * dy * units;
        }
    }

    /// Move `self` toward `goal` by `t` (0 to 1): the stage's damping.
    /// Yaw goes the short way round.
    pub fn ease_to(&mut self, goal: &View, t: f32) {
        let t = t.clamp(0.0, 1.0);
        let turn = std::f32::consts::TAU;
        let dyaw = (goal.yaw - self.yaw + std::f32::consts::PI).rem_euclid(turn) - std::f32::consts::PI;
        self.yaw += dyaw * t;
        self.pitch += (goal.pitch - self.pitch) * t;
        self.zoom += (goal.zoom - self.zoom) * t;
        for k in 0..3 {
            self.pan[k] += (goal.pan[k] - self.pan[k]) * t;
        }
        self.bounds = goal.bounds;
    }

    /// Whether `self` is within a hair of `goal`.
    pub fn settled(&self, goal: &View) -> bool {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let turn = std::f32::consts::TAU;
        let yaw = (goal.yaw - self.yaw + std::f32::consts::PI).rem_euclid(turn) - std::f32::consts::PI;
        yaw.abs() < 1e-4
            && close(self.pitch, goal.pitch)
            && close(self.zoom, goal.zoom)
            && (0..3).all(|k| close(self.pan[k], goal.pan[k]))
    }
}


/// The mouth: its weight, and the sound it was read from when it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mouth {
    /// 0 closed to 1 open.
    pub weight: f32,
    /// The sound whose curve gave the weight, and its name.
    pub sound: Option<(TagId, String)>,
    /// Where in the sound, ms.
    pub at_ms: u64,
    /// The sound's curve, read: its length in 30 Hz ticks, and the byte
    /// the instant takes (`None` past the end or unvoiced).
    pub ticks: Option<usize>,
    pub byte: Option<u8>,
}

/// A named pose, bone by bone by name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    /// The character it was made on.
    pub from: String,
    pub nodes: Vec<PresetNode>,
}

/// One bone of a preset: its keyed channels, local.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetNode {
    pub node: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<[f32; 3]>,
}

/// The Pose page's state.
#[derive(Default)]
pub struct PoseStudio {
    pub character: Option<Character>,
    /// The bone selected, by node index.
    pub selected: Option<usize>,
    pub mouth: Mouth,
    pub view: View,
    /// What the character stands against (`app::pose_background`).
    pub background: super::pose_background::Background,
    /// The map whose sky the Sky background draws; `None` the character's
    /// own map ([`App::pose_sky_map`]).
    pub sky: Option<String>,
    /// The Sky background's map picker (its rows unused: the source's maps).
    pub skies: Picker<String>,
    /// The map whose level the Level background draws; `None` the
    /// character's own map ([`App::pose_level_map`]).
    pub level: Option<String>,
    /// The Level background's map picker (the skies' dialog, for a level).
    pub levels: Picker<String>,
    /// Where the Level background stands the character; `None` the
    /// level's first spot (`app::pose_spots`).
    pub spot: Option<super::pose_spots::Spot>,
    /// The Level card's name for the spot it saves.
    pub spot_name: String,
    /// The stage's light: its rig and the preset or saved rig it came
    /// from (`app::stage_light`).
    pub light: super::stage_light::StageLight,
    pub characters: Picker<CharacterRow>,
    /// Every map's characters, for the picker with no map open
    /// (`app::pose_catalog`).
    pub catalog: super::pose_catalog::Catalog,
    /// The picker's pictures (`app::pose_thumbs`).
    pub thumbs: super::pose_thumbs::Thumbs,
    pub sounds: Picker<(TagId, String)>,
    /// The last command's outcome, or why it was refused.
    pub said: Option<Result<String, String>>,
    /// Each character's pose document, by map and object.
    docs: HashMap<(Option<String>, TagId), u64>,
    /// The drafts Save as animation made (`app::pose_clip`).
    pub(super) clips: super::pose_clip::PoseClips,
    /// Read from the data root on first use.
    presets: Option<Result<Vec<Preset>, String>>,
    /// What a drag on the selected bone's handle does.
    pub tool: Tool,
    /// The axes the Rotate and Move gizmos turn and move along.
    pub space: Space,
    /// The bones' points and lines hidden on the stage (`H`).
    pub bones_hidden: bool,
    /// The columns: the tab each shows, the right one folded to its rail,
    /// the left one's drawer open over the stage on a narrow page.
    pub panels: Panels,
    /// Hands and feet held where they are while other bones move.
    pub pins: Vec<Pin>,
    /// Each limb's pole, by the bone ending it: where its elbow or knee
    /// points.
    pub poles: HashMap<usize, [f32; 3]>,
    /// The Look tool's point, model space.
    pub look: Option<[f32; 3]>,
    /// What drew the stage's picture last, as its renderer's chip says
    /// (`app::pose_stage`).
    pub shown: super::pose_stage::Shown,
    /// What the game's renderer answers the character's emblem names with
    /// (`HostObjects::set_emblem`): the executable's, read with its tables
    /// (`App::install_retail_tables`).
    pub host_emblem: Option<game_render::native_objects_glue::host::HostEmblem>,
}

/// What a drag on the selected bone's handle does (docs/apps/studio/
/// pose-studio.md, "Controls").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Rings on the bone: turn it (E).
    #[default]
    Rotate,
    /// Arrows: move it, or on a hand or a foot reach the limb to it by IK
    /// (W).
    Move,
    /// A point in front of the face the head and neck turn to (Q).
    Look,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Rotate, Tool::Move, Tool::Look];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Rotate => "rotate",
            Tool::Move => "move",
            Tool::Look => "look",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tool::Rotate => "Rotate",
            Tool::Move => "Move",
            Tool::Look => "Look",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
}

/// The gizmo's axes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    #[default]
    Local,
    World,
}

/// The left column's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeftTab {
    #[default]
    Bones,
    Poses,
}

impl LeftTab {
    pub const ALL: [LeftTab; 2] = [LeftTab::Bones, LeftTab::Poses];

    pub fn label(self) -> &'static str {
        match self {
            LeftTab::Bones => "Bones",
            LeftTab::Poses => "Poses",
        }
    }
}

/// The right column's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RightTab {
    #[default]
    Bone,
    Look,
}

impl RightTab {
    pub const ALL: [RightTab; 2] = [RightTab::Bone, RightTab::Look];

    pub fn label(self) -> &'static str {
        match self {
            RightTab::Bone => "Bone",
            RightTab::Look => "Look",
        }
    }
}

/// The page's columns (`pose.panel`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Panels {
    pub left: LeftTab,
    pub right: RightTab,
    /// The right column folded to its rail (Cmd+Alt+0).
    pub right_folded: bool,
    /// On a page under 760 wide, the left column's tab open as a drawer
    /// over the stage.
    pub drawer: Option<LeftTab>,
    /// Cmd+S asked for the pose to be saved: the Poses tab's name field
    /// takes the keys once.
    pub save_asked: bool,
}

/// A hand or a foot held in place (`P`): IK keeps it at `at` (model
/// space) while the pelvis or spine moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub end: usize,
    pub at: [f32; 3],
}

fn refused(why: impl Into<String>) -> AnimError {
    AnimError::Refused(why.into())
}

fn id_text(id: TagId) -> String {
    format!("{:#010x}", id.0)
}

// ---------------------------------------------------------------------
// Left and right.

/// Whether `word` names a side, and which: `Some(true)` for left.
pub(super) fn side_of(word: &str) -> Option<bool> {
    match word.to_ascii_lowercase().as_str() {
        "l" | "left" | "lf" => Some(true),
        "r" | "right" | "rt" => Some(false),
        _ => None,
    }
}

/// `word` for the other side, in the same case.
fn swap_side(word: &str, left: bool) -> String {
    let other = match (word.to_ascii_lowercase().as_str(), left) {
        ("l", _) => "r",
        ("r", _) => "l",
        ("lf", _) => "rt",
        ("rt", _) => "lf",
        (_, true) => "right",
        (_, false) => "left",
    };
    if word.chars().all(|c| c.is_ascii_uppercase()) {
        other.to_ascii_uppercase()
    } else if word.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        let mut s = other.to_owned();
        s[..1].make_ascii_uppercase();
        s
    } else {
        other.to_owned()
    }
}

/// The name of the bone on the other side: the first side word of `name`
/// (words split at spaces, `_`, `-` and `.`) swapped, or a leading
/// `left`/`right` run into the next word (`LeftArm`). `None` for a bone
/// with no side.
pub fn opposite_name(name: &str) -> Option<String> {
    let mut start = 0;
    for (i, c) in name.char_indices().chain(std::iter::once((name.len(), ' '))) {
        if matches!(c, ' ' | '_' | '-' | '.') {
            let word = &name[start..i];
            if let Some(left) = side_of(word) {
                return Some(format!("{}{}{}", &name[..start], swap_side(word, left), &name[i..]));
            }
            // A side run into its word: `LeftArm`, `rightHand`.
            for (prefix, left) in [("left", true), ("right", false)] {
                if word.len() > prefix.len() && word.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix)) {
                    let swapped = swap_side(&word[..prefix.len()], left);
                    return Some(format!("{}{}{}{}", &name[..start], swapped, &word[prefix.len()..], &name[i..]));
                }
            }
            start = i + c.len_utf8();
        }
    }
    None
}

/// The bone on the other side of `node`: the node named [`opposite_name`]
/// (any case). `None` for a bone with no side or no partner.
pub fn opposite(nodes: &[Node], node: usize) -> Option<usize> {
    let want = opposite_name(nodes.get(node)?.name.as_deref()?)?;
    nodes
        .iter()
        .position(|n| n.name.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(&want)))
        .filter(|&o| o != node)
}

// ---------------------------------------------------------------------
// Quaternions, `[x, y, z, w]`, composed as the engine does ([`hamilton`]).

pub(super) const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

pub(super) fn conj([x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [-x, -y, -z, w]
}

pub(super) fn unit(q: [f32; 4]) -> [f32; 4] {
    let l = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if l > 1e-12 && l.is_finite() { q.map(|v| v / l) } else { IDENTITY }
}

/// `v` turned by `q`.
pub(super) fn rotate(q: [f32; 4], [x, y, z]: [f32; 3]) -> [f32; 3] {
    let [a, b, c, _] = hamilton(hamilton(q, [x, y, z, 0.0]), conj(q));
    [a, b, c]
}

/// The turn `q` seen in a mirror across the y = 0 plane.
fn reflect([x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [-x, y, -z, w]
}

/// Each node's model-space rotation from its local ones, parents first.
fn world_rotations(nodes: &[Node], local: impl Fn(usize) -> [f32; 4]) -> Vec<[f32; 4]> {
    let mut world = vec![IDENTITY; nodes.len()];
    for (i, _) in tree_order(nodes) {
        world[i] = match parent_of(nodes, i) {
            Some(p) => unit(hamilton(world[p], local(i))),
            None => local(i),
        };
    }
    world
}

/// The keys that mirror a pose: for each `(target, source)` of `pairs`,
/// the target's rotation and translation so that it is the source's turn
/// and move from rest, reflected across the model's y = 0 plane, on the
/// target's own rest. `local` holds every node's current local rotation
/// and translation; `rest` the model's rest. Nodes are walked parents
/// first, so a mirrored parent carries its children as they were.
pub fn mirror_values(
    nodes: &[Node],
    rest: &[NodeDefault],
    local: &[([f32; 4], [f32; 3])],
    pairs: &[(usize, usize)],
) -> Vec<(usize, Kind, [f32; 4])> {
    let n = nodes.len().min(rest.len()).min(local.len());
    if n < nodes.len() {
        return Vec::new();
    }
    let current = world_rotations(nodes, |i| local[i].0);
    let at_rest = world_rotations(nodes, |i| rest[i].rotation);
    let source: HashMap<usize, usize> = pairs.iter().copied().filter(|&(t, s)| t < n && s < n).collect();
    let mut placed = vec![IDENTITY; n];
    let mut out = Vec::new();
    for (i, _) in tree_order(nodes) {
        let parent = parent_of(nodes, i).map(|p| placed[p]);
        let Some(&s) = source.get(&i) else {
            placed[i] = parent.map_or(local[i].0, |p| unit(hamilton(p, local[i].0)));
            continue;
        };
        // The source's turn from rest, in the model frame, reflected.
        let turn = unit(hamilton(current[s], conj(at_rest[s])));
        let world = unit(hamilton(reflect(turn), at_rest[i]));
        let rotation = parent.map_or(world, |p| unit(hamilton(conj(p), world)));
        // The source's move from rest, in the model frame, reflected, in
        // the target's new parent frame.
        let from = parent_of(nodes, s).map_or(IDENTITY, |p| current[p]);
        let moved = rotate(from, std::array::from_fn(|k| local[s].1[k] - rest[s].translation[k]));
        let back = rotate(conj(parent.unwrap_or(IDENTITY)), [moved[0], -moved[1], moved[2]]);
        let t: [f32; 3] = std::array::from_fn(|k| rest[i].translation[k] + back[k]);
        placed[i] = world;
        out.push((i, Kind::Rotation, rotation));
        out.push((i, Kind::Translation, [t[0], t[1], t[2], 0.0]));
    }
    out
}

/// The pairs that mirror a whole pose: every bone takes its opposite's
/// (a bone with no side, its own).
pub fn whole_pairs(nodes: &[Node]) -> Vec<(usize, usize)> {
    (0..nodes.len()).map(|i| (i, opposite(nodes, i).unwrap_or(i))).collect()
}

// ---------------------------------------------------------------------
// The page's commands.

impl App {
    /// The objects of the map the Tags tool shows that the page can pose:
    /// each one whose model names an animation graph.
    pub fn pose_characters(&self) -> Result<Vec<CharacterRow>, String> {
        let mut map = self.open_shown_map().map_err(|e| format!("the map: {e}"))?;
        characters_in(&mut map)
    }

    /// Open the character picker: every map's characters
    /// ([`App::pose_catalog`], read on a worker as it draws).
    pub fn pose_open_picker(&mut self) {
        self.pose.characters.open = true;
    }

    /// Put `object` on the page: its graph's pose document (a new one the
    /// first time; the pose it was left in after), its rest, no bone
    /// selected. Refused for an object whose model names no graph or does
    /// not use it, and when its rest and the graph disagree.
    pub fn pose_open(&mut self, object: TagId) -> Result<&Character, AnimError> {
        // The shown map's tag list names the character and its graph.
        self.sync_tags();
        let graph = self.face_graph(object)?;
        let key = (self.shown_map_name().map(str::to_owned), object);
        let doc = match self.pose.docs.get(&key).copied().filter(|&d| self.anim_doc_tag(d).is_ok()) {
            Some(doc) => doc,
            None => {
                let doc = self.anim_new_pose(graph, DOC_NAME)?;
                self.pose.docs.insert(key, doc);
                doc
            }
        };
        let rest = match self.anim_rest(doc, Some(&id_text(object)))? {
            Some((_, rest)) => rest,
            None => return Err(refused(format!("{}: no model uses its graph", id_text(object)))),
        };
        let entry = self.shown_tags().tag(object);
        let name = entry.map_or_else(|| id_text(object), |t| t.name.clone());
        let group = entry.map_or_else(String::new, |t| tags::defs::fourcc_text(t.group));
        let same = self.pose.character.as_ref().is_some_and(|c| c.object == object);
        let map = self.shown_map_name().map(str::to_owned);
        self.pose.character = Some(Character { object, name, group, map, graph, doc, rest });
        if !same {
            self.pose.selected = None;
            self.pose.pins.clear();
            self.pose.poles.clear();
            self.pose.look = None;
            self.pose.mouth = Mouth::default();
            let angle = (self.pose.view.yaw, self.pose.view.pitch);
            self.pose.view = View { yaw: angle.0, pitch: angle.1, ..View::default() };
            // Frame the pose as it opens.
            if let Ok(face) = self.pose_picture() {
                self.pose.view.bounds = face.pose.model.as_ref().and_then(|m| m.bounds);
            }
        }
        self.pose.characters.open = false;
        Ok(self.pose.character.as_ref().expect("just set"))
    }

    /// The map whose sky the Sky background draws: the one picked
    /// (`PoseStudio::sky`), else the character's own, else the shown map.
    pub fn pose_sky_map(&self) -> Option<String> {
        self.pose
            .sky
            .clone()
            .or_else(|| self.pose.character.as_ref().and_then(|c| c.map.clone()))
            .or_else(|| self.shown_map_name().map(str::to_owned))
    }

    /// The source's maps the Sky background offers, each with its title:
    /// the name the level lists give it (the map's card, as the Open level
    /// picker shows it), else a menu or shared map's own
    /// (`map_cards::shared_map_name`), else its file name.
    pub fn pose_sky_maps(&self) -> Vec<(String, String)> {
        self.halo2_map_entries()
            .into_iter()
            .map(|e| {
                let title = match super::map_cards::shared_map_name(e.stem) {
                    Some(own) if e.label.eq_ignore_ascii_case(e.stem) => own,
                    _ => e.label,
                };
                (e.stem.to_owned(), title.to_owned())
            })
            .collect()
    }

    /// The title of map `stem` as [`Self::pose_sky_maps`] gives it.
    pub fn pose_sky_title(&self, stem: &str) -> String {
        self.pose_sky_maps().into_iter().find(|(s, _)| s.eq_ignore_ascii_case(stem)).map_or_else(|| stem.to_owned(), |(_, t)| t)
    }

    /// Picks `map`'s sky for the Sky background (`None`: the character's
    /// own map's). A map the source has not is refused.
    pub fn pose_sky_pick(&mut self, map: Option<&str>) -> Result<(), String> {
        let Some(map) = map else {
            self.pose.sky = None;
            return Ok(());
        };
        let found = self.maps().iter().find(|m| m.eq_ignore_ascii_case(map)).cloned();
        let found = found.ok_or_else(|| {
            let maps = self.pose_sky_maps();
            let groups = super::pose_background::sky_groups(&maps, "");
            let names: Vec<&str> = groups.iter().flat_map(|g| g.1.iter().map(|(stem, _)| *stem)).collect();
            format!("{map:?} is no map of the source (one of {})", names.join(", "))
        })?;
        self.pose.sky = Some(found);
        Ok(())
    }

    /// The map whose level the Level background draws: the one picked
    /// (`PoseStudio::level`), else the character's own, else the shown map.
    pub fn pose_level_map(&self) -> Option<String> {
        self.pose
            .level
            .clone()
            .or_else(|| self.pose.character.as_ref().and_then(|c| c.map.clone()))
            .or_else(|| self.shown_map_name().map(str::to_owned))
    }

    /// Picks `map`'s level for the Level background (`None`: the
    /// character's own map's), refused as [`Self::pose_sky_pick`] refuses.
    /// Another map forgets the spot.
    pub fn pose_level_pick(&mut self, map: Option<&str>) -> Result<(), String> {
        let sky = self.pose.sky.clone();
        self.pose_sky_pick(map)?;
        let picked = std::mem::replace(&mut self.pose.sky, sky);
        let before = self.pose_level_map().map(|m| m.to_lowercase());
        self.pose.level = picked;
        if self.pose_level_map().map(|m| m.to_lowercase()) != before {
            self.pose.spot = None;
        }
        Ok(())
    }

    /// The character on the page, or why there is none.
    pub fn pose_character(&self) -> Result<&Character, AnimError> {
        self.pose
            .character
            .as_ref()
            .ok_or_else(|| refused("no character is on the Pose page: open one first (pose.open)"))
    }

    /// The pose drawn: the document on the character's model with the
    /// mouth at its weight.
    pub fn pose_picture(&mut self) -> Result<FacePose, AnimError> {
        let c = self.pose_character()?;
        let (doc, object) = (c.doc, c.object);
        self.anim_doc_pose_mouth(doc, object, self.pose.mouth.weight)
    }

    /// The skeleton's nodes.
    pub fn pose_nodes(&self) -> Result<&[Node], AnimError> {
        let doc = self.pose_character()?.doc;
        Ok(self.anim_doc(doc)?.nodes())
    }

    /// A node by name (any case) or index.
    pub fn pose_node(&self, want: &str) -> Result<usize, AnimError> {
        let nodes = self.pose_nodes()?;
        if let Ok(i) = want.trim_start_matches('#').parse::<usize>()
            && i < nodes.len()
        {
            return Ok(i);
        }
        nodes
            .iter()
            .position(|n| n.name.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(want)))
            .ok_or_else(|| refused(format!("the skeleton has no bone {want:?}")))
    }

    /// A node's local rotation and translation now: its key, else its rest.
    pub fn pose_local(&self, node: usize) -> Result<([f32; 4], [f32; 3]), AnimError> {
        let c = self.pose_character()?;
        let doc = self.anim_doc(c.doc)?;
        if node >= doc.nodes().len() {
            return Err(refused(format!("no bone {node} of {}", doc.nodes().len())));
        }
        let (r, _) = channel_value(doc, node, Kind::Rotation, 0.0, false, Some(c.rest.as_slice()));
        let (t, _) = channel_value(doc, node, Kind::Translation, 0.0, false, Some(c.rest.as_slice()));
        Ok((r, [t[0], t[1], t[2]]))
    }

    /// Whether a node's rotation and translation are keyed (posed).
    pub fn pose_keyed(&self, node: usize) -> Result<[bool; 2], AnimError> {
        let doc = self.anim_doc(self.pose_character()?.doc)?;
        Ok([Kind::Rotation, Kind::Translation].map(|k| !doc.keys(node, k).is_empty()))
    }

    fn pose_key(&mut self, values: &[(usize, Kind, [f32; 4])]) -> Result<usize, AnimError> {
        let doc = self.pose_character()?.doc;
        key_values(self.anim_doc_mut(doc)?, 0, values).map_err(AnimError::Refused)
    }

    /// Set a bone's local rotation (a unit quaternion) and translation, one
    /// undo step; how many channels changed.
    pub fn pose_set(&mut self, node: usize, rotation: Option<[f32; 4]>, translation: Option<[f32; 3]>) -> Result<usize, AnimError> {
        let n = self.pose_nodes()?.len();
        if node >= n {
            return Err(refused(format!("no bone {node} of {n}")));
        }
        let mut values = Vec::new();
        if let Some(r) = rotation {
            values.push((node, Kind::Rotation, unit(r)));
        }
        if let Some([x, y, z]) = translation {
            values.push((node, Kind::Translation, [x, y, z, 0.0]));
        }
        if values.is_empty() {
            return Err(refused("give a rotation or a translation"));
        }
        let verb = match (rotation, translation) {
            (Some(_), None) => "Rotate",
            (None, _) => "Move",
            _ => "Turn and move",
        };
        let title = format!("{verb} {}", self.pose_bone_name(node));
        let before = self.pose_serial();
        let g = self.pose_gesture(None)?;
        let doc = self.pose_character()?.doc;
        let clip = self.anim_doc_mut(doc)?;
        let mut changed = 0;
        for &(n, kind, value) in &values {
            changed += usize::from(clip.set_key_during_gesture(n, kind, 0, value, None, Some(g)).map_err(AnimError::Refused)?);
        }
        // Hands and feet pinned stay where they are.
        self.pose_hold_pins(g, Some(node))?;
        self.pose_title(before, title);
        Ok(changed)
    }

    /// Back to rest: `node`'s keys, or every bone's, removed in one undo
    /// step; how many keys went.
    pub fn pose_reset(&mut self, node: Option<usize>) -> Result<usize, AnimError> {
        let doc = self.pose_character()?.doc;
        let before = self.pose_serial();
        let title = node.map_or_else(|| "Reset pose".to_owned(), |n| format!("Reset {}", self.pose_bone_name(n)));
        let clip = self.anim_doc_mut(doc)?;
        if let Some(n) = node
            && n >= clip.nodes().len()
        {
            return Err(refused(format!("no bone {n} of {}", clip.nodes().len())));
        }
        let nodes = node.map(|n| vec![n]);
        let wanted = tracks(clip, nodes.as_deref(), &Kind::ALL);
        let removed = edit_range(clip, &wanted, 0, 0, RangeEdit::Delete).map_err(AnimError::Refused)?;
        self.pose_title(before, title);
        Ok(removed)
    }

    /// Mirror: with `node`, its pose onto the bone on its other side; with
    /// none, the whole pose swapped left for right. One undo step; the
    /// bones written.
    pub fn pose_mirror(&mut self, node: Option<usize>) -> Result<Vec<usize>, AnimError> {
        let nodes = self.pose_nodes()?.to_vec();
        let pairs = match node {
            Some(n) => {
                let other = opposite(&nodes, n).ok_or_else(|| {
                    refused(format!("{} has no bone on the other side (no left or right in its name, or no partner)", node_label(&nodes, n)))
                })?;
                vec![(other, n)]
            }
            None => whole_pairs(&nodes),
        };
        let local = (0..nodes.len()).map(|i| self.pose_local(i)).collect::<Result<Vec<_>, _>>()?;
        let rest = self.pose_character()?.rest.clone();
        let values = mirror_values(&nodes, &rest, &local, &pairs);
        let before = self.pose_serial();
        self.pose_key(&values)?;
        self.pose_title(before, node.map_or_else(|| "Mirror pose".to_owned(), |n| format!("Mirror {}", self.pose_bone_name(n))));
        let mut wrote: Vec<usize> = pairs.iter().map(|p| p.0).collect();
        wrote.dedup();
        Ok(wrote)
    }

    /// The pose's newest step not undone, by number: what
    /// [`Self::pose_title`] compares against.
    pub fn pose_serial(&self) -> Option<u64> {
        self.anim_doc(self.pose_character().ok()?.doc).ok()?.step_serial()
    }

    /// Name the step an edit made since `before` (its [`Self::pose_serial`]):
    /// the Edit menu then reads "Undo {title}" ("Undo Rotate l_forearm",
    /// `AnimDoc::name_step`).
    pub fn pose_title(&mut self, before: Option<u64>, title: impl Into<String>) {
        let Ok(doc) = self.pose_character().map(|c| c.doc) else { return };
        if let Ok(clip) = self.anim_doc_mut(doc) {
            clip.name_step(before, title);
        }
    }

    /// The name of the step Undo (`undo`) or Redo of the pose's graph's
    /// document would take, when that step is the pose's (another document
    /// of the graph, the Animation tab's, names none).
    pub fn pose_step_title(&self, undo: bool) -> Option<String> {
        let c = self.pose_character().ok()?;
        let clip = self.anim_doc(c.doc).ok()?;
        let mine = if undo { clip.step_serial() } else { clip.redo_serial() };
        if mine.is_none() || mine != self.doc_next_serial(c.graph, undo) {
            return None;
        }
        if undo { clip.step_label() } else { clip.redo_label() }.map(str::to_owned)
    }

    /// The bone's name for a step's title (`l_forearm`).
    pub fn pose_bone_name(&self, node: usize) -> String {
        self.pose_nodes().map_or_else(|_| format!("node {node}"), |n| node_label(n, node))
    }

    /// Undo (or with `redo`, redo) the newest step of the pose's graph's
    /// document, the step the page's Undo and Cmd+Z take
    /// (`Action::UndoDoc` on `Doc::Tag(graph)`); whether one moved.
    pub fn pose_undo(&mut self, redo: bool) -> Result<bool, AnimError> {
        let graph = self.pose_character()?.graph;
        self.sync_tags();
        let step = self.doc_step(graph, !redo).map_err(AnimError::Refused)?;
        Ok(step.is_some())
    }

    /// Whether the pose's graph's document has a step to undo and one to
    /// redo.
    pub fn pose_history(&self) -> Result<[bool; 2], AnimError> {
        let (undo, redo) = self.doc_can(super::Doc::Tag(self.pose_character()?.graph));
        Ok([undo, redo])
    }

    /// The mouth open by `weight` (0 to 1), by hand: no sound.
    pub fn pose_mouth(&mut self, weight: f32) -> Result<f32, AnimError> {
        self.pose_character()?;
        if !(0.0..=1.0).contains(&weight) {
            return Err(refused("the mouth's weight is 0 (closed) to 1 (open)"));
        }
        self.pose.mouth = Mouth { weight, ..Mouth::default() };
        Ok(weight)
    }

    /// The mouth at `at_ms` into `sound`'s first permutation, as the game
    /// reads its lip-sync curve ([`App::face_weight`]); an unvoiced sound
    /// closes it.
    pub fn pose_lipsync(&mut self, sound: TagId, at_ms: u64) -> Result<Option<FaceWeight>, String> {
        self.pose_character().map_err(|e| e.to_string())?;
        let w = self.face_weight(sound, 0, 0, at_ms).map_err(|e| e.to_string())?;
        let name = self.shown_tags().tag(sound).map_or_else(|| id_text(sound), |t| t.name.clone());
        self.pose.mouth = Mouth {
            weight: w.map_or(0.0, |w| w.weight),
            sound: Some((sound, name)),
            at_ms,
            ticks: w.map(|w| w.ticks),
            byte: w.and_then(|w| w.byte),
        };
        Ok(w)
    }

    /// The sounds of the shown map, for the lip-sync picker.
    pub fn pose_sounds(&self) -> Vec<(TagId, String)> {
        let mut out: Vec<(TagId, String)> = self
            .shown_tags()
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"snd!")
            .map(|t| (t.id, t.name.clone()))
            .collect();
        out.sort_by(|a, b| a.1.cmp(&b.1));
        out
    }

    // -- Presets ------------------------------------------------------

    fn presets_path(&self) -> PathBuf {
        self.data_root().join(PRESETS_FILE)
    }

    /// The saved presets, read from the data root the first time.
    pub fn pose_presets(&mut self) -> Result<&[Preset], String> {
        if self.pose.presets.is_none() {
            let path = self.presets_path();
            let read = match std::fs::read(&path) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(e) => Err(format!("{}: {e}", path.display())),
            };
            self.pose.presets = Some(read);
        }
        match self.pose.presets.as_ref().expect("read") {
            Ok(p) => Ok(p.as_slice()),
            Err(e) => Err(e.clone()),
        }
    }

    /// Keep the pose's keyed bones as preset `name`, replacing one of that
    /// name, and write the file.
    pub fn pose_preset_save(&mut self, name: &str) -> Result<&Preset, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a preset needs a name".into());
        }
        let c = self.pose_character().map_err(|e| e.to_string())?;
        let from = c.name.clone();
        let doc = self.anim_doc(c.doc).map_err(|e| e.to_string())?;
        let nodes: Vec<PresetNode> = (0..doc.nodes().len())
            .filter_map(|i| {
                let rotation = doc.value_at(i, Kind::Rotation, 0.0);
                let translation = doc.value_at(i, Kind::Translation, 0.0).map(|t| [t[0], t[1], t[2]]);
                (rotation.is_some() || translation.is_some()).then(|| PresetNode {
                    node: node_label(doc.nodes(), i),
                    rotation,
                    translation,
                })
            })
            .collect();
        if nodes.is_empty() {
            return Err("nothing is posed: a preset of the rest pose would apply nothing".into());
        }
        let mut presets = self.pose_presets()?.to_vec();
        presets.retain(|p| !p.name.eq_ignore_ascii_case(name));
        presets.push(Preset { name: name.to_owned(), from, nodes });
        presets.sort_by_key(|p| p.name.to_lowercase());
        let path = self.presets_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_vec_pretty(&presets).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        self.pose.presets = Some(Ok(presets));
        let presets = self.pose_presets()?;
        Ok(presets.iter().find(|p| p.name == name).expect("just saved"))
    }

    /// Put preset `name` on the character: every bone back to rest, then
    /// each bone of the preset whose name the skeleton has keyed as the
    /// preset holds it, one undo step. The bones applied, and the preset's
    /// bones the skeleton lacks.
    pub fn pose_preset_apply(&mut self, name: &str) -> Result<(usize, Vec<String>), String> {
        let preset = self
            .pose_presets()?
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .cloned()
            .ok_or_else(|| format!("no preset {name:?}"))?;
        let before = self.pose_serial();
        let doc = self.pose_character().map_err(|e| e.to_string())?.doc;
        let clip = self.anim_doc_mut(doc).map_err(|e| e.to_string())?;
        let mut values = Vec::new();
        let mut missing = Vec::new();
        for p in &preset.nodes {
            let Some(i) = clip.nodes().iter().position(|n| n.name.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(&p.node))) else {
                missing.push(p.node.clone());
                continue;
            };
            if let Some(r) = p.rotation {
                values.push((i, Kind::Rotation, unit(r)));
            }
            if let Some([x, y, z]) = p.translation {
                values.push((i, Kind::Translation, [x, y, z, 0.0]));
            }
        }
        if values.is_empty() {
            return Err(format!("{}: none of its bones are in this skeleton", preset.name));
        }
        // One gesture: the clear and the keys undo together.
        let gesture = clip.begin_gesture();
        let keyed: Vec<(usize, Kind)> = clip.channels().map(|(n, k, _)| (n, k)).collect();
        for (n, k) in keyed {
            clip.replace_keys(n, k, Vec::new(), Some(gesture))?;
        }
        let mut bones: Vec<usize> = Vec::new();
        for &(node, kind, value) in &values {
            clip.set_key_during_gesture(node, kind, 0, value, None, Some(gesture))?;
            if !bones.contains(&node) {
                bones.push(node);
            }
        }
        self.pose_title(before, format!("Apply pose \"{}\"", preset.name));
        Ok((bones.len(), missing))
    }
}

/// `model` drawn by the stage's renderer (the native preview's resident
/// portrait, `preview::Portrait`) at `camera` over `background`'s clear
/// (no sweep and no shadow: the preview has no backdrop pass), lit by
/// `light`'s strongest lamp, as RGBA bytes: what `pose.render` writes when
/// the game's renderer cannot draw. Transparent is drawn over black and
/// over white, the difference its alpha (`pose_background::matte`).
pub fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    model: &PoseModel,
    camera: &Camera,
    background: &super::pose_background::Background,
    light: super::stage_light::Rig,
    size: [u32; 2],
) -> Result<(Vec<u8>, u32, u32), String> {
    let mut stage = preview::Portrait::new(device, queue, &model.piece, size);
    let key = light.main_toward(camera);
    let mut over = |clear: [f64; 3]| {
        stage.render(device, queue, &model.nodes, model.sphere, camera, key, clear);
        let texture = stage.texture();
        let rgba = crate::headless::read_texture(device, queue, texture).map_err(|e| format!("{e:#}"))?;
        Ok::<_, String>((rgba, texture.width(), texture.height()))
    };
    if background.kind == super::pose_background::Kind::Transparent {
        let (black, w, h) = over([0.0; 3])?;
        let (white, ..) = over([1.0; 3])?;
        return Ok((super::pose_background::matte(&black, &white), w, h));
    }
    over(background.clear_f64())
}

// ---------------------------------------------------------------------
// Selection, IK, look and pins (docs/apps/studio/pose-studio.md,
// "Controls").

/// A step of the selection through the skeleton (the stage's keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `[`: the parent.
    Parent,
    /// `]`: the first child.
    Child,
    /// Up: the sibling before.
    Previous,
    /// Down: the sibling after.
    Next,
    /// Tab: the bone on the other side.
    Opposite,
}

impl App {
    /// Every bone's local rotation and translation as posed.
    fn pose_locals(&self) -> Result<(Vec<Node>, Vec<([f32; 4], [f32; 3])>), AnimError> {
        let nodes = self.pose_nodes()?.to_vec();
        let local = (0..nodes.len()).map(|i| self.pose_local(i)).collect::<Result<Vec<_>, _>>()?;
        Ok((nodes, local))
    }

    /// Every bone's model-space rotation and position as posed (no
    /// mouth): where the IK, look and pin handles stand.
    pub fn pose_world(&self) -> Result<Vec<([f32; 4], [f32; 3])>, AnimError> {
        let (nodes, local) = self.pose_locals()?;
        Ok(super::pose_ik::world(&nodes, &local))
    }

    /// The limb `end` ends, when it is a hand or a foot.
    pub fn pose_limb(&self, end: usize) -> Option<super::pose_ik::Limb> {
        super::pose_ik::limb(self.pose_nodes().ok()?, end)
    }

    /// Select `node` (none with `None`), refused for a bone the skeleton
    /// lacks.
    pub fn pose_select(&mut self, node: Option<usize>) -> Result<Option<usize>, AnimError> {
        let n = self.pose_nodes()?.len();
        if let Some(i) = node
            && i >= n
        {
            return Err(refused(format!("no bone {i} of {n}")));
        }
        self.pose.selected = node;
        Ok(node)
    }

    /// Move the selection a `step`; the bone it lands on, or the same one
    /// where the step leads nowhere.
    pub fn pose_select_step(&mut self, step: Step) -> Result<Option<usize>, AnimError> {
        let nodes = self.pose_nodes()?.to_vec();
        let Some(at) = self.pose.selected else {
            return Ok(None);
        };
        let siblings = |p: Option<usize>| -> Vec<usize> { (0..nodes.len()).filter(|&i| parent_of(&nodes, i) == p).collect() };
        let to = match step {
            Step::Parent => parent_of(&nodes, at),
            Step::Child => (0..nodes.len()).find(|&i| parent_of(&nodes, i) == Some(at)),
            Step::Previous | Step::Next => {
                let row = siblings(parent_of(&nodes, at));
                let k = row.iter().position(|&i| i == at).unwrap_or(0);
                match step {
                    Step::Previous => k.checked_sub(1).map(|k| row[k]),
                    _ => row.get(k + 1).copied(),
                }
            }
            Step::Opposite => opposite(&nodes, at),
        };
        if let Some(to) = to {
            self.pose.selected = Some(to);
        }
        Ok(self.pose.selected)
    }

    /// The gesture `gesture` names, else a new one: every write of one
    /// edit (a limb's two bones, the pins it holds) is one step.
    pub(super) fn pose_gesture(&mut self, gesture: Option<Gesture>) -> Result<Gesture, AnimError> {
        let doc = self.pose_character()?.doc;
        Ok(match gesture {
            Some(g) => g,
            None => self.anim_doc_mut(doc)?.begin_gesture(),
        })
    }

    /// Key `rotations` (local) at frame 0 as part of `gesture`.
    fn pose_turn(&mut self, rotations: &[(usize, [f32; 4])], gesture: Gesture) -> Result<(), AnimError> {
        let doc = self.pose_character()?.doc;
        let clip = self.anim_doc_mut(doc)?;
        for &(node, r) in rotations {
            clip.set_key_during_gesture(node, Kind::Rotation, 0, unit(r), None, Some(gesture)).map_err(AnimError::Refused)?;
        }
        Ok(())
    }

    /// Where `l`'s elbow or knee points: where its pole was last put, else
    /// out through the joint.
    pub fn pose_pole(&self, l: super::pose_ik::Limb) -> Result<[f32; 3], AnimError> {
        if let Some(p) = self.pose.poles.get(&l.end) {
            return Ok(*p);
        }
        Ok(super::pose_ik::default_pole(&self.pose_world()?, l))
    }

    /// Reach the limb `end` ends to `target` (model space), its elbow or
    /// knee toward `pole` (kept for the limb; its last one without), as
    /// one undo step or part of `gesture`'s: "Undo Move r_hand (IK)".
    /// Refused for a bone that ends no arm or leg.
    pub fn pose_ik(&mut self, end: usize, target: [f32; 3], pole: Option<[f32; 3]>, gesture: Option<Gesture>) -> Result<(), AnimError> {
        let (nodes, local) = self.pose_locals()?;
        let l = super::pose_ik::limb(&nodes, end).ok_or_else(|| {
            refused(format!(
                "{} ends no arm or leg: IK reaches from a hand (under a forearm and an upper arm) or a foot (under a calf and a thigh)",
                node_label(&nodes, end)
            ))
        })?;
        let pole = match pole {
            Some(p) => p,
            None => self.pose_pole(l)?,
        };
        self.pose.poles.insert(end, pole);
        let (upper, lower) = super::pose_ik::solve(&nodes, &local, l, target, pole).ok_or_else(|| refused("the limb's bones have no length"))?;
        let before = self.pose_serial();
        let g = self.pose_gesture(gesture)?;
        self.pose_turn(&[(l.upper, upper), (l.lower, lower)], g)?;
        self.pose_hold_pins(g, Some(end))?;
        self.pose_title(before, format!("Move {} (IK)", node_label(&nodes, end)));
        Ok(())
    }

    /// The Look tool's point: where it was put, else in front of the face
    /// (Halo's models face +x).
    pub fn pose_look_point(&self) -> Result<[f32; 3], AnimError> {
        if let Some(p) = self.pose.look {
            return Ok(p);
        }
        let (head, _) = super::pose_ik::head_and_neck(self.pose_nodes()?).ok_or_else(|| refused("the skeleton has no head bone"))?;
        let [x, y, z] = self.pose_world()?[head].1;
        Ok([x + LOOK_AHEAD, y, z])
    }

    /// Turn the head and neck so the face follows the Look point to `to`
    /// (model space), one step or part of `gesture`'s: "Undo Look".
    pub fn pose_look(&mut self, to: [f32; 3], gesture: Option<Gesture>) -> Result<(), AnimError> {
        let from = self.pose_look_point()?;
        let (nodes, local) = self.pose_locals()?;
        let (head, neck) = super::pose_ik::head_and_neck(&nodes).ok_or_else(|| refused("the skeleton has no head bone"))?;
        let turns = super::pose_ik::look(&nodes, &local, head, neck, from, to);
        let before = self.pose_serial();
        let g = self.pose_gesture(gesture)?;
        self.pose_turn(&turns, g)?;
        self.pose.look = Some(to);
        self.pose_title(before, format!("Look with {}", node_label(&nodes, head)));
        Ok(())
    }

    /// Pin a hand or a foot where it stands (`on`), or let it go; whether
    /// it is pinned now.
    pub fn pose_pin(&mut self, end: usize, on: bool) -> Result<bool, AnimError> {
        let nodes = self.pose_nodes()?;
        if super::pose_ik::limb(nodes, end).is_none() {
            return Err(refused(format!("{} is not a hand or a foot", node_label(nodes, end))));
        }
        self.pose.pins.retain(|p| p.end != end);
        if on {
            let at = self.pose_world()?[end].1;
            self.pose.pins.push(Pin { end, at });
        }
        Ok(on)
    }

    /// Reach each pinned limb but `moved` back to its pin, as part of
    /// `gesture` (the edit that moved what it hangs from).
    pub fn pose_hold_pins(&mut self, gesture: Gesture, moved: Option<usize>) -> Result<(), AnimError> {
        for pin in self.pose.pins.clone() {
            if Some(pin.end) == moved {
                continue;
            }
            let (nodes, local) = self.pose_locals()?;
            let Some(l) = super::pose_ik::limb(&nodes, pin.end) else { continue };
            // A pinned limb's own bones turned by hand let it go.
            if moved.is_some_and(|m| m == l.upper || m == l.lower) {
                continue;
            }
            let pole = self.pose_pole(l)?;
            if let Some((upper, lower)) = super::pose_ik::solve(&nodes, &local, l, pin.at, pole) {
                self.pose_turn(&[(l.upper, upper), (l.lower, lower)], gesture)?;
            }
        }
        Ok(())
    }

    /// Turn `node` by `degrees` about its own axis `axis` (0 x roll, 1 y
    /// pitch, 2 z yaw), one step: the stage's Cmd+arrow nudge.
    pub fn pose_nudge(&mut self, node: usize, axis: usize, degrees: f32) -> Result<usize, AnimError> {
        let (r, _) = self.pose_local(node)?;
        let mut a = [0.0; 3];
        a[axis.min(2)] = 1.0;
        let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
        let turn = [a[0] * s, a[1] * s, a[2] * s, c];
        self.pose_set(node, Some(hamilton(r, turn)), None)
    }
}

/// How far in front of the face the Look point starts, model units.
const LOOK_AHEAD: f32 = 0.4;

#[cfg(test)]
#[path = "pose_tests.rs"]
mod tests;

/// The objects of `map` the page can pose: each one whose model names an
/// animation graph, by group and name.
pub fn characters_in<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>) -> Result<Vec<CharacterRow>, String> {
    let ctx = Context::read(map).map_err(|e| format!("the map's tags: {e}"))?;
    let mut out: Vec<CharacterRow> = ctx
        .catalog
        .tags
        .values()
        .filter(|t| tags::object::is_object_group(t.group))
        .filter_map(|t| {
            let (_, model) = scenario_edit::object_collision::resolve(&ctx, t.id).ok()?;
            let graph = model?.animation?.id;
            (graph != TagId::NULL).then(|| CharacterRow {
                object: t.id,
                name: t.name.clone().unwrap_or_else(|| id_text(t.id)),
                group: tags::defs::fourcc_text(t.group),
                graph,
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.group, &a.name).cmp(&(&b.group, &b.name)));
    Ok(out)
}
