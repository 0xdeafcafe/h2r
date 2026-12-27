//! Mouth shapes on an invented head: a jaw and a lip.
use super::*;

const JAW: usize = 1;
const LIP: usize = 2;

fn nodes() -> Vec<Node> {
    [("head", -1), ("jaw", 0), ("lip", 0)]
        .map(|(name, parent)| Node {
            name: Some(name.into()),
            parent,
        })
        .into()
}

/// A turn about y.
fn about(degrees: f32) -> [f32; 4] {
    let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
    [0.0, s, 0.0, c]
}

fn change(jaw: Option<f32>, lip: Option<[f32; 3]>) -> Pose {
    let mut nodes = vec![NodeTransform::default(); 3];
    if let Some(degrees) = jaw {
        nodes[JAW].rotation = about(degrees);
        nodes[JAW].has_rotation = true;
    }
    if let Some(at) = lip {
        nodes[LIP].translation = at;
        nodes[LIP].has_translation = true;
    }
    Pose { nodes }
}

fn line(json: serde_json::Value) -> MouthKeys {
    serde_json::from_value(json).unwrap()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn turned(n: &NodeTransform, degrees: f32) -> bool {
    (turn(n.rotation).to_degrees() - degrees).abs() < 0.05
}

#[test]
fn a_line_plays_the_characters_own_shapes() {
    let mut face = Face::default();
    face.set(Shape::Open, change(Some(20.0), None));
    face.set(Shape::Wide, change(Some(5.0), Some([0.0, 0.2, 0.0])));
    let keys = line(serde_json::json!({
        "open": {"keys": [{"at": 0, "value": 0}, {"at": 10, "value": 1}, {"at": 20, "value": 0}]},
        "wide": {"keys": [{"at": 10, "value": 0}, {"at": 20, "value": 1}]},
    }));
    let doc = face.clip("line".into(), nodes(), &keys, 21).unwrap();
    assert_eq!(doc.frames(), 21);
    let at = |frame: f32| doc.sample(frame).nodes;
    assert!(turned(&at(0.0)[JAW], 0.0));
    assert!(turned(&at(10.0)[JAW], 20.0));
    assert!(turned(&at(20.0)[JAW], 5.0));
    assert!(close(at(10.0)[LIP].translation[1], 0.0));
    assert!(close(at(15.0)[LIP].translation[1], 0.1));
    assert!(close(at(20.0)[LIP].translation[1], 0.2));
    // The head and the lip's turn are not the mouth's.
    let tracks: Vec<_> = doc.channels().map(|(n, k, _)| (n, k)).collect();
    assert_eq!(tracks, [(JAW, Kind::Rotation), (LIP, Kind::Translation)]);
}

#[test]
fn a_shape_nobody_posed_opens_the_jaw_by_its_amount() {
    let mut face = Face::default();
    let round = line(serde_json::json!({"round": 1}));
    assert!(face.clip("line".into(), nodes(), &round, 3).is_err());
    face.set(Shape::Open, change(Some(20.0), None));
    let pose = face.at(&round, 0.0, 3).unwrap();
    // By the game's rule for part of a turn, which is near to 0.4 of it.
    assert!(turned(&pose.nodes[JAW], 8.0), "{:?}", pose.nodes[JAW]);
    // With a pose of its own it is that alone.
    face.set(Shape::Round, change(None, Some([0.1, 0.0, 0.0])));
    let pose = face.at(&round, 0.0, 3).unwrap();
    assert!(turned(&pose.nodes[JAW], 0.0));
    assert!(close(pose.nodes[LIP].translation[0], 0.1));
}

#[test]
fn a_shape_is_carried_to_another_skeleton_by_its_bones_names() {
    let mut from = change(Some(20.0), Some([0.0; 3]));
    from.nodes[0].has_rotation = true;
    let other: Vec<Node> = ["hips", "jaw"]
        .map(|name| Node {
            name: Some(name.into()),
            parent: -1,
        })
        .into();
    // The lip and the head have keys that do nothing, so nobody misses them.
    let made = carried(&from, &nodes(), &other).unwrap();
    assert!(!made.nodes[0].has_rotation && made.nodes[1].has_rotation);
    assert!(turned(&made.nodes[1], 20.0));
    let why = carried(&from, &nodes(), &other[..1]).unwrap_err();
    assert_eq!(why, "the skeleton has no jaw");
    let nothing = change(None, None);
    assert!(carried(&nothing, &nodes(), &other[..1]).is_ok());
}

#[test]
fn the_jaw_is_measured_against_open() {
    let mut face = Face::default();
    assert_eq!(face.jaw(Some(JAW)), Amounts::JAW);
    face.set(Shape::Open, change(Some(20.0), None));
    face.set(Shape::Wide, change(Some(10.0), None));
    face.set(Shape::Closed, change(None, Some([0.0, 0.0, 0.1])));
    let jaw = face.jaw(Some(JAW));
    let is = |shape, want: f64| (jaw.get(shape) - want).abs() < 1e-3;
    assert!(is(Shape::Open, 1.0) && is(Shape::Wide, 0.5) && is(Shape::Closed, 0.0));
    assert!(is(Shape::Round, 0.4), "not posed: the usual");
    assert_eq!(face.jaw(None), Amounts::JAW);
}

#[test]
fn a_pose_becomes_a_shape_as_one_step() {
    let rest = [0.0_f32, 30.0, 0.0].map(|degrees| NodeDefault {
        parent: -1,
        rotation: about(degrees),
        translation: [1.0, 0.0, 0.0],
        scale: 1.0,
    });
    // A whole pose: the jaw 12 further than its rest, the lip where it was.
    let pose = change(Some(42.0), Some([1.0, 0.0, 0.0]));
    let by = change_from_rest(&pose, &rest).unwrap();
    assert!(turned(&by.nodes[JAW], 12.0));
    assert!(change_from_rest(&pose, &rest[..2]).is_err());

    let mut doc = AnimDoc::new("mouth_open".into(), 1, nodes()).unwrap();
    doc.set_key(LIP, Kind::Translation, 0, [0.5, 0.0, 0.0, 0.0], None)
        .unwrap();
    assert!(doc.hold_change(&by).unwrap());
    let tracks: Vec<_> = doc.channels().map(|(n, k, _)| (n, k)).collect();
    assert_eq!(tracks, [(JAW, Kind::Rotation)], "the lip did not move");
    assert!(!doc.hold_change(&by).unwrap());
    assert!(doc.undo());
    let tracks: Vec<_> = doc.channels().map(|(n, k, _)| (n, k)).collect();
    assert_eq!(tracks, [(LIP, Kind::Translation)]);
}
