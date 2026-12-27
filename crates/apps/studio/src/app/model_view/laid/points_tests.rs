//! Points and sides of an invented square, each side of which is the whole
//! picture's.

use std::collections::BTreeSet;

use super::super::held::Map;
use super::super::tests::piece;
use super::super::{Laid, Tile};
use super::{Mode, Picks};

fn laid() -> Laid {
    Laid::new(&piece(), 0, Tile::default(), [64, 32])
}

fn point(laid: &Laid, at: [f32; 2]) -> u32 {
    laid.points().near(at, 0.5)[0]
}

#[test]
fn corners_in_one_place_are_one_point() {
    let laid = laid();
    let points = laid.points();
    assert_eq!((points.at.len(), points.sides.len()), (4, 5), "two faces share two points and the side between");
    let first = point(&laid, [0.0, 0.0]);
    assert_eq!(points.at[first as usize], [0.0, 0.0]);
    assert_eq!(points.near([32.0, 0.0], 46.0).len(), 4);
    assert!(points.near([32.0, 16.0], 5.0).is_empty());
    let [side] = points.near_side([32.0, 1.0], 2.0)[..] else { panic!("one side is there") };
    assert_eq!(points.side(side).map(|p| p[1]), [0.0; 2]);
    let (face, [a, b]) = points.on_face(side).unwrap();
    assert!(a != b && points.of(face).is_some_and(|of| side.iter().all(|p| of.contains(p))));
}

#[test]
fn what_is_picked_goes_over_to_another_kind() {
    let laid = laid();
    let face = laid.picks(Mode::Face, [0]);
    assert_eq!((face.len(), laid.points_of(&face).len()), (1, 3));
    assert_eq!(laid.picked_as(&face, Mode::Edge).sides.len(), 3);
    assert_eq!(laid.picked_as(&face, Mode::Face), face, "its other half is not all in it");
    let piece = laid.picked_as(&face, Mode::Piece);
    assert_eq!(piece.faces, BTreeSet::from([0, 1]));
    assert_eq!(laid.picks(Mode::Piece, [1]), piece);
    let mut picks = laid.picks(Mode::Point, [0]);
    let one = Picks { points: laid.points_of(&picks).into_iter().take(1).collect(), ..picks.clone() };
    picks.toggle(&one);
    assert_eq!(picks.len(), 2);
    picks.toggle(&one);
    assert_eq!(picks.len(), 3);
}

#[test]
fn a_box_picks_what_is_all_in_it() {
    let laid = laid();
    let left = [[-1.0, -1.0], [1.0, 33.0]];
    assert_eq!(laid.picks_in(Mode::Point, left).points.len(), 2);
    assert_eq!(laid.picks_in(Mode::Edge, left).sides.len(), 1);
    assert!(laid.picks_in(Mode::Face, left).is_empty() && laid.picks_in(Mode::Piece, left).is_empty());
    assert_eq!(laid.picks_in(Mode::Piece, [[-1.0, -1.0], [65.0, 33.0]]).faces.len(), 2);
}

#[test]
fn a_point_takes_its_corners_along_and_is_found_again() {
    let laid = laid();
    let (first, far) = (point(&laid, [0.0, 0.0]), point(&laid, [64.0, 32.0]));
    let loose = laid.loose(&BTreeSet::from([first])).unwrap();
    assert!(!loose.has_room(), "a point has no size");
    assert!(loose.faces.iter().all(|(_, goes)| goes.iter().filter(|g| **g).count() == 1));
    let both = laid.loose(&BTreeSet::from([first, far])).unwrap();
    assert_eq!((both.has_room(), both.ends), (true, [[0.0, 0.0], [64.0, 32.0]]));

    let map = Map::shift([16.0, 8.0]);
    let corners = laid.corners_at(&[first], &map).unwrap();
    assert_eq!(corners.len(), loose.faces.len());
    assert!(corners.iter().all(|(_, _, uv)| *uv == [0.25, 0.25]), "a quarter of the picture each way: {corners:?}");

    let picks = Picks { mode: Mode::Point, points: BTreeSet::from([first]), ..Picks::default() };
    assert_eq!(laid.at_spots(Mode::Point, &laid.spots(&picks, &Map::NONE)), picks);
    let sides = laid.picks(Mode::Edge, [0]);
    assert_eq!(laid.at_spots(Mode::Edge, &laid.spots(&sides, &Map::NONE)), sides);
    let faces = laid.picks(Mode::Face, [1]);
    assert_eq!(laid.at_spots(Mode::Face, &laid.spots(&faces, &Map::NONE)), faces);
}

#[test]
fn a_picture_that_repeats_gives_the_corners_their_own_numbers() {
    let tile = Tile { times: [2.0, 0.5], from: [0.25, 1.0] };
    let laid = Laid::new(&piece(), 0, tile, [64, 32]);
    let all: Vec<u32> = laid.points_of(&laid.picks(Mode::Face, [0, 1])).into_iter().collect();
    for (_, _, uv) in laid.corners_at(&all, &Map::NONE).unwrap() {
        assert!(uv.iter().all(|v| v.abs() < 1e-5 || (v - 1.0).abs() < 1e-5), "each is a corner of the square: {uv:?}");
    }
    let none = Laid::new(&piece(), 0, Tile { times: [0.0, 1.0], from: [0.0; 2] }, [64, 32]);
    assert!(none.corners_at(&[0], &Map::NONE).is_err());
}
