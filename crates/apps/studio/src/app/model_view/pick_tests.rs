//! Finding a part in the picture and the line around it. Invented shapes.

use super::*;
use crate::app::model_view::{Orbit, Preset};

const ALL: ([f32; 3], [f32; 3]) = ([-1.0; 3], [1.0; 3]);

fn front() -> Camera {
    Orbit::from(Preset::Front).camera(ALL, [400, 400])
}

/// A square facing +x, `r` from its middle at `at`.
fn square(region: &str, at: [f32; 3], r: f32) -> PartShape {
    let corner = |y: f32, z: f32| [at[0], at[1] + y * r, at[2] + z * r];
    PartShape {
        region: region.into(),
        permutation: "base".into(),
        points: vec![
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ],
        faces: vec![[0, 1, 2], [0, 2, 3]],
    }
}

#[test]
fn the_nearest_part_under_the_pointer_is_the_one() {
    let (near, far) = (
        square("near", [0.5, 0.0, 0.0], 0.2),
        square("far", [-0.5, 0.0, 0.0], 0.8),
    );
    let shapes = [far.clone(), near];
    let camera = front();
    let found = |uv| at(&shapes, &camera, 1.0, uv).map(|(s, _)| s.region.as_str());
    assert_eq!(found([0.5, 0.5]), Some("near"));
    let (lo, _) = far.place(&camera, 1.0).unwrap();
    assert_eq!(
        found([lo[0] + 0.02, 0.5]),
        Some("far"),
        "past the near one's edge"
    );
    assert_eq!(found([0.001, 0.001]), None);
}

#[test]
fn a_part_is_framed_by_its_own_box() {
    let part = square("wheel", [0.0, 0.5, 0.0], 0.25);
    assert_eq!(part.bounds(), Some(([0.0, 0.25, -0.25], [0.0, 0.75, 0.25])));
    assert_eq!(PartShape::default().bounds(), None);
}

#[test]
fn the_line_around_a_part_is_closed_and_goes_by_its_edge() {
    let part = square("hull", [0.0; 3], 0.5);
    let camera = front();
    let lines = part.outline(&camera, 1.0, [100, 100]);
    assert_eq!(
        lines.len(),
        1,
        "one line, and no hole along the two faces' shared edge"
    );
    let (lo, hi) = part.place(&camera, 1.0).unwrap();
    for p in &lines[0] {
        let off = |k: usize| (p[k] - lo[k]).abs().min((p[k] - hi[k]).abs());
        assert!(
            off(0).min(off(1)) < 0.025,
            "{p:?} is away from the edge of {lo:?} to {hi:?}"
        );
    }
}

#[test]
fn a_ring_has_a_line_inside_too_and_a_rod_still_shows() {
    let mut mask = Mask::new([20, 20]);
    for y in 4..16 {
        for x in 4..16 {
            mask.on[y * 20 + x] = !(8..12).contains(&x) || !(8..12).contains(&y);
        }
    }
    let mut long: Vec<usize> = mask.lines().iter().map(Vec::len).collect();
    long.sort_unstable();
    assert_eq!(long, [16, 48], "the hole's sides and the ring's");

    let mut mask = Mask::new([20, 20]);
    mask.face([[2.5, 5.1], [17.5, 5.1], [17.5, 5.2]]);
    assert_eq!(mask.on.iter().filter(|on| **on).count(), 16);
}
