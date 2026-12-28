//! The Pose page's eyelids (docs/apps/studio/pose-studio.md, "Face"): how
//! far shut both eyes are, 0 at rest to 1.
//!
//! The game's human faces have an upper and a lower lid for each eye
//! (`f_l_eyelid_upper`). Shut is the upper lid moved to where the lower one
//! rests, as Lips' blinks have it. Like a brow's weight, it is read off the
//! bones' own keys and kept nowhere else.

use anim_edit::{Gesture, Node};
use tags::anim_keys::Kind;
use tags::anim_sample::NodeDefault;

use super::App;
use super::anim::{AnimError, parent_of};
use super::pose::{IDENTITY, conj, rotate, side_of};

/// The upper lids of a skeleton at `rest`, each with the move that shuts
/// it, in its parent's frame. An eye without both of its lids has none.
pub(crate) fn lids(nodes: &[Node], rest: &[NodeDefault]) -> Vec<(usize, [f32; 3])> {
    let find = |left: bool, end: &str| nodes.iter().position(|node| {
        let Some(name) = &node.name else { return false };
        let name = name.to_ascii_lowercase();
        let words: Vec<_> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
        words.iter().any(|word| matches!(*word, "eyelid" | "lid"))
            && words.iter().find_map(|word| side_of(word)) == Some(left)
            && words.contains(&end)
    });
    let pairs: Vec<_> = [true, false].into_iter()
        .filter_map(|left| Some((find(left, "upper")?, find(left, "lower")?)))
        .filter(|&(upper, lower)| upper.max(lower) < rest.len())
        .collect();
    if pairs.is_empty() {
        return Vec::new();
    }
    let local: Vec<_> = rest.iter().map(|r| (r.rotation, r.translation)).collect();
    let world = super::pose_ik::world(nodes, &local);
    pairs.into_iter().filter_map(|(upper, lower)| {
        let close: [f32; 3] = std::array::from_fn(|k| world[lower].1[k] - world[upper].1[k]);
        let parent = parent_of(nodes, upper).map_or(IDENTITY, |p| world[p].0);
        close.iter().any(|value| value.abs() > 1e-5).then(|| (upper, rotate(conj(parent), close)))
    }).collect()
}

/// How far shut a lid at `at` is.
fn shut(close: [f32; 3], at: [f32; 3], rest: [f32; 3]) -> f32 {
    let dot = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| a[k] * b[k]).sum::<f32>();
    dot(std::array::from_fn(|k| at[k] - rest[k]), close) / dot(close, close)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// How far shut the character's eyes are, or none without eyelids.
    pub fn pose_blink(&self) -> Result<Option<f32>, AnimError> {
        let rest = &self.pose_character()?.rest;
        let lids = lids(self.pose_nodes()?, rest);
        let mut sum = 0.0;
        for &(node, close) in &lids {
            sum += shut(close, self.pose_local(node)?.1, rest[node].translation);
        }
        Ok((!lids.is_empty()).then(|| sum / lids.len() as f32))
    }

    /// Shut both eyes this far, 0 to 1, one undo step or part of
    /// `gesture`'s: "Undo Blink". An eye open as at rest loses its key.
    pub fn pose_blink_set(&mut self, to: f32, gesture: Option<Gesture>) -> Result<(), AnimError> {
        if !(0.0..=1.0).contains(&to) {
            return Err(AnimError::Refused("a blink is 0 (open) to 1 (shut)".into()));
        }
        let c = self.pose_character()?;
        let mut moves = Vec::new();
        for (node, close) in lids(self.pose_nodes()?, &c.rest) {
            let (at, rest) = (self.pose_local(node)?.1, c.rest[node].translation);
            let by = to - shut(close, at, rest);
            let [x, y, z]: [f32; 3] = std::array::from_fn(|k| at[k] + close[k] * by);
            let rests = [x, y, z].iter().zip(rest).all(|(at, rest)| (at - rest).abs() < 1e-6);
            moves.push((node, Kind::Translation, (!rests).then_some([x, y, z, 0.0])));
        }
        if moves.is_empty() {
            return Err(AnimError::Refused("the skeleton has no eyelid bones (f_l_eyelid_upper and the like)".into()));
        }
        let before = self.pose_serial();
        let gesture = self.pose_gesture(gesture)?;
        self.pose_keys(&moves, gesture)?;
        self.pose_title(before, "Blink");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_eye_shuts_onto_its_lower_lid() {
        let names = ["head", "f_l_eyelid_upper", "f_l_eyelid_lower", "f_r_eyelid_upper"];
        let nodes: Vec<Node> = names.iter().enumerate().map(|(i, name)| Node { name: Some((*name).into()), parent: if i == 0 { -1 } else { 0 } }).collect();
        let rest = |parent: i16, z: f32| NodeDefault { parent, rotation: IDENTITY, translation: [0.0, 0.0, z], scale: 1.0 };
        let rest = [rest(-1, 1.0), rest(0, 0.03), rest(0, 0.01), rest(0, 0.03)];
        let found = lids(&nodes, &rest);
        assert_eq!(found.iter().map(|lid| lid.0).collect::<Vec<_>>(), [1], "the right eye has no lower lid");
        let close = found[0].1;
        assert!((close[2] + 0.02).abs() < 1e-6);
        assert!((shut(close, [0.0, 0.0, 0.02], rest[1].translation) - 0.5).abs() < 1e-4);
    }
}
