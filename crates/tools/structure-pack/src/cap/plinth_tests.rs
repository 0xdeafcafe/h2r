//! Invented buildings on slopes.

use building_kit::{Library, Settings, Style};

use super::*;
use crate::fixtures::{GROUND, STONE, Sketch, recipe};
use crate::recipe::Volume;
use crate::settle::settle;

/// Takes what stands from 0, 0 to 12, 12 out of a level.
fn stood(s: &Sketch) -> (Level, Taken, Settled) {
    let level = s.level();
    let library = Library::read(
        &Style::new("invented", "Invented", &["invented"], &[]),
        std::slice::from_ref(&level.structure),
        &Settings::default(),
    );
    let all = recipe(vec![Volume::Prism {
        prism: vec![[-1.0, -1.0], [12.0, -1.0], [12.0, 12.0], [-1.0, 12.0]],
        from: -9.0,
        to: 20.0,
    }]);
    let (taken, settled) = settle(&level, &all, &Words::default(), &library.unwrap());
    (level, taken, settled)
}

/// Ground that rises `by` for each unit along x, through 0, 0, 0.
fn slope(s: &mut Sketch, by: f32) {
    let z = 20.0 * by;
    let p = [
        [-20.0, -20.0, -z],
        [20.0, -20.0, z],
        [20.0, 20.0, z],
        [-20.0, 20.0, -z],
    ];
    s.quad(p, GROUND);
}

/// What the faces go round, with the ground at 0. It is only right when they
/// are closed down to that and all show their outside.
fn volume<'a>(faces: impl Iterator<Item = &'a Face>) -> f32 {
    let of = |f: &Face| {
        let [a, b, c] = points(f);
        dot(a, cross(b, c)) / 6.0
    };
    faces.map(of).sum()
}

fn all<'a>(taken: &'a Taken, plinth: &'a Plinth) -> impl Iterator<Item = &'a Face> {
    let own = taken.faces.iter().map(|f| &f.face);
    own.chain(plinth.faces.iter().map(|f| &f.face))
}

#[test]
fn a_hall_on_a_slope_is_carried_down_to_level_ground() {
    let mut s = Sketch::new();
    slope(&mut s, 0.5);
    let (x, y, top) = (8.0, 6.0, 6.0);
    s.quad(
        [
            [0.0, 0.0, 0.0],
            [x, 0.0, 4.0],
            [x, 0.0, top],
            [0.0, 0.0, top],
        ],
        STONE,
    );
    s.quad(
        [[x, y, 4.0], [0.0, y, 0.0], [0.0, y, top], [x, y, top]],
        STONE,
    );
    s.quad(
        [
            [0.0, y, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, top],
            [0.0, y, top],
        ],
        STONE,
    );
    s.quad(
        [[x, 0.0, 4.0], [x, y, 4.0], [x, y, top], [x, 0.0, top]],
        STONE,
    );
    s.quad(
        [[0.0, 0.0, top], [x, 0.0, top], [x, y, top], [0.0, y, top]],
        STONE,
    );
    let (level, taken, settled) = stood(&s);
    let out = plinth(&level, &taken, &settled, &Words::default(), 0.0).unwrap();
    assert!(out.left.is_empty(), "{:?}", out.left);
    assert!((out.area - 56.0).abs() < 0.3, "{}", out.area);
    assert!((out.high - 4.0).abs() < 1e-3);
    let round = volume(all(&taken, &out));
    assert!((round - x * y * top).abs() < 1.0, "{round}");
    for f in &out.faces {
        assert_eq!(f.face.material, STONE);
        assert!(
            taken.faces.iter().any(|t| t.from == f.from),
            "it is the hall's own"
        );
    }
    let long: f32 = out.ground.iter().map(|[a, b]| length(sub(*b, *a))).sum();
    assert!((long - 22.0).abs() < 0.01, "{long}");
    // Nothing of it is above the top of the slope.
    let above = plinth(&level, &taken, &settled, &Words::default(), 4.5);
    assert_eq!(above, None);
}

#[test]
fn a_hall_that_runs_into_a_cliff_gets_the_wall_it_never_had() {
    let mut s = Sketch::new();
    slope(&mut s, 1.0);
    // Its roof ends at the cliff: there is no wall at the far end.
    let (y, top) = (6.0, 6.0);
    let side = |s: &mut Sketch, x: [f32; 2], y: f32| {
        // Each row of stone ends where the cliff is.
        s.quad(
            [
                [x[0], y, x[0]],
                [x[1], y, x[1]],
                [x[1], y, top],
                [x[0], y, top],
            ],
            STONE,
        );
    };
    for x in [[0.0, 2.0], [2.0, 4.0]] {
        side(&mut s, x, 0.0);
        side(&mut s, [x[1], x[0]], y);
    }
    s.quad(
        [
            [5.0, 0.0, 5.0],
            [6.0, 0.0, top],
            [4.0, 0.0, top],
            [4.0, 0.0, 4.0],
        ],
        STONE,
    );
    s.quad(
        [[5.0, y, 5.0], [4.0, y, 4.0], [4.0, y, top], [6.0, y, top]],
        STONE,
    );
    s.quad(
        [
            [0.0, y, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, top],
            [0.0, y, top],
        ],
        STONE,
    );
    s.quad(
        [
            [0.0, 0.0, top],
            [6.0, 0.0, top],
            [6.0, y, top],
            [0.0, y, top],
        ],
        STONE,
    );
    let (level, taken, settled) = stood(&s);
    let out = plinth(&level, &taken, &settled, &Words::default(), 0.0).unwrap();
    assert!(out.left.is_empty(), "{:?}", out.left);
    assert!((out.area - 72.0).abs() < 0.4, "{}", out.area);
    let round = volume(all(&taken, &out));
    assert!((round - 216.0).abs() < 1.0, "{round}");
}

#[test]
fn a_wall_with_ground_on_top_stays_open_there() {
    let mut s = Sketch::new();
    s.ground([-20.0, -20.0], [20.0, 0.05], 0.0);
    s.ground([-20.0, -0.05], [20.0, 20.0], 4.0);
    s.quad(
        [
            [0.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            [6.0, 0.0, 4.0],
            [0.0, 0.0, 4.0],
        ],
        STONE,
    );
    let (level, taken, settled) = stood(&s);
    let out = plinth(&level, &taken, &settled, &Words::default(), -1.0).unwrap();
    assert!((out.area - 6.0).abs() < 0.05, "{}", out.area);
    let top = |e: &&[Vec3; 2]| e.iter().all(|p| (p[2] - 4.0).abs() < 1e-3);
    let open: f32 = out
        .left
        .iter()
        .filter(top)
        .map(|[a, b]| length(sub(*b, *a)))
        .sum();
    assert!((open - 6.0).abs() < 0.01, "{:?}", out.left);
}

#[test]
fn what_is_under_an_edge_ends_at_the_ground() {
    let square = |s: &Slab| s.area();
    let rising: Vec<Slab> = under([[0.0, 1.0], [4.0, 3.0]], 0.0).collect();
    assert_eq!(rising.len(), 2);
    assert!((rising.iter().map(square).sum::<f32>() - 8.0).abs() < 1e-5);
    assert!(rising[1].has([3.5, 2.0]) && !rising[1].has([0.5, 2.0]));
    let falling: Vec<Slab> = under([[0.0, 3.0], [4.0, 0.0]], 0.0).collect();
    assert_eq!(falling.len(), 1);
    assert!(falling[0].has([0.5, 2.0]) && !falling[0].has([3.5, 2.0]));
    let cut = above([[0.0, 0.0, -1.0], [4.0, 0.0, 3.0]], 0.0).unwrap();
    assert_eq!(cut, [[1.0, 0.0, 0.0], [4.0, 0.0, 3.0]]);
    assert_eq!(above([[0.0; 3], [1.0, 0.0, 0.0]], 0.0), None);
}
