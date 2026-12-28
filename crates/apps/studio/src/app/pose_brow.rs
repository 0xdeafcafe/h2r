//! The Pose page's brows (docs/apps/studio/pose-studio.md, "Face"): a
//! weight for each brow bone, -1 lowered to 1 raised.
//!
//! The game's human faces have four brow bones, named `f_l_brow_inner`,
//! `f_l_brow_outer` and their right sides. The reach is Studio's own, not
//! the game's: a weight of 1 moves the bone up the face by [`REACH`] of
//! its brow's length (inner to outer bone), so it scales with the head.
//! The weight is not kept anywhere: it is read off the bone's own key, so a
//! dial, a mirror, a preset or an undo that moves the bone moves its
//! slider.

use anim_edit::{Gesture, Node};
use tags::anim_keys::Kind;
use tags::anim_sample::NodeDefault;

use super::App;
use super::anim::{AnimError, parent_of};
use super::pose::{IDENTITY, conj, rotate, side_of};

/// How far a weight of 1 moves a bone, of its brow's length.
pub const REACH: f32 = 0.35;

/// Which end of the brow a bone is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Inner,
    Outer,
}

impl Part {
    pub const ALL: [Part; 2] = [Part::Inner, Part::Outer];

    pub fn name(self) -> &'static str {
        match self {
            Part::Inner => "inner",
            Part::Outer => "outer",
        }
    }
}

/// A brow bone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brow {
    pub node: usize,
    pub left: bool,
    pub part: Part,
    /// The move of a weight of 1, in the bone's parent's frame.
    up: [f32; 3],
}

impl Brow {
    /// Local translation added at this weight.
    pub(super) fn offset(&self, weight: f32) -> [f32; 3] {
        self.up.map(|component| component * weight)
    }

    /// The weight of a bone at `translation`, at `rest` at 0.
    fn weight(&self, translation: [f32; 3], rest: [f32; 3]) -> f32 {
        let dot = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| a[k] * b[k]).sum::<f32>();
        dot(std::array::from_fn(|k| translation[k] - rest[k]), self.up) / dot(self.up, self.up)
    }
}

/// The side and the end of the brow bone named `name`.
pub(super) fn named(name: &str) -> Option<(bool, Part)> {
    let name = name.to_ascii_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    if !words.iter().any(|w| matches!(*w, "brow" | "eyebrow")) {
        return None;
    }
    let side = words.iter().find_map(|w| side_of(w))?;
    let part = Part::ALL.into_iter().find(|p| words.contains(&p.name()))?;
    Some((side, part))
}

/// The brow bones of a skeleton at `rest`, left before right and inner
/// before outer. A side with only one of its two has none: its length is
/// what the reach is taken from.
pub fn brows(nodes: &[Node], rest: &[NodeDefault]) -> Vec<Brow> {
    let local: Vec<_> = rest.iter().map(|r| (r.rotation, r.translation)).collect();
    let find = |left: bool, part: Part| nodes.iter().position(|n| n.name.as_deref().and_then(named) == Some((left, part)));
    let pairs: Vec<(bool, usize, usize)> = [true, false]
        .into_iter()
        .filter_map(|left| Some((left, find(left, Part::Inner)?, find(left, Part::Outer)?)))
        .filter(|&(_, a, b)| a < local.len() && b < local.len())
        .collect();
    if pairs.is_empty() {
        return Vec::new();
    }
    let world = super::pose_ik::world(nodes, &local);
    let mut out = Vec::new();
    for (left, inner, outer) in pairs {
        let (a, b) = (world[inner].1, world[outer].1);
        let length = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
        if length < 1e-5 {
            continue;
        }
        for (node, part) in [(inner, Part::Inner), (outer, Part::Outer)] {
            // Up the face is the model's up: Halo's models stand along z.
            let parent = parent_of(nodes, node).map_or(IDENTITY, |p| world[p].0);
            out.push(Brow { node, left, part, up: rotate(conj(parent), [0.0, 0.0, REACH * length]) });
        }
    }
    out
}

impl App {
    /// The character's brow bones, each with its weight as posed. None for
    /// a skeleton without them.
    pub fn pose_brows(&self) -> Result<Vec<(Brow, f32)>, AnimError> {
        let c = self.pose_character()?;
        brows(self.pose_nodes()?, &c.rest)
            .into_iter()
            .map(|b| Ok((b, b.weight(self.pose_local(b.node)?.1, c.rest[b.node].translation))))
            .collect()
    }

    /// Put brow bones (by node) at weights, -1 to 1, one undo step or part
    /// of `gesture`'s: "Undo Set brows". What a hand moved across the face
    /// stays; a bone left at its rest loses its key.
    pub fn pose_brow(&mut self, set: &[(usize, f32)], gesture: Option<Gesture>) -> Result<(), AnimError> {
        let refused = |why: String| Err(AnimError::Refused(why));
        let have = self.pose_brows()?;
        if have.is_empty() {
            return refused("the skeleton has no brow bones (f_l_brow_inner and the like)".into());
        }
        let c = self.pose_character()?;
        let doc = c.doc;
        let mut moves = Vec::new();
        for &(node, weight) in set {
            if !(-1.0..=1.0).contains(&weight) {
                return refused("a brow's weight is -1 (lowered) to 1 (raised)".into());
            }
            let Some((brow, now)) = have.iter().find(|(b, _)| b.node == node) else {
                return refused(format!("{} is no brow bone", self.pose_bone_name(node)));
            };
            let (at, rest) = (self.pose_local(node)?.1, c.rest[node].translation);
            let offset = brow.offset(weight - now);
            let to: [f32; 3] = std::array::from_fn(|k| at[k] + offset[k]);
            let rests = (0..3).all(|k| (to[k] - rest[k]).abs() < 1e-6);
            moves.push((node, (!rests).then_some(to)));
        }
        let before = self.pose_serial();
        let gesture = self.pose_gesture(gesture)?;
        let clip = self.anim_doc_mut(doc)?;
        for (node, to) in moves {
            match to {
                Some([x, y, z]) => clip.set_key_during_gesture(node, Kind::Translation, 0, [x, y, z, 0.0], None, Some(gesture)),
                None => clip.replace_keys(node, Kind::Translation, Vec::new(), Some(gesture)),
            }
            .map_err(AnimError::Refused)?;
        }
        self.pose_title(before, "Set brows");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, parent: i16) -> Node {
        Node { name: Some(name.to_owned()), parent }
    }

    fn rest(parent: i16, rotation: [f32; 4], translation: [f32; 3]) -> NodeDefault {
        NodeDefault { parent, rotation, translation, scale: 1.0 }
    }

    /// The game's names; the head's own frame has x up, as its bones lie
    /// along x.
    fn face() -> (Vec<Node>, Vec<NodeDefault>) {
        let half = 0.5f32.sqrt();
        let head = [0.0, -half, 0.0, half];
        (
            vec![
                node("b_head", -1),
                node("f_r_brow_outer", 0),
                node("f_r_brow_inner", 0),
                node("f_l_brow_inner", 0),
                node("f_l_brow_outer", 0),
                node("f_l_eyelid_upper", 0),
            ],
            vec![
                rest(-1, head, [0.0, 0.0, 0.6]),
                rest(0, IDENTITY, [0.05, -0.03, 0.0]),
                rest(0, IDENTITY, [0.05, -0.01, 0.0]),
                rest(0, IDENTITY, [0.05, 0.01, 0.0]),
                rest(0, IDENTITY, [0.05, 0.03, 0.0]),
                rest(0, IDENTITY, [0.04, 0.02, 0.0]),
            ],
        )
    }

    #[test]
    fn brows_are_the_four_named_bones_and_rise_along_the_models_up() {
        let (nodes, rest) = face();
        let found = brows(&nodes, &rest);
        let order: Vec<_> = found.iter().map(|b| (b.node, b.left, b.part)).collect();
        assert_eq!(order, [(3, true, Part::Inner), (4, true, Part::Outer), (2, false, Part::Inner), (1, false, Part::Outer)]);
        for b in &found {
            let up = rotate(rest[0].rotation, b.up);
            assert!(up[0].abs() < 1e-6 && up[1].abs() < 1e-6 && (up[2] - 0.02 * REACH).abs() < 1e-6, "{up:?}");
        }
    }

    #[test]
    fn a_weight_reads_back_and_ignores_a_move_across_the_face() {
        let (nodes, rest) = face();
        let b = brows(&nodes, &rest)[0];
        let at = rest[b.node].translation;
        assert_eq!(b.weight(at, at), 0.0);
        let raised: [f32; 3] = std::array::from_fn(|k| at[k] + b.up[k] * 0.5);
        assert!((b.weight(raised, at) - 0.5).abs() < 1e-4);
        assert!((b.weight([raised[0], raised[1] + 0.01, raised[2]], at) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn a_skeleton_without_a_whole_brow_has_none() {
        let (mut nodes, rest) = face();
        nodes[4].name = Some("f_l_cheek".into());
        assert!(brows(&nodes, &rest).iter().all(|b| !b.left), "the left brow has no outer bone");
        nodes[1].name = None;
        assert!(brows(&nodes, &rest).is_empty());
    }
}
