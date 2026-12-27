use sky_edit::{Cut, Op, Orb};

use super::*;

const HOUR: f32 = 21.0;

fn moon(azimuth: f32, up: f32, size: f32) -> Layer {
    Layer::new("moon", Kind::Moon(Orb::new(Place::At { azimuth: azimuth.into(), up: up.into() }, size)))
}

fn spire(at: [f32; 3]) -> Layer {
    Layer::new("spire", Kind::Piece(Piece::new(Cut::Own { mesh: "spire".into() }, at)))
}

fn sky_of(layers: Vec<Layer>) -> Sky {
    Sky { layers, turn: 0.0, ..Sky::default() }
}

fn made(from: &Sky, ops: &[Op]) -> Sky {
    let mut sky = from.clone();
    ops.iter().for_each(|op| sky.apply(op).unwrap());
    sky
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-2 * b.abs().max(1.0)
}

#[test]
fn the_changes_between_two_skies_make_one_of_the_other_either_way() {
    let a = sky_of(vec![moon(10.0, 20.0, 4.0), spire([1_000.0, 0.0, 0.0])]);
    let mut b = a.clone();
    let (ops, _) = b.doubled(&["moon".to_owned()]).unwrap();
    b = made(&b, &ops);
    turn(&mut b, "spire", "size", HOUR, |v| v * 3.0).unwrap();
    assert_eq!(between(&a, &a), []);
    assert_eq!(made(&a, &between(&a, &b)), b, "a copy in its place, and a new size");
    assert_eq!(made(&b, &between(&b, &a)), a, "and all of it back");
}

#[test]
fn a_piece_goes_nearer_and_stays_as_large_to_the_eye() {
    let mut sky = sky_of(vec![spire([300.0, 400.0, 0.0])]);
    pulled(&mut sky, "spire", Pull::Away(0.5), HOUR).unwrap();
    let [_, _, away] = seen_at(&sky, "spire", HOUR).unwrap();
    assert!(near(away, 250.0), "{away}");
    assert!(near(number(&sky, "spire", "size", HOUR).unwrap().0, 0.5));
    // What is painted has no distance.
    let mut sky = sky_of(vec![moon(0.0, 10.0, 4.0)]);
    assert!(pulled(&mut sky, "moon", Pull::Away(0.5), HOUR).unwrap_err().contains("painted"));
}

#[test]
fn a_piece_stands_where_it_is_said_to_be_whichever_way_the_sky_is_turned() {
    for whole in [0.0, 70.0, -120.0] {
        let mut sky = Sky { turn: whole, ..sky_of(vec![spire([1_000.0, 0.0, 0.0])]) };
        stand_at(&mut sky, "spire", [182.0, 16.6, 118.0], HOUR, true).unwrap();
        let [across, up, away] = seen_at(&sky, "spire", HOUR).unwrap();
        assert!(near(across, 182.0) && near(up, 16.6) && near(away, 118.0), "{whole}: {across} {up} {away}");
        // It turned as far as it went round, so the same side is seen.
        let heading = number(&sky, "spire", "heading", HOUR).unwrap().0;
        assert!(near(half(heading - (182.0 - whole)), 0.0), "{whole}: {heading}");
    }
}

#[test]
fn a_pull_does_to_each_kind_what_that_kind_can_take() {
    let mut sky = sky_of(vec![moon(10.0, 20.0, 4.0), spire([1_000.0, 0.0, 0.0])]);
    pulled(&mut sky, "moon", Pull::Size(2.0), HOUR).unwrap();
    pulled(&mut sky, "moon", Pull::Turn(30.0), HOUR).unwrap();
    pulled(&mut sky, "moon", Pull::Glow(40.0), HOUR).unwrap();
    let of = |field: &str| number(&sky, "moon", field, HOUR).unwrap().0;
    assert_eq!((of("size"), of("roll"), of("glow_reach")), (8.0, 30.0, 40.0));
    assert!(pulled(&mut sky, "spire", Pull::Glow(40.0), HOUR).is_err());
    pulled(&mut sky, "spire", Pull::Stretch([2.0, 0.5]), HOUR).unwrap();
    assert_eq!(piece(&sky, "spire").unwrap().stretch, [2.0, 2.0, 0.5]);
}

#[test]
fn a_size_keeps_to_what_it_may_be() {
    let mut sky = sky_of(vec![moon(10.0, 20.0, 4.0)]);
    pulled(&mut sky, "moon", Pull::Size(1e9), HOUR).unwrap();
    let (size, [_, most]) = number(&sky, "moon", "size", HOUR).unwrap();
    assert_eq!(size, most);
}

#[test]
fn every_dial_that_takes_a_key_is_one_its_kind_has() {
    let kinds = [
        moon(0.0, 10.0, 4.0).kind,
        Kind::Planet(Orb::new(Place::AcrossSun { on: 0.0 }, 4.0)),
        spire([1_000.0, 0.0, 0.0]).kind,
        Kind::Clouds(Default::default()),
        Kind::Far(Default::default()),
        Kind::Stars(Default::default()),
        Kind::Ring(Default::default()),
    ];
    for kind in kinds {
        let sky = sky_of(vec![Layer::new("a", kind.clone())]);
        for field in placed(&kind) {
            assert!(sky.flip_key(&format!("a.{field}"), HOUR).is_ok(), "{kind:?}: {field}");
        }
    }
}
