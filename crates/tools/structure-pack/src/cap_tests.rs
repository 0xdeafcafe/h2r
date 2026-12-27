//! Invented buildings, cut through.

use building_kit::{Library, Material, Part, Settings, Style};

use super::*;
use crate::find::Proposal;
use crate::fixtures::{GROUND, STONE, Sketch, recipe};
use crate::joint::JointKind;
use crate::recipe::Volume;
use crate::settle::settle;

/// A stone `Sketch` has not.
const TILE: u16 = 3;

fn prism(x: [f32; 2], y: [f32; 2]) -> Volume {
    let ([x0, x1], [y0, y1]) = (x, y);
    Volume::Prism {
        prism: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
        from: -9.0,
        to: 20.0,
    }
}

/// A room of the box, seen from inside, open at neither end.
fn hollow(s: &mut Sketch, low: Vec3, high: Vec3) {
    let [[x, y, z], [u, v, w]] = [low, high];
    s.quad([[x, y, w], [u, y, w], [u, y, z], [x, y, z]], STONE);
    s.quad([[u, v, w], [x, v, w], [x, v, z], [u, v, z]], STONE);
    s.quad([[x, v, w], [x, y, w], [x, y, z], [x, v, z]], STONE);
    s.quad([[u, y, w], [u, v, w], [u, v, z], [u, y, z]], STONE);
    s.quad([[x, v, w], [u, v, w], [u, y, w], [x, y, w]], STONE);
    s.quad([[x, y, z], [u, y, z], [u, v, z], [x, v, z]], STONE);
}

fn settled(mut s: Sketch, recipe: &Recipe) -> (Level, Taken, Settled) {
    s.part = Part::Room(0);
    let mut level = s.level();
    let tile = Material::new(r"shaders\human\plain_tile", false);
    level.structure.materials.push(tile);
    let library = Library::read(
        &Style::new("invented", "Invented", &["invented"], &[]),
        std::slice::from_ref(&level.structure),
        &Settings::default(),
    );
    let words = Words::default();
    let (taken, settled) = settle(&level, recipe, &words, &library.unwrap());
    (level, taken, settled)
}

#[test]
fn a_cut_is_moved_where_fewer_holes_are_left_and_the_ground_line_stays() {
    // A box off the ground with a thin wall that goes on from its side.
    let mut s = Sketch::new();
    s.part = Part::Room(0);
    s.cuboid([0.0, 0.0, 5.0], [8.0, 4.0, 8.0], STONE);
    let at = |x: f32, z: f32| [x, 0.0, z];
    s.quad(
        [at(8.0, 5.0), at(20.0, 5.0), at(20.0, 8.0), at(8.0, 8.0)],
        STONE,
    );
    let level = s.level();
    let (style, words) = (
        Style::new("invented", "Invented", &["invented"], &[]),
        Words::default(),
    );
    let structures = std::slice::from_ref(&level.structure);
    let library = Library::read(&style, structures, &Settings::default()).unwrap();
    let mut recipe = recipe(vec![prism([-1.0, 9.5], [-1.0, 5.0])]);
    recipe.ground = 3.0;
    let taken = crate::take::take(&level, &recipe, &words);
    let mut drawn = Proposal::new(recipe.clone(), taken);
    let mut moved = drawn.clone();
    drawn.close(&level, &words, &library);
    moved.settle_if_closer(&level, &words, &library);
    let left = |p: &Proposal| p.settled.closed.left.len();
    assert!(left(&moved) == 0, "{:?}", moved.settled.closed.left);
    assert_eq!(moved.recipe.cut != recipe.cut, left(&drawn) > 0);
    assert_eq!(moved.recipe.ground, 3.0);
}

/// The faces that close holes, and how large they are together.
fn caps(settled: &Settled) -> (Vec<PatchFace>, f32) {
    let patches = settled.closed.closed.iter().flat_map(|(_, p)| p);
    let faces: Vec<PatchFace> = patches
        .filter(|p| p.piece.is_none())
        .flat_map(|p| p.faces.clone())
        .collect();
    let size = faces.iter().map(|f| area(&whole(points(&f.face)))).sum();
    (faces, size)
}

#[test]
fn the_walls_of_a_corridor_are_covered_and_the_corridor_stays_open() {
    let building = || {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 5.0], [12.0, 4.0, 9.0], STONE);
        hollow(&mut s, [1.0, 1.0, 6.0], [11.0, 3.0, 8.0]);
        s
    };
    let mut half = recipe(vec![prism([-1.0, 5.0], [-1.0, 6.0])]);
    // Another piece can join there, so it is left alone.
    let (_, _, open) = settled(building(), &half);
    assert_eq!((caps(&open).1, open.joints.len()), (0.0, 1));
    assert!(open.closed.left.is_empty());

    half.capped = true;
    let (level, taken, out) = settled(building(), &half);
    let (faces, size) = caps(&out);
    assert!((size - 12.0).abs() < 0.05, "4 by 4 but for 2 by 2: {size}");
    assert!(out.closed.left.is_empty(), "{:?}", out.closed.left);
    for f in &faces {
        assert_eq!(f.face.material, STONE);
        assert_eq!(level.structure.faces[f.from as usize].material, STONE);
        let [a, b, c] = points(&f.face);
        assert!(cross(sub(b, a), sub(c, a))[0] > 0.0, "it shows its outside");
        for c in &f.face.corners {
            let [x, y, z] = c.position;
            assert!((x - 5.0).abs() < 1e-3 && c.normal[0] > 0.999, "{c:?}");
            let inside = y > 1.01 && y < 2.99 && z > 6.01 && z < 7.99;
            assert!(!inside, "the corridor is open: {c:?}");
        }
    }
    let [passage] = out.joints.as_slice() else {
        panic!("{:?}", out.joints)
    };
    assert_eq!(passage.name, "bridge-1");
    assert_eq!(passage.kind, JointKind::Bridge);
    assert!((passage.size[0] - 2.0).abs() < 0.01 && (passage.size[1] - 2.0).abs() < 0.01);
    assert!(taken.cuts.len() >= 8);
}

#[test]
fn a_wall_the_ground_meets_is_covered_down_to_it() {
    let mut s = Sketch::new();
    s.ground([-20.0, -20.0], [20.0, 20.0], 0.0);
    // Its faces end at the ground, as a level's own do.
    let (x, y, z) = ([0.0, 12.0], [0.0, 3.0], [0.0, 4.0]);
    let at = |i: usize, j: usize, k: usize| [x[i], y[j], z[k]];
    s.quad([at(0, 0, 0), at(1, 0, 0), at(1, 0, 1), at(0, 0, 1)], STONE);
    s.quad([at(1, 1, 0), at(0, 1, 0), at(0, 1, 1), at(1, 1, 1)], STONE);
    s.quad([at(0, 1, 0), at(0, 0, 0), at(0, 0, 1), at(0, 1, 1)], STONE);
    s.quad([at(1, 0, 0), at(1, 1, 0), at(1, 1, 1), at(1, 0, 1)], STONE);
    s.quad([at(0, 0, 1), at(1, 0, 1), at(1, 1, 1), at(0, 1, 1)], STONE);
    let half = Recipe {
        capped: true,
        ..recipe(vec![prism([-1.0, 5.0], [-1.0, 6.0])])
    };
    let (_, _, out) = settled(s, &half);
    let (faces, size) = caps(&out);
    assert!((size - 12.0).abs() < 0.05, "{size}");
    assert!(faces.iter().all(|f| f.face.material != GROUND));
    assert!(out.closed.left.is_empty() && out.joints.is_empty());
}

#[test]
fn a_cut_round_a_corner_closes_on_both_sides_of_it() {
    let mut s = Sketch::new();
    s.cuboid([0.0, 0.0, 5.0], [12.0, 9.0, 9.0], STONE);
    let quarter = Recipe {
        capped: true,
        ..recipe(vec![prism([-1.0, 5.0], [-1.0, 4.0])])
    };
    let (_, _, out) = settled(s, &quarter);
    let (_, size) = caps(&out);
    assert!((size - 36.0).abs() < 0.1, "4 by 4 and 5 by 4: {size}");
    assert!(out.closed.left.is_empty(), "{:?}", out.closed.left);
}

#[test]
fn the_recipe_says_which_opening_and_what_closes_it() {
    let mut s = Sketch::new();
    s.cuboid([0.0, 0.0, 5.0], [12.0, 4.0, 9.0], STONE);
    // A small flat side of another stone, elsewhere.
    s.quad(
        [
            [40.0, 0.0, 5.0],
            [41.5, 0.0, 5.0],
            [41.5, 0.0, 6.0],
            [40.0, 0.0, 6.0],
        ],
        TILE,
    );
    let mut middle = recipe(vec![prism([3.0, 7.0], [-1.0, 6.0])]);
    middle.close = vec![Close {
        at: [7.0, 2.0, 7.0],
        with: Some([40.5, 0.0, 5.5]),
    }];
    let (_, _, out) = settled(s, &middle);
    let (faces, size) = caps(&out);
    assert!((size - 16.0).abs() < 0.05, "laid again and again: {size}");
    for f in &faces {
        assert_eq!(f.face.material, TILE);
        assert!(
            f.face
                .corners
                .iter()
                .all(|c| (c.position[0] - 7.0).abs() < 1e-3)
        );
        for c in &f.face.corners {
            // The texture is no larger or smaller than it was.
            assert!(c.uv[0] >= 39.99 && c.uv[0] <= 41.51, "{c:?}");
        }
    }
    // The other end is as it was: somewhere to join.
    assert_eq!(out.joints.len(), 1);
    assert!((out.joints[0].at[0] - 3.0).abs() < 0.01);
}

#[test]
fn an_outline_with_nothing_solid_round_it_is_not_covered() {
    let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
    let round = |turn: bool| -> Vec<Line> {
        (0..4)
            .map(|i| (i, (i + 1) % 4))
            .map(|(a, b)| Line {
                ends: if turn { [b, a] } else { [a, b] },
                edge: Some(a as u32),
            })
            .collect()
    };
    let all = [0, 1, 2, 3];
    let slabs = fill(&square, &round(false), &all).unwrap();
    assert_eq!(slabs.len(), 1);
    assert!((slabs[0].area() - 4.0).abs() < 1e-5);
    assert_eq!(fill(&square, &round(true), &all), None);
}

/// The open edges round a rectangle of the plane x = 0, `low` to `high` in y
/// and z, with something solid in it, or round it for a corridor. `but` one.
fn ring(low: [f32; 2], high: [f32; 2], corridor: bool, but: Option<usize>) -> Vec<OpenEdge> {
    let ([y, z], [v, w]) = (low, high);
    let p = [[0.0, y, z], [0.0, v, z], [0.0, v, w], [0.0, y, w]];
    let out = [
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, -1.0, 0.0],
    ];
    let sides = (0..4).filter(|i| Some(*i) != but);
    sides
        .map(|i| OpenEdge {
            face: 0,
            ends: [p[i], p[(i + 1) % 4]],
            uv: [[0.0; 2]; 2],
            normal: scale(out[i], if corridor { -1.0 } else { 1.0 }),
            facing: [1.0, 0.0, 0.0],
            across: Across::Cut(NOWHERE),
            door: None,
        })
        .collect()
}

fn section(edges: &[OpenEdge]) -> Section {
    let on: Vec<u32> = (0..edges.len() as u32).collect();
    let plane = Plane::new([1.0, 0.0, 0.0], 0.0);
    Section::new(plane, &on, edges, &[], &Foot::default())
}

fn solid(section: &Section) -> f32 {
    section.slabs.iter().map(|(s, _)| s.area()).sum()
}

#[test]
fn an_outline_that_does_not_close_leaves_the_others_as_they_are() {
    let mut edges = ring([0.0, 0.0], [4.0, 4.0], false, None);
    // Beside it, open at one side that is too long to close.
    edges.extend(ring([9.0, 0.0], [11.0, 9.0], false, Some(3)));
    let found = section(&edges);
    assert!((solid(&found) - 16.0).abs() < 1e-3);
    let open: Vec<u32> = found.open.iter().map(|(e, _)| *e).collect();
    assert_eq!(open, [4, 5, 6]);
    assert!(matches!(found.open[0].1, Unclosed::Ends(far) if (far - 9.0).abs() < 1e-3));
}

#[test]
fn an_outline_that_ends_on_the_side_of_the_cut_is_closed_along_it() {
    let mut edges = ring([0.0, 0.0], [4.0, 4.0], false, None);
    edges.extend(ring([9.0, 0.0], [11.0, 2.0], false, Some(3)));
    let found = section(&edges);
    assert!((solid(&found) - 20.0).abs() < 1e-3);
    assert!(found.open.is_empty(), "{:?}", found.open);

    // One of the ends is too far off, and the other is closed all the same.
    edges.extend(ring([20.0, 0.0], [22.0, 9.0], false, Some(3)));
    let found = section(&edges);
    assert!((solid(&found) - 20.0).abs() < 1e-3);
    let open: Vec<u32> = found.open.iter().map(|(e, _)| *e).collect();
    assert_eq!(open, [7, 8, 9]);
}

#[test]
fn an_outline_is_not_closed_across_another() {
    let mut edges = ring([9.0, 0.0], [11.0, 2.0], false, Some(3));
    // It stands where the first one is open.
    edges.extend(ring([8.5, 0.5], [9.5, 1.5], false, None));
    let found = section(&edges);
    assert!((solid(&found) - 1.0).abs() < 1e-3, "{}", solid(&found));
    let open: Vec<u32> = found.open.iter().map(|(e, _)| *e).collect();
    assert_eq!(open, [0, 1, 2]);
}

#[test]
fn what_is_round_a_corridor_that_does_not_close_is_not_covered() {
    let wall = |hole: Vec<OpenEdge>| {
        let mut edges = ring([0.0, 0.0], [12.0, 12.0], false, None);
        edges.extend(hole);
        section(&edges)
    };
    let corridor = wall(ring([1.0, 1.0], [7.0, 3.0], true, Some(0)));
    assert_eq!((solid(&corridor), corridor.open.len()), (0.0, 7));
    // Too low to go through: a strip of trim in the wall.
    let trim = wall(ring([1.0, 1.0], [7.0, 1.2], true, Some(0)));
    assert!((solid(&trim) - 144.0).abs() < 1e-3);
    assert_eq!(trim.open.len(), 3);
    // One that a short line closes stays the way through it is.
    let narrow = wall(ring([1.0, 1.0], [3.0, 3.0], true, Some(0)));
    assert!((solid(&narrow) - 140.0).abs() < 1e-3);
    assert!(narrow.open.is_empty(), "{:?}", narrow.open);
}

#[test]
fn a_hole_in_one_plane_faces_out() {
    // The top of a box, which its four walls leave open.
    let p = [
        [0.0, 0.0, 3.0],
        [2.0, 0.0, 3.0],
        [2.0, 2.0, 3.0],
        [0.0, 2.0, 3.0],
    ];
    let out = [
        [0.0, -1.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
    ];
    let edge = |i: usize, normal: Vec3, facing: Vec3| OpenEdge {
        face: 0,
        ends: [p[(i + 1) % 4], p[i]],
        uv: [[0.0; 2]; 2],
        normal,
        facing,
        across: Across::Open,
        door: None,
    };
    let area_of = |edges: &[OpenEdge]| {
        let on: Vec<u32> = (0..edges.len() as u32).collect();
        let plane = flat(&edges.iter().collect::<Vec<_>>()).unwrap();
        let found = Section::new(plane, &on, edges, &[], &Foot::default());
        (plane.n, solid(&found))
    };
    let top: Vec<OpenEdge> = (0..4).map(|i| edge(i, out[i], [0.0, 0.0, 1.0])).collect();
    let (n, size) = area_of(&top);
    assert!(
        n == [0.0, 0.0, 1.0] && (size - 4.0).abs() < 1e-3,
        "{n:?} {size}"
    );
    // A hole in a roof: the faces round it lie in its plane.
    let up = [0.0, 0.0, 1.0];
    let within = |i: usize| edge(i, up, scale(out[i], -1.0));
    let (n, size) = area_of(&(0..4).map(within).collect::<Vec<_>>());
    assert!(n == up && (size - 4.0).abs() < 1e-3, "{n:?} {size}");
    // One corner off it.
    let mut bent = top;
    bent[0].ends[0][2] += 0.4;
    bent[1].ends[1][2] += 0.4;
    assert!(flat(&bent.iter().collect::<Vec<_>>()).is_none());
}
