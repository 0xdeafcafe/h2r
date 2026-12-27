//! What is done by hand: layers picked in the picture, turned by a drag and
//! arranged in their list.

use super::{keyed, plain, same_way};
use crate::turn::between;
use crate::{Clip, Clouds, Cut, Kind, Layer, Op, Orb, Piece, Place, Ring, Sky, Stars, angles, day, way};

fn at(azimuth: f32, up: f32) -> Place {
    Place::At { azimuth: azimuth.into(), up: up.into() }
}

/// A sky with nothing in it but `layers`.
fn with(layers: Vec<Layer>) -> Sky {
    let sky = Sky { layers, ..plain([0.1; 3]) };
    sky.check().expect("a sky");
    sky
}

fn done(sky: &Sky, ops: &[Op]) -> Sky {
    let mut next = sky.clone();
    for op in ops {
        next.apply(op).expect("a change it takes");
    }
    next
}

/// Five layers called a to e, the furthest first.
fn five() -> Sky {
    with(["a", "b", "c", "d", "e"].map(|id| Layer::new(id, Kind::Clouds(Clouds::default()))).to_vec())
}

fn order(sky: &Sky) -> String {
    sky.layers.iter().map(|l| &*l.id).collect()
}

fn ids(of: &str) -> Vec<String> {
    of.chars().map(String::from).collect()
}

#[test]
fn a_drag_takes_a_body_where_the_pointer_goes() {
    let mut sky = with(vec![Layer::new("moon", Kind::Moon(Orb::new(at(170.0, 10.0), 3.0)))]);
    // Past the back, where one way round ends and the other begins.
    let by = between(way(150.0, 5.0), way(-160.0, 25.0));
    assert!((by[0] - 50.0).abs() < 1e-3 && (by[1] - 20.0).abs() < 1e-3, "{by:?}");
    let op = sky.turned_layer("moon", by, 0.0).expect("it turns");
    sky.apply(&op).unwrap();
    same_way(sky.way_to("moon", 0.0).unwrap(), way(-140.0, 30.0), 0.01);
    // Never past straight up.
    let op = sky.turned_layer("moon", [0.0, 200.0], 0.0).unwrap();
    sky.apply(&op).unwrap();
    same_way(sky.way_to("moon", 0.0).unwrap(), way(0.0, 90.0), 0.01);
}

#[test]
fn a_body_with_keys_goes_at_the_hour_that_is_shown() {
    let place = Place::At { azimuth: keyed(&[(0.0, 0.0), (12.0, 90.0)]), up: 20.0.into() };
    let mut sky = with(vec![Layer::new("moon", Kind::Moon(Orb::new(place, 3.0)))]);
    let op = sky.turned_layer("moon", [15.0, 0.0], 12.0).unwrap();
    sky.apply(&op).unwrap();
    same_way(sky.way_to("moon", 12.0).unwrap(), way(105.0, 20.0), 0.01);
    same_way(sky.way_to("moon", 0.0).unwrap(), way(0.0, 20.0), 0.01);
}

#[test]
fn a_moon_across_from_the_sun_keeps_to_the_suns_path() {
    let sky = with(vec![Layer::new("moon", Kind::Moon(Orb::new(Place::AcrossSun { on: 0.0 }, 3.0)))]);
    let hour = 23.0;
    // Where it would be so far on is where the pointer takes it.
    let is = sky.way_to("moon", hour).unwrap();
    let by = between(is, sky.day.across(hour, 35.0));
    let next = done(&sky, &[sky.turned_layer("moon", by, hour).unwrap()]);
    let Kind::Moon(Orb { place: Place::AcrossSun { on }, .. }) = &next.layers[0].kind else { panic!("it is one yet") };
    assert!((on - 35.0).abs() < 0.1, "{on}");
}

#[test]
fn a_piece_goes_round_the_eye_with_the_same_side_to_it() {
    let piece = Piece::new(Cut::Own { mesh: "ship".into() }, [300.0, 0.0, 400.0]);
    let sky = Sky { turn: 30.0, ..with(vec![Layer::new("ship", Kind::Piece(piece))]) };
    let was = sky.way_to("ship", 0.0).unwrap();
    let next = done(&sky, &[sky.turned_layer("ship", [40.0, -20.0], 0.0).unwrap()]);
    let [azimuth, up] = angles(was);
    same_way(next.way_to("ship", 0.0).unwrap(), way(azimuth + 40.0, up - 20.0), 0.01);
    let Kind::Piece(moved) = &next.layers[0].kind else { panic!("a piece") };
    let far = moved.at.each_ref().map(|n| day::at(n, 0.0)).iter().map(|v| v * v).sum::<f32>().sqrt();
    assert!((far - 500.0).abs() < 0.01, "{far}");
    assert_eq!(day::at(&moved.turn[0], 0.0), 40.0);
}

#[test]
fn what_is_all_round_turns_with_the_whole_sky_alone() {
    let heaps = Clouds::default();
    let streaks = Clouds { stretch: 5.0, along: 10.0, ..heaps.clone() };
    let mut sky = with(vec![
        Layer::new("stars", Kind::Stars(Stars::default())),
        Layer::new("ring", Kind::Ring(Ring::default())),
        Layer::new("heaps", Kind::Clouds(heaps)),
        Layer::new("streaks", Kind::Clouds(streaks)),
    ]);
    for id in ["stars", "heaps", "nothing"] {
        assert!(sky.turned_layer(id, [10.0, 0.0], 0.0).is_err(), "{id}");
    }
    let (ring, streaks) = (sky.turned_layer("ring", [10.0, 5.0], 0.0), sky.turned_layer("streaks", [10.0, 5.0], 0.0));
    sky = done(&sky, &[ring.unwrap(), streaks.unwrap(), sky.turned_round(-25.0)]);
    assert_eq!(sky.turn, -25.0);
    let (Kind::Ring(ring), Kind::Clouds(streaks)) = (&sky.layers[1].kind, &sky.layers[3].kind) else {
        panic!("{sky:?}")
    };
    assert_eq!((ring.azimuth, ring.tilt, streaks.along), (10.0, 5.0, 20.0));
}

#[test]
fn a_click_finds_what_is_seen_there_the_nearest_first() {
    let sky = with(vec![
        Layer::new("stars", Kind::Stars(Stars::default())),
        Layer::new("moon", Kind::Moon(Orb::new(at(40.0, 50.0), 6.0))),
        Layer::new("clouds", Kind::Clouds(Clouds { cover: 1.0.into(), ..Clouds::default() })),
        Layer { hidden: true, ..Layer::new("gone", Kind::Moon(Orb::new(at(40.0, 50.0), 6.0))) },
    ]);
    let now = sky.at(0.0, 0.0, None).expect("a sky");
    assert_eq!(now.under(way(40.0, 51.0)), ["clouds", "moon"]);
    assert_eq!(now.under(way(60.0, 50.0)), ["clouds"]);
    assert!(now.under(way(40.0, -20.0)).is_empty(), "nothing is under the ground");
}

#[test]
fn layers_step_and_are_carried_together() {
    let sky = five();
    let step = |of: &str, nearer: bool| order(&done(&sky, &sky.stepped(&ids(of), nearer).unwrap()));
    assert_eq!((step("bc", true), step("bc", false)), ("adbce".into(), "bcade".into()));
    assert_eq!((step("ce", true), step("ab", false)), ("abdce".into(), "abcde".into()), "one at the end stays");
    let carry = |of: &str, gap: usize| order(&done(&sky, &sky.carried(&ids(of), gap).unwrap()));
    assert_eq!(carry("bd", 5), "acebd");
    assert_eq!(carry("bd", 0), "bdace");
    assert_eq!(carry("ae", 3), "bcaed", "from both sides of the gap");
    assert_eq!(carry("abe", 3), "cabed");
    assert_eq!(carry("bc", 2), "abcde");
    assert!(sky.carried(&ids("bc"), 2).unwrap().is_empty(), "it is so already");
    assert!(sky.stepped(&ids("x"), true).is_err());
}

#[test]
fn one_is_looked_at_alone_and_then_all_again() {
    let sky = five();
    let shown = |sky: &Sky| sky.layers.iter().filter(|l| !l.hidden).map(|l| &*l.id).collect::<String>();
    let one = done(&sky, &sky.alone(&ids("b")).unwrap());
    assert_eq!(shown(&one), "b");
    assert_eq!(shown(&done(&one, &one.alone(&ids("cd")).unwrap())), "cd");
    assert_eq!(shown(&done(&one, &one.alone(&ids("b")).unwrap())), "abcde");
    assert_eq!(shown(&done(&sky, &sky.hidden(&ids("ae"), true).unwrap())), "bcd");
    assert_eq!(done(&one, &one.all_shown()), sky);
    assert_eq!(order(&done(&sky, &sky.without(&ids("ace")).unwrap())), "bd");
}

#[test]
fn a_copy_stands_before_what_it_is_of_under_the_next_name() {
    let mut sky = five();
    sky.layers[1].id = "moon-1".into();
    let (ops, made) = sky.doubled(&["a".into(), "moon-1".into()]).unwrap();
    assert_eq!(made, ["a-1", "moon-2"]);
    let next = done(&sky, &ops);
    assert_eq!(next.layers.iter().map(|l| &*l.id).collect::<Vec<_>>(), ["a", "a-1", "moon-1", "moon-2", "c", "d", "e"]);

    // By way of text, to a sky that has only some of the names.
    let clip = Clip::read(&sky.copied(&["d".into(), "a".into()]).unwrap().text()).expect("it reads back");
    let to = with(vec![Layer::new("a", Kind::Stars(Stars::default()))]);
    let (ops, made) = to.pasted(&clip.sky_layers, 9).unwrap();
    assert_eq!(made, ["a-1", "d"]);
    assert_eq!(done(&to, &ops).layers.len(), 3);
    assert!(Clip::read("a note").is_none() && Clip::read(r#"{"sky_layers":[]}"#).is_none());
}

#[test]
fn a_name_is_one_a_layer_can_have_and_no_other_has() {
    let sky = five();
    let (ops, name) = sky.renamed("b", " Big moon ").unwrap();
    assert_eq!(name, "Big-moon");
    let next = done(&sky, &ops);
    assert_eq!(next.layers[1], Layer { id: name, ..sky.layers[1].clone() });
    assert!(sky.renamed("b", "b").unwrap().0.is_empty());
    for taken in ["c", "sun", ""] {
        assert!(sky.renamed("b", taken).is_err(), "{taken:?}");
    }
}

#[test]
fn a_layer_goes_where_its_numbers_say_it_is_seen() {
    let ring = Ring { azimuth: 10.0, tilt: 5.0, ..Ring::default() };
    let mut sky = with(vec![
        Layer::new("moon", Kind::Moon(Orb::new(at(100.0, 20.0), 4.0))),
        Layer::new("ring", Kind::Ring(ring)),
        Layer::new("ship", Kind::Piece(Piece::new(Cut::Own { mesh: "ship".into() }, [300.0, 0.0, 400.0]))),
    ]);
    sky.turn = 30.0;
    for (id, to) in [("moon", [198.3, 21.4, 0.0]), ("ring", [350.0, -12.0, 0.0]), ("ship", [182.0, 16.6, 118.0])] {
        let next = done(&sky, &[sky.put_at(id, to, 0.0).unwrap()]);
        let is = next.seen_at(id, 0.0).unwrap();
        assert!((0..3).all(|i| (is[i] - to[i]).abs() < 0.02), "{id}: {is:?} and not {to:?}");
    }
    // It was seen 30 degrees round, and goes 152 on with the same side to the eye.
    let next = done(&sky, &[sky.put_at("ship", [182.0, 16.6, 118.0], 0.0).unwrap()]);
    let Kind::Piece(ship) = &next.layers[2].kind else { panic!("a piece") };
    assert!((day::at(&ship.turn[0], 0.0) - 152.0).abs() < 0.01);
    assert!(sky.put_at("ship", [0.0, 95.0, 10.0], 0.0).is_err() && sky.put_at("ship", [0.0, 0.0, -1.0], 0.0).is_err());
    let stars = with(vec![Layer::new("stars", Kind::Stars(crate::Stars::default()))]);
    assert!(stars.seen_at("stars", 0.0).is_none() && stars.put_at("stars", [0.0; 3], 0.0).is_err());
}

#[test]
fn a_corner_keeps_the_shape_and_an_edge_does_not() {
    let mut ship = Piece::new(Cut::Own { mesh: "ship".into() }, [300.0, 0.0, 40.0]);
    // On its side: what stands up is its own y.
    ship.turn = [0.0, 0.0, 90.0].map(Into::into);
    let sky = with(vec![
        Layer::new("moon", Kind::Moon(Orb::new(at(100.0, 20.0), 4.0))),
        Layer::new("ship", Kind::Piece(ship)),
    ]);
    let ship = |sky: &Sky| {
        let Kind::Piece(piece) = &sky.layers[1].kind else { panic!("a piece") };
        (day::at(&piece.size, 0.0), piece.stretch)
    };
    assert_eq!(ship(&done(&sky, &[sky.sized("ship", [2.0, 2.0], 0.0).unwrap()])), (2.0, [1.0; 3]));
    assert_eq!(ship(&done(&sky, &[sky.sized("ship", [3.0, 0.5], 0.0).unwrap()])), (1.0, [3.0, 0.5, 3.0]));
    let next = done(&sky, &[sky.sized("moon", [1.5, 1.5], 0.0).unwrap()]);
    let Kind::Moon(moon) = &next.layers[0].kind else { panic!("a moon") };
    assert_eq!(day::at(&moon.size, 0.0), 6.0);
    assert!(sky.sized("moon", [1.5, 1.0], 0.0).is_err() && sky.sized("ship", [0.0, 0.0], 0.0).is_err());
}
