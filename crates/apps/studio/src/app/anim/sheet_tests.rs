//! The Clip screen's tracks, over an invented body.

use super::*;
use anim_edit::Node;
use anim_edit::graph::{ClipType, Event};

fn doc() -> AnimDoc {
    let nodes = ["pelvis", "spine", "l_hand"];
    let nodes = nodes.iter().enumerate().map(|(i, n)| Node { name: Some((*n).to_owned()), parent: i as i16 - 1 }).collect();
    let mut doc = AnimDoc::new("invented".to_owned(), 21, nodes).unwrap();
    for (frame, x) in [(0, 0.0), (10, 1.0), (20, 0.0)] {
        doc.set_key_during_gesture(1, Kind::Translation, frame, [x, 0.0, 0.0, 0.0], None, None).unwrap();
    }
    doc.set_key_during_gesture(1, Kind::Rotation, 10, grab::stored(Kind::Rotation, [30.0, 0.0, 0.0]), None, None).unwrap();
    doc
}

fn clip() -> graph::Clip {
    let event = |frame, what, index| Event { frame, what, index };
    let events = vec![
        event(4, What::Frame(2), 0),
        event(6, What::Sound { sound: 0, marker: "right_hand".to_owned() }, 0),
        event(8, What::Effect(1), 0),
    ];
    graph::Clip { name: "walk".to_owned(), kind: ClipType::Base, frames: 21, loop_from: 0, weight: 1.0, next: None, first: None, movement: 1, events }
}

fn shown(doc: &AnimDoc, open: &[usize], only: bool, bones: &[usize], held: Option<&Held>) -> Vec<Row> {
    let (open, bones) = (open.iter().copied().collect(), bones.iter().copied().collect());
    let clip = clip();
    let named = |what: &What| (plain(what), if matches!(what, What::Sound { .. }) { 9.0 } else { 0.0 });
    let steps = [[0.1, 0.0, 0.0, 0.0]; 21];
    rows(&Ask { doc: Some(doc), clip: Some(&clip), named: &named, steps: Ok(&steps), open: &open, curves: false, only, bones: &bones, held })
}

#[test]
fn numbers_say_what_they_are_of() {
    for of in [Of::Moments, Of::Sounds, Of::Moves, Of::Bone(0), Of::Bone(52), Of::Channel(0, Kind::Rotation), Of::Channel(254, Kind::Scale)] {
        assert_eq!(Of::from_id(of.id()), Some(of));
    }
    assert_eq!(Of::from_id(9), None);
    for dot in [
        Dot::Bone { node: 0, frame: 0 },
        Dot::Bone { node: 254, frame: 17_999 },
        Dot::Axis { node: 3, kind: Kind::Scale, axis: 0, frame: 17_999 },
        Dot::Axis { node: 254, kind: Kind::Rotation, axis: 2, frame: 1 },
    ] {
        assert_eq!(Dot::from_id(dot.id()), Some(dot));
    }
    for (list, index) in [(EventList::Frame, 0), (EventList::Sound, 3), (EventList::Effect, 700)] {
        assert_eq!(bar_of(bar_id(list, index)), Some((list, index)));
    }
}

#[test]
fn the_moments_the_way_he_goes_and_the_keyed_bones_have_tracks() {
    let rows = shown(&doc(), &[], false, &[], None);
    let said: Vec<(&str, &str)> = rows.iter().map(|r| (r.name.as_str(), r.note.as_str())).collect();
    assert_eq!(said, [("Moments", ""), ("Sounds, effects", ""), ("Moves him", "2.0 units on"), ("spine", "3 keys")]);
    assert_eq!(rows[0].bars[0].name, "left foot");
    assert_eq!((rows[0].bars[0].from, rows[0].bars[0].to), (4.0, 4.0), "a moment has no length");
    let bars: Vec<(f32, f32)> = rows[1].bars.iter().map(|b| (b.from, b.to)).collect();
    assert_eq!(bars, [(6.0, 15.0), (8.0, 8.0)]);
    assert_eq!(rows[3].dots.iter().map(|d| d.1).collect::<Vec<_>>(), [0, 10, 20]);
}

#[test]
fn a_bone_folds_open_to_a_curve_for_each_number() {
    let rows = shown(&doc(), &[1], false, &[], None);
    let names: Vec<&str> = rows[3..].iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["spine", "Turn", "Move"]);
    let places = &rows[5];
    assert_eq!((places.curves.len(), places.dots.len()), (3, 9), "X, Y and Z, three keys each");
    assert!(places.dots.iter().all(|d| d.2.is_some_and(|h| (0.0..=1.0).contains(&h))));
}

#[test]
fn only_what_is_picked_can_be_listed_keyed_or_not() {
    let names = |rows: Vec<Row>| rows.into_iter().skip(3).map(|r| (r.name, r.note)).collect::<Vec<_>>();
    assert_eq!(names(shown(&doc(), &[], true, &[2], None)), [("l_hand".to_owned(), "no keys".to_owned())]);
    let both = names(shown(&doc(), &[], false, &[2], None));
    assert_eq!(both.len(), 2, "a bone that is picked is there to be keyed: {both:?}");
}

#[test]
fn a_key_that_is_dragged_past_another_leaves_it_alone_until_it_is_let_go_on_it() {
    let doc = doc();
    let dot = Dot::Bone { node: 1, frame: 0 };
    let mut held = Held::new(7, &doc, &[dot]);
    let frames = |tracks: &[(usize, Kind, Vec<Key>)], kind| -> Vec<usize> {
        tracks.iter().find(|t| t.1 == kind).map(|t| t.2.iter().map(|k| k.frame).collect()).unwrap_or_default()
    };
    assert_eq!(frames(&held.moved(&[(dot, 10, None)], 20), Kind::Translation), [10, 20], "on the one at 10");
    let past = held.moved(&[(dot, 14, None)], 20);
    assert_eq!(frames(&past, Kind::Translation), [10, 14, 20], "the one at 10 is back");
    assert_eq!(frames(&past, Kind::Rotation), [10], "no key of its turn was at 0");
    assert_eq!(held.now((1, Kind::Translation, 0)), 14);
    assert_eq!(held.renumbered(dot.id()), Dot::Bone { node: 1, frame: 14 }.id());
    assert_eq!(frames(&held.moved(&[(dot, 90, None)], 20), Kind::Translation), [10, 20], "no further than the end");
}

#[test]
fn a_key_keeps_its_number_while_it_is_dragged() {
    let mut doc = doc();
    let dot = Dot::Axis { node: 1, kind: Kind::Translation, axis: 0, frame: 10 };
    let mut held = Held::new(7, &doc, &[dot]);
    for (n, k, keys) in held.moved(&[(dot, 12, Some(0.5))], 20) {
        doc.replace_keys(n, k, keys, None).unwrap();
    }
    let rows = shown(&doc, &[1], false, &[], Some(&held));
    let at = rows[5].dots.iter().find(|d| d.0 == dot.id()).unwrap();
    assert_eq!(at.1, 12);
    assert!((at.2.unwrap() - 0.5).abs() < 1e-3, "{at:?}: the curve keeps the room it had");
}

#[test]
fn a_key_that_is_raised_changes_that_number_alone() {
    let doc = doc();
    let dot = Dot::Axis { node: 1, kind: Kind::Translation, axis: 1, frame: 10 };
    let mut held = Held::new(7, &doc, &[dot]);
    let [lo, hi] = held.range(1, Kind::Translation).unwrap();
    let tracks = held.moved(&[(dot, 10, Some((0.25 - lo) / (hi - lo)))], 20);
    let key = tracks[0].2.iter().find(|k| k.frame == 10).unwrap();
    assert_eq!(key.value[0], 1.0);
    assert!((key.value[1] - 0.25).abs() < 1e-5, "{}", key.value[1]);
    let level = held.moved(&[(dot, 11, Some((0.0 - lo) / (hi - lo)))], 20);
    assert_eq!(level[0].2.iter().find(|k| k.frame == 11).unwrap().value, [1.0, 0.0, 0.0, 0.0], "only its time changed");
}

#[test]
fn how_he_moves_is_said_the_way_he_faces() {
    assert_eq!(moves_words(&[[0.0; 4]; 5]), "stays in place");
    assert_eq!(moves_words(&[[-0.1, 0.0, 0.0, 0.0], [0.0; 4]]), "0.1 units back");
    let turn = std::f32::consts::FRAC_PI_2;
    assert_eq!(moves_words(&[[0.0, 0.0, 0.0, -turn], [0.0; 4]]), "turns 90 degrees right");
}
