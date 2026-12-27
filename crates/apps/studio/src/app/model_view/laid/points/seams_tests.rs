//! Cuts and joins of invented squares: one of two faces, and two side by
//! side on the model.

use std::collections::BTreeSet;
use std::sync::Arc;

use scenario_edit::native_view::preview::Piece;

use super::super::Mode;
use super::fit;
use crate::app::model_view::laid::held::Map;
use crate::app::model_view::laid::tests::piece;
use crate::app::model_view::laid::{Laid, Tile};

const SIZE: [u32; 2] = [64, 32];

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (0..2).all(|i| (a[i] - b[i]).abs() < 1e-3)
}

/// The two squares of one material, the second lying as `uv` says.
fn two(uv: impl Fn([f32; 2]) -> [f32; 2]) -> Piece {
    let mut piece = piece();
    piece.model.model.draws[1].material = 0;
    for v in &mut piece.model.model.vertices[4..] {
        v.uv = uv(v.uv);
    }
    piece
}

/// The one side of `laid` that has another across from it, of the first
/// piece.
fn shared(laid: &Laid) -> [u32; 2] {
    let all = laid.points();
    let mut found = all.sides.iter().filter(|s| laid.across(**s).is_some() && all.on_face(**s).is_some_and(|(n, _)| n < 2));
    let one = *found.next().unwrap();
    assert!(found.next().is_none(), "one edge is beside both");
    one
}

#[test]
fn the_nearest_way_to_lie_along_an_edge_is_found() {
    let from = [[2.0, 1.0], [6.0, 1.0], [6.0, 3.0]];
    for (mirrored, by) in [(false, Map([[0.0, -2.0, 5.0], [2.0, 0.0, -1.0]])), (true, Map([[-1.0, 0.0, 9.0], [0.0, 1.0, 2.0]]))] {
        let pairs: Vec<_> = from.iter().map(|p| (*p, by.at(*p))).collect();
        let found = fit(&pairs, mirrored).unwrap();
        assert!(near(found.at([10.0, -4.0]), by.at([10.0, -4.0])), "{found:?}");
        // An edge alone is enough.
        let found = fit(&pairs[..2], mirrored).unwrap();
        assert!(near(found.at([10.0, -4.0]), by.at([10.0, -4.0])), "{found:?}");
    }
    assert!(fit(&[([1.0; 2], [2.0; 2]), ([1.0; 2], [3.0; 2])], false).is_none(), "a point is no edge");
}

#[test]
fn a_cut_makes_pieces_that_lie_where_they_did() {
    let piece = piece();
    let laid = Laid::new(&piece, 0, Tile::default(), SIZE);
    let every: BTreeSet<[u32; 2]> = laid.points().sides.iter().copied().collect();
    let between = laid.holding(&every);
    assert_eq!(between.len(), 1, "the sides round it hold nothing");
    assert!(laid.parts(&between) && laid.joined(&between).is_err());
    let cuts = laid.points().faces_of(*between.first().unwrap()).map(|(n, [a, b])| (n, if b == (a + 1) % 3 { a } else { b })).collect();
    let cut = Laid::cut(&piece, 0, Tile::default(), SIZE, Arc::new(cuts));
    assert_eq!((cut.pieces(), cut.points().at.len()), (2, 6));
    assert_eq!(cut.pieces_round.len(), laid.pieces_round.len() + 1, "the cut is drawn once");

    // Joined again, nothing moves.
    let side = cut.points().sides.iter().copied().find(|s| cut.across(*s).is_some()).unwrap();
    let other = cut.across(side).unwrap();
    assert!((0..2).all(|k| near(cut.points().at[side[k] as usize], cut.points().at[other[k] as usize])));
    for (n, on, uv) in cut.joined(&BTreeSet::from([side])).unwrap() {
        assert!(near(uv, [on[1] + 1.0, 0.5 - on[2]]), "face {n} at {on:?} lies at {uv:?}");
    }
}

#[test]
fn a_piece_comes_to_lie_along_the_one_beside_it() {
    // The second lies on the same place, or turned over at half the size.
    for uv in [(|uv| uv) as fn([f32; 2]) -> [f32; 2], |[u, v]: [f32; 2]| [1.0 - 0.5 * u, 0.5 * v]] {
        let laid = Laid::new(&two(uv), 0, Tile::default(), SIZE);
        assert_eq!(laid.pieces(), 2);
        let side = shared(&laid);
        let to = laid.joined(&BTreeSet::from([side])).unwrap();
        assert!([2, 3].iter().all(|n| to.iter().any(|c| c.0 == *n)), "all of the second goes");
        for (_, on, uv) in to {
            assert!(near(uv, [on[1] + 1.0, 0.5 - on[2]]), "{on:?} lies at {uv:?}");
        }
    }
}

#[test]
fn faces_that_are_picked_have_sides_round_them() {
    let laid = Laid::new(&piece(), 0, Tile::default(), SIZE);
    assert_eq!(laid.round(&laid.picks(Mode::Face, [0]).faces).len(), 3);
    assert_eq!(laid.round(&laid.picks(Mode::Face, [0, 1]).faces).len(), 4);
}
