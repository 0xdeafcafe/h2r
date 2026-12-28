use sky_edit::air::Shape;

use super::*;
use crate::outside::tests::{FIELD, GROUND, flat, sky, slab};
use crate::outside::{Face, Level};

fn field(faces: impl IntoIterator<Item = Face>) -> Level {
    let faces: Vec<Face> = [flat(GROUND, 0.0, true)].into_iter().chain(faces).collect();
    Level::new(&faces, &[sky(FIELD)])
}

fn falls(dry: &Dry, at: [f32; 3]) -> bool {
    !dry.places.iter().any(|p| p.holds(at))
}

#[test]
fn a_roof_is_one_box_from_the_floor_to_its_underside() {
    let dry = field(slab([-5.0, 5.0, -5.0, 5.0], [3.0, 3.5])).dry(&[]);
    assert_eq!((dry.places.len(), dry.found), (1, 1));
    assert_eq!(dry.places[0].planes.len(), 6);
    for x in [-5.0, 0.0, 5.0] {
        for z in [0.0, 1.5, 3.0] {
            assert!(!falls(&dry, [x, 4.9, z]), "dry at {x} {z}");
        }
    }
    assert!(falls(&dry, [0.0, 0.0, 3.6]), "it rains on the roof");
    assert!(falls(&dry, [6.5, 0.0, 1.0]), "and beside it");
    let place = &dry.places[0];
    let far = (0..3).map(|k| ([5.0, 5.0, 3.0][k] - place.centre[k]).powi(2)).sum::<f32>().sqrt();
    assert!(far <= place.radius, "the ball holds its corners");
}

#[test]
fn a_sloped_roof_is_dry_all_the_way_up() {
    let ring = vec![[-6.0, -6.0, 2.0], [6.0, -6.0, 6.0], [6.0, 6.0, 6.0], [-6.0, 6.0, 2.0]];
    let dry = field([Face::new(ring, [0.0, 0.0, -1.0])]).dry(&[]);
    for k in 0..=20 {
        let x = -5.9 + 11.8 * k as f32 / 20.0;
        let under = 4.0 + x / 3.0 - 0.05;
        assert!(!falls(&dry, [x, 0.0, under]) && !falls(&dry, [x, 0.0, 0.0]), "dry at {x}");
    }
}

#[test]
fn many_roofs_are_joined_and_none_is_left_wet() {
    let huts: Vec<[f32; 4]> = (0..100)
        .map(|k| [(k % 10) as f32 * 4.0 - 19.0, (k / 10) as f32 * 4.0 - 19.0])
        .map(|[x, y]| [x, x + 1.5, y, y + 1.5])
        .collect();
    let dry = field(huts.iter().flat_map(|h| slab(*h, [2.0, 2.2]))).dry(&[]);
    assert_eq!((dry.places.len(), dry.found), (MOST, 100));
    for [x0, x1, y0, y1] in huts {
        assert!(!falls(&dry, [(x0 + x1) / 2.0, (y0 + y1) / 2.0, 1.0]));
    }
}

#[test]
fn the_documents_dry_places_are_kept_beside_the_roofs() {
    let l = vec![[8.0, 8.0], [16.0, 8.0], [16.0, 12.0], [12.0, 12.0], [12.0, 16.0], [8.0, 16.0]];
    let also = [
        Volume { shape: Shape::Outline { points: l }, floor: 0.0, ceiling: 5.0 },
        Volume { shape: Shape::Round { at: [-12.0, -12.0], size: [6.0, 6.0], turn: 0.0 }, floor: 1.0, ceiling: 4.0 },
        Volume { shape: Shape::Rectangle { at: [12.0, -12.0], size: [6.0, 2.0], turn: 90.0 }, floor: 0.0, ceiling: 4.0 },
    ];
    let level = field([]);
    let dry = level.dry(&also);
    for k in 0..4000 {
        let at = [(k % 80) as f32 / 2.0 - 20.0, (k / 80) as f32 / 1.25 - 20.0, 2.0];
        if also.iter().any(|v| v.depth(at) > 0.0) {
            assert!(!falls(&dry, at), "dry at {at:?}");
        }
    }
    assert!(falls(&dry, [15.0, 15.0, 2.0]), "outside its corner inwards");
    assert!(falls(&dry, [12.0, -9.5, 0.0]) || also[2].depth([12.0, -9.5, 1.0]) > 0.0);
    assert!(falls(&dry, [-12.0, -12.0, 0.5]), "under its floor");
    let round = dry.places.iter().find(|p| p.holds([-12.0, -12.0, 2.0])).unwrap();
    assert_eq!(round.planes.len(), SIDES + 2);
}

#[test]
fn a_document_full_of_places_is_still_no_more_than_the_game_takes() {
    let also: Vec<Volume> = (0..256)
        .map(|k| {
            let at = [(k % 16) as f32 * 2.0 - 15.0, (k / 16) as f32 * 2.0 - 15.0];
            Volume { shape: Shape::Round { at, size: [1.0, 1.0], turn: 0.0 }, floor: 0.0, ceiling: 2.0 }
        })
        .collect();
    let dry = field([]).dry(&also);
    assert_eq!((dry.places.len(), dry.found), (MOST, 256));
    assert!(also.iter().all(|v| !falls(&dry, [v.shape.corners()[0][0] - 0.1, v.shape.corners()[0][1], 1.0])));
}

/// Two floors one over the other with no ceiling are a place when one can
/// stand there, and the inside of a rock when one cannot.
#[test]
fn a_small_rock_is_no_place() {
    let rock = |half: f32| slab([-half, half, -half, half], [-1.0, 2.0]);
    assert_eq!(field(rock(0.6)).dry(&[]).places.len(), 0);
    assert_eq!(field(rock(3.0)).dry(&[]).places.len(), 1);
}
