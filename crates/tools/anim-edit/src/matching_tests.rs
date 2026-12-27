use super::*;

/// A skeleton from where its bones stand in the model and how they are
/// turned there. Its root holds everything at `size`.
pub(crate) struct Made {
    pub nodes: Vec<Node>,
    pub rest: Vec<NodeDefault>,
}

impl Made {
    pub fn new(size: f32, bones: &[(&str, Option<usize>, [f32; 3], [f32; 4])]) -> Self {
        let nodes = bones.iter().map(|(name, up, ..)| Node { name: Some((*name).to_owned()), parent: up.map_or(-1, |p| p as i16) }).collect();
        let rest = bones
            .iter()
            .map(|(_, up, at, turn)| {
                let (on, from, by) = up.map_or((IDENTITY, [0.0; 3], 1.0), |p| (bones[p].3, bones[p].2, 1.0 / size));
                let back = crate::turn::conj(on);
                NodeDefault {
                    parent: up.map_or(-1, |p| p as i16),
                    rotation: unit(hamilton(back, *turn)),
                    translation: rotate(back, scale(sub(*at, from), by)),
                    scale: if up.is_none() { size } else { 1.0 },
                }
            })
            .collect();
        Self { nodes, rest }
    }

    pub fn body(&self) -> Skeleton<'_> {
        Skeleton { nodes: &self.nodes, rest: &self.rest }
    }

    pub fn bone(&self, name: &str) -> usize {
        self.nodes.iter().position(|n| n.name.as_deref() == Some(name)).unwrap_or_else(|| panic!("no {name}"))
    }
}

pub(crate) fn about(axis: usize, degrees: f32) -> [f32; 4] {
    let half = degrees.to_radians() / 2.0;
    let mut q = [0.0, 0.0, 0.0, half.cos()];
    q[axis] = half.sin();
    q
}

/// One of ours, his arms half down, his arm bones on axes of their own.
pub(crate) fn marine() -> Made {
    let odd = about(0, 70.0);
    let mut bones = vec![
        ("pelvis", None, [0.0, 0.0, 0.40], IDENTITY),
        ("spine", Some(0), [0.0, 0.0, 0.45], IDENTITY),
        ("spine1", Some(1), [0.0, 0.0, 0.52], IDENTITY),
        ("neck", Some(2), [0.0, 0.0, 0.64], IDENTITY),
        ("head", Some(3), [0.0, 0.0, 0.68], IDENTITY),
    ];
    for (side, y) in [("l", 1.0), ("r", -1.0)] {
        let names: [&'static str; 8] = if side == "l" {
            ["l_clavicle", "l_upperarm", "l_forearm", "l_hand", "l_thigh", "l_calf", "l_foot", "l_toe"]
        } else {
            ["r_clavicle", "r_upperarm", "r_forearm", "r_hand", "r_thigh", "r_calf", "r_foot", "r_toe"]
        };
        let n = bones.len();
        bones.extend([
            (names[0], Some(2), [0.0, 0.02 * y, 0.62], IDENTITY),
            (names[1], Some(n), [0.0, 0.08 * y, 0.62], odd),
            (names[2], Some(n + 1), [0.0, 0.15 * y, 0.55], odd),
            (names[3], Some(n + 2), [0.0, 0.22 * y, 0.48], odd),
            (names[4], Some(0), [0.0, 0.04 * y, 0.38], IDENTITY),
            (names[5], Some(n + 4), [0.0, 0.04 * y, 0.21], IDENTITY),
            (names[6], Some(n + 5), [0.0, 0.04 * y, 0.04], IDENTITY),
            (names[7], Some(n + 6), [0.05, 0.04 * y, 0.01], IDENTITY),
        ]);
    }
    let hand = bones.iter().position(|b| b.0 == "l_hand").unwrap();
    bones.push(("l_ring1", Some(hand), [0.0, 0.235, 0.465], odd));
    bones.push(("l_ring2", Some(bones.len() - 1), [0.0, 0.245, 0.455], odd));
    Made::new(1.0, &bones)
}

/// Somebody else's: his names, his arms straight out, twice as tall, in
/// hundredths, facing `turned` degrees round from ours.
pub(crate) fn stranger(turned: f32) -> Made {
    let round = about(2, turned);
    let mut bones = vec![
        ("Armature", None, [0.0; 3], IDENTITY),
        ("mixamorig:Hips", Some(0), [0.0, 0.0, 0.80], IDENTITY),
        ("mixamorig:Spine", Some(1), [0.0, 0.0, 0.90], IDENTITY),
        ("mixamorig:Spine1", Some(2), [0.0, 0.0, 1.00], IDENTITY),
        ("mixamorig:Spine2", Some(3), [0.0, 0.0, 1.12], IDENTITY),
        ("mixamorig:Neck", Some(4), [0.0, 0.0, 1.28], IDENTITY),
        ("mixamorig:Head", Some(5), [0.0, 0.0, 1.36], IDENTITY),
    ];
    for (left, y) in [(true, 1.0), (false, -1.0)] {
        let names: [&'static str; 8] = if left {
            ["LeftShoulder", "LeftArm", "LeftForeArm", "LeftHand", "LeftUpLeg", "LeftLeg", "LeftFoot", "LeftToeBase"]
        } else {
            ["RightShoulder", "RightArm", "RightForeArm", "RightHand", "RightUpLeg", "RightLeg", "RightFoot", "RightToeBase"]
        };
        let n = bones.len();
        bones.extend([
            (names[0], Some(4), [0.0, 0.04 * y, 1.24], IDENTITY),
            (names[1], Some(n), [0.0, 0.16 * y, 1.24], IDENTITY),
            (names[2], Some(n + 1), [0.0, 0.36 * y, 1.24], IDENTITY),
            (names[3], Some(n + 2), [0.0, 0.56 * y, 1.24], IDENTITY),
            (names[4], Some(1), [0.0, 0.08 * y, 0.76], IDENTITY),
            (names[5], Some(n + 4), [0.0, 0.08 * y, 0.42], IDENTITY),
            (names[6], Some(n + 5), [0.0, 0.08 * y, 0.08], IDENTITY),
            (names[7], Some(n + 6), [0.10, 0.08 * y, 0.02], IDENTITY),
        ]);
    }
    let hand = bones.iter().position(|b| b.0 == "LeftHand").unwrap();
    bones.push(("LeftHandRing1", Some(hand), [0.0, 0.60, 1.24], IDENTITY));
    bones.push(("LeftHandPinky1", Some(hand), [-0.02, 0.60, 1.24], IDENTITY));
    for bone in &mut bones[1..] {
        bone.2 = rotate(round, bone.2);
    }
    Made::new(0.01, &bones)
}

fn asked(made: &Made) -> Vec<usize> {
    (1..made.nodes.len()).collect()
}

fn row<'a>(found: &'a Matched, from: &Made, name: &str) -> &'a Match {
    let s = from.bone(name);
    found.rows.iter().find(|m| m.source == s).unwrap()
}

#[test]
fn a_name_is_the_same_however_it_is_written() {
    let one = |a: &str, b: &str| assert_eq!(called(a), called(b), "{a} and {b}");
    one("LeftForeArm", "l_forearm");
    one("mixamorig:LeftHand", "l_hand");
    one("mixamorigRightHand", "Bip01 R Hand");
    one("LeftHandIndex1", "l_index1");
    one("Spine01", "spine1");
    one("hand.L", "b_l_hand");
    assert_ne!(called("LeftHand"), called("RightHand"));
    assert_ne!(called("Spine"), called("Spine1"));
    assert!(is_finger("LeftHandPinky1") && !is_finger("LeftHand"));
}

#[test]
fn a_strangers_bones_are_found_by_name_and_then_by_place() {
    let (from, to) = (stranger(0.0), marine());
    let found = match_bones(from.body(), to.body(), &asked(&from), &[]).unwrap();
    let is = |name: &str, target: &str, why: Why| {
        let m = row(&found, &from, name);
        assert_eq!((m.target, m.why), (Some(to.bone(target)), Some(why)), "{name}");
    };
    is("mixamorig:Hips", "pelvis", Why::Place);
    is("mixamorig:Spine1", "spine1", Why::Name);
    is("LeftShoulder", "l_clavicle", Why::Place);
    is("LeftArm", "l_upperarm", Why::Place);
    is("LeftForeArm", "l_forearm", Why::Name);
    is("RightHand", "r_hand", Why::Name);
    is("RightUpLeg", "r_thigh", Why::Place);
    is("LeftLeg", "l_calf", Why::Place);
    is("LeftToeBase", "l_toe", Why::Place);
    is("LeftHandRing1", "l_ring1", Why::Name);
    for name in ["mixamorig:Spine2", "LeftHandPinky1"] {
        let m = row(&found, &from, name);
        assert_eq!((m.target, m.why), (None, None), "{name}");
    }
    let next = neighbour(from.body(), to.body(), &found, from.bone("LeftHandPinky1"));
    assert_eq!(next, Some(to.bone("l_ring2")));
}

#[test]
fn a_choice_goes_first_and_no_bone_is_given_twice() {
    let (from, to) = (stranger(0.0), marine());
    let choose = |name: &str, target: Option<&str>| NodeMapping { source: from.bone(name), target: target.map(|t| to.bone(t)) };
    let chosen = [choose("LeftHandPinky1", Some("l_ring1")), choose("RightHand", None)];
    let found = match_bones(from.body(), to.body(), &asked(&from), &chosen).unwrap();
    assert_eq!(row(&found, &from, "LeftHandPinky1").why, Some(Why::Choice));
    assert_eq!(row(&found, &from, "LeftHandRing1").target, None);
    let left_out = row(&found, &from, "RightHand");
    assert_eq!((left_out.target, left_out.why), (None, Some(Why::Choice)));

    let twice = [choose("LeftHand", Some("l_hand")), choose("RightHand", Some("l_hand"))];
    assert!(match_bones(from.body(), to.body(), &asked(&from), &twice).unwrap_err().contains("twice"));
}

#[test]
fn bones_with_no_names_are_found_by_place() {
    let (mut from, to) = (marine(), marine());
    for (i, node) in from.nodes.iter_mut().enumerate() {
        node.name = Some(format!("bone_{i}"));
    }
    let all: Vec<usize> = (0..from.nodes.len()).collect();
    let found = match_bones(from.body(), to.body(), &all, &[]).unwrap();
    assert!(found.rows.iter().all(|m| m.target == Some(m.source) && m.why == Some(Why::Place)), "{:?}", found.rows);
}

#[test]
fn which_hand_is_left_tells_how_he_faces() {
    let to = marine();
    for (turned, back) in [(0.0, 0.0), (90.0, -90.0), (-90.0, 90.0)] {
        let from = stranger(turned);
        let found = match_bones(from.body(), to.body(), &asked(&from), &[]).unwrap();
        let want = about(2, back);
        assert!(found.facing.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3), "{turned}: {:?}", found.facing);
        assert_eq!(row(&found, &from, "LeftToeBase").target, Some(to.bone("l_toe")));
    }
}
