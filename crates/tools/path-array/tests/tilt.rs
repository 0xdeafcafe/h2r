//! Tilt and scale per control point, and the bank and upright options.

mod common;

use common::{assert_near, assert_unit_frame, dot};
use path_array::{Align, PathRecipe, PieceSpec, Spacing};

fn line() -> PathRecipe {
    PathRecipe::polyline(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], false)
}

/// Z turned by `deg` degrees about +X.
fn up_at(deg: f64) -> [f64; 3] {
    let a = deg.to_radians();
    [0.0, -a.sin(), a.cos()]
}

#[test]
fn tilt_blends_by_arc_length() {
    let mut r = line();
    r.points[1].tilt = 90.0;
    let curve = r.curve().unwrap();
    for (s, deg) in [
        (0.0, 0.0),
        (2.5, 22.5),
        (5.0, 45.0),
        (7.5, 67.5),
        (10.0, 90.0),
    ] {
        let f = curve.frame_at(s);
        assert_near(f.up, up_at(deg), 1e-6);
        assert!((f.tilt - deg.to_radians()).abs() < 1e-9);
        assert_unit_frame(f.forward, f.up);
    }
}

#[test]
fn tilt_is_per_segment_across_several_points() {
    let mut r = PathRecipe::polyline(
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [20.0, 0.0, 0.0]],
        false,
    );
    r.points[1].tilt = 90.0;
    r.points[2].tilt = 0.0;
    let curve = r.curve().unwrap();
    assert_eq!(curve.segment_count(), 2);
    assert_near(curve.frame_at(5.0).up, up_at(45.0), 1e-6);
    assert_near(curve.frame_at(10.0).up, up_at(90.0), 1e-6);
    assert_near(curve.frame_at(15.0).up, up_at(45.0), 1e-6);
    assert_near(curve.frame_at(20.0).up, up_at(0.0), 1e-6);
}

#[test]
fn placements_carry_the_tilt() {
    let mut r = line();
    r.points[1].tilt = 90.0;
    r.spacing = Spacing::Count { count: 3 };
    r.pieces = vec![PieceSpec { length: 1.0 }];
    let layout = r.place().unwrap();
    // Centres at 0.5, 5 and 9.5.
    assert_near(layout.placements[0].up, up_at(4.5), 1e-3);
    assert_near(layout.placements[1].up, up_at(45.0), 1e-3);
    assert_near(layout.placements[2].up, up_at(85.5), 1e-3);
    for p in &layout.placements {
        assert_unit_frame(p.forward, p.up);
    }
}

#[test]
fn bank_rolls_every_piece() {
    let mut r = line();
    r.bank = 30.0;
    for p in &r.place().unwrap().placements {
        assert_near(p.up, up_at(30.0), 1e-9);
    }
    // Bank and tilt add.
    r.points[0].tilt = 15.0;
    r.points[1].tilt = 15.0;
    for p in &r.place().unwrap().placements {
        assert_near(p.up, up_at(45.0), 1e-6);
    }
}

#[test]
fn upright_ignores_the_frame_but_keeps_tilt() {
    let mut r = PathRecipe::polyline(&[[0.0, 0.0, 0.0], [10.0, 0.0, 5.0]], false);
    r.align = Align::Upright;
    for p in &r.place().unwrap().placements {
        // On a slope, up is the vertical made square to the slope.
        assert_unit_frame(p.forward, p.up);
        assert!(p.up[2] > 0.89);
        assert!(p.up[1].abs() < 1e-9);
        assert!(dot(p.forward, [0.0, 0.0, 1.0]) > 0.4);
    }
    r.points[0].tilt = 90.0;
    r.points[1].tilt = 90.0;
    for p in &r.place().unwrap().placements {
        // Rolled a quarter turn about the slope: up now points along -Y.
        assert_near(p.up, [0.0, -1.0, 0.0], 1e-6);
    }
}

#[test]
fn scale_blends_like_tilt() {
    let mut r = line();
    r.points[1].scale = 3.0;
    let curve = r.curve().unwrap();
    assert!((curve.frame_at(0.0).scale - 1.0).abs() < 1e-9);
    assert!((curve.frame_at(5.0).scale - 2.0).abs() < 1e-6);
    assert!((curve.frame_at(10.0).scale - 3.0).abs() < 1e-9);
    r.spacing = Spacing::Count { count: 2 };
    let layout = r.place().unwrap();
    assert!((layout.placements[0].scale - 1.0 - 2.0 * 0.5 / 10.0).abs() < 1e-6);
    assert!((layout.placements[1].scale - 1.0 - 2.0 * 9.5 / 10.0).abs() < 1e-6);
}
