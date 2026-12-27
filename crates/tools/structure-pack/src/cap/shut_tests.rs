//! Invented corridors, closed off.

use building_kit::{Library, Settings, Style};

use super::*;
use crate::fixtures::{STONE, Sketch, recipe};
use crate::recipe::Volume;
use crate::settle::settle;

/// A building off the ground with a corridor along it, cut across at x 5.
fn cut(capped: bool) -> (Level, Taken, Settled) {
    let mut s = Sketch::new();
    s.cuboid([0.0, 0.0, 5.0], [12.0, 4.0, 9.0], STONE);
    let ([x, y, z], [u, v, w]) = ([1.0, 1.0, 6.0], [11.0, 3.0, 8.0]);
    s.quad([[x, y, w], [u, y, w], [u, y, z], [x, y, z]], STONE);
    s.quad([[u, v, w], [x, v, w], [x, v, z], [u, v, z]], STONE);
    s.quad([[x, v, w], [x, y, w], [x, y, z], [x, v, z]], STONE);
    s.quad([[u, y, w], [u, v, w], [u, v, z], [u, y, z]], STONE);
    s.quad([[x, v, w], [u, v, w], [u, y, w], [x, y, w]], STONE);
    s.quad([[x, y, z], [u, y, z], [u, v, z], [x, v, z]], STONE);
    let level = s.level();
    let library = Library::read(
        &Style::new("invented", "Invented", &["invented"], &[]),
        std::slice::from_ref(&level.structure),
        &Settings::default(),
    );
    let mut half = recipe(vec![Volume::Prism {
        prism: vec![[-1.0, -1.0], [5.0, -1.0], [5.0, 6.0], [-1.0, 6.0]],
        from: -9.0,
        to: 20.0,
    }]);
    half.capped = capped;
    let (taken, settled) = settle(&level, &half, &Words::default(), &library.unwrap());
    (level, taken, settled)
}

fn size(lid: &Lid) -> f32 {
    let faces = lid.faces.iter();
    faces.map(|f| area(&whole(points(&f.face)))).sum()
}

#[test]
fn a_joint_is_closed_off_with_what_is_solid_round_it() {
    // With its walls covered already, the corridor alone is left.
    for (capped, wide) in [(false, 16.0), (true, 4.0)] {
        let (level, taken, settled) = cut(capped);
        let [joint] = settled.joints.as_slice() else {
            panic!("{:?}", settled.joints)
        };
        let lid = shut(&level, &taken, &settled, &Words::default(), joint).unwrap();
        assert!((size(&lid) - wide).abs() < 0.05, "{} of {wide}", size(&lid));
        assert!(lid.edges.len() >= 4);
        for f in &lid.faces {
            assert_eq!(f.face.material, STONE);
            let [a, b, c] = points(&f.face);
            assert!(cross(sub(b, a), sub(c, a))[0] > 0.0, "it shows its outside");
            assert!([a, b, c].iter().all(|p| (p[0] - 5.0).abs() < 1e-3));
        }
    }
}

#[test]
fn edges_that_are_not_in_the_joints_plane_are_not_closed_off() {
    let (level, taken, settled) = cut(true);
    let mut joint = settled.joints[0].clone();
    // Off the plane its edges lie in.
    joint.at[0] += 0.5;
    assert_eq!(
        shut(&level, &taken, &settled, &Words::default(), &joint),
        None
    );
    joint.edges.clear();
    joint.at[0] -= 0.5;
    assert_eq!(
        shut(&level, &taken, &settled, &Words::default(), &joint),
        None
    );
}
