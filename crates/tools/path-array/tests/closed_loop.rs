//! A closed loop: a circle of four bezier segments.

mod common;

use common::{assert_near, assert_unit_frame, dist, dot};
use path_array::{Align, ControlPoint, PathRecipe, PieceSpec, Spacing};

const R: f64 = 10.0;
const K: f64 = 0.552_284_749_8 * R;

fn circle() -> PathRecipe {
    let mut r = PathRecipe::default();
    r.closed = true;
    r.points = vec![
        ControlPoint::smooth([R, 0.0, 0.0], [0.0, K, 0.0]),
        ControlPoint::smooth([0.0, R, 0.0], [-K, 0.0, 0.0]),
        ControlPoint::smooth([-R, 0.0, 0.0], [0.0, -K, 0.0]),
        ControlPoint::smooth([0.0, -R, 0.0], [K, 0.0, 0.0]),
    ];
    r
}

#[test]
fn length_is_the_circumference() {
    let curve = circle().curve().unwrap();
    assert!(curve.is_closed());
    assert_eq!(curve.segment_count(), 4);
    let want = 2.0 * std::f64::consts::PI * R;
    assert!(
        (curve.length() - want).abs() / want < 1e-3,
        "{}",
        curve.length()
    );
}

#[test]
fn frames_wrap_and_stay_flat() {
    let curve = circle().curve().unwrap();
    let l = curve.length();
    assert_near(curve.frame_at(0.0).position, [R, 0.0, 0.0], 1e-9);
    assert_near(curve.frame_at(l).position, [R, 0.0, 0.0], 1e-6);
    assert_near(
        curve.frame_at(l * 1.25).position,
        curve.frame_at(l * 0.25).position,
        1e-6,
    );
    assert_near(
        curve.frame_at(-l * 0.25).position,
        curve.frame_at(l * 0.75).position,
        1e-6,
    );
    // A planar loop gathers no twist: up stays Z all the way round.
    assert!(curve.loop_twist().abs() < 1e-6);
    for i in 0..=400 {
        let f = curve.frame_at(l * i as f64 / 400.0);
        assert_unit_frame(f.forward, f.up);
        assert!(dot(f.up, [0.0, 0.0, 1.0]) > 0.999_999);
        let radius = dist(f.position, [0.0; 3]);
        assert!((radius - R).abs() < 0.03, "radius {radius}");
    }
}

#[test]
fn even_frames_do_not_repeat_the_start() {
    let curve = circle().curve().unwrap();
    let frames = curve.even_frames(8);
    assert_eq!(frames.len(), 8);
    for (i, f) in frames.iter().enumerate() {
        let a = std::f64::consts::TAU * i as f64 / 8.0;
        assert_near(f.position, [R * a.cos(), R * a.sin(), 0.0], 0.05);
    }
}

#[test]
fn count_pieces_close_the_loop() {
    let mut r = circle();
    r.spacing = Spacing::Count { count: 20 };
    r.pieces = vec![PieceSpec { length: 2.0 }];
    let layout = r.place().unwrap();
    assert_eq!(layout.placements.len(), 20);
    let step = layout.length / 20.0;
    for (i, p) in layout.placements.iter().enumerate() {
        // Pieces are spaced one step apart, including over the seam.
        let d = p.distance - (i as f64 * step + 1.0);
        assert!(d.abs() < 1e-6, "{d}");
        assert!((dist(p.position, [0.0; 3]) - R).abs() < 0.2);
        assert!(dot(p.up, [0.0, 0.0, 1.0]) > 0.999_999);
        // Tangent to the circle: forward is square to the radius.
        let radial = [p.position[0] / R, p.position[1] / R, 0.0];
        assert!(dot(p.forward, radial).abs() < 0.05);
    }
}

#[test]
fn fixed_length_pieces_on_a_closed_path() {
    let mut r = circle();
    r.pieces = vec![PieceSpec { length: 5.0 }];
    let layout = r.place().unwrap();
    // 62.83 round: twelve whole pieces, a 2.83 remainder.
    assert_eq!(layout.placements.len(), 12);
    // A closed path with a gap leaves room for the gap at the seam.
    r.spacing = Spacing::Gap { gap: 5.0 };
    assert_eq!(r.place().unwrap().placements.len(), 6);
    // Six steps of 10 use 60 of 62.83: a 4.7% stretch closes the seam.
    r.scale_to_fit = true;
    let layout = r.place().unwrap();
    assert_eq!(layout.placements.len(), 6);
    let want = layout.length / 60.0;
    assert!(layout
        .placements
        .iter()
        .all(|p| (p.stretch - want).abs() < 1e-9));
    // Six steps of 10.2 use 61.2: a 2.7% stretch.
    r.spacing = Spacing::Gap { gap: 5.2 };
    let layout = r.place().unwrap();
    assert_eq!(layout.placements.len(), 6);
    assert!(layout
        .placements
        .iter()
        .all(|p| p.stretch > 1.02 && p.stretch < 1.03));
}

#[test]
fn upright_on_a_banked_loop_keeps_z() {
    let mut r = circle();
    r.spacing = Spacing::Count { count: 12 };
    r.align = Align::Upright;
    for p in &r.place().unwrap().placements {
        assert_near(p.up, [0.0, 0.0, 1.0], 1e-6);
    }
}

/// A saddle: a closed loop whose rotation-minimising frame does not return
/// by itself. The frames must still close and never jump.
#[test]
fn a_skew_loop_closes_its_frames() {
    let mut r = PathRecipe::default();
    r.closed = true;
    r.points = vec![
        ControlPoint::smooth([R, 0.0, 3.0], [0.0, K, 2.0]),
        ControlPoint::smooth([0.0, R, -3.0], [-K, 0.0, -2.0]),
        ControlPoint::smooth([-R, 0.0, 3.0], [0.0, -K, 2.0]),
        ControlPoint::smooth([0.0, -R, -3.0], [K, 0.0, -2.0]),
    ];
    let curve = r.curve().unwrap();
    let l = curve.length();
    let steps = 2000;
    let mut prev = curve.frame_at(0.0);
    for i in 1..=steps {
        let f = curve.frame_at(l * i as f64 / steps as f64 - if i == steps { 1e-9 } else { 0.0 });
        assert_unit_frame(f.forward, f.up);
        assert!(dot(f.up, prev.up) > 0.999, "up jumps at step {i}");
        prev = f;
    }
    let first = curve.frame_at(0.0);
    assert!(
        dot(first.up, prev.up) > 0.999_99,
        "{}",
        dot(first.up, prev.up)
    );
    assert!(dot(first.forward, prev.forward) > 0.999_99);
}
