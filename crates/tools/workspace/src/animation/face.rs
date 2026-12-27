//! The mouth shapes a character of the map has, and a pose with its mouth
//! moved. A shape is an overlay of the character's own animations, found as
//! the game finds `talk`, which is `open` when there is no `mouth_open`
//! (docs/tools/anim-edit/animation-documents.md, "The mouth").
use std::collections::BTreeMap;

use anim_edit::Node;
use anim_edit::mouth::{Amounts, Face, Shape, carried, shape_action};
use tags::anim_sample::{NodeDefault, Pose};

use super::alone::find_overlay;
use super::*;

/// A unit's reference to its model, and the model's to what is drawn and to
/// its animations.
const MODEL: u32 = 0x34;
const DRAWN: u32 = 0;
const GRAPH: u32 = 0x10;
/// The skeleton of what is drawn.
const BONES: usize = 0x48;
const BONE_SIZE: usize = 0x60;

/// What a character's face can do.
pub(crate) struct Character {
    /// Each shape, by the skeleton of the graph it is in.
    shapes: Vec<(Shape, Vec<Node>, Pose)>,
    /// Where each bone of its model rests, or why nobody knows.
    rest: Result<BTreeMap<String, NodeDefault>, String>,
}

impl Character {
    /// The character of a biped or a vehicle.
    pub fn read(cx: &Cx<'_>, unit: TagId) -> Result<Self, String> {
        let model = cx.read_block(unit)?.tag_at(MODEL);
        let model = cx.read_block(model.ok_or("it has no model")?)?;
        let graph = model
            .tag_at(GRAPH)
            .ok_or("its model has no animations of its own")?;
        let mut shapes = Vec::new();
        for shape in Shape::ALL {
            let own = shape_action(shape);
            let actions = [own.as_str(), "talk"];
            // `talk` is the jaw all the way down.
            let actions = &actions[..if shape == Shape::Open { 2 } else { 1 }];
            for action in actions {
                let on = |why: String| format!("its animation {action:?}: {why}");
                if let Some(found) = find_overlay(cx, graph, action).map_err(on)? {
                    let pose = found.clip.sample(0.0).map_err(|e| on(e.to_string()))?;
                    shapes.push((shape, found.nodes, pose));
                    break;
                }
            }
        }
        if !shapes.iter().any(|(shape, ..)| *shape == Shape::Open) {
            return Err("it has no animation \"talk\" or \"mouth_open\" to open it with".into());
        }
        let rest = match model.tag_at(DRAWN) {
            Some(drawn) => cx
                .read_block(drawn)
                .and_then(|b| resting(&b, &cx.set.strings)),
            None => Err("its model draws nothing".into()),
        };
        Ok(Self { shapes, rest })
    }

    /// Its mouth on the skeleton `nodes`.
    pub fn on(&self, nodes: &[Node]) -> Result<Mouth, String> {
        let mut face = Face::default();
        let mut moved = vec![[false; 3]; nodes.len()];
        for (shape, from, pose) in &self.shapes {
            let change = carried(pose, from, nodes)
                .map_err(|why| format!("the {} mouth: {why}", shape.name()))?;
            for (moved, n) in moved.iter_mut().zip(&change.nodes) {
                moved[0] |= n.has_rotation;
                moved[1] |= n.has_translation;
                moved[2] |= n.has_scale;
            }
            face.set(*shape, change);
        }
        let rest = |n: &Node| {
            let rest = self.rest.as_ref().map_err(String::clone)?;
            let name = n.name.as_deref().unwrap_or_default();
            let rest = rest.get(name).copied();
            rest.ok_or_else(|| format!("its model has no bone {name:?}"))
        };
        Ok(Mouth {
            face,
            rest: nodes.iter().map(rest).collect(),
            moved,
        })
    }
}

/// A character's mouth on one skeleton.
pub(crate) struct Mouth {
    face: Face,
    rest: Vec<Result<NodeDefault, String>>,
    /// Whether a shape turns, moves or scales each bone.
    moved: Vec<[bool; 3]>,
}

impl Mouth {
    /// Lays the mouth over `pose`. A bone the pose says nothing of is at
    /// rest under it.
    pub fn over(&self, pose: &mut Pose, weights: &Amounts) -> Result<(), String> {
        let bones = pose.nodes.iter_mut().zip(&self.moved).zip(&self.rest);
        for ((to, [turns, moves, scales]), rest) in bones {
            let turn = *turns && !to.has_rotation;
            let shift = *moves && !to.has_translation;
            let scale = *scales && !to.has_scale;
            if !(turn || shift || scale) {
                continue;
            }
            let rest = rest.as_ref().map_err(|why| {
                format!("the animations leave a bone of the mouth at rest, and {why}")
            })?;
            if turn {
                (to.rotation, to.has_rotation) = (rest.rotation, true);
            }
            if shift {
                (to.translation, to.has_translation) = (rest.translation, true);
            }
            if scale {
                (to.scale, to.has_scale) = (rest.scale, true);
            }
        }
        let change = self.face.with(weights, pose.nodes.len())?;
        pose.add_overlay(&change, 1.0).map_err(|e| e.to_string())
    }
}

/// Where each bone of a render model rests, by its name.
fn resting(
    drawn: &Block,
    strings: &[Option<String>],
) -> Result<BTreeMap<String, NodeDefault>, String> {
    let bones = rows(drawn, BONES, BONE_SIZE)
        .map_err(|_| "its model's skeleton is damaged".to_owned())?
        .ok_or("its model has no skeleton")?;
    let mut rest = BTreeMap::new();
    for at in (0..bones.bytes.len()).step_by(BONE_SIZE) {
        let float = |from: usize| f32::from_bits(word(&bones.bytes, at + from));
        let Some(name) = row_name(bones, at, strings)? else {
            continue;
        };
        let bone = NodeDefault {
            parent: half(&bones.bytes, at + 4) as i16,
            translation: std::array::from_fn(|k| float(0xc + 4 * k)),
            rotation: std::array::from_fn(|k| float(0x18 + 4 * k)),
            scale: float(0x28),
        };
        rest.insert(name.to_owned(), bone);
    }
    Ok(rest)
}
