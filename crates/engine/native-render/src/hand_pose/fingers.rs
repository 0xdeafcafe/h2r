//! The free left hand's finger pose for the middle-finger gesture
//! (docs/extensions/game/vr-head-look.md, "The middle finger"): the fingers
//! of the arms model laid over the retail pose, nothing else touched.
//!
//! The pose is one frame of the Master Chief's first-person sprint overlay
//! of the SMG (`first_person:dual:sprint:var0`, frame 30 of 45: the
//! frames 25 to 44 hold it): the middle finger straight (its three bones 12,
//! 20 and 14 degrees from rest) and the other four fingers and the thumb
//! curled into the fist (65 to 80 degrees). The overlay is a replacement
//! (animation type 2): each of its 37 rotation channels is a bone's local
//! rotation, so a finger bone's local rotation goes to it and its local
//! translation (the bone's length) stays the retail pose's. Reproduce the
//! numbers with `cargo xtask probe fp-sprint-pose`.
//!
//! Render only: nothing here reaches the sim.

use frame_scene::NodeMatrix;

use super::{inverse, norm};

/// One of the five fingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finger {
    Index,
    Middle,
    Pinky,
    Ring,
    Thumb,
}

/// A finger's three bones, from the palm out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    Low,
    Mid,
    Tip,
}

/// A bone of the left hand's fingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FingerBone {
    pub finger: Finger,
    pub segment: Segment,
}

impl FingerBone {
    /// The left finger bone a model node name (`l_middle_mid`) names; nothing
    /// for the right hand, the arm, the hand or any other node.
    pub fn from_node_name(name: &str) -> Option<Self> {
        let rest = name.strip_prefix("l_")?;
        let (finger, segment) = rest.split_once('_')?;
        let finger = match finger {
            "index" => Finger::Index,
            "middle" => Finger::Middle,
            "pinky" => Finger::Pinky,
            "ring" => Finger::Ring,
            "thumb" => Finger::Thumb,
            _ => return None,
        };
        let segment = match segment {
            "low" => Segment::Low,
            "mid" => Segment::Mid,
            "tip" => Segment::Tip,
            _ => return None,
        };
        Some(Self { finger, segment })
    }

    /// The bone's local rotation in the pose, `[x, y, z, w]`.
    pub fn pose_rotation(self) -> [f32; 4] {
        MIDDLE_FINGER[self.finger as usize][self.segment as usize]
    }
}

/// Frame 30 of the SMG's `first_person:dual:sprint:var0` on the Master
/// Chief's graph (`objects\characters\masterchief\fp\weapons\rifle\fp_smg\fp_smg`,
/// map `ascension`; the graph's `l_*_low`, `_mid`, `_tip` channels), by
/// [`Finger`] then [`Segment`].
const MIDDLE_FINGER: [[[f32; 4]; 3]; 5] = [
    // index
    [[-0.0216, -0.0294, 0.6146, -0.7880], [0.0029, 0.0034, 0.6545, -0.7560], [0.0, 0.0, 0.4313, -0.9022]],
    // middle: nearly straight
    [[-0.0002, -0.0023, 0.0879, -0.9961], [0.0033, 0.0211, 0.1708, -0.9851], [0.0, 0.0, 0.1203, 0.9927]],
    // pinky
    [[0.0146, -0.0026, 0.6322, -0.7747], [0.0242, 0.0276, 0.6332, -0.7731], [0.0, 0.0, 0.5381, -0.8429]],
    // ring
    [[0.0052, 0.0092, 0.6216, -0.7833], [0.0264, 0.0320, 0.6243, -0.7801], [0.0, 0.0, -0.5305, 0.8477]],
    // thumb
    [[-0.0149, 0.1774, 0.5670, -0.8043], [0.0177, -0.4741, -0.0448, -0.8792], [0.0, -0.5495, 0.0, -0.8355]],
];

type V = [f32; 3];
type Q = [f32; 4];

/// The rotation of a node's axes (forward, left, up are its columns), as a unit quaternion.
fn quat_of(m: &NodeMatrix) -> Option<Q> {
    let (f, l, u) = (norm(m.forward)?, norm(m.left)?, norm(m.up)?);
    // Rows `r`, columns `c` of the rotation matrix.
    let r = [[f[0], l[0], u[0]], [f[1], l[1], u[1]], [f[2], l[2], u[2]]];
    let trace = r[0][0] + r[1][1] + r[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(r[2][1] - r[1][2]) / s, (r[0][2] - r[2][0]) / s, (r[1][0] - r[0][1]) / s, s / 4.0]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [s / 4.0, (r[0][1] + r[1][0]) / s, (r[0][2] + r[2][0]) / s, (r[2][1] - r[1][2]) / s]
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [(r[0][1] + r[1][0]) / s, s / 4.0, (r[1][2] + r[2][1]) / s, (r[0][2] - r[2][0]) / s]
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [(r[0][2] + r[2][0]) / s, (r[1][2] + r[2][1]) / s, s / 4.0, (r[1][0] - r[0][1]) / s]
    };
    unit(q)
}

fn unit(q: Q) -> Option<Q> {
    let n = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    (n.is_finite() && n > 1e-6).then(|| q.map(|c| c / n))
}

/// The axes (forward, left, up) of unit quaternion `q`.
fn axes_of(q: Q) -> (V, V, V) {
    let [x, y, z, w] = q;
    (
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z), 2.0 * (x * z - w * y)],
        [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)],
        [2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y)],
    )
}

/// `a` turned `t` (0 to 1) of the way to `b` along the shorter arc.
fn slerp(a: Q, b: Q, t: f32) -> Option<Q> {
    let mut dot: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let b = if dot < 0.0 {
        dot = -dot;
        b.map(|c| -c)
    } else {
        b
    };
    if dot > 0.9995 {
        return unit(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t));
    }
    let theta = dot.clamp(-1.0, 1.0).acos();
    let (wa, wb) = (((1.0 - t) * theta).sin(), (t * theta).sin());
    unit(std::array::from_fn(|i| a[i] * wa + b[i] * wb))
}

/// Blends the left hand's finger bones toward the middle-finger pose by
/// `weight` (0 leaves the nodes, 1 is the pose). `nodes` are world frames in
/// one space (the arms model's retail space, the hand already moved by the
/// arm solve), `bones` classifies each node, `hand` is the `l_hand` node. Only
/// the nodes `bones` names change; each takes the blended local rotation and
/// keeps its own local translation, under its already blended parent: low
/// bones under the hand, mid under low, tip under mid. A finger whose chain
/// is incomplete is left as it is.
pub fn blend(nodes: &mut [NodeMatrix], bones: &[Option<FingerBone>], hand: usize, weight: f32) {
    let w = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.0 };
    if w <= 0.0 || hand >= nodes.len() || bones.len() != nodes.len() {
        return;
    }
    let old = nodes.to_vec();
    let mut posed = vec![false; nodes.len()];
    let find = |finger: Finger, segment: Segment| bones.iter().position(|b| *b == Some(FingerBone { finger, segment }));
    for segment in [Segment::Low, Segment::Mid, Segment::Tip] {
        for (i, bone) in bones.iter().enumerate() {
            let Some(bone) = bone.filter(|b| b.segment == segment) else { continue };
            let parent = match segment {
                Segment::Low => Some(hand),
                Segment::Mid => find(bone.finger, Segment::Low),
                Segment::Tip => find(bone.finger, Segment::Mid),
            };
            // A bone follows only a parent that took the pose (the hand always).
            let Some(parent) = parent.filter(|p| *p == hand || posed[*p]) else { continue };
            let local = inverse(&old[parent]).compose(&old[i]);
            let Some(q) = quat_of(&local).and_then(|q| slerp(q, bone.pose_rotation(), w)) else { continue };
            let (forward, left, up) = axes_of(q);
            let blended = NodeMatrix { forward, left, up, ..local };
            let placed = nodes[parent].compose(&blended);
            if placed.is_finite() {
                nodes[i] = placed;
                posed[i] = true;
            }
        }
    }
}

/// One step of the pose's weight toward `target_on` over `dt` seconds: it
/// rises over `blend_in_s` and falls over `blend_out_s`, so the pose comes
/// and goes without a pop.
pub fn step_weight(weight: f32, target_on: bool, dt: f32, blend_in_s: f32, blend_out_s: f32) -> f32 {
    let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
    let w = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.0 };
    if target_on {
        if blend_in_s > 0.0 { (w + dt / blend_in_s).min(1.0) } else { 1.0 }
    } else if blend_out_s > 0.0 {
        (w - dt / blend_out_s).max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: V, b: V, eps: f32) -> bool {
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() < eps)
    }

    /// The pose a `NodeMatrix` of local rotation `q` and translation `t` makes.
    fn local(q: Q, t: V) -> NodeMatrix {
        let (forward, left, up) = axes_of(unit(q).unwrap());
        NodeMatrix { scale: 1.0, forward, left, up, position: t }
    }

    const NAMES: [&str; 22] = [
        "base", "l_forearm", "l_hand", "r_hand", "l_index_low", "l_middle_low", "l_pinky_low", "l_ring_low", "l_thumb_low", "l_index_mid",
        "l_middle_mid", "l_pinky_mid", "l_ring_mid", "l_thumb_mid", "l_index_tip", "l_middle_tip", "l_pinky_tip", "l_ring_tip", "l_thumb_tip",
        "r_index_low", "r_middle_mid", "gun",
    ];

    /// A hand with its fingers in a slightly curled rest, each bone 3 cm
    /// along its parent's x, and the names' parents.
    // A four-place test quaternion, kept as written (not FRAC_1_SQRT_2).
    #[allow(clippy::approx_constant)]
    fn rig() -> (Vec<NodeMatrix>, Vec<Option<FingerBone>>, usize) {
        let bones: Vec<_> = NAMES.iter().map(|n| FingerBone::from_node_name(n)).collect();
        let parent = |name: &str| -> Option<usize> {
            let b = FingerBone::from_node_name(name)?;
            Some(match b.segment {
                Segment::Low => 2,
                Segment::Mid => NAMES.iter().position(|n| FingerBone::from_node_name(n) == Some(FingerBone { finger: b.finger, segment: Segment::Low }))?,
                Segment::Tip => NAMES.iter().position(|n| FingerBone::from_node_name(n) == Some(FingerBone { finger: b.finger, segment: Segment::Mid }))?,
            })
        };
        let mut nodes = vec![NodeMatrix::IDENTITY; NAMES.len()];
        // The hand turned a quarter about up and placed away from the origin.
        nodes[2] = local([0.0, 0.0, 0.7071, 0.7071], [0.5, 0.2, 0.1]);
        for (i, name) in NAMES.iter().enumerate() {
            if let Some(p) = parent(name) {
                let curl = local([0.0, 0.0, 0.2, 0.98], [0.03, 0.0, 0.0]);
                nodes[i] = nodes[p].compose(&curl);
            }
        }
        nodes[3] = local([0.0, 0.0, 0.0, 1.0], [-0.5, 0.2, 0.1]);
        (nodes, bones, 2)
    }

    #[test]
    fn only_the_left_fingers_have_a_pose() {
        assert_eq!(FingerBone::from_node_name("l_middle_mid"), Some(FingerBone { finger: Finger::Middle, segment: Segment::Mid }));
        assert_eq!(FingerBone::from_node_name("l_thumb_tip"), Some(FingerBone { finger: Finger::Thumb, segment: Segment::Tip }));
        for name in ["l_hand", "l_forearm", "l_upperarm", "r_middle_low", "r_index_tip", "gun", "base", "l_pinky", "l_middle_", "l_toe_low"] {
            assert_eq!(FingerBone::from_node_name(name), None, "{name}");
        }
        // Fifteen bones, each with a unit rotation.
        assert_eq!(NAMES.iter().filter(|n| FingerBone::from_node_name(n).is_some()).count(), 15);
        for finger in MIDDLE_FINGER {
            for q in finger {
                assert!((q.iter().map(|c| c * c).sum::<f32>().sqrt() - 1.0).abs() < 2e-3, "{q:?}");
            }
        }
    }

    #[test]
    fn the_blend_moves_the_finger_bones_and_nothing_else() {
        let (before, bones, hand) = rig();
        let mut after = before.clone();
        blend(&mut after, &bones, hand, 1.0);
        for (i, name) in NAMES.iter().enumerate() {
            if bones[i].is_some() {
                assert_ne!(after[i], before[i], "{name} takes the pose");
            } else {
                assert_eq!(after[i], before[i], "{name} is not a finger bone");
            }
        }
    }

    #[test]
    fn full_weight_is_the_pose_zero_weight_is_the_retail_pose_and_bones_keep_their_length() {
        let (before, bones, hand) = rig();
        let mut off = before.clone();
        blend(&mut off, &bones, hand, 0.0);
        assert_eq!(off, before, "weight 0 changes nothing");
        let mut nan = before.clone();
        blend(&mut nan, &bones, hand, f32::NAN);
        assert_eq!(nan, before, "a bad weight changes nothing");

        let mut full = before.clone();
        blend(&mut full, &bones, hand, 1.0);
        let find = |f, s| bones.iter().position(|b| *b == Some(FingerBone { finger: f, segment: s })).unwrap();
        for (i, bone) in bones.iter().enumerate() {
            let Some(bone) = bone else { continue };
            let parent = match bone.segment {
                Segment::Low => hand,
                Segment::Mid => find(bone.finger, Segment::Low),
                Segment::Tip => find(bone.finger, Segment::Mid),
            };
            let got = inverse(&full[parent]).compose(&full[i]);
            let want = axes_of(unit(bone.pose_rotation()).unwrap());
            // The quaternion's sign is free: its axes are not.
            assert!(near(got.forward, want.0, 1e-4) && near(got.left, want.1, 1e-4) && near(got.up, want.2, 1e-4), "{bone:?}");
            assert!(near(got.position, [0.03, 0.0, 0.0], 1e-5), "{bone:?} keeps its length and place in its parent: {:?}", got.position);
        }
        // The middle finger is straighter than the ring finger's curl.
        let angle = |i: usize, parent: usize| {
            let l = inverse(&full[parent]).compose(&full[i]);
            quat_of(&l).unwrap()[3].abs().acos().to_degrees() * 2.0
        };
        let middle = angle(find(Finger::Middle, Segment::Low), hand);
        let ring = angle(find(Finger::Ring, Segment::Low), hand);
        assert!(middle < 15.0 && ring > 60.0, "middle {middle}, ring {ring}");

        // Half weight is between rest and the pose.
        let mut half = before.clone();
        blend(&mut half, &bones, hand, 0.5);
        let i = find(Finger::Ring, Segment::Low);
        let mid_angle = angle_of(&half, i, hand);
        let (rest, posed) = (angle_of(&before, i, hand), angle_of(&full, i, hand));
        assert!(mid_angle > rest.min(posed) - 1e-3 && mid_angle < rest.max(posed) + 1e-3, "{rest} {mid_angle} {posed}");
    }

    fn angle_of(nodes: &[NodeMatrix], i: usize, parent: usize) -> f32 {
        quat_of(&inverse(&nodes[parent]).compose(&nodes[i])).unwrap()[3].abs().acos().to_degrees() * 2.0
    }

    #[test]
    fn a_finger_without_its_parent_bone_stays_put() {
        let (before, mut bones, hand) = rig();
        let low = bones.iter().position(|b| *b == Some(FingerBone { finger: Finger::Ring, segment: Segment::Low })).unwrap();
        bones[low] = None;
        let mut after = before.clone();
        blend(&mut after, &bones, hand, 1.0);
        for (i, bone) in bones.iter().enumerate() {
            if matches!(bone, Some(b) if b.finger == Finger::Ring) {
                assert_eq!(after[i], before[i]);
            }
        }
    }

    #[test]
    fn the_weight_rises_and_falls_over_its_blend_times() {
        let w = step_weight(0.0, true, 0.06, 0.12, 0.15);
        assert!((w - 0.5).abs() < 1e-5);
        assert_eq!(step_weight(w, true, 1.0, 0.12, 0.15), 1.0);
        let w = step_weight(1.0, false, 0.075, 0.12, 0.15);
        assert!((w - 0.5).abs() < 1e-5);
        assert_eq!(step_weight(w, false, 1.0, 0.12, 0.15), 0.0);
        assert_eq!(step_weight(0.3, true, 0.0, 0.12, 0.15), 0.3);
        assert_eq!(step_weight(f32::NAN, true, f32::NAN, 0.12, 0.15), 0.0);
        assert_eq!(step_weight(0.0, true, 0.01, 0.0, 0.15), 1.0, "an instant blend");
    }

    #[test]
    fn a_quaternion_round_trips_through_its_axes() {
        for q in [[0.0, 0.0, 0.0, 1.0], [0.5, 0.5, 0.5, 0.5], [0.8, 0.0, 0.0, 0.6], [0.0, 0.6, 0.0, -0.8], [0.0, 0.0, 1.0, 0.0], [0.1, -0.7, 0.2, 0.3]] {
            let q = unit(q).unwrap();
            let (forward, left, up) = axes_of(q);
            let back = quat_of(&NodeMatrix { scale: 1.0, forward, left, up, position: [0.0; 3] }).unwrap();
            let dot: f32 = q.iter().zip(&back).map(|(a, b)| a * b).sum();
            assert!(dot.abs() > 0.9999, "{q:?} {back:?}");
        }
    }
}
