//! Clusters from portals on hand-made rooms seen from inside: one-sided
//! faces wound towards the room, rooms in a row along x joined by
//! doorways through walls half a unit thick.

use crate::zones::{Idle, Leak};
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
fn leaf_areas_sum_to_the_cluster_areas() {
    let polys = rooms(2);
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1])]);
    for (strip, n) in [
        (face(2, 0.0, true, [1.0, DOOR_Y[0], 0.0], [7.0, DOOR_Y[1], 0.0]).points, [0.0, 0.0, 1.0]),
        (face(2, 1.0, true, [1.0, 0.5, 0.0], [7.0, 1.0, 0.0]).points, [0.0, 0.0, 1.0]),
        (face(2, 0.0, true, [1.0, DOOR_Y[0], 0.0], [7.0, DOOR_Y[1], 0.0]).points, [0.0, 0.0, -1.0]),
    ] {
        let leaves = z.leaf_areas(&strip, n);
        assert!(leaves.windows(2).all(|w| w[0].0 < w[1].0), "{leaves:?}");
        assert!(leaves.iter().all(|(l, a)| *l < z.leaf_cluster.len() && *a > 0.0), "{leaves:?}");
        let mut by_cluster: std::collections::BTreeMap<u16, f64> = std::collections::BTreeMap::new();
        for (l, a) in &leaves {
            *by_cluster.entry(z.leaf_cluster[*l]).or_insert(0.0) += a;
        }
        let want = z.areas(&strip, n);
        assert_eq!(by_cluster.len(), want.len(), "{leaves:?} {want:?}");
        for ((gc, ga), (wc, wa)) in by_cluster.iter().zip(&want) {
            assert_eq!(gc, wc);
            assert!((ga - wa).abs() < 1e-9, "{leaves:?} {want:?}");
        }
    }
}

#[test]
fn every_portal_link_names_a_plane_and_the_welded_polygon_is_kept() {
    let polys = rooms(2);
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1])]);
    assert_eq!(z.portal_points, vec![door_portal(0, DOOR_Y[1])]);
    assert!(!z.portal_links.is_empty());
    for p in &z.portal_links {
        let [x, y, w, d] = z.compiled.bsp.planes[p.plane as usize].0;
        // The doorway's portal lies on x = door_x(0).
        assert!((x.abs() - 1.0).abs() < 1e-5 && y.abs() < 1e-5 && w.abs() < 1e-5, "{p:?}");
        assert!((d * x - door_x(0)).abs() < 1e-4, "{p:?}");
    }
    assert!(zone(&polys, &[]).portal_points.is_empty());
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

/// Two rooms like `rooms(2)`, the wall between them cut by each doorway
/// in `holes` (y span, top z), sorted by y and apart.
fn rooms_with_holes(holes: &[([f32; 2], f32)]) -> Vec<Polygon> {
    let wall = |at: f32, up: bool, out: &mut Vec<Polygon>| {
        let mut y = 0.0;
        for &([y0, y1], top) in holes {
            out.push(face(0, at, up, [0.0, y, 0.0], [0.0, y0, 3.0]));
            out.push(face(0, at, up, [0.0, y0, top], [0.0, y1, 3.0]));
            y = y1;
        }
        out.push(face(0, at, up, [0.0, y, 0.0], [0.0, ROOM, 3.0]));
    };
    let mut out = Vec::new();
    for i in 0..2 {
        let [x0, x1] = room_x(i);
        out.push(face(2, 0.0, true, [x0, 0.0, 0.0], [x1, ROOM, 0.0]));
        out.push(face(2, 3.0, false, [x0, 0.0, 0.0], [x1, ROOM, 0.0]));
        out.push(face(1, 0.0, true, [x0, 0.0, 0.0], [x1, 0.0, 3.0]));
        out.push(face(1, ROOM, false, [x0, 0.0, 0.0], [x1, 0.0, 3.0]));
        if i == 0 {
            out.push(face(0, x0, true, [0.0, 0.0, 0.0], [0.0, ROOM, 3.0]));
            wall(x1, false, &mut out);
            let t = [x1, x1 + WALL];
            for &([y0, y1], top) in holes {
                out.push(face(2, 0.0, true, [t[0], y0, 0.0], [t[1], y1, 0.0]));
                out.push(face(2, top, false, [t[0], y0, 0.0], [t[1], y1, 0.0]));
                out.push(face(1, y0, true, [t[0], 0.0, 0.0], [t[1], 0.0, top]));
                out.push(face(1, y1, false, [t[0], 0.0, 0.0], [t[1], 0.0, top]));
            }
        } else {
            wall(x0, true, &mut out);
            out.push(face(0, x1, false, [0.0, 0.0, 0.0], [0.0, ROOM, 3.0]));
        }
    }
    out
}

/// `source`'s leak, which it must have.
fn leak(z: &Zoned, source: usize) -> Leak {
    match z.idle_why(source) {
        Some(Idle::Leak(l)) => l,
        other => panic!("portal {source}: {other:?}"),
    }
}

/// Whether `p` is in the box `lo..hi` grown by `slack`.
fn within(p: [f32; 3], lo: [f32; 3], hi: [f32; 3], slack: f32) -> bool {
    (0..3).all(|a| p[a] >= lo[a] - slack && p[a] <= hi[a] + slack)
}

#[test]
fn a_portal_that_closes_its_doorway_is_not_idle() {
    let z = zone(&rooms(2), &[door_portal(0, DOOR_Y[1])]);
    assert_eq!(z.idle_why(0), None);
    assert!(z.idle_whys().is_empty());
    assert!(!z.open_links.is_empty());
    assert!(z.portal_links.iter().all(|p| p.source == 0));
    // Each portal link's centre is on the portal, in the doorway.
    let x = door_x(0);
    for p in &z.portal_links {
        assert!(within(p.centre, [x, DOOR_Y[0], 0.0], [x, DOOR_Y[1], DOOR_TOP], 1e-3), "{p:?}");
    }
}

#[test]
fn a_portal_short_of_one_side_leaks_through_the_gap() {
    // The portal stops 0.3 short of the doorway's far side in y.
    let top = DOOR_Y[1] - 0.3;
    let z = zone(&rooms(2), &[door_portal(0, top)]);
    assert_eq!(z.idle, vec![0]);
    let l = leak(&z, 0);
    assert!((1..=3).contains(&l.links), "{l:?}");
    assert_eq!(l.path.len(), l.links + 2);
    assert_eq!(l.path.first(), l.path.last());
    // Area over perimeter of the 0.3 by 2 gap is about half its width.
    let gap = DOOR_Y[1] - top;
    assert!(l.narrowest > 0.3 * gap && l.narrowest < 0.6 * gap, "{l:?}");
    assert!(within(l.at, [room_x(0)[1], top, 0.0], [room_x(1)[0], DOOR_Y[1], DOOR_TOP], 1e-3), "{l:?}");
    // The gap is the only way round, so it is the widest one too.
    assert!(l.widest > 0.3 * gap && l.widest < 0.6 * gap, "{l:?}");
    assert!(within(l.widest_at, [room_x(0)[1], top, 0.0], [room_x(1)[0], DOOR_Y[1], DOOR_TOP], 1e-3), "{l:?}");
    assert_eq!(z.idle_whys(), vec![(0, Idle::Leak(l))]);
}

#[test]
fn a_portal_inside_a_wall_lies_in_solid() {
    // Beside the doorway, between the two faces of the wall.
    let buried = face(0, door_x(0), true, [0.0, 0.3, 0.5], [0.0, 1.2, 1.5]).points;
    let z = zone(&rooms(2), &[door_portal(0, DOOR_Y[1]), buried]);
    assert_eq!(z.idle, vec![1]);
    assert_eq!(z.idle_why(0), None);
    assert_eq!(z.idle_why(1), Some(Idle::Solid));
    assert!(z.portal_links.iter().all(|p| p.source == 0));
}

#[test]
fn rooms_joined_by_a_second_doorway_leak_round_through_it() {
    // Doorway A is closed by a portal; doorway B, small and unportalled,
    // joins the rooms, and is the narrowest place on the way round.
    let b = ([3.2, 3.4], 0.3);
    let polys = rooms_with_holes(&[(DOOR_Y, DOOR_TOP), b]);
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1])]);
    assert_eq!(z.clusters, 1);
    assert_eq!(z.idle, vec![0]);
    let l = leak(&z, 0);
    assert!(l.links >= 2, "{l:?}");
    assert!(within(l.at, [room_x(0)[1], b.0[0], 0.0], [room_x(1)[0], b.0[1], b.1], 1e-3), "{l:?}");}

#[test]
fn the_widest_way_round_is_through_the_larger_of_two_holes() {
    // Doorway A is closed by a portal. Two unportalled holes join the
    // rooms: C, 0.8 by 1.0, and B, 0.2 by 0.3. Leaving out gaps as wide
    // as B still leaves C, so C's width is what closes the portal.
    let c = ([0.2, 1.0], 1.0);
    let b = ([3.2, 3.4], 0.3);
    let polys = rooms_with_holes(&[c, (DOOR_Y, DOOR_TOP), b]);
    let z = zone(&polys, &[door_portal(0, DOOR_Y[1])]);
    assert_eq!(z.idle, vec![0]);
    let l = leak(&z, 0);
    assert!(l.widest >= l.narrowest, "{l:?}");
    // Area over perimeter: 0.8 / 3.6 for C, 0.06 / 1.0 for B.
    assert!(l.widest > 0.15 && l.widest < 0.3, "{l:?}");
    assert!(within(l.widest_at, [room_x(0)[1], c.0[0], 0.0], [room_x(1)[0], c.0[1], c.1], 1e-3), "{l:?}");
}

#[test]
fn leaks_depend_only_on_the_input() {
    let polys = rooms_with_holes(&[(DOOR_Y, DOOR_TOP), ([3.2, 3.4], 0.3)]);
    let portals = [door_portal(0, DOOR_Y[1])];
    let a = zone(&polys, &portals);
    let b = zone(&polys, &portals);
    assert_eq!(a.open_links, b.open_links);
    assert_eq!(a.portal_links, b.portal_links);
    assert_eq!(a.idle_whys(), b.idle_whys());
    assert_eq!(a.idle_whys().len(), a.idle.len());
}
