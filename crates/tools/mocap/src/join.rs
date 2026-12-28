//! How a take goes into the game: which of it is his, what the rest of him
//! does, what his hands stay on, how often it goes round, and how it blends
//! with the clips either side.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::motion::weight;
use crate::rig::{Fitted, Rig};
use crate::{Joint, Map, Pose, Skeleton, Solved};

/// Which parts of the character the take moves.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moves {
    #[default]
    Upper,
    ArmsAndHead,
    Arms,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Legs {
    #[default]
    Yours,
    Stance,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Joins {
    /// Frames that go over from the clip before, and to the clip after.
    pub blend_in: u32,
    pub blend_out: u32,
    pub times: u32,
    pub moves: Moves,
    pub legs: Legs,
    /// The right hand keeps the stance's hold of the weapon's grip.
    pub on_grip: bool,
    /// The left hand stays where the stance has it on the weapon.
    pub on_barrel: bool,
}

impl Joins {
    pub const MOST_TIMES: u32 = 20;
    pub const MOST_BLEND: u32 = 60;
}

impl Default for Joins {
    fn default() -> Self {
        Self { blend_in: 0, blend_out: 0, times: 1, moves: Moves::Upper, legs: Legs::Yours, on_grip: false, on_barrel: false }
    }
}

/// The game's own clips round a take, on the same skeleton. A root is an
/// offset from where the skeleton stands at rest.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around<'a> {
    pub before: Option<&'a Pose>,
    pub after: Option<&'a Pose>,
    /// The stance that holds the weapon, over its own frames.
    pub stance: &'a [Pose],
}

/// What moves a node of the character.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Region {
    Legs,
    Body,
    Head,
    Arms,
}

fn regions(rig: &Rig) -> Vec<Region> {
    use Joint::*;
    let of = |node: usize| {
        let mut next = Some(node);
        while let Some(node) = next {
            for (joints, region) in [
                (&[LeftShoulder, RightShoulder][..], Region::Arms),
                (&[CenterHead, TopHead], Region::Head),
                (&[LeftHip, RightHip], Region::Legs),
                (&[Spine, CenterShoulder], Region::Body),
                (&[Root], Region::Legs),
            ] {
                if joints.iter().any(|&j| rig.node(j) == Some(node)) {
                    return region;
                }
            }
            next = rig.parent(node);
        }
        Region::Legs
    };
    (0..rig.len()).map(of).collect()
}

/// `solved` as it goes into the game. What needs a stance and has none is
/// left as it is.
pub fn into_game(solved: &Solved, skeleton: &Skeleton, map: &Map, into: &Joins, game: Around) -> Solved {
    let mut out = solved.clone();
    let bones = skeleton.bones.len();
    let fits = |pose: &&Pose| pose.rotations.len() == bones;
    let stance: Vec<Fitted> = game.stance.iter().filter(fits).map(Fitted::from).collect();
    let rig = Rig::new(skeleton, map);
    let regions = regions(&rig);
    let mut poses: Vec<Fitted> = solved.root.iter().zip(&solved.rotations).map(|(root, r)| Fitted::new(*root, r)).collect();
    if poses.is_empty() {
        return out;
    }

    let mine = |region: Region| match region {
        Region::Legs => into.legs == Legs::Yours,
        Region::Body => into.moves == Moves::Upper,
        Region::Head => into.moves != Moves::Arms,
        Region::Arms => true,
    };
    let once = poses.len();
    let times = into.times.clamp(1, Joins::MOST_TIMES) as usize;
    poses = (0..once * times).map(|n| poses[n % once].clone()).collect();
    if !stance.is_empty() {
        for (n, pose) in poses.iter_mut().enumerate() {
            let his = &stance[n % stance.len()];
            if !regions.iter().all(|r| mine(*r)) {
                *pose = mixed(&rig, pose, his, |node| mine(regions[node]));
            }
            if into.on_grip {
                rig.hold_grip(pose, his);
            }
            if into.on_barrel {
                rig.hold_barrel(pose, his);
            }
        }
    }

    let all = poses.len();
    let (mut head, mut tail) = (into.blend_in as usize, into.blend_out as usize);
    if head + tail > all {
        head = head * all / (head + tail);
        tail = all - head;
    }
    for (frames, from, other) in [(head, false, game.before), (tail, true, game.after)] {
        let Some(other) = other.filter(fits).map(Fitted::from) else { continue };
        for step in 0..frames {
            let pose = &mut poses[if from { all - 1 - step } else { step }];
            pose.blend(&other, 1.0 - weight((step + 1) as f32 / (frames + 1) as f32));
        }
    }
    out.root = poses.iter().map(|p| p.root.to_array()).collect();
    out.rotations = poses.iter().map(|p| p.rotations.iter().map(|q| q.to_array()).collect()).collect();
    out
}

/// `mine` where `keep` says so and `his` elsewhere. What is kept points where
/// it pointed, whatever it hangs from now.
fn mixed(rig: &Rig, mine: &Fitted, his: &Fitted, keep: impl Fn(usize) -> bool) -> Fitted {
    let world = rig.turns(mine);
    let mut out = his.clone();
    if rig.root().is_some_and(|node| keep(node)) {
        out.root = mine.root;
    }
    for &node in rig.order() {
        if !keep(node) {
            continue;
        }
        // Under what is kept, its own turn says the same.
        if rig.parent(node).is_some_and(&keep) {
            out.rotations[node] = mine.rotations[node];
        } else {
            rig.set_world(&mut out, node, world[node]);
        }
    }
    out
}

impl Fitted {
    pub(super) fn new(root: [f32; 3], rotations: &[crate::Quat]) -> Self {
        let turns = rotations.iter().map(|q| glam::Quat::from_array(*q)).collect();
        Self { root: Vec3::from_array(root), rotations: turns }
    }

    /// `amount` of the way to `other`.
    pub(super) fn blend(&mut self, other: &Self, amount: f32) {
        self.root = self.root.lerp(other.root, amount);
        for (q, to) in self.rotations.iter_mut().zip(&other.rotations) {
            *q = q.slerp(*to, amount).normalize();
        }
    }
}

impl From<&Pose> for Fitted {
    fn from(pose: &Pose) -> Self {
        Self::new(pose.root, &pose.rotations)
    }
}
