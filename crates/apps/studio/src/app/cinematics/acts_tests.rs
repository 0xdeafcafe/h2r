//! What the properties and drops make of a timeline, over an invented
//! cinematic.
use ::workspace::cinematic::Edge;

use super::*;

fn point(name: &str, position: [f32; 3], yaw: f32) -> Point {
    Point { name: name.into(), position, orientation: [yaw, 0.0, 0.0] }
}

fn camera_at(point: &str) -> What {
    What::Camera(Camera::new(Stand::Point { point: point.into() }))
}

/// Two shots, `a` for 90 ticks and `b` for 60, and somebody who walks.
fn lake() -> Cinematic {
    let mut doc = Cinematic::new("Lake", "example");
    doc.points = vec![point("a", [0.0, 0.0, 1.0], 0.0), point("b", [4.0, 0.0, 1.0], 3.0), point("c", [8.0, 0.0, 1.0], -3.0)];
    let actor = Actor { name: "miranda".into(), object: "miranda".into(), tag: None, position: [2.0, 2.0, 0.0], yaw: 0.0 };
    let changes = [put(None, "wide", 0, 90, camera_at("a")), put(None, "low", 90, 60, camera_at("b")), Change::AddActor { actor }];
    line::change(&mut doc, &changes).unwrap();
    doc
}

fn shot(doc: &Cinematic, i: usize) -> Clip {
    line::clips(&doc.to_timeline(), Kind::Camera)[i].clone()
}

fn camera(doc: &Cinematic, i: usize) -> Camera {
    match shot(doc, i).what {
        What::Camera(c) => c,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_shot_comes_in_straight_over_or_through_black() {
    let mut doc = lake();
    let way = |doc: &Cinematic| comes(&doc.to_timeline(), &shot(doc, 1));
    assert_eq!(way(&doc), Come::Cut);
    for to in [Come::Black, Come::Moves, Come::Black, Come::Cut] {
        let line = doc.to_timeline();
        let changes = come(&line, &shot(&doc, 1), to, SOON);
        line::change(&mut doc, &changes).unwrap();
        assert_eq!(way(&doc), to);
    }
    let line = doc.to_timeline();
    let changes = come(&line, &shot(&doc, 1), Come::Black, 10);
    line::change(&mut doc, &changes).unwrap();
    // Down before the cut, black on it, up after it.
    let player = ::workspace::cinematic::Player::new(&doc).unwrap();
    let dark = |t: f64| player.at(t).fades.first().map_or(0.0, |f| f.amount);
    assert_eq!((dark(79.0), dark(90.0), dark(100.0)), (0.0, 1.0, 0.0));
    assert!((dark(85.0) - 0.5).abs() < 1e-9, "{}", dark(85.0));
}

#[test]
fn the_whole_comes_in_and_goes_out() {
    let mut doc = lake();
    assert_eq!(whole(&doc.to_timeline()), [0, 0]);
    for (end, ticks) in [(0, 15), (1, 30), (0, 20)] {
        let changes = set_whole(&doc.to_timeline(), end, ticks);
        line::change(&mut doc, &changes).unwrap();
    }
    assert_eq!(whole(&doc.to_timeline()), [20, 30]);
    assert_eq!(doc.to_timeline().main.ticks(), 150, "it is as long as it was");
    let changes = set_whole(&doc.to_timeline(), 0, 0);
    line::change(&mut doc, &changes).unwrap();
    assert_eq!(whole(&doc.to_timeline()), [0, 30]);
}

#[test]
fn a_shot_travels_to_a_point_the_short_way_round() {
    let mut doc = lake();
    assert_eq!(moves(&doc, &camera(&doc, 1)), Moves::Still);
    let change = go(&doc, &shot(&doc, 1), Some("c")).unwrap();
    line::change(&mut doc, &[change]).unwrap();
    assert_eq!(moves(&doc, &camera(&doc, 1)), Moves::To("c".into()));
    assert_eq!(ease(&camera(&doc, 1)), Some(Ease::EaseInOut));
    let (at, turn) = seen(&doc, 120.0).unwrap();
    assert!((at[0] - 6.0).abs() < 1e-6, "half way at its middle: {at:?}");
    // From 3 to -3 radians is over the half turn, not back through 0.
    assert!((turn[0] - std::f64::consts::PI).abs() < 1e-6, "{turn:?}");
    let change = set_ease(&shot(&doc, 1), Ease::Linear).unwrap();
    line::change(&mut doc, &[change]).unwrap();
    assert_eq!(ease(&camera(&doc, 1)), Some(Ease::Linear));
    // Still again, on the point it started from.
    let change = go(&doc, &shot(&doc, 1), None).unwrap();
    line::change(&mut doc, &[change]).unwrap();
    assert_eq!(camera(&doc, 1).stand, Stand::Point { point: "b".into() });
}

#[test]
fn a_shot_follows_somebody_and_lets_go_where_it_was() {
    let mut doc = lake();
    let change = follow(&doc, &shot(&doc, 0), Some("miranda")).unwrap();
    line::change(&mut doc, &[change]).unwrap();
    assert_eq!(moves(&doc, &camera(&doc, 0)), Moves::With("miranda".into()));
    let Stand::With { offset, .. } = camera(&doc, 0).stand else { panic!("it follows") };
    assert_eq!(offset, [-2.0, -2.0, 1.0]);
    let change = follow(&doc, &shot(&doc, 0), None).unwrap();
    line::change(&mut doc, &[change]).unwrap();
    assert_eq!(camera(&doc, 0).stand, Stand::Point { point: "a".into() });
    assert!(follow(&doc, &shot(&doc, 0), Some("nobody")).is_err());
}

#[test]
fn taking_hold_of_the_picture_moves_what_the_shot_stands_on() {
    let mut doc = lake();
    let edit = |doc: &Cinematic, tick| moved(doc, &doc.to_timeline(), tick, [1.0, 2.0, 3.0], [0.5, 0.1, 0.0]);
    let Some(Edit::PointSet { index: 0, position: Some(p), orientation: Some(_) }) = edit(&doc, 10) else { panic!("its point") };
    assert_eq!(p, [1.0, 2.0, 3.0]);
    let change = go(&doc, &shot(&doc, 1), Some("c")).unwrap();
    line::change(&mut doc, &[change]).unwrap();
    let Some(Edit::Line(changes)) = edit(&doc, 120) else { panic!("its keys") };
    line::change(&mut doc, &changes).unwrap();
    let (at, _) = seen(&doc, 120.0).unwrap();
    assert!((at[0] - 1.0).abs() < 1e-6 && (at[2] - 3.0).abs() < 1e-6, "{at:?}");
    // On its way over from the shot before it is nobody's to move.
    let id = shot(&doc, 1).id;
    line::change(&mut doc, &[fades(id, Some(travels(30)), None)]).unwrap();
    assert!(matches!(hand(&doc, &doc.to_timeline(), 100), Hand::Off(_)));
    assert_eq!(hand(&doc, &doc.to_timeline(), 130), Hand::Clip(id));
    assert!(matches!(hand(&doc, &doc.to_timeline(), 150), Hand::Off(_)), "past the end");
}

#[test]
fn a_thing_let_go_becomes_what_it_is_for() {
    let doc = lake();
    let line = doc.to_timeline();
    let on = On::Actor(1, "miranda".into());
    let thing = |class, path, on| Thing { class, path, on, at: 30, ticks: Some(45), place: Some([1.0, 1.0, 0.0]) };
    let made = |t| dropped(&line, t).map(|(_, c)| c.into_iter().next());
    let Ok(Some(Change::AddClip { actor, len: 45, what: What::Dialogue(l), .. })) = made(thing("snd!", "d\\line", Some(&on))) else {
        panic!("a line of hers")
    };
    assert_eq!((actor.as_deref(), l.speaker.as_deref(), l.sound.as_str()), (Some("miranda"), Some("miranda"), "d\\line"));
    assert!(matches!(made(thing("snd!", "d\\wind", None)), Ok(Some(Change::AddClip { what: What::Sound(_), .. }))));
    let Ok(Some(Change::SetActor { actor, to })) = made(thing("bipd", "o\\elite", Some(&on))) else { panic!("the part is the elite's") };
    assert_eq!((actor.as_str(), to.name.as_str(), to.tag.as_deref(), to.object.as_str()), ("miranda", "miranda", Some("bipd:o\\elite"), "elite"));
    let Ok(Some(Change::AddActor { actor })) = made(thing("vehi", "o\\peli can", None)) else { panic!("somebody new") };
    assert_eq!((actor.name.as_str(), actor.position), ("peli_can", [1.0, 1.0, 0.0]));
    assert!(made(thing("weap", "o\\rifle", None)).is_err());
    assert!(made(thing("bitm", "o\\sky", None)).is_err());
    let nowhere = Thing { place: None, ..thing("bipd", "o\\elite", None) };
    assert!(dropped(&line, nowhere).unwrap_err().contains("ground"));
    // Everything a drop makes is a change the timeline takes.
    for t in [thing("snd!", "d\\a", Some(&on)), thing("effe", "e\\b", None), thing("weap", "w", Some(&on)), thing("vehi", "v", None)] {
        let mut doc = doc.clone();
        let (_, changes) = dropped(&line, t).unwrap();
        line::change(&mut doc, &changes).unwrap();
    }
}

#[test]
fn a_shake_is_a_percentage_and_a_length_moves_what_is_after() {
    let mut c = Camera::new(Stand::Point { point: "a".into() });
    c.shake = shake(50.0);
    assert!((shakes(&c, 0.0) - 50.0).abs() < 1e-9);
    assert_eq!(shake(0.0), None);
    let mut doc = lake();
    let first = shot(&doc, 0);
    assert!(matches!(lasts(&first, 30), Change::Trim { edge: Edge::End, to: 30, .. }));
    line::change(&mut doc, &[lasts(&first, 30)]).unwrap();
    assert_eq!((shot(&doc, 1).at, shot(&doc, 1).len), (30, 60));
    let line = doc.to_timeline();
    let (a, b) = (shot(&doc, 0), shot(&doc, 1));
    assert_eq!((after(&line, &a), before(&line, &b), before(&line, &a)), (Some(b.id), Some(a.id), None));
}

#[test]
fn a_key_here_leaves_the_camera_point_and_a_lens_starts_from_the_games() {
    let mut doc = lake();
    let low = shot(&doc, 1);
    let keys = key_here(&doc, &low, 100).unwrap();
    line::change(&mut doc, &keys).unwrap();
    let Stand::Keys { position, turn } = camera(&doc, 1).stand else { panic!("a place of its own") };
    assert_eq!((position.curve().unwrap().keys().len(), turn.is_keyed()), (1, true));
    assert_eq!(position.at(0.0), [4.0, 0.0, 1.0]);
    assert_eq!(doc.points[1].position, [4.0, 0.0, 1.0], "the point stays");
    // The lens has no value until it is set: the first key is the game's.
    let line = doc.to_timeline();
    let track = line.main.track_of(low.id).unwrap().id;
    assert!(key_on(&line, track, "mouth_open", 100, None).is_err());
    assert!(key_on(&line, track, "fov", 400, None).unwrap_err().contains("no clip"));
    line::change(&mut doc, &key_on(&line, track, "fov", 100, None).unwrap()).unwrap();
    let fov = camera(&doc, 1).fov.unwrap();
    assert_eq!((fov.is_keyed(), fov.at(0.0)), (true, f64::from(crate::play::camera::DEFAULT_FOV)));
    let wider = lens(&shot(&doc, 0), 0, 35.0).unwrap();
    line::change(&mut doc, &[wider]).unwrap();
    assert_eq!(camera(&doc, 0).fov, Some(Keyed::Fixed(35.0)));
}

#[test]
fn a_camera_point_let_go_on_the_timeline_is_a_shot_that_makes_room() {
    let mut doc = lake();
    line::change(&mut doc, &[shot_from("c", 90)]).unwrap();
    let names: Vec<String> = line::clips(&doc.to_timeline(), Kind::Camera).iter().map(|c| c.name.clone()).collect();
    assert_eq!(names, ["wide", "c", "low"]);
    assert_eq!((shot(&doc, 1).at, shot(&doc, 2).at), (90, 90 + line::PUT_IN));
}

/// Somebody told to go to a mark walks straight there from where they are,
/// for as long as that takes, and is there when the walk ends.
#[test]
fn a_walk_to_a_mark_ends_on_it() {
    let mut doc = lake();
    doc.flags.push(::workspace::cinematic::Flag { name: "door".into(), position: [2.0, 5.0, 0.0], facing: [0.0; 2] });
    let change = walk(&doc, "miranda", "door", 30).unwrap();
    line::change(&mut doc, &[change]).unwrap();
    // Three units at 1.2 a second is 2.5 seconds.
    let player = ::workspace::cinematic::Player::new(&doc).unwrap();
    for (tick, y) in [(0.0, 2.0), (30.0, 2.0), (67.5, 3.5), (105.0, 5.0), (140.0, 5.0)] {
        let (at, _) = player.place_of("miranda", tick).unwrap();
        assert!((at[1] - y).abs() < 1e-3 && (at[0] - 2.0).abs() < 1e-3, "{at:?} at tick {tick}, not y {y}");
    }
    assert!(walk(&doc, "miranda", "door", 120).unwrap_err().contains("already"));
    assert!(walk(&doc, "miranda", "nowhere", 0).is_err());
}
