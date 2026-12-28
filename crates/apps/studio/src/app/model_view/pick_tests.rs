//! Finding a part in the picture. Invented shapes.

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
