//! Studio's in-memory sparse animation document. See the animation editor
//! in `docs/apps/studio/studio-redesign.md`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tags::anim_keys::{self, Keys, Kind};
use tags::anim_sample::{NodeTransform, Pose};

mod angles;
mod carry;
mod check;
mod clip;
pub mod curl;
mod fit;
mod foot;
mod gltf;
pub mod graph;
pub mod ik;
mod layers;
mod matching;
pub mod mirror;
mod mocap_clip;
pub mod mouth;
mod retarget;
mod rig;
pub mod skeleton;
mod source;
pub mod turn;
mod worn;

pub use angles::{
    angles_near, angles_to_rotation, rotation_to_angles, tangent_from_angles, tangent_to_angles,
};
pub use carry::{Carried, Fit, carry};
pub use check::{Check, FootContact, NodeCheck};
pub use clip::{Body, Bone, ClipEdit, Outcome, Planted};
pub use foot::{Contact, Slide, contacts, feet_not_followed, slides};
pub use gltf::{GltfClip, gltf_clips, read_gltf};
pub use layers::{How, Layer};
pub use matching::{Match, Matched, Skeleton, Why, is_finger, match_bones, moving, neighbour};
pub use mocap_clip::to_clip;
pub use retarget::{DroppedChannel, NodeMapping, RetargetReport, retarget, retarget_report};
pub use rig::{Limit, Limits, Past, past_limits};
pub use source::{
    ClipKind, Encoded, Operation, Source, SourceChannel, SourceKey, SourceKind, SourceLayer, SourceLimit, SourceNode,
    encode,
};

/// A graph node, indexed by its position in the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: Option<String>,
    pub parent: i16,
}

/// Interpolation from a key to the next key. Outside the keyed interval
/// the channel holds the nearest key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Interp {
    Step,
    #[default]
    Linear,
    Smooth,
}

impl Interp {
    pub const ALL: [Self; 3] = [Self::Step, Self::Linear, Self::Smooth];

    pub fn name(self) -> &'static str {
        match self {
            Self::Step => "step",
            Self::Linear => "linear",
            Self::Smooth => "smooth",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub frame: usize,
    /// Quaternion xyzw, translation xyz, or scale in the first component.
    pub value: [f32; 4],
    pub interp: Interp,
    /// Cubic slope per frame, in the channel's stored coordinates.
    pub tangent: [f32; 4],
}

type Track = (usize, Kind);
type Tracks = BTreeMap<Track, Arc<Vec<Key>>>;

/// Consecutive writes from a single pointer gesture share an undo entry.
/// An intervening ordinary write, undo, or redo starts a new entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gesture(u64);

/// What an undo step puts back.
#[derive(Clone, Debug, PartialEq)]
struct State {
    frames: usize,
    tracks: Tracks,
    layers: Arc<Vec<Layer>>,
    limits: Arc<Limits>,
}

#[derive(Debug)]
struct Undo {
    was: State,
    gesture: Option<Gesture>,
    /// The step's number ([`AnimDoc::share_steps`]).
    serial: u64,
    /// What the step did, for an Edit menu ("Rotate l_forearm"):
    /// [`AnimDoc::name_step`].
    label: Option<String>,
}

/// A clip, its skeleton, and its edit history. Track storage is shared
/// with undo entries until an edit writes that track.
#[derive(Debug)]
pub struct AnimDoc {
    name: String,
    frames: usize,
    nodes: Vec<Node>,
    tracks: Tracks,
    layers: Arc<Vec<Layer>>,
    limits: Arc<Limits>,
    undo: Vec<Undo>,
    /// Each undone step: what it gives back, its number and its name.
    redo: Vec<(State, u64, Option<String>)>,
    revision: u64,
    next_gesture: u64,
    /// Numbers the steps: this document's own counter until the host
    /// shares its ([`Self::share_steps`]).
    steps: Arc<AtomicU64>,
    /// What it held before the skeleton lost bones, and its revision then
    /// ([`Self::follow`]).
    held: Option<(State, u64)>,
}

impl State {
    /// This with nothing for a bone past `nodes`, and whether there was
    /// something.
    fn within(mut self, nodes: usize) -> (Self, bool) {
        let mut cut = false;
        let mut keep = |node: usize| {
            cut |= node >= nodes;
            node < nodes
        };
        self.tracks.retain(|&(node, _), _| keep(node));
        if self.limits.keys().any(|&node| node >= nodes) {
            Arc::make_mut(&mut self.limits).retain(|&node, _| keep(node));
        }
        if self.layers.iter().any(|l| l.check(nodes).is_err()) {
            for layer in Arc::make_mut(&mut self.layers) {
                layer.tracks.retain(|&(node, _), _| keep(node));
                if let Some(on) = &mut layer.nodes {
                    on.retain(|&node| keep(node));
                }
            }
        }
        (self, cut)
    }
}

impl AnimDoc {
    pub fn new(name: String, frames: usize, nodes: Vec<Node>) -> Result<Self, String> {
        if name.trim().is_empty() {
            return Err("the animation needs a name".to_owned());
        }
        if !(1..=i16::MAX as usize).contains(&frames) {
            return Err(format!("frame count must be 1 to {}", i16::MAX));
        }
        Ok(Self {
            name,
            frames,
            nodes,
            tracks: Tracks::new(),
            layers: Arc::default(),
            limits: Arc::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            next_gesture: 0,
            steps: Arc::new(AtomicU64::new(0)),
            held: None,
        })
    }

    /// Import AN1's reduction, keeping its linear interpolation.
    pub fn from_reduced(name: String, nodes: Vec<Node>, keys: Keys) -> Result<Self, String> {
        if nodes.len() != keys.nodes {
            return Err("the reduction and graph have different node counts".to_owned());
        }
        let mut doc = Self::new(name, keys.frames, nodes)?;
        for channel in keys.channels {
            let track = (channel.node, channel.kind);
            let keys = channel
                .keys
                .into_iter()
                .map(|key| Key {
                    frame: key.frame,
                    value: key.value,
                    interp: Interp::Linear,
                    tangent: [0.0; 4],
                })
                .collect::<Vec<_>>();
            doc.validate_keys(track, &keys)?;
            if !keys.is_empty() {
                doc.tracks.insert(track, Arc::new(keys));
            }
        }
        Ok(doc)
    }

    /// Copy the active tracks and layers into a separately editable
    /// document.
    pub fn duplicate(&self, name: String) -> Result<Self, String> {
        let mut doc = Self::new(name, self.frames, self.nodes.clone())?;
        doc.tracks = self.tracks.clone();
        doc.layers = Arc::clone(&self.layers);
        doc.limits = Arc::clone(&self.limits);
        Ok(doc)
    }

    /// A new document `name` that holds this one's `frame` for `frames`
    /// frames: each keyed channel one key at frame 0, an unkeyed one left
    /// unkeyed. It has no undo history.
    pub fn hold(&self, frame: f32, name: String, frames: usize) -> Result<Self, String> {
        let mut doc = Self::new(name, frames, self.nodes.clone())?;
        doc.limits = Arc::clone(&self.limits);
        let flat = self.flattened();
        for (node, kind, keys) in flat.as_ref().unwrap_or(self).channels() {
            let Some(value) = value_at(kind, keys, frame) else {
                continue;
            };
            let key = Key {
                frame: 0,
                value: clean_value(kind, value)?,
                interp: Interp::default(),
                tangent: [0.0; 4],
            };
            doc.tracks.insert((node, kind), Arc::new(vec![key]));
        }
        Ok(doc)
    }

    /// Take `other`'s length and keys, dropping the undo history: its
    /// steps were made on the keys replaced. The name, the host's step
    /// counter and the skeleton stay, and the revision moves on, so what
    /// was cached of the old keys is not taken for the new. Refused when
    /// the skeletons differ.
    pub fn become_copy_of(&mut self, other: &Self) -> Result<(), String> {
        if self.nodes != other.nodes {
            return Err("the two animations have different skeletons".to_owned());
        }
        self.set_state(other.state());
        self.undo.clear();
        self.redo.clear();
        self.revision += 1;
        Ok(())
    }

    /// Go on with the skeleton as it is by now: a bone added at its end, or
    /// one of another name or parent. It is no step and no edit of the
    /// clip's own, so the revision stays: the skeleton's edit is one. What
    /// it holds for a bone that is gone is kept aside, and comes back with
    /// the bone if nothing was edited in between.
    pub fn follow(&mut self, nodes: Vec<Node>) {
        if self.nodes == nodes {
            return;
        }
        let held = self.held.take().filter(|(_, revision)| *revision == self.revision);
        let all = held.map_or_else(|| self.state(), |(all, _)| all);
        self.nodes = nodes;
        let (state, cut) = all.clone().within(self.nodes.len());
        self.set_state(state);
        self.held = cut.then_some((all, self.revision));
    }

    fn state(&self) -> State {
        State {
            frames: self.frames,
            tracks: self.tracks.clone(),
            layers: Arc::clone(&self.layers),
            limits: Arc::clone(&self.limits),
        }
    }

    fn set_state(&mut self, state: State) {
        let (state, _) = state.within(self.nodes.len());
        self.frames = state.frames;
        self.tracks = state.tracks;
        self.layers = state.layers;
        self.limits = state.limits;
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Call it something else. No undo step: the name is the document's, not
    /// its keys'. The revision moves on, so it is saved again.
    pub fn rename(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("the animation needs a name".to_owned());
        }
        if name != self.name {
            name.clone_into(&mut self.name);
            self.revision += 1;
        }
        Ok(())
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn channels(&self) -> impl Iterator<Item = (usize, Kind, &[Key])> {
        self.tracks
            .iter()
            .map(|(&(node, kind), keys)| (node, kind, keys.as_slice()))
    }

    pub fn keys(&self, node: usize, kind: Kind) -> &[Key] {
        self.tracks.get(&(node, kind)).map_or(&[], |k| k.as_slice())
    }

    pub fn key(&self, node: usize, kind: Kind, frame: usize) -> Option<Key> {
        let keys = self.keys(node, kind);
        keys.binary_search_by_key(&frame, |k| k.frame)
            .ok()
            .map(|i| keys[i])
    }

    pub fn begin_gesture(&mut self) -> Gesture {
        self.next_gesture += 1;
        Gesture(self.next_gesture)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Number this document's steps on `steps`, the counter its host
    /// numbers its other undo stacks on. A document whose steps come from
    /// several places (a graph's tab holds its tags' writes and each of
    /// its animation documents) undoes them in the order they were made:
    /// [`Self::step_serial`] and [`Self::redo_serial`] give the numbers to
    /// compare by. A document numbers its steps on its own counter until
    /// the host shares one.
    pub fn share_steps(&mut self, steps: Arc<AtomicU64>) {
        self.steps = steps;
    }

    /// The number of the newest step not undone ([`Self::share_steps`]),
    /// or `None` when every step is undone.
    pub fn step_serial(&self) -> Option<u64> {
        self.undo.last().map(|u| u.serial)
    }

    /// The number of the oldest undone step, the next a redo takes: the
    /// steps of one document are undone newest first.
    pub fn redo_serial(&self) -> Option<u64> {
        self.redo.last().map(|(_, serial, _)| *serial)
    }

    /// Drops the undone steps older than step `before`, which was made in
    /// another history on the same counter after they were undone.
    pub fn forget_undone(&mut self, before: u64) {
        self.redo.retain(|(_, serial, _)| *serial >= before);
    }

    /// Name the newest step when an edit made it after the step `since`
    /// was newest ([`Self::step_serial`] before the edit): what an Edit
    /// menu says ("Undo Rotate l_forearm"). No new step, no name; a
    /// gesture's later writes join the step its first write named.
    pub fn name_step(&mut self, since: Option<u64>, label: impl Into<String>) {
        if let Some(step) = self.undo.last_mut().filter(|u| Some(u.serial) > since) {
            step.label = Some(label.into());
        }
    }

    /// The number of each step an undo (`undo`), or a redo, takes, the next
    /// one first, with its name where it has one ([`Self::name_step`]).
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = (u64, Option<&str>)> {
        let done = self.undo.iter().rev().filter(move |_| undo).map(|u| (u.serial, u.label.as_deref()));
        let undone = self.redo.iter().rev().filter(move |_| !undo).map(|(_, serial, label)| (*serial, label.as_deref()));
        done.chain(undone)
    }

    /// The name of the step an undo takes ([`Self::name_step`]).
    pub fn step_label(&self) -> Option<&str> {
        self.undo.last().and_then(|u| u.label.as_deref())
    }

    /// The name of the step a redo takes.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().and_then(|(_, _, label)| label.as_deref())
    }

    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo.pop() else {
            return false;
        };
        self.redo.push((self.state(), entry.serial, entry.label));
        self.set_state(entry.was);
        if let Some(previous) = self.undo.last_mut() {
            previous.gesture = None;
        }
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((state, serial, label)) = self.redo.pop() else {
            return false;
        };
        self.undo.push(Undo {
            was: self.state(),
            gesture: None,
            serial,
            label,
        });
        self.set_state(state);
        self.revision += 1;
        true
    }

    /// Insert a key or update its value. Keep the old interpolation and
    /// tangent when updating unless interpolation is supplied.
    pub fn set_key(
        &mut self,
        node: usize,
        kind: Kind,
        frame: usize,
        value: [f32; 4],
        interp: Option<Interp>,
    ) -> Result<bool, String> {
        self.set_key_during_gesture(node, kind, frame, value, interp, None)
    }

    pub fn set_key_during_gesture(
        &mut self,
        node: usize,
        kind: Kind,
        frame: usize,
        value: [f32; 4],
        interp: Option<Interp>,
        gesture: Option<Gesture>,
    ) -> Result<bool, String> {
        let mut keys = self.keys(node, kind).to_vec();
        let index = keys.binary_search_by_key(&frame, |key| key.frame);
        let mut value = if index.is_ok_and(|i| keys[i].value == value) {
            value
        } else {
            clean_value(kind, value)?
        };
        let mut key = Key {
            frame,
            value,
            interp: interp.unwrap_or_default(),
            tangent: [0.0; 4],
        };
        if let Ok(i) = index {
            let old = keys[i];
            if kind == Kind::Rotation && dot(old.value, value) < 0.0 {
                value = value.map(|v| -v);
            }
            key.value = value;
            key.interp = interp.unwrap_or(old.interp);
            key.tangent = old.tangent;
            keys[i] = key;
        } else if let Err(i) = index {
            keys.insert(i, key);
        }
        self.replace_keys(node, kind, keys, gesture)
    }

    /// Set the slope at a key. Both sides of a smooth segment use the same
    /// key tangent, including when the key's own outgoing segment is linear.
    pub fn set_tangent(
        &mut self,
        node: usize,
        kind: Kind,
        frame: usize,
        tangent: [f32; 4],
        gesture: Option<Gesture>,
    ) -> Result<bool, String> {
        let mut keys = self.keys(node, kind).to_vec();
        let i = keys
            .binary_search_by_key(&frame, |key| key.frame)
            .map_err(|_| format!("no {} key at frame {frame}", kind.name()))?;
        keys[i].tangent = tangent;
        keys[i].tangent[kind.width()..].fill(0.0);
        self.replace_keys(node, kind, keys, gesture)
    }

    pub fn remove_key(&mut self, node: usize, kind: Kind, frame: usize) -> Result<bool, String> {
        self.validate_position(node, frame)?;
        let mut keys = self.keys(node, kind).to_vec();
        if let Ok(i) = keys.binary_search_by_key(&frame, |key| key.frame) {
            keys.remove(i);
            return self.replace_keys(node, kind, keys, None);
        }
        Ok(false)
    }

    /// Replace one track atomically, for timeline edits spanning several
    /// keys. A collision or out-of-range frame leaves the track untouched.
    pub fn replace_keys(
        &mut self,
        node: usize,
        kind: Kind,
        keys: Vec<Key>,
        gesture: Option<Gesture>,
    ) -> Result<bool, String> {
        let track = (node, kind);
        self.validate_keys(track, &keys)?;
        if self.keys(node, kind) == keys {
            return Ok(false);
        }
        let merge = gesture.is_some() && self.undo.last().is_some_and(|u| u.gesture == gesture);
        if !merge {
            self.undo.push(Undo {
                was: self.state(),
                gesture,
                serial: self.steps.fetch_add(1, Ordering::Relaxed) + 1,
                label: None,
            });
            self.redo.clear();
        }
        if keys.is_empty() {
            self.tracks.remove(&track);
        } else {
            self.tracks.insert(track, Arc::new(keys));
        }
        if merge && self.undo.last().is_some_and(|u| u.was.tracks == self.tracks) {
            self.undo.pop();
        }
        self.revision += 1;
        Ok(true)
    }

    fn validate_position(&self, node: usize, frame: usize) -> Result<(), String> {
        if node >= self.nodes.len() {
            return Err(format!("no node {node} of {}", self.nodes.len()));
        }
        if frame >= self.frames {
            return Err(format!("no frame {frame} of {}", self.frames));
        }
        Ok(())
    }

    fn validate_keys(&self, (node, kind): Track, keys: &[Key]) -> Result<(), String> {
        self.validate_position(node, 0)?;
        if keys.windows(2).any(|pair| pair[0].frame >= pair[1].frame) {
            return Err("keys must be in frame order with one key per frame".to_owned());
        }
        for key in keys {
            self.validate_position(node, key.frame)?;
            if !key.value.into_iter().chain(key.tangent).all(f32::is_finite) {
                return Err("key values and tangents must be finite".to_owned());
            }
            if kind == Kind::Rotation && (dot(key.value, key.value) - 1.0).abs() > 1e-5 {
                return Err("rotation keys must be unit quaternions".to_owned());
            }
        }
        Ok(())
    }

    /// What the document's own keys show, under its layers.
    pub fn value_at(&self, node: usize, kind: Kind, frame: f32) -> Option<[f32; 4]> {
        value_at(kind, self.keys(node, kind), frame)
    }

    /// Sample local channels, leaving unkeyed channels at identity with
    /// their flags clear so the pose pipeline can merge skeleton defaults,
    /// with the layers over them.
    pub fn sample(&self, frame: f32) -> Pose {
        let mut nodes = vec![NodeTransform::default(); self.nodes.len()];
        for (node, kind, keys) in self.channels() {
            let Some(value) = value_at(kind, keys, frame) else {
                continue;
            };
            let n = &mut nodes[node];
            match kind {
                Kind::Rotation => {
                    n.rotation = value;
                    n.has_rotation = true;
                }
                Kind::Translation => {
                    n.translation = [value[0], value[1], value[2]];
                    n.has_translation = true;
                }
                Kind::Scale => {
                    n.scale = value[0];
                    n.has_scale = true;
                }
            }
        }
        let mut pose = Pose { nodes };
        for layer in self.layers.iter() {
            layers::lay(&mut pose, layer, frame);
        }
        pose
    }

    pub fn bake(&self) -> Vec<Pose> {
        (0..self.frames).map(|f| self.sample(f as f32)).collect()
    }
}

fn dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn normalize(q: [f32; 4]) -> Option<[f32; 4]> {
    let length = q.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>().sqrt();
    (length > 0.0 && length.is_finite()).then(|| q.map(|v| (f64::from(v) / length) as f32))
}

fn clean_value(kind: Kind, mut value: [f32; 4]) -> Result<[f32; 4], String> {
    value[kind.width()..].fill(0.0);
    if !value.into_iter().all(f32::is_finite) {
        return Err("the key value must be finite".to_owned());
    }
    // Preserve a unit key's stored value when only interpolation changes.
    if kind == Kind::Rotation && (dot(value, value) - 1.0).abs() > f32::EPSILON * 2.0 {
        return normalize(value).ok_or_else(|| "rotation needs a nonzero quaternion".to_owned());
    }
    Ok(value)
}

fn value_at(kind: Kind, keys: &[Key], frame: f32) -> Option<[f32; 4]> {
    let first = keys.first()?;
    let last = keys.last()?;
    if frame.is_nan() || frame <= first.frame as f32 {
        return Some(first.value);
    }
    if frame >= last.frame as f32 {
        return Some(last.value);
    }
    let after = keys.partition_point(|k| (k.frame as f32) <= frame);
    let (a, b) = (keys[after - 1], keys[after]);
    if frame == a.frame as f32 || a.interp == Interp::Step {
        return Some(a.value);
    }
    let span = (b.frame - a.frame) as f32;
    let t = (frame - a.frame as f32) / span;
    Some(match a.interp {
        Interp::Step => a.value,
        Interp::Linear => {
            let value = anim_keys::lerp(kind, a.value, b.value, t);
            if value.into_iter().all(f32::is_finite) {
                value
            } else {
                // Opposite finite endpoints can overflow the subtraction.
                let t = f64::from(t);
                std::array::from_fn(|i| {
                    (f64::from(a.value[i]) * (1.0 - t) + f64::from(b.value[i]) * t) as f32
                })
            }
        }
        Interp::Smooth => smooth(kind, a, b, span, t),
    })
}

/// How fast `keys` move at `frame`, per frame: what a key put there needs
/// for a smooth stretch to keep its shape on both sides.
fn slope_at(kind: Kind, keys: &[Key], frame: f32) -> [f32; 4] {
    let after = keys.partition_point(|k| (k.frame as f32) <= frame);
    let Some(a) = after.checked_sub(1).map(|i| keys[i]) else {
        return [0.0; 4];
    };
    if a.frame as f32 == frame {
        return a.tangent;
    }
    let Some(b) = keys.get(after).filter(|_| a.interp == Interp::Smooth) else {
        return [0.0; 4];
    };
    let turns = kind == Kind::Rotation;
    let s = if turns && dot(a.value, b.value) < 0.0 { -1.0 } else { 1.0 };
    let span = (b.frame - a.frame) as f64;
    let t = (f64::from(frame) - a.frame as f64) / span;
    let part = |i: usize, w: [f64; 4]| {
        w[0] * f64::from(a.value[i])
            + w[1] * span * f64::from(a.tangent[i])
            + w[2] * f64::from(s * b.value[i])
            + w[3] * span * f64::from(s * b.tangent[i])
    };
    let (t2, t3) = (t * t, t * t * t);
    let value = [2.0 * t3 - 3.0 * t2 + 1.0, t3 - 2.0 * t2 + t, 3.0 * t2 - 2.0 * t3, t3 - t2];
    let slope = [6.0 * t2 - 6.0 * t, 3.0 * t2 - 4.0 * t + 1.0, 6.0 * t - 6.0 * t2, 3.0 * t2 - 2.0 * t];
    let mut d: [f64; 4] = std::array::from_fn(|i| part(i, slope) / span);
    if turns {
        // The sample goes back onto the sphere, and its slope with it.
        let v: [f64; 4] = std::array::from_fn(|i| part(i, value));
        let square = v.iter().map(|x| x * x).sum::<f64>().max(1e-12);
        let out = v.iter().zip(d).map(|(x, y)| x * y).sum::<f64>() / square;
        d = std::array::from_fn(|i| (d[i] - out * v[i]) / square.sqrt());
    }
    d.map(|v| v as f32)
}

/// Hermite interpolation. For a rotation the endpoints and derivatives
/// have to share a hemisphere, and every sample goes back onto the sphere.
fn smooth(kind: Kind, a: Key, b: Key, span: f32, t: f32) -> [f32; 4] {
    let s = if kind == Kind::Rotation && dot(a.value, b.value) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let (t, span) = (f64::from(t), f64::from(span));
    let t2 = t * t;
    let t3 = t2 * t;
    let out = std::array::from_fn(|i| {
        let value = (2.0 * t3 - 3.0 * t2 + 1.0) * f64::from(a.value[i])
            + (t3 - 2.0 * t2 + t) * span * f64::from(a.tangent[i])
            + (-2.0 * t3 + 3.0 * t2) * f64::from(s * b.value[i])
            + (t3 - t2) * span * f64::from(s * b.tangent[i]);
        value.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
    });
    if kind == Kind::Rotation {
        normalize(out).unwrap_or_else(|| anim_keys::lerp(kind, a.value, b.value, t as f32))
    } else {
        out
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod clip_tests;
