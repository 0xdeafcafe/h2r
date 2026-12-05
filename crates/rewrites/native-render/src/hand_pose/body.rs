//! The player's own body in VR: retail's look-down body (the first-person
//! body model, posed by the sim's unit nodes, so its legs walk and crouch
//! with the unit) moved under the headset and turned to the arms' body
//! heading, its head, the arms the IK draws and anything near the eye
//! collapsed (docs/extensions/game/vr-head-look.md, "The own body").
//! Render only: nothing here reaches the sim.

use frame_scene::NodeMatrix;
use frame_types::vr_tuning::OwnBody;

use super::BodyAnchor;

type V = [f32; 3];

/// What a node of the look-down body is, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyPart {
    /// `head`: the helmet. Never drawn in VR.
    Head,
    /// `neck`: where the body hangs under the headset. Never drawn in VR.
    Neck,
    /// An `l_`/`r_` node from the upper arm to the fingertips: drawn only
    /// where the IK arms do not draw that side.
    Arm { left: bool },
    /// An `l_`/`r_` thigh, calf, foot or toe.
    Leg,
    /// The pelvis, the spine, the clavicles and anything else.
    Torso,
}

impl BodyPart {
    pub fn from_node_name(name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        if name.starts_with("head") {
            return Self::Head;
        }
        if name == "neck" {
            return Self::Neck;
        }
        let left = if name.starts_with("l_") {
            true
        } else if name.starts_with("r_") {
            false
        } else {
            return Self::Torso;
        };
        let rest = &name[2..];
        if ["thigh", "calf", "foot", "toe", "leg", "knee"].iter().any(|p| rest.contains(p)) {
            Self::Leg
        } else if rest.contains("clavicle") {
            Self::Torso
        } else {
            Self::Arm { left }
        }
    }
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(a: V) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// The yaw of `v` across the floor, `None` for a vertical one.
fn yaw_of(v: V) -> Option<f32> {
    (v[0].hypot(v[1]) > 1e-6).then(|| v[1].atan2(v[0]))
}

/// Where the body's neck goes: `neck_behind_eye` behind the eye along the
/// heading and `neck_below_eye` below it, the height taken only
/// `follow_height` of the way from the unit's own neck `neck`.
pub fn neck_target(neck: V, anchor: &BodyAnchor, t: &OwnBody) -> V {
    let eye = anchor.head.position;
    let h = anchor.heading;
    let z = eye[2] - t.neck_below_eye;
    [eye[0] - h[0] * t.neck_behind_eye, eye[1] - h[1] * t.neck_behind_eye, neck[2] + (z - neck[2]) * t.follow_height]
}

/// The rigid move that takes the unit's body (its neck at `neck`, facing
/// `facing`) to the neck target, turned about the vertical from the unit's
/// facing to the heading.
pub fn place(neck: V, facing: V, anchor: &BodyAnchor, t: &OwnBody) -> Option<NodeMatrix> {
    let turn = yaw_of(anchor.heading)? - yaw_of(facing)?;
    let (s, c) = turn.sin_cos();
    let r = NodeMatrix { scale: 1.0, forward: [c, s, 0.0], left: [-s, c, 0.0], up: [0.0, 0.0, 1.0], position: [0.0; 3] };
    let to = neck_target(neck, anchor, t);
    let turned = r.point(neck);
    let m = NodeMatrix { position: sub(to, turned), ..r };
    m.is_finite().then_some(m)
}

/// `p` moved straight away from `eye` until it is `at_least` from it.
fn away_from(eye: V, p: V, at_least: f32) -> V {
    let d = sub(p, eye);
    let l = length(d);
    if l >= at_least {
        return p;
    }
    let dir = if l > 1e-6 { d.map(|v| v / l) } else { [0.0, 0.0, -1.0] };
    std::array::from_fn(|i| eye[i] + dir[i] * at_least)
}

/// Poses the look-down body's `nodes` (world, as the sim posed the unit;
/// `parts` by node) for the headset: each moved by [`place`], and the head,
/// the neck, the arms of the sides in `hide_arms` (right, left) and every
/// node within `near_eye` plus `node_reach` of the eye collapsed onto the
/// placed neck (itself kept `near_eye` from the eye). `facing` is the
/// unit's forward. Returns the move, `None` (the nodes untouched) for a
/// body with no neck or head node or a heading that is not one.
pub fn pose(nodes: &mut [NodeMatrix], parts: &[Option<BodyPart>], facing: V, anchor: &BodyAnchor, hide_arms: [bool; 2], t: &OwnBody) -> Option<NodeMatrix> {
    let find = |want: BodyPart| parts.iter().position(|p| *p == Some(want)).filter(|&i| i < nodes.len());
    let neck = nodes[find(BodyPart::Neck).or_else(|| find(BodyPart::Head))?].position;
    let m = place(neck, facing, anchor, t)?;
    let eye = anchor.head.position;
    let collapse = away_from(eye, m.point(neck), t.near_eye);
    for (i, node) in nodes.iter_mut().enumerate() {
        let moved = m.compose(node);
        let hidden = match parts.get(i).copied().flatten() {
            Some(BodyPart::Head | BodyPart::Neck) => true,
            Some(BodyPart::Arm { left }) => hide_arms[usize::from(left)],
            _ => false,
        } || length(sub(moved.position, eye)) < t.near_eye + t.node_reach;
        *node = if hidden { NodeMatrix { scale: 0.0, position: collapse, ..NodeMatrix::IDENTITY } } else { moved };
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: V, b: V, eps: f32) -> bool {
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() < eps)
    }

    fn at(position: V) -> NodeMatrix {
        NodeMatrix { position, ..NodeMatrix::IDENTITY }
    }

    /// A unit standing at (5, 5) facing +x: the neck 0.21 up (world units),
    /// the head above it, an arm, a leg and the pelvis.
    fn unit() -> (Vec<NodeMatrix>, Vec<Option<BodyPart>>) {
        let names = ["pelvis", "spine1", "neck", "head", "r_clavicle", "r_upperarm", "l_upperarm", "r_thigh", "l_foot"];
        let at_ = [[5.0, 5.0, 0.12], [5.0, 5.0, 0.18], [5.0, 5.0, 0.21], [5.0, 5.0, 0.23], [5.0, 4.97, 0.2], [5.0, 4.94, 0.19], [5.0, 5.06, 0.19], [5.0, 4.98, 0.1], [5.01, 5.02, 0.0]];
        (at_.iter().map(|p| at(*p)).collect(), names.iter().map(|n| Some(BodyPart::from_node_name(n))).collect())
    }

    /// A headset at (1, 2, 0.3) looking along +y, the heading +y.
    fn anchor() -> BodyAnchor {
        let head = NodeMatrix { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], ..at([1.0, 2.0, 0.3]) };
        BodyAnchor { head, heading: [0.0, 1.0, 0.0] }
    }

    #[test]
    fn node_names_sort_into_head_neck_arms_legs_and_torso() {
        use BodyPart::*;
        let cases = [("head", Head), ("neck", Neck), ("l_upperarm", Arm { left: true }), ("r_forearm", Arm { left: false }),
            ("r_index_low", Arm { left: false }), ("l_clavicle", Torso), ("r_thigh", Leg), ("l_calf", Leg), ("l_toe", Leg),
            ("pelvis", Torso), ("spine1", Torso), ("base", Torso)];
        for (name, part) in cases {
            assert_eq!(BodyPart::from_node_name(name), part, "{name}");
        }
    }

    #[test]
    fn the_body_hangs_below_and_behind_the_eye_facing_the_heading() {
        let t = OwnBody::default();
        let (mut nodes, parts) = unit();
        let before = nodes.clone();
        let a = anchor();
        let m = pose(&mut nodes, &parts, [1.0, 0.0, 0.0], &a, [true, true], &t).unwrap();
        // The neck lands under and behind the eye.
        let neck = m.point(before[2].position);
        assert!(near(neck, [1.0, 2.0 - t.neck_behind_eye, 0.3 - t.neck_below_eye], 1e-5), "{neck:?}");
        // The unit's forward (+x) now points along the heading (+y).
        assert!(near(m.vector([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0], 1e-6));
        // The legs keep the unit's pose relative to the neck: the foot is
        // still 0.21 below it and, turned, its +0.01 forward is +y.
        let foot = nodes[8].position;
        assert!(near(foot, [neck[0] - 0.02, neck[1] + 0.01, neck[2] - 0.21], 1e-5), "{foot:?}");
        assert_eq!(nodes[8].scale, 1.0);
        // The pelvis draws; the head and neck and the IK's arms do not.
        assert_eq!(nodes[0].scale, 1.0);
        for i in [2, 3, 5, 6] {
            assert_eq!(nodes[i].scale, 0.0, "node {i}");
        }
    }

    #[test]
    fn an_arm_the_ik_does_not_draw_is_the_bodys() {
        let (mut nodes, parts) = unit();
        let t = OwnBody { near_eye: 0.0, node_reach: 0.0, ..OwnBody::default() };
        pose(&mut nodes, &parts, [1.0, 0.0, 0.0], &anchor(), [true, false], &t).unwrap();
        assert_eq!((nodes[5].scale, nodes[6].scale), (0.0, 1.0), "right hidden, left drawn");
    }

    #[test]
    fn nothing_is_drawn_near_the_eye() {
        let t = OwnBody::default();
        let a = anchor();
        // Placed with no drop, the body's neck would sit at the eye.
        for t in [t, OwnBody { neck_below_eye: 0.0, neck_behind_eye: 0.0, ..t }] {
            let (mut nodes, parts) = unit();
            pose(&mut nodes, &parts, [1.0, 0.0, 0.0], &a, [false, false], &t).unwrap();
            for n in &nodes {
                let d = length(sub(n.position, a.head.position));
                if n.scale != 0.0 {
                    assert!(d >= t.near_eye + t.node_reach, "a drawn node {d} from the eye");
                } else {
                    assert!(d >= t.near_eye - 1e-6, "a collapsed node {d} from the eye");
                }
            }
        }
    }

    #[test]
    fn follow_height_zero_keeps_the_body_on_the_sims_feet() {
        let t = OwnBody { follow_height: 0.0, ..OwnBody::default() };
        let (mut nodes, parts) = unit();
        let before = nodes.clone();
        let m = pose(&mut nodes, &parts, [1.0, 0.0, 0.0], &anchor(), [true, true], &t).unwrap();
        assert!((m.point(before[8].position)[2] - before[8].position[2]).abs() < 1e-6, "the foot keeps its height");
    }

    #[test]
    fn a_body_with_no_neck_or_head_is_left_alone() {
        let mut nodes = vec![at([0.0; 3]); 2];
        let before = nodes.clone();
        let parts = [Some(BodyPart::Torso), Some(BodyPart::Leg)];
        assert!(pose(&mut nodes, &parts, [1.0, 0.0, 0.0], &anchor(), [true, true], &OwnBody::default()).is_none());
        assert_eq!(nodes, before);
    }
}
