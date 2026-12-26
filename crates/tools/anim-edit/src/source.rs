//! The package's sparse `.anim.yaml` source and its bake to codecs 1 and 3.

use std::sync::Arc;

use key_curves::Keyed;
use serde::{Deserialize, Serialize};
use tags::anim::AnimationType;
use tags::anim_keys::Kind;
use tags::anim_sample::flag_array_bytes;
use tags::anim_write::{
    SelectedChannels, animated_stream_selected, flag_set_selected, static_stream_selected,
};

use crate::{AnimDoc, How, Interp, Key, Layer, Limit, Limits, Node, Tracks};

/// An animation item joins an existing local graph. The graph path has no
/// group prefix. The skeleton is in graph order, including unkeyed nodes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub graph: String,
    pub name: String,
    pub operation: Operation,
    pub frames: usize,
    pub nodes: Vec<SourceNode>,
    #[serde(default)]
    pub channels: Vec<SourceChannel>,
    /// Clips laid over the channels, the lowest first. A build plays what
    /// comes out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<SourceLayer>,
    /// How far the joints turn: for whoever edits it next. A build plays
    /// the keys as they are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<SourceLimit>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLimit {
    pub node: usize,
    pub limit: Limit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLayer {
    pub name: String,
    pub how: How,
    #[serde(default = "full")]
    pub weight: Keyed<f32>,
    /// The clip's frame its first falls on.
    #[serde(default)]
    pub at: usize,
    /// The bones it works on; absent is all it has keys for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<usize>>,
    #[serde(default = "yes")]
    pub on: bool,
    pub frames: usize,
    pub channels: Vec<SourceChannel>,
}

fn full() -> Keyed<f32> {
    Keyed::Fixed(1.0)
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Replace {
        animation: String,
    },
    Add {
        mode: String,
        class: String,
        #[serde(default = "any_type")]
        weapon_type: String,
        action: String,
        #[serde(default)]
        kind: ClipKind,
    },
}

fn any_type() -> String {
    "any".to_owned()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    #[default]
    Base,
    Overlay,
    Replacement,
}

impl From<ClipKind> for AnimationType {
    fn from(kind: ClipKind) -> Self {
        match kind {
            ClipKind::Base => Self::Base,
            ClipKind::Overlay => Self::Overlay,
            ClipKind::Replacement => Self::Replacement,
        }
    }
}

impl TryFrom<AnimationType> for ClipKind {
    type Error = String;

    fn try_from(kind: AnimationType) -> Result<Self, Self::Error> {
        match kind {
            AnimationType::Base => Ok(Self::Base),
            AnimationType::Overlay => Ok(Self::Overlay),
            AnimationType::Replacement => Ok(Self::Replacement),
            AnimationType::Unknown(n) => Err(format!("unsupported animation type {n}")),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceNode {
    pub name: Option<String>,
    pub parent: i16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Rotation,
    Translation,
    Scale,
}

impl From<SourceKind> for Kind {
    fn from(kind: SourceKind) -> Self {
        match kind {
            SourceKind::Rotation => Self::Rotation,
            SourceKind::Translation => Self::Translation,
            SourceKind::Scale => Self::Scale,
        }
    }
}

impl From<Kind> for SourceKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Rotation => Self::Rotation,
            Kind::Translation => Self::Translation,
            Kind::Scale => Self::Scale,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceChannel {
    pub node: usize,
    pub channel: SourceKind,
    pub keys: Vec<SourceKey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceKey {
    pub frame: usize,
    pub value: Vec<f32>,
    #[serde(default)]
    pub interp: Interp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tangent: Option<Vec<f32>>,
}

impl Source {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        serde_yaml_ng::from_slice(bytes).map_err(|err| err.to_string())
    }

    pub fn to_yaml(&self) -> Result<String, String> {
        serde_yaml_ng::to_string(self).map_err(|err| err.to_string())
    }

    /// Save sparse keys without reducing or converting rotations to angles.
    pub fn from_doc(graph: String, operation: Operation, doc: &AnimDoc) -> Self {
        Self {
            graph,
            name: doc.name().to_owned(),
            operation,
            frames: doc.frames(),
            nodes: doc
                .nodes()
                .iter()
                .map(|node| SourceNode {
                    name: node.name.clone(),
                    parent: node.parent,
                })
                .collect(),
            channels: channels_of(&doc.tracks),
            layers: doc
                .layers()
                .iter()
                .map(|layer| SourceLayer {
                    name: layer.name.clone(),
                    how: layer.how,
                    weight: layer.weight.clone(),
                    at: layer.at,
                    nodes: layer.nodes.clone(),
                    on: layer.on,
                    frames: layer.frames,
                    channels: channels_of(&layer.tracks),
                })
                .collect(),
            limits: doc
                .limits()
                .iter()
                .map(|(&node, &limit)| SourceLimit { node, limit })
                .collect(),
        }
    }

    /// Validate the item and make a document with empty undo history.
    pub fn doc(&self) -> Result<AnimDoc, String> {
        name("graph", &self.graph)?;
        name("name", &self.name)?;
        if self.graph.contains(':') {
            return Err("graph is a tag path without a group prefix".to_owned());
        }
        match &self.operation {
            Operation::Replace { animation } => name("animation", animation)?,
            Operation::Add {
                mode,
                class,
                weapon_type,
                action,
                ..
            } => {
                for (key, value) in [
                    ("mode", mode),
                    ("class", class),
                    ("weapon_type", weapon_type),
                    ("action", action),
                ] {
                    name(key, value)?;
                }
            }
        }
        node_count(self.nodes.len())?;
        let nodes = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| {
                if let Ok(parent) = usize::try_from(node.parent)
                    && (parent >= self.nodes.len() || parent == i)
                {
                    return Err(format!("node {i} has invalid parent {parent}"));
                }
                Ok(Node {
                    name: node.name.clone(),
                    parent: node.parent,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut doc = AnimDoc::new(self.name.clone(), self.frames, nodes.clone())?;
        fill(&mut doc, &self.channels)?;
        let mut layers = Vec::with_capacity(self.layers.len());
        for layer in &self.layers {
            let problem = |err: String| format!("layer {:?}: {err}", layer.name);
            let mut clip = AnimDoc::new(layer.name.clone(), layer.frames, nodes.clone()).map_err(problem)?;
            fill(&mut clip, &layer.channels).map_err(problem)?;
            let layer = Layer {
                name: layer.name.clone(),
                how: layer.how,
                weight: layer.weight.clone(),
                at: layer.at,
                nodes: layer.nodes.clone(),
                on: layer.on,
                frames: layer.frames,
                tracks: clip.tracks,
            };
            layer.check(nodes.len())?;
            layers.push(layer);
        }
        doc.layers = Arc::new(layers);
        let mut limits = Limits::new();
        for l in &self.limits {
            let problem = |err: String| format!("the limit of node {}: {err}", l.node);
            l.limit.check().map_err(problem)?;
            if l.node >= nodes.len() {
                return Err(problem(format!("the skeleton has {} nodes", nodes.len())));
            }
            if limits.insert(l.node, l.limit).is_some() {
                return Err(problem("it is given twice".into()));
            }
        }
        doc.limits = Arc::new(limits);
        Ok(doc)
    }
}

fn channels_of(tracks: &Tracks) -> Vec<SourceChannel> {
    let key = |kind: Kind, key: &Key| SourceKey {
        frame: key.frame,
        value: key.value[..kind.width()].to_vec(),
        interp: key.interp,
        tangent: (key.tangent != [0.0; 4]).then(|| key.tangent[..kind.width()].to_vec()),
    };
    tracks
        .iter()
        .map(|(&(node, kind), keys)| SourceChannel {
            node,
            channel: kind.into(),
            keys: keys.iter().map(|k| key(kind, k)).collect(),
        })
        .collect()
}

fn fill(doc: &mut AnimDoc, channels: &[SourceChannel]) -> Result<(), String> {
    for channel in channels {
        let track = (channel.node, Kind::from(channel.channel));
        let keys = channel.keys().map_err(|err| channel.problem(err))?;
        doc.validate_keys(track, &keys)
            .map_err(|err| channel.problem(err))?;
        if doc.tracks.insert(track, Arc::new(keys)).is_some() {
            return Err(channel.problem("channel appears twice"));
        }
    }
    Ok(())
}

fn name(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.as_bytes().contains(&0) {
        return Err(format!("{field} needs a nonempty name without NUL bytes"));
    }
    Ok(())
}

fn node_count(nodes: usize) -> Result<(), String> {
    if nodes == 0 {
        return Err("an animation graph needs at least one skeleton node".to_owned());
    }
    if nodes > usize::from(u8::MAX) {
        return Err(format!("a jmad animation has at most {} nodes", u8::MAX));
    }
    Ok(())
}

impl SourceChannel {
    fn problem(&self, message: impl std::fmt::Display) -> String {
        let kind = Kind::from(self.channel);
        format!("node {} {}: {message}", self.node, kind.name())
    }

    fn keys(&self) -> Result<Vec<Key>, String> {
        if self.keys.is_empty() {
            return Err("channel has no keys".to_owned());
        }
        let kind = Kind::from(self.channel);
        self.keys
            .iter()
            .map(|key| {
                let components = |field, values: &[f32]| {
                    if values.len() != kind.width() {
                        return Err(format!(
                            "frame {} {field} needs {} values",
                            key.frame,
                            kind.width()
                        ));
                    }
                    let mut out = [0.0; 4];
                    out[..values.len()].copy_from_slice(values);
                    Ok(out)
                };
                Ok(Key {
                    frame: key.frame,
                    value: components("value", &key.value)?,
                    interp: key.interp,
                    tangent: key
                        .tangent
                        .as_deref()
                        .map(|slope| components("tangent", slope))
                        .transpose()?
                        .unwrap_or([0.0; 4]),
                })
            })
            .collect()
    }
}

#[derive(Debug)]
pub struct Encoded {
    pub bytes: Vec<u8>,
    pub static_size: u16,
    pub animated_size: u32,
    /// Byte length of each of the two flag sets.
    pub flag_size: u8,
}

/// Bake sparse poses at integer frames. A base clip can put a constant
/// channel in codec 1. The engine reads only the animated stream for other
/// kinds, so even a constant keyed delta must use codec 3 there.
pub fn encode(doc: &AnimDoc, kind: ClipKind) -> Result<Encoded, String> {
    let flat = doc.flattened();
    let doc = flat.as_ref().unwrap_or(doc);
    let nodes = doc.nodes().len();
    node_count(nodes)?;
    let flag_size = (3 * flag_array_bytes(nodes)) as u8;
    let sample = |node, channel, frame| {
        doc.value_at(node, channel, frame as f32)
            .expect("the selected channel has keys")
    };

    let mut static_channels = SelectedChannels::default();
    let mut animated_channels = SelectedChannels::default();
    for (node, channel, keys) in doc.channels() {
        let constant = kind == ClipKind::Base
            && (keys.len() == 1 || {
                let first = keys[0].value;
                (1..doc.frames()).all(|frame| {
                    let value = sample(node, channel, frame);
                    value == first || (channel == Kind::Rotation && value == first.map(|v| -v))
                })
            });
        let index = match channel {
            Kind::Rotation => 0,
            Kind::Translation => 1,
            Kind::Scale => 2,
        };
        if constant {
            static_channels[index].push(node);
        } else {
            animated_channels[index].push(node);
        }
    }

    let mut bytes = if static_channels.iter().any(|nodes| !nodes.is_empty()) {
        static_stream_selected(&static_channels, |node, channel| sample(node, channel, 0))
    } else {
        Vec::new()
    };
    // Even a graph with the maximum node count fits the static size's
    // signed 16-bit field and the animated size's 32-bit field.
    let static_size = bytes.len() as u16;
    let animated_size = if animated_channels.iter().any(|nodes| !nodes.is_empty()) {
        let animated = animated_stream_selected(doc.frames(), &animated_channels, false, sample);
        bytes.extend(&animated);
        animated.len() as u32
    } else {
        0
    };
    bytes.extend(flag_set_selected(&static_channels, nodes));
    bytes.extend(flag_set_selected(&animated_channels, nodes));
    Ok(Encoded {
        bytes,
        static_size,
        animated_size,
        flag_size,
    })
}

#[cfg(test)]
mod tests;
