//! Map Review's geometry checks on invented surfaces.

use super::*;
use scenario_edit::collision_view::SurfaceClass;

fn surface(surface: usize, plane: [f32; 4], ring: &[Vec3]) -> CollisionSurface {
    CollisionSurface {
        bsp: 0,
        surface,
        instance: None,
        plane,
        flags: 0,
        breakable: 0xff,
        material: 0,
        ring: ring.to_vec(),
        class: SurfaceClass::Drawn,
        covered: 1.0,
    }
}

/// A level quad from -5 to 5 at height `z`, facing up.
fn floor(z: f32) -> CollisionSurface {
    surface(
        0,
        [0.0, 0.0, 1.0, z],
        &[
            [-5.0, -5.0, z],
            [5.0, -5.0, z],
            [5.0, 5.0, z],
            [-5.0, 5.0, z],
        ],
    )
}

/// A wall across x = `x`.
fn wall(x: f32) -> CollisionSurface {
    surface(
        1,
        [1.0, 0.0, 0.0, x],
        &[[x, -5.0, 0.0], [x, 5.0, 0.0], [x, 5.0, 3.0], [x, -5.0, 3.0]],
    )
}

fn run(surfaces: &[CollisionSurface], starts: &[(usize, Vec3)]) -> Vec<Issue> {
    check(surfaces, &[], &[], 0, starts)
}

fn kinds(issues: &[Issue]) -> Vec<(&'static str, bool)> {
    issues.iter().map(|i| (i.kind, i.error)).collect()
}

#[test]
fn a_clear_start_has_no_findings() {
    assert_eq!(run(&[floor(0.0), wall(2.0)], &[(0, [0.0, 0.0, 0.1])]), []);
}

#[test]
fn missing_and_distant_floors_are_reported() {
    let found = run(
        &[floor(0.0)],
        &[(3, [20.0, 0.0, 0.0]), (4, [0.0, 0.0, 4.0])],
    );
    assert_eq!(
        kinds(&found),
        [("no_floor", true), ("spawn_above_floor", false)]
    );
    assert!(found[0].message.starts_with("starting location 3:"));
    assert_eq!(found[1].at, Some([0.0, 0.0, 4.0]));
}

#[test]
fn a_low_ceiling_and_a_near_wall_are_reported() {
    let found = run(&[floor(0.0), floor(0.4)], &[(0, [0.0, 0.0, 0.0])]);
    assert_eq!(kinds(&found), [("low_headroom", true)]);
    let found = run(&[floor(0.0), floor(0.6)], &[(0, [0.0, 0.0, 0.0])]);
    assert_eq!(kinds(&found), [("low_headroom", false)]);
    let found = run(&[floor(0.0), wall(0.05)], &[(0, [0.0, 0.0, 0.0])]);
    assert_eq!(kinds(&found), [("spawn_in_wall", false)]);
}

#[test]
fn starts_overlap_only_on_the_same_level() {
    let found = run(
        &[],
        &[
            (0, [0.0, 0.0, 0.0]),
            (1, [0.0, 0.0, 0.0]),
            (2, [0.2, 0.0, 0.0]),
            (3, [0.0, 0.0, 2.0]),
        ],
    );
    assert_eq!(
        kinds(&found),
        [
            ("no_collision", true),
            ("overlapping_spawns", true),
            ("overlapping_spawns", false),
            ("overlapping_spawns", false),
        ]
    );
}

#[test]
fn broken_and_nonfinite_geometry_is_grouped() {
    let line = [[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
    let up = [0.0, 0.0, 1.0, 0.0];
    let surfaces = [
        floor(0.0),
        surface(2, up, &line),
        surface(3, up, &line),
        surface(4, up, &line[..2]),
        surface(5, up, &[[f32::NAN, 0.0, 0.0], line[1], line[2]]),
    ];
    let world = [Tri {
        p: [[f32::INFINITY, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        n: [0.0, 0.0, 1.0],
    }];
    let found = check(&surfaces, &world, &[], 0, &[(0, [f32::NAN, 0.0, 0.0])]);
    assert_eq!(
        kinds(&found),
        [
            ("broken_collision", true),
            ("degenerate_collision", false),
            ("nonfinite_collision", true),
            ("nonfinite_geometry", true),
            ("nonfinite_spawn", true),
        ]
    );
    assert!(found[1].message.contains("2 collision surface(s)"));
    assert!(found[1].message.ends_with("BSP 0 surface 2"));
}

#[test]
fn unread_collision_softens_no_floor() {
    let found = check(
        &[floor(0.0)],
        &[],
        &[(1, "bad block".into())],
        0,
        &[(0, [20.0, 0.0, 0.0])],
    );
    assert_eq!(
        kinds(&found),
        [("collision_unread", true), ("no_floor", false)]
    );
}

#[test]
fn many_findings_of_a_kind_are_counted() {
    let starts: Vec<_> = (0..40).map(|i| (i, [10.0 + i as f32, 0.0, 0.0])).collect();
    let found = run(&[floor(0.0)], &starts);
    assert_eq!(found.len(), PER_KIND + 1);
    assert_eq!(
        found[PER_KIND].message,
        "24 more no_floor findings not listed"
    );
    assert!(found[PER_KIND].error);
}
