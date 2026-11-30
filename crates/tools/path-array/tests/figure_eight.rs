//! A figure of eight that crosses itself: the frame must not flip at the
//! crossing, and both passes through it are placed.

mod common;

use common::{assert_near, assert_unit_frame, dist, dot};
use path_array::{ControlPoint, PathRecipe, PieceSpec, Spacing};

const H: f64 = 1.1;

/// Right lobe clockwise, left lobe anticlockwise; the centre is a point
/// twice, passed heading (1, 1) and then (-1, 1).
fn eight() -> PathRecipe {
    let d = std::f64::consts::FRAC_1_SQRT_2 * H;
    let mut r = PathRecipe::default();
    r.closed = true;
    r.points = vec![
        ControlPoint::smooth([0.0, 0.0, 0.0], [d, d, 0.0]),
        ControlPoint::smooth([2.0, 0.0, 0.0], [0.0, -H, 0.0]),
        ControlPoint::smooth([0.0, 0.0, 0.0], [-d, d, 0.0]),
        ControlPoint::smooth([-2.0, 0.0, 0.0], [0.0, -H, 0.0]),
    ];
    r
}

#[test]
fn it_crosses_itself_at_the_centre() {
    let curve = eight().curve().unwrap();
    let l = curve.length();
    let first = curve.frame_at(0.0);
    let second = curve.frame_at(l / 2.0);
    assert_near(first.position, [0.0; 3], 1e-9);
    assert_near(second.position, [0.0; 3], 1e-6);
    // The two passes cross at a right angle.
    assert!(dot(first.forward, second.forward).abs() < 1e-3);
    assert_near(first.forward, [std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2, 0.0], 1e-3);
    assert_near(second.forward, [-std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2, 0.0], 1e-3);
    // The lobes are mirror images.
    let a = curve.frame_at(l * 0.25).position;
    let b = curve.frame_at(l * 0.75).position;
    assert_near(a, [2.0, 0.0, 0.0], 1e-6);
    assert_near(b, [-2.0, 0.0, 0.0], 1e-6);
}

#[test]
fn the_frame_never_flips() {
    let curve = eight().curve().unwrap();
    let l = curve.length();
    assert!(curve.loop_twist().abs() < 1e-6);
    let steps = 4000;
    let mut prev = curve.frame_at(0.0);
    for i in 0..=steps {
        let f = curve.frame_at(l * i as f64 / steps as f64);
        assert_unit_frame(f.forward, f.up);
        // Up stays on the +Z side of the plane the path lies in, through
        // both lobes and both passes of the crossing.
        assert!(dot(f.up, [0.0, 0.0, 1.0]) > 0.999_999, "flip at step {i}");
        assert!(dot(f.up, prev.up) > 0.999);
        // The path turns smoothly: no jump in direction.
        assert!(dot(f.forward, prev.forward) > 0.99, "kink at step {i}");
        prev = f;
    }
}

#[test]
fn pieces_pass_through_the_crossing_twice() {
    let mut r = eight();
    r.spacing = Spacing::Count { count: 32 };
    r.pieces = vec![PieceSpec { length: 0.2 }];
    let layout = r.place().unwrap();
    assert_eq!(layout.placements.len(), 32);
    let l = layout.length;
    // Pieces 0 and 16 straddle the two passes of the centre, half a loop
    // apart, and cross at a right angle.
    let near_centre: Vec<_> = layout
        .placements
        .iter()
        .filter(|p| dist(p.position, [0.0; 3]) < 0.2)
        .collect();
    assert_eq!(near_centre.len(), 2, "{near_centre:?}");
    let (a, b) = (near_centre[0], near_centre[1]);
    assert!(((b.distance - a.distance) - l / 2.0).abs() < l / 32.0 + 1e-6);
    assert!(dot(a.forward, b.forward).abs() < 0.35);
    for p in &layout.placements {
        assert_unit_frame(p.forward, p.up);
        assert!(dot(p.up, [0.0, 0.0, 1.0]) > 0.999_999);
    }
}

/// The same eight lifted into 3D by a tilted lobe: the loop's frame closes.
#[test]
fn a_lifted_eight_closes_its_frames() {
    let mut r = eight();
    r.points[1].position[2] = 1.5;
    r.points[3].position[2] = -1.5;
    let curve = r.curve().unwrap();
    let l = curve.length();
    let mut prev = curve.frame_at(0.0);
    for i in 1..=3000 {
        let s = l * i as f64 / 3000.0 - if i == 3000 { 1e-9 } else { 0.0 };
        let f = curve.frame_at(s);
        assert_unit_frame(f.forward, f.up);
        assert!(dot(f.up, prev.up) > 0.998, "jump at {i}");
        prev = f;
    }
    assert!(dot(curve.frame_at(0.0).up, prev.up) > 0.999_9);
}
