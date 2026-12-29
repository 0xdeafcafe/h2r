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
        shape: Some([1080, 1920]),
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
    assert_eq!(map.lacks().count(), 0, "the crown goes with the head");
    assert_eq!(map.bones[&Joint::Root], 1);
    assert_eq!(map.bones[&Joint::LeftKnee], 12);
    map.set(Joint::TopHead, Some(5));
    assert!(map.missing.is_empty());
    map.set(Joint::CenterHead, Some(5));
    assert_eq!(map.missing, [Joint::TopHead]);
    map.set(Joint::CenterHead, None);
    assert_eq!(map.lacks().collect::<Vec<_>>(), [Joint::CenterHead, Joint::TopHead]);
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

fn hidden_wrist() -> Take {
    let mut input = take(30, 3, |t| make_frame(t, 0.0, 0.0, (t as f32 * 1.7).sin().powi(2)));
    for f in &mut input.frames[30..45] {
        f.seen[Joint::LeftWrist as usize] = 0.0;
    }
    input
}

#[test]
fn a_guess_goes_when_it_looks_right_or_is_put_right() {
    let (skeleton, input) = (character(false), hidden_wrist());
    let map = Map::guess(&skeleton);
    let guessed = |clean: &Clean| solve(&input, clean, &skeleton, &map).guesses;
    let found = guessed(&Clean::default());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].part, Joint::LeftWrist);
    assert!(guessed(&Clean { settled: found.clone(), ..Clean::default() }).is_empty());
    let other = Guess { part: Joint::RightWrist, ..found[0].clone() };
    assert_eq!(guessed(&Clean { settled: vec![other], ..Clean::default() }), found);

    let to = [0.5, 0.9, 0.3];
    let fixed = Clean { fixes: vec![Fix { part: Joint::LeftWrist, at: 1.25, to }], ..Clean::default() };
    assert!(guessed(&fixed).is_empty());
    let at = |clean: &Clean, time: f64| joints_at(&input, clean, time)[Joint::LeftWrist as usize].unwrap();
    let far = |a: [f32; 3], b: [f32; 3]| Vec3::from_array(a).distance(Vec3::from_array(b));
    assert!(far(at(&fixed, 1.25), to) < 1e-5, "the joint is where it was put");
    assert_eq!(at(&fixed, 0.5), at(&Clean::default(), 0.5), "and nowhere else is changed");
    let pose = |clean: &Clean| solve(&input, clean, &skeleton, &map).rotations[37].clone();
    assert_ne!(pose(&fixed), pose(&Clean::default()), "the character follows it");
}

/// Where the camera saw a joint wrongly, what it saw close by is left out.
#[test]
fn a_joint_that_was_seen_is_put_right_too() {
    let input = take(30, 2, |t| make_frame(t, 0.0, 0.0, 0.0));
    let to = [1.0, 1.0, 1.0];
    let clean = Clean { fixes: vec![Fix { part: Joint::RightWrist, at: 1.0, to }], ..Clean::default() };
    let at = |time| Vec3::from_array(joints_at(&input, &clean, time)[Joint::RightWrist as usize].unwrap());
    let seen = Vec3::from_array(input.frames[0].joints[Joint::RightWrist as usize]);
    assert!(at(1.0).distance(Vec3::from_array(to)) < 1e-5);
    assert!(at(1.0 + 2.0 * Fix::NEAR).distance(seen) < 1e-5);
    assert!(at(1.0 + Fix::NEAR * 0.5).distance(seen) > 0.2, "it goes there and back");
}

#[test]
fn lines_share_one_scale_and_say_what_smoothing_did() {
    let mut input = take(30, 2, |t| make_frame(t, 0.0, 0.0, (t as f32 * 1.7).sin().powi(2)));
    for (n, f) in input.frames.iter_mut().enumerate() {
        f.joints[Joint::LeftWrist as usize][1] += if n % 2 == 0 { 0.03 } else { -0.03 };
    }
    let clean = Clean { trim_start: Some(0.5), trim_end: Some(1.0), smooth_arms: 0.9, keep_snap: false, ..Clean::default() };
    let lines = curves(&input, &clean, &[Group::LeftArm, Group::RightArm, Group::Travel]);
    let [left, right, travel] = lines.as_slice() else { panic!("{lines:?}") };
    assert_eq!((left.before.len(), left.after.len()), (60, 60), "the whole take, whatever is trimmed");
    assert!(left.before.iter().chain(&left.after).all(|p| (0.0..=1.0).contains(&p[1])));
    let rough = |line: &[[f32; 2]]| line.windows(2).map(|w| (w[1][1] - w[0][1]).abs()).sum::<f32>();
    assert!(rough(&left.after) < rough(&left.before) * 0.5);
    assert!(left.range[1] - left.range[0] > 0.3);
    for still in [right, travel] {
        assert!(still.before.iter().all(|p| (p[1] - 0.5).abs() < 0.1), "{still:?}");
    }
    let waves = busy(&input.frames, Group::LeftArm);
    assert_eq!(waves.len(), input.frames.len());
    assert!(waves.iter().copied().fold(0.0, f32::max) > 0.3);
    assert!(busy(&input.frames, Group::Legs).iter().all(|v| *v < 0.01));
}

#[test]
fn the_action_is_what_is_between_standing_still() {
    let busy = take(30, 6, |t| {
        let wave = if (2.0..4.0).contains(&t) { ((t as f32 - 2.0) * std::f32::consts::FRAC_PI_2).sin() } else { 0.0 };
        make_frame(t, 0.0, 0.0, wave)
    });
    let [from, to] = action(&busy).unwrap();
    assert!((1.7..2.2).contains(&from) && (3.8..4.3).contains(&to), "{from} to {to}");
    assert_eq!(action(&take(30, 2, |t| make_frame(t, 0.0, 0.0, 0.0))), None);
}

#[test]
fn a_held_foot_does_not_slide_and_one_let_go_does() {
    let skeleton = character(false);
    let map = Map::guess(&skeleton);
    let input = take(30, 2, |t| make_frame(t, 0.01 + t as f32 * 0.36, 0.0, 0.0));
    let clean = Clean { stay_on_spot: false, ..Clean::default() };
    let held = solve(&input, &clean, &skeleton, &map);
    assert!(sliding(&held, 0.0, &skeleton, &map).unwrap() < 0.05);
    let free: Vec<Plant> = held.plants.iter().map(|p| Plant { hold: false, ..p.clone() }).collect();
    // Kept on the spot, the floor goes by under a step that nothing holds.
    let on_spot = solve(&input, &Clean { plants: Some(free), ..Clean::default() }, &skeleton, &map);
    assert!(sliding(&on_spot, 0.0, &skeleton, &map).unwrap() > 0.1);
    let none = solve(&input, &Clean { plants: Some(Vec::new()), ..clean }, &skeleton, &map);
    assert_eq!(sliding(&none, 0.0, &skeleton, &map), None);
}

/// A stance: turned, with both hands before him, `lift` up at the left.
fn stance(skeleton: &Skeleton, map: &Map, turn: f32) -> Pose {
    let mut rotations: Vec<Quat> = skeleton.bones.iter().map(|b| b.rotation).collect();
    let mut put = |joint: Joint, axis: Vec3, by: f32| rotations[map.bones[&joint]] = Rotation::from_axis_angle(axis, by).to_array();
    put(Joint::Root, Vec3::Z, turn);
    put(Joint::LeftShoulder, Vec3::Z, -0.5);
    put(Joint::LeftElbow, Vec3::Z, -0.7);
    put(Joint::LeftWrist, Vec3::X, 0.4);
    put(Joint::RightElbow, Vec3::Z, 0.6);
    put(Joint::RightWrist, Vec3::Y, 0.3);
    put(Joint::LeftKnee, Vec3::Y, 0.2);
    Pose { root: [0.0, 0.0, -0.02], rotations }
}

#[test]
fn a_take_joins_the_clips_either_side_and_goes_round() {
    let skeleton = character(false);
    let map = Map::guess(&skeleton);
    let input = take(30, 1, |t| make_frame(t, 0.0, 0.0, (t as f32 * 1.7).sin().powi(2)));
    let solved = solve(&input, &Clean::default(), &skeleton, &map);
    assert_eq!(into_game(&solved, &skeleton, &map, &Joins::default(), Around::default()), solved, "nothing asked, nothing changed");

    let (before, after) = (stance(&skeleton, &map, 0.4), stance(&skeleton, &map, -0.4));
    let around = Around { before: Some(&before), after: Some(&after), stance: &[] };
    let joins = Joins { blend_in: 6, blend_out: 4, times: 2, ..Joins::default() };
    let out = into_game(&solved, &skeleton, &map, &joins, around);
    assert_eq!((out.root.len(), out.rotations.len()), (60, 60));
    let apart = |a: &[Quat], b: &[Quat]| a.iter().zip(b).map(|(a, b)| Rotation::from_array(*a).angle_between(Rotation::from_array(*b))).fold(0.0, f32::max);
    assert!(apart(&out.rotations[0], &before.rotations) < apart(&out.rotations[0], &solved.rotations[0]));
    assert!(apart(&out.rotations[59], &after.rotations) < apart(&out.rotations[59], &solved.rotations[29]));
    let same = |a: usize, b: usize| apart(&out.rotations[a], &solved.rotations[b]) < 1e-2;
    assert!(same(6, 6) && same(30, 0) && same(55, 25), "between the blends it is the take");
    // Blends longer than the take share it.
    let long = Joins { blend_in: 60, blend_out: 60, ..Joins::default() };
    assert_eq!(into_game(&solved, &skeleton, &map, &long, around).root.len(), 30);
}

#[test]
fn legs_keep_the_stance_and_hands_stay_on_the_weapon() {
    let skeleton = character(false);
    let map = Map::guess(&skeleton);
    let input = take(30, 1, |t| make_frame(t, 0.0, 0.0, (t as f32 * 1.7).sin().powi(2) * 0.3));
    let solved = solve(&input, &Clean::default(), &skeleton, &map);
    let his = [stance(&skeleton, &map, 0.4)];
    let around = Around { stance: &his, ..Around::default() };
    let joins = Joins { legs: Legs::Stance, on_grip: true, on_barrel: true, ..Joins::default() };
    let out = into_game(&solved, &skeleton, &map, &joins, around);
    let bone = |joint: Joint| map.bones[&joint];
    let theirs = world(&skeleton, &his[0].rotations, his[0].root);
    for (n, rotations) in out.rotations.iter().enumerate() {
        let now = world(&skeleton, rotations, out.root[n]);
        let mine = world(&skeleton, &solved.rotations[n], solved.root[n]);
        for leg in [Joint::Root, Joint::LeftKnee, Joint::RightAnkle] {
            assert!(now[bone(leg)].0.distance(theirs[bone(leg)].0) < 1e-4, "{leg:?} at {n}");
        }
        for turned in [Joint::Spine, Joint::CenterHead, Joint::RightElbow] {
            assert!(now[bone(turned)].1.angle_between(mine[bone(turned)].1) < 1e-2, "{turned:?} at {n}");
        }
    }

    // The right arm goes a little way and takes the weapon with it.
    let mut turned = his[0].clone();
    let elbow = bone(Joint::RightElbow);
    turned.rotations[elbow] = (Rotation::from_array(turned.rotations[elbow]) * Rotation::from_rotation_z(0.03)).to_array();
    turned.rotations[bone(Joint::LeftShoulder)] = skeleton.bones[bone(Joint::LeftShoulder)].rotation;
    let moved = Solved { root: vec![turned.root], rotations: vec![turned.rotations], ..solved.clone() };
    let between = |pose: &[Quat], root: [f32; 3]| {
        let w = world(&skeleton, pose, root);
        let (right, left) = (w[bone(Joint::RightWrist)], w[bone(Joint::LeftWrist)]);
        right.1.conjugate() * (left.0 - right.0)
    };
    let on = between(&his[0].rotations, his[0].root);
    let far = |joins: &Joins| {
        let out = into_game(&moved, &skeleton, &map, joins, around);
        between(&out.rotations[0], out.root[0]).distance(on)
    };
    assert!(far(&Joins { on_barrel: true, ..Joins::default() }) < 0.02, "the left hand stays on the weapon");
    assert!(far(&Joins::default()) > 0.05, "and is left alone when it is not asked");
    let arms = into_game(&solved, &skeleton, &map, &Joins { moves: Moves::Arms, legs: Legs::Stance, ..Joins::default() }, around);
    let now = world(&skeleton, &arms.rotations[5], arms.root[5]);
    assert!(now[bone(Joint::CenterHead)].0.distance(theirs[bone(Joint::CenterHead)].0) < 1e-4);
    assert!(now[bone(Joint::LeftElbow)].1.angle_between(world(&skeleton, &solved.rotations[5], solved.root[5])[bone(Joint::LeftElbow)].1) < 1e-2);
}
