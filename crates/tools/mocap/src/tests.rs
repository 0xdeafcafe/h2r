use glam::{Quat as Rotation, Vec3};

use super::*;

fn bone(name: &str, parent: Option<usize>, translation: [f32; 3]) -> Bone {
    Bone {
        name: name.into(),
        parent,
        translation,
        rotation: Rotation::IDENTITY.to_array(),
    }
}

fn character(reversed: bool) -> Skeleton {
    let mut bones = vec![
        bone("bip01", None, [0.0, 0.0, 0.0]),
        bone("bip01 pelvis", Some(0), [0.0, 0.0, 0.89]),
        bone("spine", Some(1), [0.0, 0.0, 0.24]),
        bone("neck", Some(2), [0.0, 0.0, 0.29]),
        bone("head", Some(3), [0.0, 0.0, 0.16]),
        bone("head_top", Some(4), [0.0, 0.0, 0.14]),
    ];
    let flex = if reversed { -0.07 } else { 0.07 };
    for (side, sign) in [("l", 1.0), ("r", -1.0)] {
        let start = bones.len();
        let limb = |name, parent, p| bone(&format!("bip01 {side} {name}"), Some(parent), p);
        bones.push(limb("upperarm", 3, [0.0, 0.17 * sign, -0.02]));
        bones.push(limb("forearm", start, [0.05, 0.22 * sign, -0.16]));
        bones.push(limb("hand", start + 1, [0.10, 0.17 * sign, -0.13]));
        bones.push(limb("finger0", start + 2, [0.04, 0.045 * sign, 0.0]));
        bones.push(limb("finger01", start + 3, [0.03, 0.02 * sign, 0.0]));
        let thigh = bones.len();
        bones.push(limb("thigh", 1, [0.0, 0.105 * sign, 0.0]));
        bones.push(limb("calf", thigh, [flex, 0.0, -0.44]));
        if reversed {
            bones.push(limb("horselink", thigh + 1, [-flex * 0.4, 0.0, -0.28]));
            bones.push(limb("foot", thigh + 2, [-flex * 0.6, 0.0, -0.16]));
        } else {
            bones.push(limb("foot", thigh + 1, [-flex, 0.0, -0.44]));
        }
    }
    Skeleton { bones }
}

fn camera(v: Vec3) -> [f32; 3] {
    [v.y, v.z, v.x]
}

fn make_frame(time: f64, progress: f32, crouch: f32, wave: f32) -> Frame {
    use Joint::*;
    let root = Vec3::new(progress, 0.0, 0.89 - crouch);
    let mut frame = Frame {
        time,
        root: camera(root),
        seen: [1.0; JOINTS],
        ..Frame::default()
    };
    let mut joint = |part: Joint, p: Vec3| {
        frame.joints[part as usize] = camera(p);
    };
    joint(Root, Vec3::ZERO);
    joint(Spine, Vec3::new(0.0, 0.0, 0.24));
    joint(CenterShoulder, Vec3::new(0.0, 0.0, 0.53));
    joint(CenterHead, Vec3::new(0.0, 0.0, 0.69));
    joint(TopHead, Vec3::new(0.0, 0.0, 0.83));
    for (side, arm, leg) in [
        (
            1.0,
            [LeftShoulder, LeftElbow, LeftWrist],
            [LeftHip, LeftKnee, LeftAnkle],
        ),
        (
            -1.0,
            [RightShoulder, RightElbow, RightWrist],
            [RightHip, RightKnee, RightAnkle],
        ),
    ] {
        let shoulder = Vec3::new(0.0, 0.17 * side, 0.51);
        let elbow = shoulder
            + Vec3::new(
                0.06,
                0.24 * side,
                -0.17 + if side > 0.0 { wave * 0.30 } else { 0.0 },
            );
        let wrist = elbow
            + Vec3::new(
                0.08,
                (0.13 - wave * 0.16) * side,
                -0.14 + if side > 0.0 { wave * 0.37 } else { 0.0 },
            );
        for (part, position) in arm.into_iter().zip([shoulder, elbow, wrist]) {
            joint(part, position);
        }
        let hip = Vec3::new(0.0, side * 0.105, 0.0);
        let (x, lift) = if progress == 0.0 {
            (0.0, 0.0)
        } else {
            let time = time as f32;
            let phase = (time + if side > 0.0 { 0.0 } else { 0.5 }).rem_euclid(1.0);
            let cycle = (time + if side > 0.0 { 0.0 } else { 0.5 }).floor();
            let swing = ((phase - 0.62) / 0.38).clamp(0.0, 1.0);
            (
                cycle * 0.36 + swing * 0.36 + 0.12 + 0.0025 * (time * 13.0).sin(),
                0.145 * (std::f32::consts::PI * swing).sin(),
            )
        };
        let ankle = Vec3::new(x - progress, side * 0.105, lift + 0.01 - root.z);
        let delta = ankle - hip;
        let axis = delta.normalize();
        let pole = (Vec3::X - axis * axis.x).normalize();
        let knee = hip
            + delta * 0.5
            + pole
                * (0.44f32.powi(2) - delta.length_squared() * 0.25)
                    .max(0.0)
                    .sqrt();
        for (part, position) in leg.into_iter().zip([hip, knee, ankle]) {
            joint(part, position);
        }
    }
    frame
}

fn take(rate: usize, duration: usize, make: impl Fn(f64) -> Frame) -> Take {
    Take {
        format: TAKE_FORMAT,
        name: "wave_them_on".into(),
        source: Source::File("test.mov".into()),
        height: 1.72,
        frames: (0..rate * duration)
            .map(|i| make(i as f64 / rate as f64))
            .collect(),
    }
}

fn world(skeleton: &Skeleton, rotations: &[Quat], root: [f32; 3]) -> Vec<(Vec3, Rotation)> {
    let mut world = Vec::<(Vec3, Rotation)>::new();
    for (bone, &rotation) in skeleton.bones.iter().zip(rotations) {
        let p = Vec3::from_array(bone.translation);
        let q = Rotation::from_array(rotation);
        let placed = bone
            .parent
            .map_or((Vec3::from_array(root) + p, q), |parent| {
                let (origin, orientation) = world[parent];
                (origin + orientation * p, orientation * q)
            });
        world.push(placed);
    }
    world
}

#[test]
fn guesses_biped_names_and_keeps_unplaced_joints_editable() {
    let mut skeleton = character(true);
    skeleton.bones[5].name = "something unrecognised".into();
    let mut map = Map::guess(&skeleton);
    assert_eq!(map.missing, [Joint::TopHead]);
    assert_eq!(map.bones[&Joint::Root], 1);
    assert_eq!(map.bones[&Joint::LeftKnee], 12);
    map.set(Joint::TopHead, Some(5));
    assert!(map.missing.is_empty());
    map.set(Joint::CenterHead, Some(5));
    assert_eq!(map.missing, [Joint::TopHead]);
}

#[test]
fn take_round_trips_as_compact_bytes_and_clean_has_defaults() {
    let take = take(24, 1, |t| make_frame(t, 0.0, 0.0, 0.0));
    let bytes = take.to_bytes().unwrap();
    assert_eq!(Take::from_bytes(&bytes).unwrap(), take);
    assert_eq!(
        rmp_serde::from_slice::<Clean>(&[0x80]).unwrap(),
        Clean::default()
    );
    let future = Take {
        format: TAKE_FORMAT + 1,
        ..take
    };
    assert!(Take::from_bytes(&future.to_bytes().unwrap()).is_err());
}

#[test]
fn walk_resamples_detects_contacts_and_holds_a_foot_within_one_centimetre() {
    let skeleton = character(false);
    let map = Map::guess(&skeleton);
    let clean = Clean {
        stay_on_spot: false,
        ..Clean::default()
    };
    for rate in [12, 24, 29, 48, 60, 120] {
        let input = take(rate, 2, |t| make_frame(t, 0.01 + t as f32 * 0.36, 0.0, 0.0));
        let solved = solve(&input, &clean, &skeleton, &map);
        assert_eq!(solved.fps, 30);
        assert_eq!(solved.root.len(), 60);
        assert_eq!(solved.rotations.len(), 60);
        assert!(
            solved.root[59][0] > 0.6,
            "root should follow the walk: {rate}"
        );
        let contact = solved
            .plants
            .iter()
            .find(|plant| plant.foot == Foot::Left && plant.to - plant.from > 0.35)
            .unwrap_or_else(|| panic!("no left contact at {rate} Hz: {:?}", solved.plants));
        let start = (contact.from * f64::from(FPS)).round() as usize + contact.ease as usize;
        let end = (contact.to * f64::from(FPS)).round() as usize - contact.ease as usize;
        let foot = map.bones[&Joint::LeftAnkle];
        let anchor = world(&skeleton, &solved.rotations[start], solved.root[start])[foot].0;
        for i in start..=end {
            let locked = world(&skeleton, &solved.rotations[i], solved.root[i])[foot].0;
            assert!(
                anchor.distance(locked) < 0.01,
                "foot moved at {rate} Hz, frame {i}"
            );
        }
    }
}

#[test]
fn crouch_preserves_lengths_and_knee_direction_for_both_leg_shapes() {
    let input = take(45, 2, |t| {
        make_frame(
            t,
            0.0,
            0.30 * (t as f32 * std::f32::consts::FRAC_PI_2).sin().powi(2),
            0.0,
        )
    });
    for reversed in [false, true] {
        let skeleton = character(reversed);
        let map = Map::guess(&skeleton);
        let solved = solve(&input, &Clean::default(), &skeleton, &map);
        let a = map.bones[&Joint::LeftHip];
        let b = map.bones[&Joint::LeftKnee];
        let c = map.bones[&Joint::LeftAnkle];
        assert!((solved.root[30][2] - solved.root[0][2]).abs() > 0.17);
        for (&root, rotations) in solved.root.iter().zip(&solved.rotations) {
            let world = world(&skeleton, rotations, root);
            for (i, bone) in skeleton.bones.iter().enumerate() {
                if let Some(parent) = bone.parent {
                    let actual = world[i].0.distance(world[parent].0);
                    assert!((Vec3::from_array(bone.translation).length() - actual).abs() < 1e-5);
                }
            }
            let upper = world[b].0 - world[a].0;
            let axis = (world[c].0 - world[a].0).normalize();
            let knee = upper - axis * upper.dot(axis);
            assert!(
                knee.x * if reversed { -1.0 } else { 1.0 } > -1e-5,
                "backwards knee {knee:?} (reverse rig: {reversed})"
            );
        }
    }
}

#[test]
fn wave_reconstructs_missing_wrist_and_animates_live() {
    let skeleton = character(false);
    let map = Map::guess(&skeleton);
    let shoulder = map.bones[&Joint::LeftShoulder];
    let elbow = map.bones[&Joint::LeftElbow];
    let wrist = map.bones[&Joint::LeftWrist];
    let rest_plane = Vec3::from_array(skeleton.bones[elbow].translation)
        .cross(Vec3::from_array(skeleton.bones[wrist].translation));
    let mut input = take(53, 2, |t| {
        make_frame(t, 0.0, 0.0, (t as f32 * 1.7).sin().powi(2))
    });
    let clean = Clean {
        plants: Some(Vec::new()),
        ..Clean::default()
    };
    let reference = solve(&input, &clean, &skeleton, &map);
    for f in &mut input.frames[27..33] {
        f.seen[Joint::LeftWrist as usize] = 0.0;
        f.joints[Joint::LeftWrist as usize] = [f32::NAN; 3];
    }
    let solved = solve(&input, &clean, &skeleton, &map);
    let guess = solved
        .guesses
        .iter()
        .find(|g| g.part == Joint::LeftWrist)
        .unwrap();
    assert_eq!(guess.from, input.frames[27].time);
    assert_eq!(guess.to, input.frames[32].time);
    for (rotations, &root) in solved.rotations.iter().zip(&solved.root) {
        let rig = world(&skeleton, rotations, root);
        let bend = (rig[elbow].0 - rig[shoulder].0).cross(rig[wrist].0 - rig[elbow].0);
        assert!(bend.dot(rig[shoulder].1 * rest_plane) >= -1e-6);
    }
    for i in 16..=18 {
        let actual = world(&skeleton, &solved.rotations[i], solved.root[i])[wrist].0;
        let expected = world(&skeleton, &reference.rotations[i], reference.root[i])[wrist].0;
        assert!(actual.distance(expected) < 0.04);
    }
    let mut live = Live::new(skeleton.clone(), map);
    let first = live.step(&input.frames[0]);
    let pose = input
        .frames
        .iter()
        .skip(1)
        .take(51)
        .fold(first.clone(), |_, frame| live.step(frame));
    let a = world(&skeleton, &first.rotations, first.root)[wrist].0;
    let b = world(&skeleton, &pose.rotations, pose.root)[wrist].0;
    assert!(
        b.z - a.z > 0.35,
        "the live wrist should rise as the actor waves"
    );
}

#[test]
fn cleanup_uses_trim_loop_and_hand_controls() {
    let skeleton = character(false);
    let map = Map::guess(&skeleton);
    let input = take(60, 4, |t| make_frame(t, 0.0, 0.0, (t as f32).sin().powi(2)));
    let mut clean = Clean {
        trim_start: Some(0.60),
        trim_end: Some(3.40),
        looping: true,
        join: 6,
        left_hand: Hand::Closed,
        plants: Some(Vec::new()),
        ..Clean::default()
    };
    let closed = solve(&input, &clean, &skeleton, &map);
    assert_eq!(closed.rotations.len(), 84);
    assert_eq!(closed.root[0], closed.root[83]);
    for (&a, &b) in closed.rotations[0].iter().zip(&closed.rotations[83]) {
        assert!(Rotation::from_array(a).dot(Rotation::from_array(b)).abs() > 0.99999);
    }
    clean.left_hand = Hand::Open;
    let open = solve(&input, &clean, &skeleton, &map);
    let finger = skeleton
        .bones
        .iter()
        .position(|b| b.name == "bip01 l finger0")
        .unwrap();
    assert!(
        Rotation::from_array(closed.rotations[0][finger])
            .dot(Rotation::from_array(open.rotations[0][finger]))
            .abs()
            < 0.9
    );
}
