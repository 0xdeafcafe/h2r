//! A character's mouth (docs/tools/anim-edit/animation-documents.md, "The
//! mouth"): the shapes its own face makes, and a clip of a line's
//! [`MouthKeys`] played with them.
//!
//! A shape is a change to the face at rest, as an overlay clip holds it,
//! and is laid over it by the rule the game adds an overlay with
//! ([`Pose::add_overlay`]). One the character has no pose for shows as
//! `open`, by as much as it opens the jaw, so a face with a jaw alone moves
//! as the game's does.

use std::collections::BTreeMap;
use std::sync::Arc;

pub use key_curves::mouth::{Amounts, MouthKeys, Shape};
use tags::anim_keys::Kind;
use tags::anim_sample::{NodeDefault, NodeTransform, Pose};

use crate::fit::{fit, near};
use crate::layers::unkeyed;
use crate::turn::{conj, hamilton, unit};
use crate::{AnimDoc, Interp, Key, Node};

/// The action a shape's clip plays as, and the name of its draft.
pub fn shape_action(shape: Shape) -> String {
    format!("mouth_{}", shape.name())
}

/// The shapes a character has a pose for, each a change to its rest.
#[derive(Clone, Debug, Default)]
pub struct Face(BTreeMap<Shape, Pose>);

impl Face {
    /// `change` holds what each bone does, by the graph's nodes.
    pub fn set(&mut self, shape: Shape, change: Pose) {
        self.0.insert(shape, change);
    }

    pub fn get(&self, shape: Shape) -> Option<&Pose> {
        self.0.get(&shape)
    }

    /// How far each shape opens the jaw, against how far `open` does. A
    /// shape or a jaw nobody posed has the usual amount.
    pub fn jaw(&self, jaw: Option<usize>) -> Amounts {
        let mut out = Amounts::JAW;
        let turned = |shape: Shape| {
            let node = self.get(shape)?.nodes.get(jaw?)?;
            Some(turn(node.rotation))
        };
        let Some(most) = turned(Shape::Open).filter(|t| *t > 1e-3) else {
            return out;
        };
        for shape in Shape::ALL {
            if let Some(by) = turned(shape) {
                out.set(shape, f64::from(by / most).clamp(0.0, 1.0));
            }
        }
        out
    }

    /// The change to the rest at `tick`.
    pub fn at(&self, keys: &MouthKeys, tick: f64, nodes: usize) -> Result<Pose, String> {
        self.with(&keys.weights_at(tick), nodes)
    }

    /// The change to the rest with as much of each shape as `had` says. A
    /// channel any shape has it has too, whatever the weights.
    pub fn with(&self, had: &Amounts, nodes: usize) -> Result<Pose, String> {
        let mut weights = *had;
        for (shape, weight) in had.iter() {
            if self.get(shape).is_none() {
                let open = weights.get(Shape::Open) + weight * Amounts::JAW.get(shape);
                weights.set(Shape::Open, open);
            }
        }
        let mut out = Pose {
            nodes: vec![NodeTransform::default(); nodes],
        };
        for (shape, change) in &self.0 {
            out.add_overlay(change, weights.get(*shape) as f32)
                .map_err(|e| format!("{}: {e}", shape.name()))?;
        }
        Ok(out)
    }

    /// An overlay clip of `keys` over `ticks` ticks, one frame each, with
    /// keys on the bones the shapes move alone.
    pub fn clip(
        &self,
        name: String,
        nodes: Vec<Node>,
        keys: &MouthKeys,
        ticks: usize,
    ) -> Result<AnimDoc, String> {
        if self.0.is_empty() {
            return Err("the character has no mouth shapes".into());
        }
        let poses: Vec<Pose> = (0..ticks)
            .map(|t| self.at(keys, t as f64, nodes.len()))
            .collect::<Result<_, _>>()?;
        let count = nodes.len();
        let mut doc = AnimDoc::new(name, ticks, nodes)?;
        for (node, kind) in tracks(count) {
            let moves = |p: &Pose| p.nodes.get(node).is_some_and(|n| changed(kind, n));
            if !self.0.values().any(moves) {
                continue;
            }
            let want: Vec<[f32; 4]> = poses.iter().map(|p| value(kind, &p.nodes[node])).collect();
            doc.tracks
                .insert((node, kind), Arc::new(fit(kind, &[], &want)));
        }
        Ok(doc)
    }
}

/// How far a turn goes, in radians.
fn turn(q: [f32; 4]) -> f32 {
    let [x, y, z, w] = q;
    2.0 * (x * x + y * y + z * z).sqrt().atan2(w.abs())
}

fn tracks(nodes: usize) -> impl Iterator<Item = (usize, Kind)> {
    (0..nodes).flat_map(|n| Kind::ALL.into_iter().map(move |k| (n, k)))
}

fn has(kind: Kind, n: &NodeTransform) -> bool {
    match kind {
        Kind::Rotation => n.has_rotation,
        Kind::Translation => n.has_translation,
        Kind::Scale => n.has_scale,
    }
}

fn value(kind: Kind, n: &NodeTransform) -> [f32; 4] {
    match kind {
        Kind::Rotation => n.rotation,
        Kind::Translation => [n.translation[0], n.translation[1], n.translation[2], 0.0],
        Kind::Scale => [n.scale, 0.0, 0.0, 0.0],
    }
}

/// What `change` does, for the skeleton `to` in place of its own, `from`,
/// by the bones' names. Channels it does nothing on are left out, and a
/// shape that moves only bones the other skeleton hasn't is an error.
pub fn carried(change: &Pose, from: &[Node], to: &[Node]) -> Result<Pose, String> {
    let mut nodes = vec![NodeTransform::default(); to.len()];
    let (mut lost, mut landed) = (Vec::new(), false);
    for (n, bone) in change.nodes.iter().zip(from) {
        let moves = |kind| changed(kind, n);
        if !Kind::ALL.into_iter().any(moves) {
            continue;
        }
        let Some(at) = to.iter().position(|o| o.name == bone.name) else {
            lost.push(bone.name.as_deref().unwrap_or("a bone without a name"));
            continue;
        };
        nodes[at] = NodeTransform {
            has_rotation: moves(Kind::Rotation),
            has_translation: moves(Kind::Translation),
            has_scale: moves(Kind::Scale),
            ..*n
        };
        landed = true;
    }
    if landed || lost.is_empty() {
        Ok(Pose { nodes })
    } else {
        Err(format!("the skeleton has no {}", lost.join(", ")))
    }
}

/// Whether an overlay's bone does anything on a channel.
fn changed(kind: Kind, n: &NodeTransform) -> bool {
    has(kind, n) && !near(kind, value(kind, n), unkeyed(kind, None))
}

/// The change that takes `rest` to a base clip's `pose`. A channel the
/// clip has no keys for is at rest.
pub fn change_from_rest(pose: &Pose, rest: &[NodeDefault]) -> Result<Pose, String> {
    if pose.nodes.len() != rest.len() {
        return Err(format!(
            "the clip has {} bones and the model {}",
            pose.nodes.len(),
            rest.len()
        ));
    }
    let nodes = pose.nodes.iter().zip(rest).map(|(n, rest)| {
        let mut out = NodeTransform::default();
        if n.has_rotation {
            out.rotation = unit(hamilton(conj(rest.rotation), n.rotation));
            out.has_rotation = true;
        }
        if n.has_translation {
            out.translation = std::array::from_fn(|k| n.translation[k] - rest.translation[k]);
            out.has_translation = true;
        }
        if n.has_scale && rest.scale != 0.0 {
            out.scale = n.scale / rest.scale;
            out.has_scale = true;
        }
        out
    });
    Ok(Pose {
        nodes: nodes.collect(),
    })
}

impl AnimDoc {
    /// Hold `change` from the first frame, in place of every key, as one
    /// undo step. Bones it does nothing to have none. Whether it changed
    /// anything.
    pub fn hold_change(&mut self, change: &Pose) -> Result<bool, String> {
        if change.nodes.len() != self.nodes().len() {
            return Err("the pose is of another skeleton".into());
        }
        if !self.layers().is_empty() {
            return Err("the shape has layers: flatten them first".into());
        }
        let step = self.begin_gesture();
        let mut any = false;
        for (node, kind) in tracks(change.nodes.len()) {
            let n = &change.nodes[node];
            let keys = if changed(kind, n) {
                vec![Key {
                    frame: 0,
                    value: value(kind, n),
                    interp: Interp::Linear,
                    tangent: [0.0; 4],
                }]
            } else {
                Vec::new()
            };
            any |= self.replace_keys(node, kind, keys, Some(step))?;
        }
        Ok(any)
    }
}

#[cfg(test)]
#[path = "mouth_tests.rs"]
mod tests;
