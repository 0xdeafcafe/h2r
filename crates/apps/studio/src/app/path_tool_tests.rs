//! The Path tool's own maths: a piece's turn as yaw, pitch and roll, and
//! the edits of a curve's points. The writes are tested through `path.*`
//! (`api/tests/path_tests.rs`).

use super::*;

fn near(a: Vec3, b: [f64; 3]) -> bool {
    (0..3).all(|k| (f64::from(a[k]) - b[k]).abs() < 1e-5)
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let l = len(v);
    v.map(|n| n / l)
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[test]
fn a_pieces_turn_reads_back_as_the_same_axes() {
    let ways = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.3, -0.8, 0.4], [-0.5, 0.2, -0.9], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
    for way in ways {
        let forward = unit(way);
        // Any up square to it, all the way round.
        let side = if forward[2].abs() > 0.99 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let left = unit(cross(side, forward));
        let up = cross(forward, left);
        for step in 0..8 {
            let (s, c) = (f64::from(step) * std::f64::consts::FRAC_PI_4).sin_cos();
            let up = [0, 1, 2].map(|k| up[k] * c + left[k] * s);
            let [f, _, u] = geometry::rotation(ypr_of(forward, up));
            assert!(near(f, forward) && near(u, up), "{forward:?} {up:?}: {f:?} {u:?}");
        }
    }
}

fn corner(x: f64, y: f64) -> ControlPoint {
    ControlPoint::corner([x, y, 0.0])
}

#[test]
fn handles_come_from_the_neighbours() {
    let mut points = vec![corner(0.0, 0.0), corner(3.0, 0.0), corner(3.0, 6.0)];
    for i in 0..3 {
        auto_handles(&mut points, i, false, false);
    }
    assert_eq!((points[0].handle_in, points[0].handle_out), ([0.0; 3], [1.0, 0.0, 0.0]));
    assert_eq!((points[1].handle_in, points[1].handle_out), ([-1.0, 0.0, 0.0], [0.0, 2.0, 0.0]));
    assert!(!is_smooth(&points[1]));
    auto_handles(&mut points, 1, false, true);
    assert!(is_smooth(&points[1]));
    assert!((len(points[1].handle_in) - 1.0).abs() < 1e-9 && (len(points[1].handle_out) - 2.0).abs() < 1e-9);
    // Closed, an end has both its neighbours.
    auto_handles(&mut points, 0, true, false);
    assert_eq!(points[0].handle_in, [1.0, 2.0, 0.0]);
}

#[test]
fn a_point_put_between_two_keeps_the_curve() {
    let mut recipe = PathRecipe { points: vec![corner(0.0, 0.0), corner(6.0, 0.0)], ..Default::default() };
    recipe.points[0].handle_out = [0.0, 4.0, 0.0];
    recipe.points[1].handle_in = [0.0, 4.0, 2.0];
    recipe.points[1].tilt = 30.0;
    let before = recipe.curve().unwrap();
    assert_eq!(split(&mut recipe.points, false, 1), None, "nothing follows an open path's end");
    assert_eq!(split(&mut recipe.points, false, 0), Some(1));
    assert_eq!((recipe.points.len(), recipe.points[1].tilt), (3, 15.0));
    let after = recipe.curve().unwrap();
    assert!((before.length() - after.length()).abs() < 1e-3);
    for (a, b) in before.even_frames(9).iter().zip(after.even_frames(9)) {
        assert!(len(sub(a.position, b.position)) < 1e-2, "{a:?} {b:?}");
    }
}

#[test]
fn a_pieces_middle_goes_on_the_curve() {
    // A model whose origin is at its back end: 2 long, its middle 1 ahead.
    let doc = PathDoc {
        recipe: PathRecipe {
            pieces: vec![PieceSpec { length: 2.0 }],
            ..PathRecipe::polyline(&[[0.0, 0.0, 0.0], [0.0, 4.0, 0.0]], false)
        },
        pieces: vec![Piece { block: BlockKind::Scenery, palette: 0, middle: 1.0 }],
    };
    let puts = doc.puts(&doc.layout().unwrap());
    assert_eq!(puts.len(), 2);
    assert!(near(puts[0].at, [0.0, 0.0, 0.0]) && near(puts[1].at, [0.0, 2.0, 0.0]), "{puts:?}");
    assert!((puts[0].ypr[0] - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
}
