//! Overlaps on one plane cut apart.

use crate::disjoint::{Shape, conflict, disjoint_of};
use crate::fixtures::cube;
use crate::geom;
use crate::{Compiled, DEFAULT_WELD, Error, Options, Polygon, WELDED, build, build_with, disjoint, disjoint_welded};

/// The build of what [`disjoint_welded`] made.
fn build_welded(polygons: &[Polygon]) -> crate::Result<Compiled> {
    build_with(polygons, &Options { weld: WELDED, ..Options::default() })
}

/// A rectangle on `z`, facing +z.
fn rect(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Polygon {
    Polygon::new(vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]], 0)
}

fn flipped(mut p: Polygon) -> Polygon {
    p.points.reverse();
    p
}

fn area(p: &Polygon) -> f64 {
    let pts: Vec<geom::V3> = p.points.iter().map(|&q| geom::wide(q)).collect();
    geom::area(&pts)
}

fn total(ps: &[Polygon]) -> f64 {
    ps.iter().map(area).sum()
}

fn no_pair_conflicts(ps: &[Polygon]) {
    let shapes: Vec<Shape> = ps.iter().map(|p| Shape::of(p).expect("a shape")).collect();
    for (i, a) in shapes.iter().enumerate() {
        for (j, b) in shapes.iter().enumerate() {
            assert!(
                i == j || !conflict(a, b),
                "outputs {i} and {j} conflict: {ps:#?}"
            );
        }
    }
}

#[test]
fn a_decal_inside_a_wall_is_covered_and_the_wall_untouched() {
    let wall = rect(0.0, 0.0, 4.0, 4.0, 0.0);
    let decal = rect(1.0, 1.0, 2.0, 2.0, 0.0);
    for (input, wall_at, decal_at) in [
        (vec![wall.clone(), decal.clone()], 0, 1),
        (vec![decal, wall.clone()], 1, 0),
    ] {
        let d = disjoint(&input);
        assert_eq!(d.polygons, vec![wall.clone()]);
        assert_eq!(d.source, vec![wall_at]);
        assert_eq!(d.covered, vec![decal_at]);
        assert!(d.cut.is_empty());
    }
}

#[test]
fn two_rectangles_overlapping_partly_cover_their_union() {
    let a = rect(0.0, 0.0, 2.0, 2.0, 1.0);
    let b = rect(1.0, 1.0, 4.0, 3.0, 1.0);
    let d = disjoint(&[a, b.clone()]);
    assert_eq!(d.cut, vec![0]);
    assert!(d.covered.is_empty());
    assert!(d.source.iter().filter(|&&s| s == 0).count() >= 1);
    assert_eq!(
        d.polygons[d.source.iter().position(|&s| s == 1).unwrap()],
        b
    );
    assert!(
        (total(&d.polygons) - 9.0).abs() < 1e-6,
        "{}",
        total(&d.polygons)
    );
    no_pair_conflicts(&d.polygons);
    assert!(d.polygons.iter().all(|p| p.material == 0 && p.flags == 0));
}

#[test]
fn a_coplanar_opposite_facing_one_sided_pair_is_untouched() {
    let a = rect(0.0, 0.0, 2.0, 2.0, 0.0);
    let b = flipped(rect(1.0, 1.0, 3.0, 3.0, 0.0));
    let input = vec![a, b];
    let d = disjoint(&input);
    assert_eq!(d.polygons, input);
    assert!(d.cut.is_empty() && d.covered.is_empty());
}

#[test]
fn a_two_sided_polygon_cuts_a_one_sided_one_facing_away() {
    let sheet = rect(0.0, 0.0, 4.0, 4.0, 0.0).two_sided();
    let mut tab = flipped(rect(3.0, 1.0, 6.0, 2.0, 0.0));
    tab.material = 3;
    let d = disjoint(&[sheet.clone(), tab]);
    assert_eq!(d.cut, vec![1]);
    assert_eq!(d.polygons[0], sheet);
    assert!(
        d.polygons[1..]
            .iter()
            .all(|p| p.material == 3 && p.flags == 0)
    );
    assert!((total(&d.polygons[1..]) - 2.0).abs() < 1e-6);
    no_pair_conflicts(&d.polygons);
}

#[test]
fn disjoint_inputs_come_back_identical() {
    let mut input = vec![
        rect(0.0, 0.0, 1.0, 1.0, 0.0),
        rect(1.0, 0.0, 2.0, 1.0, 0.0),
        rect(0.0, 0.0, 1.0, 1.0, 0.5),
        Polygon::new(
            vec![
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 1.0, 1.0],
                [0.0, 0.0, 1.0],
            ],
            1,
        ),
    ];
    input.extend(cube([3.0; 3], [4.0; 3]));
    let d = disjoint(&input);
    assert_eq!(d.polygons, input);
    assert_eq!(d.source, (0..input.len()).collect::<Vec<_>>());
    assert!(d.cut.is_empty() && d.covered.is_empty());
}

#[test]
fn a_degenerate_input_passes_through() {
    let flat = Polygon::new(vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], 0);
    let wall = rect(0.0, 0.0, 4.0, 4.0, 0.0);
    let d = disjoint(&[flat.clone(), wall.clone()]);
    assert_eq!(d.polygons, vec![flat, wall]);
}

#[test]
fn what_the_build_refuses_as_an_overlap_compiles_once_disjoint() {
    let mut doubled = cube([-1.0; 3], [1.0; 3]);
    doubled.push(doubled[5].clone());
    let mut decal = cube([-1.0; 3], [1.0; 3]);
    let top = &decal[5];
    let c = geom::centroid(
        &top.points
            .iter()
            .map(|&q| geom::wide(q))
            .collect::<Vec<_>>(),
    );
    let small: Vec<[f32; 3]> = top
        .points
        .iter()
        .map(|q| std::array::from_fn(|a| (c[a] + (f64::from(q[a]) - c[a]) * 0.25) as f32))
        .collect();
    decal.push(Polygon::new(small, 0));
    for p in [doubled, decal] {
        assert!(matches!(build(&p).unwrap_err(), Error::Overlap { .. }));
        let d = disjoint(&p);
        assert!(!d.cut.is_empty() || !d.covered.is_empty());
        build(&d.polygons).expect("compiles once disjoint");
        no_pair_conflicts(&d.polygons);
    }
}

#[test]
fn a_small_face_a_little_out_of_true_is_on_the_wall_it_lies_on() {
    // Its own plane is a hand off the wall by the wall's far corner.
    let wall = rect(0.0, 0.0, 40.0, 40.0, 0.0);
    let mut tab = rect(1.0, 1.0, 1.3, 1.3, 0.0);
    (tab.points[1][2], tab.points[2][2]) = (0.0002, 0.0002);
    let input = [wall.clone(), tab];
    let d = disjoint(&input);
    assert_eq!((d.polygons.as_slice(), d.covered.as_slice()), ([wall].as_slice(), [1].as_slice()));
}

#[test]
fn what_welding_moves_over_its_neighbour_is_cut() {
    let post = Polygon::new(vec![[1.0009, 0.0, 0.0], [1.0009, 1.0, 0.0], [1.0009, 1.0, -1.0], [1.0009, 0.0, -1.0]], 0);
    // They meet at 1, until the first is welded to the post.
    let input = [post, rect(0.0, 0.0, 1.0, 1.0, 0.0), rect(1.0, -1.0, 2.0, 2.0, 0.0)];
    let before = disjoint(&input);
    assert_eq!(before.polygons, input);
    assert!(matches!(build(&before.polygons).unwrap_err(), Error::Overlap { .. }));
    let d = disjoint_welded(&input, DEFAULT_WELD);
    build_welded(&d.polygons).expect("compiles");
    no_pair_conflicts(&d.polygons);
    assert!(d.covered.is_empty() && (total(&d.polygons) - total(&input)).abs() < 0.01, "{d:?}");
}

#[test]
fn two_floors_laid_through_each_other_a_hair_out_of_true_compile() {
    // Tiles of two sizes on one plane, each corner up to a weld out of place.
    let mut seed = 1u32;
    let mut out = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 16) as f32 / 65_535.0 - 0.5) * 2.0 * DEFAULT_WELD
    };
    let mut input = Vec::new();
    for (size, from, count) in [(1.0f32, 0.0f32, 8), (0.73, 3.1, 10)] {
        for tile in 0..count * count {
            let (x, y) = (from + (tile % count) as f32 * size, from + (tile / count) as f32 * size);
            let mut p = rect(x, y, x + size, y + size, 0.0);
            p.points.iter_mut().for_each(|c| (c[0], c[1]) = (c[0] + out(), c[1] + out()));
            input.push(p);
        }
    }
    let d = disjoint_welded(&input, DEFAULT_WELD);
    build_welded(&d.polygons).expect("compiles");
    // The second floor's overlap with the first is 4.9 by 4.9.
    let covers = 64.0 + 7.3 * 7.3 - 4.9 * 4.9;
    assert!((total(&d.polygons) - covers).abs() < 0.1, "{}", total(&d.polygons));
}

#[test]
fn asking_only_those_near_cuts_the_same() {
    let mut seed = 7u32;
    let mut out = |most: f32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as f32 / 65_535.0 * most
    };
    // Tiles of every size on a few floors, a sheet under them all, and walls.
    let mut input = vec![rect(-50.0, -50.0, 90.0, 90.0, 1.0)];
    for n in 0..400 {
        let (x, y, w, h) = (out(40.0), out(40.0), 0.1 + out(3.0), 0.1 + out(3.0));
        let mut p = rect(x, y, x + w, y + h, (n % 3) as f32);
        if n % 5 == 0 {
            p.points.iter_mut().for_each(|c| *c = [c[0], c[2], c[1]]);
        }
        input.push(p);
    }
    let (short, all) = (disjoint_of(&input, false), disjoint_of(&input, true));
    assert_eq!(short, all);
    assert!(!short.cut.is_empty() && !short.covered.is_empty());
}
