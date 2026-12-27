//! Clips laid over a clip (docs/tools/anim-edit/animation-documents.md,
//! "Layers"). A document samples its own tracks, then each layer in turn;
//! a build plays the frames that come out, so nothing else has to know.

use std::collections::BTreeMap;
use std::sync::Arc;

use key_curves::{Curve, Keyed};
use serde::{Deserialize, Serialize};
use tags::anim_keys::{self, Kind};
use tags::anim_sample::{NodeDefault, NodeTransform, Pose};

use crate::fit::fit;
use crate::turn::{conj, hamilton};
use crate::{AnimDoc, Interp, Key, Track, Tracks, Undo, slope_at, value_at};

/// What a layer does to what is under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Its turns and moves come on top, as the game adds an overlay.
    #[default]
    Add,
    /// It takes the place of what is there.
    Replace,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub how: How,
    /// How much of it shows at each frame of the document, 0 to 1.
    pub weight: Keyed<f32>,
    /// The document's frame its first frame falls on. Before that and past
    /// its end it holds its first and last.
    pub at: usize,
    /// The bones it works on; none given is all it has keys for.
    pub nodes: Option<Vec<usize>>,
    pub on: bool,
    pub(crate) frames: usize,
    pub(crate) tracks: Tracks,
}

impl Layer {
    /// A layer of `clip` at full weight. An `Add` of a clip that is not an
    /// overlay (`overlay` false) adds how it differs from its own first
    /// frame.
    pub fn of(clip: &AnimDoc, how: How, overlay: bool) -> Self {
        let flat = clip.flattened();
        let clip = flat.as_ref().unwrap_or(clip);
        let mut tracks = clip.tracks.clone();
        if how == How::Add && !overlay {
            for (&(_, kind), keys) in &mut tracks {
                let Some(first) = value_at(kind, keys, 0.0) else {
                    continue;
                };
                let from_first = |v: [f32; 4]| match kind {
                    Kind::Rotation => hamilton(conj(first), v),
                    Kind::Translation => std::array::from_fn(|k| v[k] - first[k]),
                    Kind::Scale => [
                        if first[0] == 0.0 {
                            1.0
                        } else {
                            v[0] / first[0]
                        },
                        0.0,
                        0.0,
                        0.0,
                    ],
                };
                let want = dense(kind, keys, clip.frames, |f| f as f64)
                    .into_iter()
                    .map(from_first)
                    .collect::<Vec<_>>();
                let slope = |t: [f32; 4]| match kind {
                    Kind::Rotation => hamilton(conj(first), t),
                    Kind::Translation => t,
                    Kind::Scale => [
                        if first[0] == 0.0 {
                            0.0
                        } else {
                            t[0] / first[0]
                        },
                        0.0,
                        0.0,
                        0.0,
                    ],
                };
                let like: Vec<Key> = keys
                    .iter()
                    .map(|k| Key {
                        value: from_first(k.value),
                        tangent: slope(k.tangent),
                        ..*k
                    })
                    .collect();
                *keys = Arc::new(fit(kind, &like, &want));
            }
        }
        Self {
            name: clip.name.clone(),
            how,
            weight: Keyed::Fixed(1.0),
            at: 0,
            nodes: None,
            on: true,
            frames: clip.frames,
            tracks,
        }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The channels it changes.
    pub fn channels(&self) -> impl Iterator<Item = (usize, Kind)> + '_ {
        let mine = move |&(node, _): &Track| self.nodes.as_ref().is_none_or(|n| n.contains(&node));
        self.tracks.keys().copied().filter(mine)
    }

    /// How much of it shows at `frame` of the document.
    pub fn weight_at(&self, frame: f32) -> f32 {
        if self.on {
            self.weight.at(f64::from(frame)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn value_at(&self, track: Track, frame: f32) -> Option<[f32; 4]> {
        value_at(track.1, self.tracks.get(&track)?, frame - self.at as f32)
    }

    pub(crate) fn check(&self, nodes: usize) -> Result<(), String> {
        let bad = |why: &str| Err(format!("layer {:?}: {why}", self.name));
        if self.name.trim().is_empty() {
            return Err("a layer needs a name".into());
        }
        if self.frames == 0 {
            return bad("it has no frames");
        }
        let given = self
            .nodes
            .iter()
            .flatten()
            .chain(self.tracks.keys().map(|(node, _)| node));
        if given.copied().any(|n| n >= nodes) {
            return bad(&format!("the skeleton has {nodes} bones"));
        }
        let weights: Vec<f32> = match &self.weight {
            Keyed::Fixed(w) => vec![*w],
            Keyed::Curve(c) => c.keys().iter().map(|k| k.value).collect(),
        };
        if weights.iter().any(|w| !(0.0..=1.0).contains(w)) {
            return bad("its weight goes from 0 to 1");
        }
        Ok(())
    }

    /// Its frames as the document's frames `src` played them.
    pub(crate) fn remap(&mut self, src: &[f64]) {
        let at = self.at as f64;
        let mine: Vec<f64> = src
            .iter()
            .map(|f| (f - at).clamp(0.0, (self.frames - 1) as f64))
            .collect();
        self.tracks = remap(&self.tracks, &mine);
        self.frames = src.len();
        self.at = 0;
        if let Keyed::Curve(c) = &self.weight {
            let seen: Vec<f32> = src.iter().map(|f| c.at(*f).clamp(0.0, 1.0)).collect();
            if let Ok(c) = Curve::from_samples(0.0, 1.0, &seen, 0.002) {
                self.weight = Keyed::Curve(c);
            }
        }
    }
}

/// Lay `layer` over `pose` at `frame`.
pub(crate) fn lay(pose: &mut Pose, layer: &Layer, frame: f32) {
    let weight = layer.weight_at(frame);
    if weight == 0.0 {
        return;
    }
    if layer.how == How::Add {
        let mut over = Pose {
            nodes: vec![NodeTransform::default(); pose.nodes.len()],
        };
        for track in layer.channels() {
            if let Some(v) = layer.value_at(track, frame) {
                put(&mut over.nodes[track.0], track.1, v);
            }
        }
        // The counts are equal, and a unit turn on a unit turn has a length.
        let added = pose.add_overlay(&over, weight);
        debug_assert!(added.is_ok());
        return;
    }
    for track in layer.channels() {
        let Some(v) = layer.value_at(track, frame) else {
            continue;
        };
        let node = &mut pose.nodes[track.0];
        let under = get(node, track.1);
        put(
            node,
            track.1,
            if weight == 1.0 {
                v
            } else {
                anim_keys::lerp(track.1, under, v, weight)
            },
        );
    }
}

pub(crate) fn put(node: &mut NodeTransform, kind: Kind, v: [f32; 4]) {
    match kind {
        Kind::Rotation => (node.rotation, node.has_rotation) = (v, true),
        Kind::Translation => (node.translation, node.has_translation) = ([v[0], v[1], v[2]], true),
        Kind::Scale => (node.scale, node.has_scale) = (v[0], true),
    }
}

pub(crate) fn get(node: &NodeTransform, kind: Kind) -> [f32; 4] {
    match kind {
        Kind::Rotation => node.rotation,
        Kind::Translation => [
            node.translation[0],
            node.translation[1],
            node.translation[2],
            0.0,
        ],
        Kind::Scale => [node.scale, 0.0, 0.0, 0.0],
    }
}

/// `keys` at `frames` frames, each showing the time `time` gives for it.
pub(crate) fn dense(
    kind: Kind,
    keys: &[Key],
    frames: usize,
    time: impl Fn(usize) -> f64,
) -> Vec<[f32; 4]> {
    (0..frames)
        .filter_map(|f| value_at(kind, keys, time(f) as f32))
        .collect()
}

/// A key at `frame` for the time `t` of `keys`, played at `speed` of those
/// frames to one, towards the time `ahead`.
pub(crate) fn key_at(
    kind: Kind,
    keys: &[Key],
    frame: usize,
    t: f64,
    ahead: f64,
    speed: f64,
) -> Key {
    // The ease of the stretch it leads into, which played backwards is the
    // one before it.
    let lead = keys
        .partition_point(|k| k.frame as f64 <= ahead)
        .saturating_sub(1);
    Key {
        frame,
        value: value_at(kind, keys, t as f32).unwrap_or_default(),
        interp: keys.get(lead).map_or(Interp::Linear, |k| k.interp),
        tangent: slope_at(kind, keys, t as f32).map(|v| v * speed as f32),
    }
}

/// `tracks` played so that frame `f` shows their time `src[f]`. A key stays
/// a key where its time still falls, on the nearest whole frame, and its
/// slope goes with the speed. Where the speed changes there is a key too,
/// so a cut or a hold leaves the shape on both sides of it alone.
pub(crate) fn remap(tracks: &Tracks, src: &[f64]) -> Tracks {
    let before = |f: usize| f.checked_sub(1).map(|b| src[f] - src[b]);
    let next = |f: usize| src.get(f + 1).map(|n| n - src[f]);
    let breaks = |f: usize| match (before(f), next(f)) {
        (Some(a), Some(b)) => (a - b).abs() > 0.25 * a.abs().max(b.abs()),
        _ => true,
    };
    // Beside a cut or a hold, the speed of the side that plays.
    let speed = |f: usize| {
        let sides = [before(f), next(f)]
            .into_iter()
            .flatten()
            .filter(|s| *s != 0.0);
        sides
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or(0.0)
    };
    let one = |(&(node, kind), keys): (&Track, &Arc<Vec<Key>>)| {
        let want = dense(kind, keys, src.len(), |f| src[f]);
        // The time nearest each frame's own of those that ask for a key.
        let mut at: BTreeMap<usize, f64> = BTreeMap::new();
        let mut ask = |frame: usize, t: f64| {
            let have = at.entry(frame).or_insert(t);
            if (t - src[frame]).abs() < (*have - src[frame]).abs() {
                *have = t;
            }
        };
        let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
            return ((node, kind), Arc::clone(keys));
        };
        let moves = first.frame as f64..=last.frame as f64;
        for (f, &now) in src.iter().enumerate() {
            if breaks(f) && moves.contains(&now) {
                ask(f, now);
            }
            let Some(was) = f.checked_sub(1).map(|b| src[b]).filter(|was| *was != now) else {
                continue;
            };
            if breaks(f) && breaks(f - 1) && f + 1 < src.len() && f > 1 {
                // A jump: the keys it passes are gone.
                continue;
            }
            let from = keys.partition_point(|k| (k.frame as f64) < was.min(now));
            for t in keys[from..]
                .iter()
                .map(|k| k.frame as f64)
                .take_while(|t| *t <= was.max(now))
            {
                ask(
                    if (t - was).abs() < (now - t).abs() {
                        f - 1
                    } else {
                        f
                    },
                    t,
                );
            }
        }
        let like: Vec<Key> = at
            .into_iter()
            .map(|(f, t)| {
                let ahead = src.get(f + 1).map_or(t, |next| (src[f] + next) / 2.0);
                key_at(kind, keys, f, t, ahead, speed(f))
            })
            .collect();
        ((node, kind), Arc::new(fit(kind, &like, &want)))
    };
    tracks.iter().map(one).collect()
}

/// What a channel with no keys shows: the model's rest on a base clip, no
/// change on an overlay.
pub(crate) fn unkeyed(kind: Kind, rest: Option<&NodeDefault>) -> [f32; 4] {
    match (kind, rest) {
        (Kind::Rotation, Some(r)) => r.rotation,
        (Kind::Translation, Some(r)) => [r.translation[0], r.translation[1], r.translation[2], 0.0],
        (Kind::Scale, Some(r)) => [r.scale, 0.0, 0.0, 0.0],
        (kind, None) => get(&NodeTransform::default(), kind),
    }
}

impl AnimDoc {
    /// The layers over the document's own tracks, the lowest first.
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Change the layers, as one undo step named `label`. Whether they
    /// changed; a bad one changes nothing. A channel a layer works on that
    /// the document has no keys for gets what is under it, `rest`, keyed at
    /// frame 0. No `rest` is an overlay's, where that is no change at all.
    pub fn edit_layers(
        &mut self,
        label: &str,
        rest: Option<&[NodeDefault]>,
        edit: impl FnOnce(&mut Vec<Layer>) -> Result<(), String>,
    ) -> Result<bool, String> {
        if rest.is_some_and(|r| r.len() != self.nodes.len()) {
            return Err("the model's skeleton is not the clip's".into());
        }
        let mut layers = self.layers.to_vec();
        edit(&mut layers)?;
        layers.iter().try_for_each(|l| l.check(self.nodes.len()))?;
        if layers == *self.layers {
            return Ok(false);
        }
        self.step(label);
        for (node, kind) in layers.iter().flat_map(Layer::channels) {
            let value = unkeyed(kind, rest.map(|r| &r[node]));
            let under = Key {
                frame: 0,
                value,
                interp: Interp::Linear,
                tangent: [0.0; 4],
            };
            self.tracks
                .entry((node, kind))
                .or_insert_with(|| Arc::new(vec![under]));
        }
        self.layers = Arc::new(layers);
        Ok(true)
    }

    /// This document with its layers put into its own keys, when it has any.
    pub fn flattened(&self) -> Option<Self> {
        if self.layers.is_empty() {
            return None;
        }
        let poses = self.bake();
        let mut tracks = self.tracks.clone();
        for (node, kind) in self
            .layers
            .iter()
            .filter(|l| l.on)
            .flat_map(Layer::channels)
        {
            let want: Vec<[f32; 4]> = poses.iter().map(|p| get(&p.nodes[node], kind)).collect();
            tracks.insert(
                (node, kind),
                Arc::new(fit(kind, self.keys(node, kind), &want)),
            );
        }
        Some(Self {
            name: self.name.clone(),
            frames: self.frames,
            nodes: self.nodes.clone(),
            tracks,
            layers: Arc::default(),
            limits: self.limits.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
            held: None,
            revision: 0,
            next_gesture: 0,
            steps: Arc::default(),
        })
    }

    /// Put the layers into the document's own keys, as one undo step.
    /// Whether it had any.
    pub fn flatten(&mut self) -> bool {
        let Some(flat) = self.flattened() else {
            return false;
        };
        self.step("Flatten layers");
        self.tracks = flat.tracks;
        self.layers = Arc::default();
        true
    }

    /// A new undo step named `label`: the document as it stands goes on the
    /// history, and its revision moves on.
    pub(crate) fn step(&mut self, label: &str) {
        let serial = self
            .steps
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        self.undo.push(Undo {
            was: self.state(),
            gesture: None,
            serial,
            label: Some(label.to_owned()),
        });
        self.redo.clear();
        self.revision += 1;
    }
}
