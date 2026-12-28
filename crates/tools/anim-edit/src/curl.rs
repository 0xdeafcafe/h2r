//! A hand's fingers opened and closed as one (docs/apps/studio/pose-studio.md,
//! "Hands").
//!
//! A skeleton says neither which way a finger bends nor how far, so both are
//! read off the hand at rest. Fingers bend about the line of the knuckles,
//! and to the side they already lean to: no hand rests bent backwards. The
//! thumb bends about its own lean. How far a joint goes at a whole curl is
//! this editor's own, and nothing of the game's.
//!
//! The curl is kept nowhere. It is the part of each joint's turn from rest
//! that is about its bend, so a joint turned by hand, a mirror, a preset or
//! an undo moves it, and a new curl keeps the rest of a joint's turn.

use crate::Node;
use crate::ik::{self, add, cross, dot, norm, scale, sub};
use crate::turn::{conj, hamilton, rotate, unit};

/// How far each joint of a finger goes at a whole curl, from the knuckle.
const FINGER: [f32; 3] = [75.0, 90.0, 60.0];
const THUMB: [f32; 3] = [20.0, 35.0, 45.0];
/// The least lean that says which way a finger bends, as the sine of it.
const LEAN: f32 = 0.02;

/// One joint and how it bends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub node: usize,
    /// What it bends about, in its own frame at rest.
    axis: [f32; 3],
    /// Its turn at a whole curl, in radians.
    whole: f32,
}

/// The joints of one hand that a curl turns.
#[derive(Clone, Debug, PartialEq)]
pub struct Curl(Vec<Joint>);

/// Each turn from the wrist along `chain`, as the cross of the two bones.
fn leans(at: &dyn Fn(usize) -> [f32; 3], wrist: usize, chain: &[usize]) -> [f32; 3] {
    let points: Vec<_> = std::iter::once(wrist).chain(chain.iter().copied()).map(at).collect();
    let bones: Vec<_> = points.windows(2).filter_map(|p| norm(sub(p[1], p[0]))).collect();
    bones.windows(2).fold([0.0; 3], |sum, b| add(sum, cross(b[0], b[1])))
}

impl Curl {
    /// How the hand at `wrist` curls, from the skeleton at `rest`. `fingers`
    /// are its chains from the knuckle out, in the order they stand on the
    /// hand, without the `thumb`. None when it has fewer than two of them,
    /// or rests too flat to say which way they bend.
    pub fn of(nodes: &[Node], rest: &[([f32; 4], [f32; 3])], wrist: usize, fingers: &[&[usize]], thumb: &[usize]) -> Option<Self> {
        let all = fingers.iter().chain([&thumb]).flat_map(|chain| chain.iter()).chain([&wrist]);
        if nodes.len() != rest.len() || all.copied().any(|n| n >= nodes.len()) {
            return None;
        }
        let world = ik::world(nodes, rest);
        let at = |n: usize| world[n].1;
        let knuckles: Vec<usize> = fingers.iter().filter_map(|chain| chain.first().copied()).collect();
        let [first, .., last] = knuckles[..] else { return None };
        let across = norm(sub(at(last), at(first)))?;
        let lean: f32 = fingers.iter().map(|chain| dot(leans(&at, wrist, chain), across)).sum();
        if lean.abs() < LEAN {
            return None;
        }
        let bend = scale(across, lean.signum());
        let joint = |node: usize, about: [f32; 3], degrees: f32| Joint { node, axis: rotate(conj(world[node].0), about), whole: degrees.to_radians() };
        let mut out = Vec::new();
        for chain in fingers {
            out.extend(chain.iter().zip(FINGER).map(|(&node, whole)| joint(node, bend, whole)));
        }
        let lean = leans(&at, wrist, thumb);
        if ik::len(lean) >= LEAN
            && let Some(about) = norm(lean)
        {
            out.extend(thumb.iter().zip(THUMB).map(|(&node, whole)| joint(node, about, whole)));
        }
        Some(Self(out))
    }

    pub fn joints(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().map(|joint| joint.node)
    }

    /// How far the hand is curled, 0 at rest and 1 closed: the mean of its
    /// joints. `turned` is a joint's turn from rest, in its own frame.
    pub fn amount(&self, turned: impl Fn(usize) -> [f32; 4]) -> f32 {
        let all = self.0.iter().map(|joint| joint.angle(turned(joint.node)) / joint.whole);
        all.sum::<f32>() / self.0.len().max(1) as f32
    }

    /// Every joint's turn from rest with the hand curled by `amount`.
    pub fn turns(&self, amount: f32, turned: impl Fn(usize) -> [f32; 4]) -> Vec<(usize, [f32; 4])> {
        self.0.iter().map(|joint| (joint.node, joint.bent(turned(joint.node), amount * joint.whole))).collect()
    }
}

impl Joint {
    /// The part of `turn` about its axis, in radians from -pi to pi.
    fn angle(&self, turn: [f32; 4]) -> f32 {
        let [x, y, z, w] = turn;
        let along = dot([x, y, z], self.axis);
        // The two signs of a quaternion are one turn.
        2.0 * if w < 0.0 { (-along).atan2(-w) } else { along.atan2(w) }
    }

    /// `turn` with the part of it about its axis now `angle`.
    fn bent(&self, turn: [f32; 4], angle: f32) -> [f32; 4] {
        let about = |angle: f32| {
            let [x, y, z] = scale(self.axis, (angle * 0.5).sin());
            [x, y, z, (angle * 0.5).cos()]
        };
        let sideways = hamilton(turn, conj(about(self.angle(turn))));
        unit(hamilton(sideways, about(angle)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

    /// A hand along x with two fingers across y and a thumb, whose fingers
    /// lean down by `lean` at each joint.
    fn hand(lean: f32) -> (Vec<Node>, Vec<([f32; 4], [f32; 3])>) {
        let node = |parent| Node { name: None, parent };
        let nodes = vec![node(-1), node(0), node(1), node(2), node(0), node(4), node(5), node(0), node(7)];
        let down = [0.0, (lean * 0.5).sin(), 0.0, (lean * 0.5).cos()];
        let bone = |y: f32| [(down, [1.0, y, 0.0]), (down, [0.5, 0.0, 0.0]), (down, [0.4, 0.0, 0.0])];
        let mut rest = vec![(STILL, [0.0; 3])];
        rest.extend(bone(0.3));
        rest.extend(bone(-0.3));
        rest.extend([(STILL, [0.2, 0.4, 0.0]), (STILL, [0.3, 0.1, -0.1])]);
        (nodes, rest)
    }

    fn curl(lean: f32) -> Option<Curl> {
        let (nodes, rest) = hand(lean);
        Curl::of(&nodes, &rest, 0, &[&[1, 2, 3], &[4, 5, 6]], &[7, 8])
    }

    #[test]
    fn fingers_close_the_way_they_lean() {
        for lean in [0.2_f32, -0.2] {
            let (nodes, mut local) = hand(lean);
            let curl = curl(lean).unwrap();
            let before = ik::world(&nodes, &local)[3].1;
            for (node, turn) in curl.turns(0.5, |_| STILL) {
                local[node].0 = hamilton(local[node].0, turn);
            }
            let after = ik::world(&nodes, &local);
            assert!((after[3].1[2] - before[2]) * lean < 0.0, "{lean}: {before:?} to {:?}", after[3].1);
            assert!((after[3].1[1] - 0.3).abs() < 1e-4 && (after[6].1[1] + 0.3).abs() < 1e-4, "no finger goes sideways");
        }
    }

    #[test]
    fn a_curl_reads_back_and_keeps_the_rest_of_a_turn() {
        let curl = curl(0.2).unwrap();
        assert_eq!(curl.amount(|_| STILL), 0.0);
        let spread = [0.0, 0.0, 0.1_f32.sin(), 0.1_f32.cos()];
        let bent = curl.turns(0.4, |_| spread);
        let turned = |node| bent.iter().find(|(n, _)| *n == node).unwrap().1;
        assert!((curl.amount(turned) - 0.4).abs() < 1e-4);
        let open = curl.turns(0.0, turned);
        for (node, turn) in open.iter().filter(|(node, _)| *node < 7) {
            let same = (0..4).all(|k| (turn[k] - spread[k]).abs() < 1e-4);
            assert!(same, "joint {node} kept {turn:?}, not {spread:?}");
        }
    }

    #[test]
    fn a_flat_hand_or_one_finger_says_nothing() {
        assert_eq!(curl(0.0), None);
        let (nodes, rest) = hand(0.2);
        assert_eq!(Curl::of(&nodes, &rest, 0, &[&[1, 2, 3]], &[7, 8]), None);
        assert_eq!(Curl::of(&nodes, &rest, 0, &[&[1, 99], &[4, 5]], &[]), None);
    }
}
