//! The Pose page (docs/apps/studio/pose-studio.md): one rigged character of
//! the map the Tags tool shows, its bones posed by hand, its mouth opened by
//! a slider or a sound's lip-sync curve, and the result drawn. The page
//! (`ui::pose_page`) and `pose.*` (`api::pose`) both call the functions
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

use anim_edit::Node;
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
}

impl Angle {
    pub const ALL: [Angle; 3] = [Angle::Front, Angle::Side, Angle::ThreeQuarter];

    pub fn name(self) -> &'static str {
        match self {
            Angle::Front => "front",
            Angle::Side => "side",
            Angle::ThreeQuarter => "three_quarter",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Angle::Front => "Front",
            Angle::Side => "Side",
            Angle::ThreeQuarter => "3/4",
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

/// What the stage is drawn over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    #[default]
    Dark,
    Mid,
    Light,
}

impl Backdrop {
    pub const ALL: [Backdrop; 3] = [Backdrop::Dark, Backdrop::Mid, Backdrop::Light];

    pub fn name(self) -> &'static str {
        match self {
            Backdrop::Dark => "dark",
            Backdrop::Mid => "mid",
            Backdrop::Light => "light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Backdrop::Dark => "Dark",
            Backdrop::Mid => "Mid",
            Backdrop::Light => "Light",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.name() == name)
    }

    /// Its clear, sRGB-encoded, from the theme's surfaces.
    pub fn colour(self) -> [f64; 3] {
        let c = match self {
            Backdrop::Dark => crate::theme::STAGE,
            Backdrop::Mid => crate::theme::CANVAS,
            Backdrop::Light => crate::theme::FAINT,
        };
        [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])]
    }
}

/// Where the key light comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Light {
    /// Over the camera's shoulder, turning with it.
    #[default]
    Camera,
    /// From above.
    Top,
    /// From behind the character, against the camera: a rim.
    Rim,
}

impl Light {
    pub const ALL: [Light; 3] = [Light::Camera, Light::Top, Light::Rim];

    pub fn name(self) -> &'static str {
        match self {
            Light::Camera => "camera",
            Light::Top => "top",
            Light::Rim => "rim",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Light::Camera => "Key",
            Light::Top => "Top",
            Light::Rim => "Rim",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }

    /// The direction toward the light for `camera`.
    pub fn key(self, camera: &Camera) -> [f32; 3] {
        use scenario_edit::geometry::{add, normalize, scale};
        let [f, r, up] = camera.basis();
        match self {
            Light::Camera => normalize(add(scale(f, -1.0), add(scale(r, -0.6), scale(up, 0.55)))),
            Light::Top => normalize([0.15, 0.1, 1.0]),
            Light::Rim => normalize(add(scale(f, 0.9), scale(up, 0.45))),
        }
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
    pub backdrop: Backdrop,
    pub light: Light,
    pub characters: Picker<CharacterRow>,
    /// Every map's characters, for the picker with no map open
    /// (`app::pose_catalog`).
    pub catalog: super::pose_catalog::Catalog,
    pub sounds: Picker<(TagId, String)>,
    /// The last command's outcome, or why it was refused.
    pub said: Option<Result<String, String>>,
    /// Each character's pose document, by map and object.
    docs: HashMap<(Option<String>, TagId), u64>,
    /// Read from the data root on first use.
    presets: Option<Result<Vec<Preset>, String>>,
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
fn side_of(word: &str) -> Option<bool> {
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

const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn conj([x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [-x, -y, -z, w]
}

fn unit(q: [f32; 4]) -> [f32; 4] {
    let l = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if l > 1e-12 && l.is_finite() { q.map(|v| v / l) } else { IDENTITY }
}

/// `v` turned by `q`.
fn rotate(q: [f32; 4], [x, y, z]: [f32; 3]) -> [f32; 3] {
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
        self.pose.character = Some(Character { object, name, group, graph, doc, rest });
        if !same {
            self.pose.selected = None;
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
        let changed = self.pose_key(&values)?;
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

    /// The name of the step Undo (`undo`) or Redo would take, if it has one.
    pub fn pose_step_title(&self, undo: bool) -> Option<String> {
        let clip = self.anim_doc(self.pose_character().ok()?.doc).ok()?;
        if undo { clip.step_label() } else { clip.redo_label() }.map(str::to_owned)
    }

    /// The bone's name for a step's title (`l_forearm`).
    pub fn pose_bone_name(&self, node: usize) -> String {
        self.pose_nodes().map_or_else(|_| format!("node {node}"), |n| node_label(n, node))
    }

    /// Undo (or with `redo`, redo) the pose's newest step; whether one moved.
    pub fn pose_undo(&mut self, redo: bool) -> Result<bool, AnimError> {
        let doc = self.pose_character()?.doc;
        let clip = self.anim_doc_mut(doc)?;
        Ok(if redo { clip.redo() } else { clip.undo() })
    }

    /// Whether the pose has a step to undo and one to redo.
    pub fn pose_history(&self) -> Result<[bool; 2], AnimError> {
        let doc = self.anim_doc(self.pose_character()?.doc)?;
        Ok([doc.can_undo(), doc.can_redo()])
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
/// portrait, `preview::Portrait`) at `camera` over `backdrop`, lit by
/// `light`, as RGBA bytes: what `pose.render` writes and the page shows.
pub fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    model: &PoseModel,
    camera: &Camera,
    backdrop: Backdrop,
    light: Light,
    size: [u32; 2],
) -> Result<(Vec<u8>, u32, u32), String> {
    let mut stage = preview::Portrait::new(device, queue, &model.piece, size);
    stage.render(device, queue, &model.nodes, model.sphere, camera, light.key(camera), backdrop.colour());
    let texture = stage.texture();
    let rgba = crate::headless::read_texture(device, queue, texture).map_err(|e| format!("{e:#}"))?;
    Ok((rgba, texture.width(), texture.height()))
}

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
