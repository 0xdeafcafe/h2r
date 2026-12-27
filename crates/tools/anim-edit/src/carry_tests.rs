use super::*;
use crate::Node;
use crate::matching::tests::{Made, about, marine, stranger};
use crate::matching::{match_bones, moving};

/// A clip of `frames` of the stranger's in which `turns` turn, in the
/// model, by so many degrees about an axis at the end.
fn clip(of: &Made, frames: usize, turns: &[(&str, usize, f32)]) -> AnimDoc {
    let mut doc = AnimDoc::new("wave".into(), frames, of.nodes.clone()).unwrap();
    // Every bone of the file is keyed, as its program writes them.
    for (i, rest) in of.rest.iter().enumerate().skip(1) {
        doc.set_key(i, Kind::Rotation, 0, rest.rotation, None).unwrap();
    }
    for &(name, axis, degrees) in turns {
        doc.set_key(of.bone(name), Kind::Rotation, frames - 1, about(axis, degrees), None).unwrap();
    }
    doc
}

fn worn(from: &Made, to: &Made, clip: &AnimDoc, how: Fit) -> Carried {
    let source = from.body();
    let found = match_bones(source, to.body(), &moving(clip), &[]).unwrap();
    carry(clip, &from.rest, to.body(), &found, &how, "posing:wave".into()).unwrap()
}

/// Where each of `of`'s bones is at `frame`.
fn at(clip: &AnimDoc, of: &Made, frame: usize) -> Vec<[f32; 3]> {
    let pose = clip.sample(frame as f32).merged(&of.rest).unwrap();
    let all = matching::stands(&of.nodes, |i| {
        let n = &pose.nodes[i];
        Stand { turn: n.rotation, at: n.translation, size: n.scale }
    });
    all.iter().map(|s| s.at).collect()
}

fn way(places: &[[f32; 3]], a: usize, b: usize) -> [f32; 3] {
    ik::norm(sub(places[b], places[a])).unwrap()
}

fn close(a: [f32; 3], b: [f32; 3], what: &str) {
    assert!(len(sub(a, b)) < 0.01, "{what}: {a:?} and {b:?}");
}

const LOOSE: Fit = Fit { size: None, feet: false, hands: false, walks: true };

#[test]
fn an_arm_lies_as_theirs_lies_whatever_its_rest_and_its_axes() {
    let (from, to) = (stranger(0.0), marine());
    let theirs = clip(&from, 5, &[("LeftArm", 0, 60.0), ("LeftForeArm", 2, 40.0), ("RightLeg", 1, 50.0)]);
    let ours = worn(&from, &to, &theirs, LOOSE).clip;
    assert_eq!((ours.name(), ours.frames()), ("posing:wave", 5));
    for frame in [0, 2, 4] {
        let (a, b) = (at(&theirs, &from, frame), at(&ours, &to, frame));
        for (s, t) in [
            (["LeftArm", "LeftForeArm"], ["l_upperarm", "l_forearm"]),
            (["LeftForeArm", "LeftHand"], ["l_forearm", "l_hand"]),
            (["RightArm", "RightForeArm"], ["r_upperarm", "r_forearm"]),
            (["RightLeg", "RightFoot"], ["r_calf", "r_foot"]),
        ] {
            let theirs = way(&a, from.bone(s[0]), from.bone(s[1]));
            close(way(&b, to.bone(t[0]), to.bone(t[1])), theirs, &format!("{} at {frame}", t[0]));
        }
    }
}

#[test]
fn he_walks_as_far_as_his_legs_are_long_and_the_way_he_faces() {
    for turned in [0.0, 90.0] {
        let (from, to) = (stranger(turned), marine());
        let mut theirs = clip(&from, 5, &[]);
        let hips = from.bone("mixamorig:Hips");
        let [x, y, z] = from.rest[hips].translation;
        // A metre ahead of them, in hundredths.
        let [dx, dy, _] = rotate(about(2, turned), [100.0, 0.0, 0.0]);
        theirs.set_key(hips, Kind::Translation, 0, [x, y, z, 0.0], None).unwrap();
        theirs.set_key(hips, Kind::Translation, 4, [x + dx, y + dy, z, 0.0], None).unwrap();
        let pelvis = to.bone("pelvis");
        let ours = worn(&from, &to, &theirs, LOOSE).clip;
        close(at(&ours, &to, 4)[pelvis], [0.5, 0.0, 0.40], "half as tall, half as far");
        let ours = worn(&from, &to, &theirs, Fit { size: Some(0.25), ..LOOSE }).clip;
        close(at(&ours, &to, 4)[pelvis], [0.25, 0.0, 0.40], "a size that was given");
        let ours = worn(&from, &to, &theirs, Fit { walks: false, ..LOOSE }).clip;
        close(at(&ours, &to, 4)[pelvis], [0.0, 0.0, 0.40], "on the spot");
    }
}

#[test]
fn hands_that_met_still_meet() {
    let (from, to) = (stranger(0.0), marine());
    // Both arms swung ahead, and the forearms in until the hands touch.
    let turns = [("LeftArm", 2, -60.0), ("RightArm", 2, 60.0), ("LeftForeArm", 2, -87.0), ("RightForeArm", 2, 87.0)];
    let theirs = clip(&from, 5, &turns);
    let ours = worn(&from, &to, &theirs, Fit { hands: true, ..LOOSE }).clip;
    let (a, b) = (at(&theirs, &from, 4), at(&ours, &to, 4));
    let theirs = sub(a[from.bone("LeftHand")], a[from.bone("mixamorig:Hips")]);
    let his = sub(b[to.bone("l_hand")], b[to.bone("pelvis")]);
    close(his, scale(theirs, 0.5), "his left hand from his hips");
}

#[test]
fn a_foot_that_stands_does_not_slide() {
    let (from, to) = (stranger(0.0), marine());
    let mut theirs = clip(&from, 9, &[]);
    let hips = from.bone("mixamorig:Hips");
    let [x, y, z] = from.rest[hips].translation;
    // The body creeps ahead and the feet with it.
    theirs.set_key(hips, Kind::Translation, 0, [x, y, z, 0.0], None).unwrap();
    theirs.set_key(hips, Kind::Translation, 8, [x + 8.0, y, z, 0.0], None).unwrap();
    let foot = to.bone("l_foot");
    let went = |how: Fit| {
        let ours = worn(&from, &to, &theirs, how).clip;
        len(sub(at(&ours, &to, 7)[foot], at(&ours, &to, 1)[foot]))
    };
    let (slid, stood) = (went(LOOSE), went(Fit { feet: true, ..LOOSE }));
    assert!(slid > 0.02 && stood < 0.005, "{slid} and {stood}");
}

#[test]
fn a_clip_with_no_bone_of_his_is_refused() {
    let to = marine();
    let from = Made::new(1.0, &[("Cube", None, [9.0, 9.0, 0.0], IDENTITY)]);
    let mut theirs = AnimDoc::new("spin".into(), 3, vec![Node { name: Some("Cube".into()), parent: -1 }]).unwrap();
    theirs.set_key(0, Kind::Rotation, 2, about(2, 90.0), None).unwrap();
    let nothing = Matched { rows: Vec::new(), facing: IDENTITY };
    let why = carry(&theirs, &from.rest, to.body(), &nothing, &Fit::default(), "spin".into()).unwrap_err();
    assert!(why.contains("none of its bones"), "{why}");
}
