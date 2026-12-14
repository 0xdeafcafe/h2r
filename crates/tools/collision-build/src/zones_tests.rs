//! Clusters from portals on hand-made rooms seen from inside: one-sided
//! faces wound towards the room, rooms in a row along x joined by
//! doorways through walls half a unit thick.

use crate::{Options, Polygon, Zoned, build_with, build_zoned, verify};

/// Room `i` spans x in `[4.5 i, 4.5 i + 4]`, y in `[0, 4]`, z in `[0, 3]`.
const ROOM: f32 = 4.0;
const WALL: f32 = 0.5;
/// The doorway: y in `[1.5, 2.5]`, z in `[0, 2]`.
const DOOR_Y: [f32; 2] = [1.5, 2.5];
const DOOR_TOP: f32 = 2.0;

/// An axis-aligned rectangle on `axis = at`, spanning `lo..hi` on the
/// other two axes (`lo[axis]` and `hi[axis]` are ignored), facing `+axis`
/// when `up`, else `-axis`.
fn face(axis: usize, at: f32, up: bool, lo: [f32; 3], hi: [f32; 3]) -> Polygon {
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let corner = |a: f32, b: f32| {
        let mut p = [0.0; 3];
        p[axis] = at;
        p[u] = a;
        p[v] = b;
        p
    };
    // Counter-clockwise in (u, v) is counter-clockwise about +axis.
    let mut points = vec![
        corner(lo[u], lo[v]),
        corner(hi[u], lo[v]),
        corner(hi[u], hi[v]),
        corner(lo[u], hi[v]),
    ];
    if !up {
        points.reverse();
    }
    Polygon::new(points, 0)
}

fn room_x(i: usize) -> [f32; 2] {
    let x0 = i as f32 * (ROOM + WALL);
    [x0, x0 + ROOM]
}

/// A wall on `x = at` facing `+x` when `up`, with the doorway cut out.
fn door_wall(at: f32, up: bool) -> Vec<Polygon> {
    vec![
        face(0, at, up, [0.0, 0.0, 0.0], [0.0, DOOR_Y[0], 3.0]),
        face(0, at, up, [0.0, DOOR_Y[1], 0.0], [0.0, ROOM, 3.0]),
        face(0, at, up, [0.0, DOOR_Y[0], DOOR_TOP], [0.0, DOOR_Y[1], 3.0]),
    ]
}

/// `n` rooms in a row, each joined to the next by a doorway.
fn rooms(n: usize) -> Vec<Polygon> {
    let mut out = Vec::new();
    for i in 0..n {
        let [x0, x1] = room_x(i);
        out.push(face(2, 0.0, true, [x0, 0.0, 0.0], [x1, ROOM, 0.0]));
        out.push(face(2, 3.0, false, [x0, 0.0, 0.0], [x1, ROOM, 0.0]));
        out.push(face(1, 0.0, true, [x0, 0.0, 0.0], [x1, 0.0, 3.0]));
        out.push(face(1, ROOM, false, [x0, 0.0, 0.0], [x1, 0.0, 3.0]));
        if i > 0 {
            out.extend(door_wall(x0, true));
        } else {
            out.push(face(0, x0, true, [0.0, 0.0, 0.0], [0.0, ROOM, 3.0]));
        }
        if i + 1 < n {
            out.extend(door_wall(x1, false));
            // The doorway's tunnel through the wall.
            let t = [x1, x1 + WALL];
            out.push(face(2, 0.0, true, [t[0], DOOR_Y[0], 0.0], [t[1], DOOR_Y[1], 0.0]));
            out.push(face(2, DOOR_TOP, false, [t[0], DOOR_Y[0], 0.0], [t[1], DOOR_Y[1], 0.0]));
            out.push(face(1, DOOR_Y[0], true, [t[0], 0.0, 0.0], [t[1], 0.0, DOOR_TOP]));
            out.push(face(1, DOOR_Y[1], false, [t[0], 0.0, 0.0], [t[1], 0.0, DOOR_TOP]));
        } else {
            out.push(face(0, x1, false, [0.0, 0.0, 0.0], [0.0, ROOM, 3.0]));
        }
    }
    out
}

/// The x of the middle of the doorway after room `i`.
fn door_x(i: usize) -> f32 {
    room_x(i)[1] + WALL / 2.0
}

/// A portal quad filling the doorway after room `i`, `y_hi` its top y.
fn door_portal(i: usize, y_hi: f32) -> Vec<[f32; 3]> {
    face(0, door_x(i), true, [0.0, DOOR_Y[0], 0.0], [0.0, y_hi, DOOR_TOP]).points
}

/// A point in the middle of room `i`.
fn centre(i: usize) -> [f32; 3] {
    let [x0, x1] = room_x(i);
    [(x0 + x1) / 2.0, ROOM / 2.0, 1.5]
}

/// Compiles, checks the BSP, and checks the surfaces against `build_with`.
fn zone(polys: &[Polygon], portals: &[Vec<[f32; 3]>]) -> Zoned {
    let opts = Options::default();
    let z = build_zoned(polys, portals, &opts).expect("compiles");
    let problems = verify::check(&z.compiled.bsp, 1);
    assert!(problems.is_empty(), "{problems:#?}");
    let plain = build_with(polys, &opts).expect("compiles");
    assert_eq!(z.compiled.bsp.surfaces.len(), plain.bsp.surfaces.len());
    assert_eq!(z.compiled.bsp.surfaces, plain.bsp.surfaces);
    assert_eq!(z.compiled.bsp.edges, plain.bsp.edges);
    assert_eq!(z.compiled.bsp.vertices, plain.bsp.vertices);
    assert_eq!(z.compiled.surface_source, plain.surface_source);
    assert_eq!(z.leaf_cluster.len(), z.compiled.bsp.leaves.len());
    assert!(z.leaf_cluster.iter().all(|&c| usize::from(c) < z.clusters));
    z
}

/// The cluster at `p`, which must be open.
fn at(z: &Zoned, p: [f32; 3]) -> u16 {
    z.cluster_at(p).unwrap_or_else(|| panic!("{p:?} is in solid"))
}

/// `portal`'s sides are the clusters of `behind` and `ahead`, whichever
/// way its plane faces.
fn joins(z: &Zoned, portal: usize, a: [f32; 3], b: [f32; 3]) {
    let zp = &z.portals[portal];
    let [nx, ny, nz, d] = z.compiled.bsp.planes[zp.plane as usize].0;
    let side = |p: [f32; 3]| nx * p[0] + ny * p[1] + nz * p[2] - d >= 0.0;
    assert_ne!(side(a), side(b), "the points are on one side of the portal's plane");
    let (behind, ahead) = if side(a) { (b, a) } else { (a, b) };
    assert_eq!(zp.clusters, [at(z, behind), at(z, ahead)]);
}

#[test]
fn no_portals_is_build_with_in_cluster_0() {
    let polys = rooms(2);
    let z = zone(&polys, &[]);
    assert_eq!(z.compiled, build_with(&polys, &Options::default()).unwrap());
    assert_eq!(z.clusters, 1);
    assert!(z.leaf_cluster.iter().all(|&c| c == 0));
    assert!(z.portals.is_empty() && z.idle.is_empty());
}

#[test]
fn doorway_with_a_portal_is_two_clusters() {
    let polys = rooms(2);
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1])]);
    assert_eq!(z.clusters, 2);
    assert_eq!(z.portals.len(), 1);
    assert!(z.idle.is_empty());
    assert_eq!(z.portals[0].source, 0);
    assert_eq!(z.portals[0].points, door_portal(0, DOOR_Y[1]));
    let (a, b) = (at(&z, centre(0)), at(&z, centre(1)));
    assert_ne!(a, b);
    joins(&z, 0, centre(0), centre(1));
    // Either side of the portal, in the doorway, is in its own room.
    let x = door_x(0);
    assert_eq!(at(&z, [x - 0.1, 2.0, 1.0]), a);
    assert_eq!(at(&z, [x + 0.1, 2.0, 1.0]), b);
}

#[test]
fn doorway_without_a_portal_is_one_cluster() {
    let polys = rooms(2);
    // A portal with no area splits nothing, so the links are found and
    // every room is one cluster.
    let flat = vec![[1.0, 1.0, 1.0], [2.0, 1.0, 1.0], [3.0, 1.0, 1.0]];
    let z = zone(&polys, &[flat]);
    assert_eq!(z.clusters, 1);
    assert_eq!(at(&z, centre(0)), at(&z, centre(1)));
    assert!(z.portals.is_empty());
    assert_eq!(z.idle, vec![0]);
}

#[test]
fn three_rooms_in_a_row_are_three_clusters() {
    let polys = rooms(3);
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1]), door_portal(1, DOOR_Y[1])]);
    assert_eq!(z.clusters, 3);
    assert_eq!(z.portals.len(), 2);
    assert!(z.idle.is_empty());
    let c: Vec<u16> = (0..3).map(|i| at(&z, centre(i))).collect();
    assert!(c[0] != c[1] && c[1] != c[2] && c[0] != c[2]);
    assert_eq!(z.portals[0].source, 0);
    assert_eq!(z.portals[1].source, 1);
    joins(&z, 0, centre(0), centre(1));
    joins(&z, 1, centre(1), centre(2));
}

#[test]
fn a_portal_in_the_middle_of_a_room_is_idle() {
    let polys = rooms(2);
    let floating = face(0, 2.0, true, [0.0, 1.0, 0.5], [0.0, 3.0, 2.5]).points;
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1]), floating]);
    assert_eq!(z.clusters, 2);
    assert_eq!(z.portals.len(), 1);
    assert_eq!(z.portals[0].source, 0);
    assert_eq!(z.idle, vec![1]);
    // Both sides of the floating portal are one room.
    assert_eq!(at(&z, [1.0, 2.0, 1.5]), at(&z, [3.0, 2.0, 1.5]));
}

#[test]
fn a_portal_short_of_its_doorway_joins_the_rooms() {
    let polys = rooms(2);
    let z = zone(&polys, &[door_portal(0, 2.0)]);
    assert_eq!(z.clusters, 1);
    assert_eq!(at(&z, centre(0)), at(&z, centre(1)));
    assert!(z.portals.is_empty());
    assert_eq!(z.idle, vec![0]);
}

#[test]
fn areas_split_a_floor_at_the_portal_and_drop_solid() {
    let polys = rooms(2);
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1])]);
    let (a, b) = (at(&z, centre(0)), at(&z, centre(1)));
    // On the floor through the doorway, x from 1 to 7, facing up.
    let strip = face(2, 0.0, true, [1.0, DOOR_Y[0], 0.0], [7.0, DOOR_Y[1], 0.0]).points;
    let got = z.areas(&strip, [0.0, 0.0, 1.0]);
    let w = f64::from(DOOR_Y[1] - DOOR_Y[0]);
    let x = f64::from(door_x(0));
    let mut want = vec![(a, (x - 1.0) * w), (b, (7.0 - x) * w)];
    want.sort_by_key(|(c, _)| *c);
    assert_eq!(got.len(), 2, "{got:?}");
    for ((gc, ga), (wc, wa)) in got.iter().zip(&want) {
        assert_eq!(gc, wc);
        assert!((ga - wa).abs() < 1e-3, "{got:?}");
    }
    // The same strip facing down goes to the solid under the floor.
    assert!(z.areas(&strip, [0.0, 0.0, -1.0]).is_empty());
    // Across the wall beside the doorway, the part in the wall is dropped.
    let side = face(2, 1.0, true, [1.0, 0.5, 0.0], [7.0, 1.0, 0.0]).points;
    let total: f64 = z.areas(&side, [0.0, 0.0, 1.0]).iter().map(|(_, a)| a).sum();
    assert!((total - 6.0 * 0.5 + f64::from(WALL) * 0.5).abs() < 1e-3, "{total}");
}

#[test]
fn a_portal_larger_than_an_open_level_still_cuts_it() {
    // A floor alone, open above; the portal reaches far past it.
    let floor = vec![face(2, 0.0, true, [0.0, 0.0, 0.0], [10.0, 10.0, 0.0])];
    let big = face(0, 5.0, true, [0.0, -100.0, -100.0], [0.0, 100.0, 100.0]).points;
    let z = build_zoned(&floor, &[big], &Options::default()).expect("compiles");
    assert_eq!(z.clusters, 2);
    assert_eq!(z.portals.len(), 1);
    assert_ne!(at(&z, [2.0, 5.0, 1.0]), at(&z, [8.0, 5.0, 1.0]));
}

/// Cluster `c`'s `behind` share of the one-sided area its leaves see.
fn behind_share(z: &Zoned, c: u16) -> f64 {
    let (f, b) = (z.facing[usize::from(c)], z.behind[usize::from(c)]);
    assert!(f + b > 0.0, "cluster {c} sees no one-sided surface");
    b / (f + b)
}

#[test]
fn rooms_see_their_walls_from_the_front() {
    let z = zone(&rooms(2), &[door_portal(0, DOOR_Y[1])]);
    assert_eq!((z.facing.len(), z.behind.len()), (z.clusters, z.clusters));
    for i in 0..2 {
        let c = at(&z, centre(i));
        assert!(behind_share(&z, c) < 0.01, "room {i}: {} {}", z.facing[usize::from(c)], z.behind[usize::from(c)]);
    }
}

#[test]
fn no_portals_measure_nothing() {
    let z = zone(&rooms(2), &[]);
    assert!(z.facing.is_empty() && z.behind.is_empty());
}

#[test]
fn under_the_floor_inside_a_box_is_seen_from_behind() {
    // A closed two-sided box through room 0's one-sided floor: under the
    // floor, inside the box, is open and sees only the floor's back.
    let mut polys = rooms(2);
    let (lo, hi) = ([0.5f32, 0.5, -0.5], [1.5f32, 1.5, 1.0]);
    for a in 0..3 {
        polys.push(face(a, lo[a], true, lo, hi).two_sided());
        polys.push(face(a, hi[a], false, lo, hi).two_sided());
    }
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1])]);
    let pocket = at(&z, [1.0, 1.0, -0.25]);
    assert!(behind_share(&z, pocket) > 0.9, "{} {}", z.facing[usize::from(pocket)], z.behind[usize::from(pocket)]);
    for i in 0..2 {
        let c = at(&z, centre(i));
        assert_ne!(c, pocket);
        assert!(behind_share(&z, c) < 0.01, "room {i}");
    }
}

#[test]
fn links_match_the_reference_on_rooms_and_a_level_of_boxes() {
    use crate::fixtures::{box_portals, boxes};
    use crate::zones::assert_links_match_reference;
    assert_links_match_reference(&rooms(2), &[door_portal(0, DOOR_Y[1])]);
    assert_links_match_reference(&rooms(3), &[door_portal(0, DOOR_Y[1]), door_portal(1, 2.0)]);
    let mut pocket = rooms(2);
    let (lo, hi) = ([0.5f32, 0.5, -0.5], [1.5f32, 1.5, 1.0]);
    for a in 0..3 {
        pocket.push(face(a, lo[a], true, lo, hi).two_sided());
        pocket.push(face(a, hi[a], false, lo, hi).two_sided());
    }
    assert_links_match_reference(&pocket, &[door_portal(0, DOOR_Y[1])]);
    let level = boxes(0x200e_5eed, 120);
    let portals = box_portals(120);
    assert_links_match_reference(&level, &portals);
    let z = build_zoned(&level, &portals, &Options::default()).expect("compiles");
    assert!(verify::check(&z.compiled.bsp, 1).is_empty());
}
