use super::*;
use pathfind::generate::{Options, generate};
use pathfind::geom::{V3 as GV3, newell};
use tags::collision::{Bsp, Edge as CEdge, Plane, Surface, Vertex};

// The same builder as pathfind's generator tests.
/// A collision BSP from polygons, with edges shared the way the engine's
/// ring rule expects: an edge's left surface walks it start -> end.
fn bsp_from(points: &[GV3], polys: &[&[u16]]) -> Bsp {
    let mut bsp = Bsp {
        vertices: points
            .iter()
            .map(|&p| Vertex { point: p, edge: 0 })
            .collect(),
        ..Bsp::default()
    };
    let mut ring_edges: Vec<Vec<usize>> = Vec::new();
    for (s, poly) in polys.iter().enumerate() {
        let pts: Vec<GV3> = poly.iter().map(|&i| points[usize::from(i)]).collect();
        let n = newell(&pts);
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let n = [n[0] / len, n[1] / len, n[2] / len];
        let d = n[0] * pts[0][0] + n[1] * pts[0][1] + n[2] * pts[0][2];
        bsp.planes.push(Plane([n[0], n[1], n[2], d]));
        let mut mine = Vec::new();
        for k in 0..poly.len() {
            let (u, v) = (poly[k], poly[(k + 1) % poly.len()]);
            let e = match bsp
                .edges
                .iter()
                .position(|e| e.start_vertex == v && e.end_vertex == u)
            {
                Some(e) => {
                    bsp.edges[e].right_surface = s as u16;
                    e
                }
                None => {
                    bsp.edges.push(CEdge {
                        start_vertex: u,
                        end_vertex: v,
                        forward_edge: 0,
                        reverse_edge: 0,
                        left_surface: s as u16,
                        right_surface: u16::MAX,
                    });
                    bsp.edges.len() - 1
                }
            };
            mine.push(e);
        }
        bsp.surfaces.push(Surface {
            plane: s as u16,
            first_edge: mine[0] as u16,
            flags: 0,
            breakable_surface: 0xff,
            material: 0,
        });
        ring_edges.push(mine);
    }
    for (s, ring) in ring_edges.iter().enumerate() {
        for k in 0..ring.len() {
            let (e, next) = (ring[k], ring[(k + 1) % ring.len()] as u16);
            if usize::from(bsp.edges[e].left_surface) == s {
                bsp.edges[e].forward_edge = next;
            } else {
                bsp.edges[e].reverse_edge = next;
            }
        }
    }
    for e in 0..bsp.edges.len() {
        if bsp.edges[e].right_surface == u16::MAX {
            bsp.edges[e].reverse_edge = e as u16;
        }
    }
    bsp
}

/// Axis-aligned floor quads `(x0, y0, x1, y1, z)`, counter-clockwise from
/// above, sharing vertices where they meet.
fn floors(quads: &[(f32, f32, f32, f32, f32)]) -> NavMesh {
    let bsp = floors_bsp(quads);
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    NavMesh::from_pathfinding(&pf, &Build::default())
}

/// [`floors`]' collision.
fn floors_bsp(quads: &[(f32, f32, f32, f32, f32)]) -> Bsp {
    let mut points: Vec<GV3> = Vec::new();
    let idx = |p: GV3, points: &mut Vec<GV3>| -> u16 {
        match points.iter().position(|q| q == &p) {
            Some(i) => i as u16,
            None => {
                points.push(p);
                (points.len() - 1) as u16
            }
        }
    };
    let mut polys: Vec<Vec<u16>> = Vec::new();
    for &(x0, y0, x1, y1, z) in quads {
        let ring = [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
        polys.push(ring.iter().map(|&p| idx(p, &mut points)).collect());
    }
    let refs: Vec<&[u16]> = polys.iter().map(|p| p.as_slice()).collect();
    bsp_from(&points, &refs)
}

fn kinds(m: &NavMesh, from: u32, to: u32) -> Vec<Kind> {
    m.out(from).filter(|e| e.to == to).map(|e| e.kind).collect()
}

#[test]
fn floors_sharing_an_edge_are_walked_both_ways() {
    let m = floors(&[(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 4.0, 2.0, 0.0)]);
    assert_eq!(m.polys.len(), 2);
    assert_eq!(kinds(&m, 0, 1), vec![Kind::Walk]);
    assert_eq!(kinds(&m, 1, 0), vec![Kind::Walk]);
    let p = m.path([0.5, 1.0, 0.0], [3.5, 1.0, 0.0]).unwrap();
    assert_eq!(
        p,
        vec![Waypoint {
            at: [3.5, 1.0, 0.0],
            kind: Kind::Walk
        }],
        "straight across"
    );
}

/// An upright quad on the plane `x`, from `y0` to `y1`, `z0` to `z1`.
fn upright_ring(x: f32, y0: f32, y1: f32, z0: f32, z1: f32) -> Vec<[f32; 3]> {
    vec![[x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1]]
}

fn built_with(quads: &[(f32, f32, f32, f32, f32)], obstacles: &[Vec<[f32; 3]>]) -> crate::cache::MapData {
    let bsp = floors_bsp(quads);
    crate::cache::build_with(&bsp, obstacles, crate::vis::Threads::foreground()).unwrap()
}

#[test]
fn an_obstacle_ring_across_a_shared_edge_cuts_the_walk_and_the_sight() {
    let quads = [(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 4.0, 2.0, 0.0)];
    let eye = ([0.5, 1.0, 0.4], [3.5, 1.0, 0.4]);
    let open = built_with(&quads, &[]);
    assert_eq!(kinds(&open.nav, 0, 1), vec![Kind::Walk]);
    assert!(open.walls.clear(eye.0, eye.1));

    let wall = upright_ring(2.0, 0.0, 2.0, 0.0, 1.0);
    let walled = built_with(&quads, &[wall]);
    assert_eq!(walled.nav.polys.len(), 2);
    assert!(kinds(&walled.nav, 0, 1).is_empty(), "no Walk edge across the obstacle");
    assert!(kinds(&walled.nav, 1, 0).is_empty());
    assert!(!walled.walls.clear(eye.0, eye.1), "the obstacle blocks the line of sight");
}

#[test]
fn a_floor_under_a_low_obstacle_is_not_standing() {
    let quads = [(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 4.0, 2.0, 0.0)];
    // A roof 0.4 over the second floor only: less than a standing body.
    let roof = vec![[1.9, -1.0, 0.4], [5.0, -1.0, 0.4], [5.0, 3.0, 0.4], [1.9, 3.0, 0.4]];
    let open = built_with(&quads, &[]);
    let roofed = built_with(&quads, &[roof]);
    let under = |d: &crate::cache::MapData| {
        d.nav.polys.iter().position(|p| p.center[0] > 2.0).unwrap()
    };
    assert!(stands_on(&open.walls, &open.nav.polys[under(&open)]));
    let u = under(&roofed);
    assert!(!stands_on(&roofed.walls, &roofed.nav.polys[u]));
    assert!(roofed.nav.out(u as u32).next().is_none(), "no link leaves a floor nobody stands on");
    assert!(roofed.nav.edges.iter().all(|e| e.to as usize != u));
}

#[test]
fn nested_corridor_filters_and_smaller_meshes_reuse_search_safely() {
    let m = floors(&[
        (0., 0., 2., 2., 0.),
        (2., 0., 4., 2., 0.),
        (4., 0., 6., 2., 0.),
    ]);
    let small = floors(&[(0., 0., 2., 2., 0.)]);
    let forward = m.corridor(0, 2).unwrap();
    assert_eq!(forward.len(), 2);
    for block in [true, false] {
        let path = m.corridor_avoiding(0, 2, &|e| {
            assert_eq!(small.corridor(0, 0), Some(vec![]));
            block && e.to == 2
        });
        assert_eq!(path.as_ref(), (!block).then_some(&forward));
        assert_eq!(small.corridor(0, 0), Some(vec![]));
    }
}

#[test]
fn locate_finds_the_floor_under_a_biped() {
    let m = floors(&[(0.0, 0.0, 2.0, 2.0, 0.0), (0.0, 0.0, 2.0, 2.0, 3.0)]);
    let lower = m.locate([1.0, 1.0, 0.3], 1.0).unwrap();
    let upper = m.locate([1.0, 1.0, 3.3], 1.0).unwrap();
    assert_ne!(lower, upper);
    assert_eq!(m.polys[upper as usize].center[2], 3.0);
    assert_eq!(
        m.locate([1.0, 1.0, 2.0], 1.0),
        None,
        "in the air between floors"
    );
    assert_eq!(m.locate([9.0, 9.0, 0.0], 1.0), None);
}

#[test]
fn an_l_shaped_corridor_turns_at_the_inner_corner() {
    // (0..2, 0..2) -> (2..4, 0..2) -> (2..4, 2..4): around the corner at (2, 2).
    let m = floors(&[
        (0.0, 0.0, 2.0, 2.0, 0.0),
        (2.0, 0.0, 4.0, 2.0, 0.0),
        (2.0, 2.0, 4.0, 4.0, 0.0),
    ]);
    let p = m.path([0.5, 1.8, 0.0], [2.2, 3.5, 0.0]).unwrap();
    assert_eq!(p.last().unwrap().at, [2.2, 3.5, 0.0]);
    // It turns at the corner (2, 2), a body's width off it, not on it.
    let turns = &p[..p.len() - 1];
    assert!(!turns.is_empty(), "{p:?}");
    for w in turns {
        let d = dist_xy(w.at, [2.0, 2.0, 0.0]);
        assert!(d > CLEARANCE - 0.01 && d < 0.5, "{p:?}");
    }
}

#[test]
fn wall_corners_are_kept_clear_and_open_vertices_are_not() {
    let m = ring();
    // (2, 2) is inside the ring: every side meeting there is walked across.
    assert!(!m.is_corner([2.0, 2.0, 0.0]));
    assert!(m.is_corner([0.0, 0.0, 0.0]));
    assert!(m.is_corner([2.0, 0.0, 0.0]));
    // A portal from the outer wall to the middle is pulled in at the wall
    // end only.
    let e = m
        .edges
        .iter()
        .find(|e| e.from == 0 && e.to == 1)
        .copied()
        .unwrap();
    let (a, b) = m.portal(&e);
    let (wall, open) = if a[1] < b[1] { (a, b) } else { (b, a) };
    assert!((wall[1] - CLEARANCE).abs() < 1e-4, "{a:?} {b:?}");
    assert!((open[1] - 2.0).abs() < 1e-4, "{a:?} {b:?}");
    // Straight across the middle: nothing to go around.
    let p = m.path([0.5, 0.5, 0.0], [3.5, 3.5, 0.0]).unwrap();
    for w in &p {
        assert!((w.at[0] - w.at[1]).abs() < 1e-3, "on the diagonal: {p:?}");
    }
}

/// Two 4x4 rooms joined by a doorway one unit wide (Y 1.5 to 2.5), the
/// way the mesh builder links surfaces that do not share an edge: each
/// room's whole wall side is linked to the doorway.
fn doorway() -> NavMesh {
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Poly::new(vec![
            [x0, y0, 0.0],
            [x1, y0, 0.0],
            [x1, y1, 0.0],
            [x0, y1, 0.0],
        ])
    };
    let polys = vec![
        quad(0.0, 0.0, 4.0, 4.0),
        quad(4.0, 1.5, 5.0, 2.5),
        quad(5.0, 0.0, 9.0, 4.0),
    ];
    let e = |from, to, a: V3, b: V3| Edge {
        from,
        to,
        a,
        b,
        kind: Kind::Walk,
    };
    let edges = vec![
        e(0, 1, [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]),
        e(1, 0, [4.0, 1.5, 0.0], [4.0, 2.5, 0.0]),
        e(1, 2, [5.0, 1.5, 0.0], [5.0, 2.5, 0.0]),
        e(2, 1, [5.0, 0.0, 0.0], [5.0, 4.0, 0.0]),
    ];
    NavMesh::new(polys, edges)
}

/// Where the path's legs cross the line X = `x`.
fn crossings(from: V3, p: &[Waypoint], x: f32) -> Vec<f32> {
    let mut out = Vec::new();
    let mut prev = from;
    for w in p {
        let (a, b) = (prev, w.at);
        if (a[0] - x) * (b[0] - x) <= 0.0 && (b[0] - a[0]).abs() > 1e-6 {
            let t = (x - a[0]) / (b[0] - a[0]);
            out.push(a[1] + (b[1] - a[1]) * t);
        }
        prev = w.at;
    }
    out
}

#[test]
fn a_doorway_off_a_long_wall_is_walked_through_not_around() {
    let m = doorway();
    // The rooms' far corners on the doorway's side: a straight line would
    // go through the wall above the door.
    let (from, to) = ([1.0, 3.8, 0.0], [8.0, 3.8, 0.0]);
    let p = m.path(from, to).unwrap();
    assert_eq!(p.last().unwrap().at, to);
    for x in [4.0, 5.0] {
        let ys = crossings(from, &p, x);
        assert!(!ys.is_empty(), "{p:?}");
        for y in ys {
            assert!(
                (1.5 + CLEARANCE - 0.01..=2.5 - CLEARANCE + 0.01).contains(&y),
                "through the door at X {x}, clear of its sides: {y} {p:?}"
            );
        }
    }
    // The way in is the doorway's span, not the whole wall.
    let into = m.edges.iter().find(|e| e.from == 0).copied().unwrap();
    let (a, b) = m.portal(&into);
    assert!((a[1].min(b[1]) - 1.8).abs() < 1e-4, "{a:?} {b:?}");
    assert!((a[1].max(b[1]) - 2.2).abs() < 1e-4, "{a:?} {b:?}");
}

#[test]
fn a_start_or_goal_off_the_mesh_snaps_to_the_nearest_floor() {
    let m = ring();
    // A goal in the air (someone seen mid-jump): the path ends on the floor
    // under it.
    let p = m.path([0.5, 0.5, 0.0], [3.0, 3.0, 2.0]).unwrap();
    let end = p.last().unwrap().at;
    assert!(
        dist_xy(end, [3.0, 3.0, 0.0]) < 1e-4 && end[2].abs() < 1e-4,
        "{p:?}"
    );
    // A start just off the west side (on a crate, knocked off the edge):
    // first onto the floor, a little inside its edge.
    let p = m.path([-1.0, 1.0, 0.0], [3.5, 3.5, 0.0]).unwrap();
    let first = p[0].at;
    assert!((first[0] - CLEARANCE).abs() < 1e-3, "{p:?}");
    assert!((first[1] - 1.0).abs() < 0.35, "{p:?}");
    assert_eq!(p[0].kind, Kind::Walk);
    assert_eq!(p.last().unwrap().at, [3.5, 3.5, 0.0]);
    // Too far from any floor: no path.
    assert_eq!(m.path([-5.0, 1.0, 0.0], [3.5, 3.5, 0.0]), None);
    assert_eq!(m.path([0.5, 0.5, 0.0], [3.0, 3.0, 9.0]), None);
    // poly_near: on the mesh, the polygon under it; off it, the nearest.
    assert_eq!(m.poly_near([0.5, 0.5, 0.0]), m.locate([0.5, 0.5, 0.0], 1.0));
    assert_eq!(m.poly_near([-1.0, 1.0, 0.0]), Some(0));
    assert_eq!(m.poly_near([-9.0, 1.0, 0.0]), None);
}

#[test]
fn a_start_beside_and_below_the_floor_jumps_up_onto_it() {
    let m = ring();
    // Half a unit under the floor's edge, beside it: the floor is higher,
    // so the first step is a jump.
    let p = m.path([-0.5, 1.0, -0.4], [1.5, 1.5, 0.0]).unwrap();
    assert_eq!(p[0].kind, Kind::Jump, "{p:?}");
}

#[test]
fn a_ledge_is_dropped_off_but_not_climbed() {
    // A platform 1.0 high beside the floor, not sharing an edge.
    let m = floors(&[(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 4.0, 2.0, 1.0)]);
    assert_eq!(kinds(&m, 1, 0), vec![Kind::Drop]);
    assert!(kinds(&m, 0, 1).is_empty());
    let down = m.path([3.5, 1.0, 1.0], [0.5, 1.0, 0.0]).unwrap();
    assert!(down.iter().any(|w| w.kind == Kind::Drop), "{down:?}");
    assert_eq!(m.path([0.5, 1.0, 0.0], [3.5, 1.0, 1.0]), None);
}

#[test]
fn a_campaign_s_mesh_walks_off_a_high_ledge_and_slides_out_to_the_ground() {
    // A shelf 4 high, and the ground two units out from its foot.
    let mut m = floors(&[(0.0, 0.0, 2.0, 2.0, 0.0), (4.0, 0.0, 6.0, 2.0, 4.0)]);
    assert!(kinds(&m, 1, 0).is_empty(), "a match's mesh keeps to its own drop");
    assert_eq!(m.add_falls(&Walls::default(), crate::vis::Threads::foreground()), 1);
    assert_eq!(kinds(&m, 1, 0), vec![Kind::Drop]);
    assert!(kinds(&m, 0, 1).is_empty());
    let mut far = floors(&[(0.0, 0.0, 2.0, 2.0, 0.0), (4.0, 0.0, 6.0, 2.0, FALL + 1.0)]);
    assert_eq!(far.add_falls(&Walls::default(), crate::vis::Threads::foreground()), 0, "too deep");
}

#[test]
fn a_campaign_s_mesh_jumps_a_gap_that_is_the_only_way_on() {
    let floor = |x: f32| Poly::new(vec![[x, 0.0, 0.0], [x + 2.0, 0.0, 0.0], [x + 2.0, 2.0, 0.0], [x, 2.0, 0.0]]);
    let two = || NavMesh::with_polys(vec![floor(0.0), floor(3.0)]);
    let mut m = two();
    assert_eq!(m.add_hops(&Walls::default()), 2);
    assert_eq!((kinds(&m, 0, 1), kinds(&m, 1, 0)), (vec![Kind::Jump], vec![Kind::Jump]));
    assert_eq!(m.add_hops(&Walls::default()), 0, "one part now");
    let wall = [[2.5, -1.0, -1.0], [2.5, 3.0, -1.0], [2.5, 3.0, 3.0], [2.5, -1.0, 3.0]];
    assert_eq!(two().add_hops(&Walls::from_polygons([&wall[..]])), 0);
    let mut far = NavMesh::with_polys(vec![floor(0.0), floor(5.0)]);
    assert_eq!(far.add_hops(&Walls::default()), 0, "too far to jump");
}

#[test]
fn a_campaign_s_mesh_leads_off_a_patch_nothing_else_leads_off() {
    let floor = |x: f32| Poly::new(vec![[x, 0.0, 0.0], [x + 2.0, 0.0, 0.0], [x + 2.0, 2.0, 0.0], [x, 2.0, 0.0]]);
    let mut m = NavMesh::with_polys((0..40).map(|i| floor(2.0 * i as f32)).collect());
    let side = |i: u32| ([2.0 * i as f32 + 2.0, 0.0, 0.0], [2.0 * i as f32 + 2.0, 2.0, 0.0]);
    let walk = |from: u32, to: u32| {
        let (a, b) = side(from.min(to));
        Edge { from, to, a, b, kind: Kind::Walk }
    };
    // All of it is one floor but the first, which nothing links.
    m.set_edges((1..39).flat_map(|i| [walk(i, i + 1), walk(i + 1, i)]).collect());
    assert_eq!(m.add_exits(), 1);
    assert_eq!((kinds(&m, 0, 1), kinds(&m, 1, 0)), (vec![Kind::Walk], vec![]));
    assert_eq!(m.add_exits(), 0);
}

#[test]
fn a_campaign_s_mesh_goes_through_a_doorway_off_the_middle_of_a_wall() {
    let floor = |x: f32| Poly::new(vec![[x, 0.0, 0.0], [x + 2.0, 0.0, 0.0], [x + 2.0, 6.0, 0.0], [x, 6.0, 0.0]]);
    let wall = |from: f32, to: f32| [[2.0, from, -1.0], [2.0, to, -1.0], [2.0, to, 2.0], [2.0, from, 2.0]];
    let two = || NavMesh::with_polys(vec![floor(0.0), floor(2.0)]);
    let (left, right) = (wall(-1.0, 4.0), wall(5.0, 7.0));
    let mut m = two();
    assert_eq!(m.add_doorways(&Walls::from_polygons([&left[..], &right[..]])), 1);
    assert_eq!((kinds(&m, 0, 1), kinds(&m, 1, 0)), (vec![Kind::Walk], vec![Kind::Walk]));
    let through = m.out(0).next().unwrap();
    let (low, high) = (through.a[1].min(through.b[1]), through.a[1].max(through.b[1]));
    assert!(low > 3.95 && high < 5.05 && high - low > 0.8, "{low} to {high}");
    let whole = wall(-1.0, 7.0);
    assert_eq!(two().add_doorways(&Walls::from_polygons([&whole[..]])), 0);
}

#[test]
fn a_stair_standing_on_an_uncut_floor_is_walked_up() {
    // The floor runs on under the treads, as a block-out's does.
    let m = floors(&[
        (-6.0, -6.0, 6.0, 6.0, 0.0),
        (0.0, 0.0, 1.0, 2.0, 0.1),
        (1.0, 0.0, 2.0, 2.0, 0.2),
    ]);
    assert_eq!(kinds(&m, 0, 1), vec![Kind::Walk; kinds(&m, 1, 0).len()]);
    assert!(kinds(&m, 1, 0).contains(&Kind::Walk));
    let up = m.path([-3.0, 1.0, 0.0], [1.5, 1.0, 0.2]).expect("a way up");
    assert!(up.iter().all(|w| w.kind == Kind::Walk), "{up:?}");
    let mut marked = m.clone();
    assert_eq!(marked.mark_out_of_map(&[[-3.0, 1.0, 0.0]]), 0);
}

#[test]
fn a_low_ledge_is_jumped_onto_and_a_seam_is_walked() {
    let m = floors(&[
        (0.0, 0.0, 2.0, 2.0, 0.0),
        (2.0, 0.0, 4.0, 2.0, 0.25),
        (-2.0, 0.0, 0.0, 2.0, 0.05),
    ]);
    // Polygons follow the walkable surfaces' order.
    assert_eq!(kinds(&m, 0, 1), vec![Kind::Jump]);
    assert_eq!(kinds(&m, 1, 0), vec![Kind::Drop]);
    assert_eq!(kinds(&m, 0, 2), vec![Kind::Walk]);
    assert_eq!(kinds(&m, 2, 0), vec![Kind::Walk]);
}

#[test]
fn a_narrow_gap_is_jumped_and_a_wide_one_is_not() {
    let m = floors(&[
        (0.0, 0.0, 2.0, 2.0, 0.0),
        (2.6, 0.0, 4.0, 2.0, 0.0),
        (5.5, 0.0, 7.0, 2.0, 0.0),
    ]);
    assert_eq!(kinds(&m, 0, 1), vec![Kind::Jump]);
    assert_eq!(kinds(&m, 1, 0), vec![Kind::Jump]);
    assert!(kinds(&m, 1, 2).is_empty());
    let p = m.path([0.5, 1.0, 0.0], [3.5, 1.0, 0.0]).unwrap();
    let jump = p.iter().position(|w| w.kind == Kind::Jump).expect("a jump");
    assert!(
        p[jump - 1].at[0] >= 1.99,
        "the jump starts at the edge: {p:?}"
    );
}

#[test]
fn the_file_round_trips_and_refuses_damage() {
    let m = floors(&[(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 4.0, 2.0, 1.0)]);
    let b = m.to_bytes();
    assert_eq!(NavMesh::from_bytes(&b), Some(m));
    assert_eq!(NavMesh::from_bytes(&b[..b.len() - 1]), None);
    let mut bad = b.clone();
    bad[0] = b'X';
    assert_eq!(NavMesh::from_bytes(&bad), None);
    let mut extra = b;
    extra.push(0);
    assert_eq!(NavMesh::from_bytes(&extra), None);
}

#[test]
fn the_follower_walks_the_waypoints_in_turn() {
    let path = vec![
        Waypoint {
            at: [2.0, 0.0, 0.0],
            kind: Kind::Walk,
        },
        Waypoint {
            at: [2.0, 2.0, 0.0],
            kind: Kind::Walk,
        },
    ];
    let mut f = Follower::new(path, 0);
    let s = f.steer([0.0, 0.0, 0.0], 1);
    assert_eq!((s.dir, s.jump, s.replan), ([1.0, 0.0], false, false));
    let s = f.steer([1.9, 0.0, 0.0], 2);
    assert!((s.dir[1] - 1.0).abs() < 0.01, "on to the second: {s:?}");
    let s = f.steer([2.0, 1.9, 0.0], 3);
    assert!(s.replan && f.done());
}

#[test]
fn a_stuck_follower_jumps_once_then_asks_for_a_new_path() {
    let mut f = Follower::new(
        vec![Waypoint {
            at: [5.0, 0.0, 0.0],
            kind: Kind::Walk,
        }],
        0,
    );
    for frame in 0..STUCK_FRAMES {
        let s = f.steer([0.0, 0.0, 0.0], frame);
        assert!(!s.jump && !s.replan, "frame {frame}");
    }
    assert!(f.steer([0.0, 0.0, 0.0], STUCK_FRAMES).jump);
    let s = f.steer([0.0, 0.0, 0.0], 2 * STUCK_FRAMES);
    assert!(s.replan);
}

#[test]
fn the_follower_bends_toward_the_next_leg_near_a_corner() {
    let walk = |x: f32, y: f32| Waypoint {
        at: [x, y, 0.0],
        kind: Kind::Walk,
    };
    // Far from the corner: straight at it.
    let mut f = Follower::new(vec![walk(2.0, 0.0), walk(2.0, 2.0)], 0);
    assert_eq!(f.steer([0.0, 0.0, 0.0], 1).dir, [1.0, 0.0]);
    // Near it: bending left, toward the next leg, still mostly on.
    let s = f.steer([1.6, 0.0, 0.0], 2);
    assert!(s.dir[1] > 0.1 && s.dir[0] > 0.5, "{s:?}");
    assert!((s.dir[0].hypot(s.dir[1]) - 1.0).abs() < 1e-4);
    // Not into a jump: those start at their edge.
    let mut j = Follower::new(
        vec![
            walk(2.0, 0.0),
            Waypoint {
                at: [2.0, 2.0, 0.0],
                kind: Kind::Jump,
            },
        ],
        0,
    );
    let d = j.steer([1.6, 0.0, 0.0], 1).dir;
    assert!((d[0] - 1.0).abs() < 1e-5 && d[1].abs() < 1e-5, "{d:?}");
}

#[test]
fn a_follower_that_fell_below_its_path_plans_again() {
    let up_there = |z: f32| {
        Follower::new(
            vec![Waypoint {
                at: [5.0, 0.0, z],
                kind: Kind::Walk,
            }],
            0,
        )
    };
    // Under a waypoint 3 up: fell off; plan again at once.
    assert!(up_there(3.0).steer([4.5, 0.0, 0.0], 1).replan);
    assert!(up_there(3.0).steer([5.0, 0.0, 0.0], 1).replan);
    // Up a ramp: 1.5 higher 5 away is a climb, not a fall.
    let s = up_there(1.5).steer([0.0, 0.0, 0.0], 1);
    assert!(!s.replan && s.dir == [1.0, 0.0], "{s:?}");
    // The goal it was asked for is remembered over the path's end.
    let f = up_there(0.0).toward([5.0, 0.0, 2.0]);
    assert_eq!(f.goal(), Some([5.0, 0.0, 2.0]));
    assert_eq!(up_there(0.0).goal(), Some([5.0, 0.0, 0.0]));
}

#[test]
fn the_follower_jumps_at_a_jump() {
    let mut f = Follower::new(
        vec![Waypoint {
            at: [0.8, 0.0, 0.0],
            kind: Kind::Jump,
        }],
        0,
    );
    assert!(f.steer([0.0, 0.0, 0.0], 1).jump);
}

/// The generator's output on a small scene (a seam, a low ledge, a high
/// ledge, a narrow gap and a wide one), as counts, links and coordinates
/// to the millimetre. When this changes, the maps' `.bots` files built
/// before are wrong: bump `cache::GENERATOR` (so every map is built again,
/// docs/live/bots/bots.md §10 stage 2) and record the new pair here.
#[test]
fn generator_output_is_pinned() {
    let bsp = floors_bsp(&[
        (0.0, 0.0, 2.0, 2.0, 0.0),
        (2.0, 0.0, 4.0, 2.0, 0.25),
        (-2.0, 0.0, 0.0, 2.0, 0.05),
        (4.0, 0.0, 6.0, 2.0, 1.2),
        (6.6, 0.0, 8.0, 2.0, 1.2),
        (9.5, 0.0, 11.0, 2.0, 1.2),
    ]);
    let d = crate::cache::build(&bsp, &[]).unwrap();
    let mut s = Vec::new();
    let mm = |v: &[f32; 3], s: &mut Vec<u8>| {
        for f in v {
            s.extend_from_slice(&((f * 1000.0).round() as i64).to_le_bytes());
        }
    };
    s.extend_from_slice(&(d.nav.polys.len() as u64).to_le_bytes());
    for p in &d.nav.polys {
        s.extend_from_slice(&(p.verts.len() as u64).to_le_bytes());
        p.verts.iter().for_each(|v| mm(v, &mut s));
    }
    for e in &d.nav.edges {
        s.extend_from_slice(&e.from.to_le_bytes());
        s.extend_from_slice(&e.to.to_le_bytes());
        s.push(e.kind as u8);
        mm(&e.a, &mut s);
        mm(&e.b, &mut s);
    }
    s.extend_from_slice(&(d.walls.tris.len() as u64).to_le_bytes());
    d.walls.tris.iter().flatten().for_each(|v| mm(v, &mut s));
    // The floor scene pins collision generation. Add a short ride competing
    // with a walk and a junction with a clear sightline to a distant lane.
    let polys: Vec<_> = [0., 3.25, 20.]
        .map(|x| floor_quad(x - 1., -1., 0., 2., 2.))
        .into();
    let links = [
        (0, 1, Kind::Walk),
        (0, 1, Kind::Lift),
        (1, 0, Kind::Walk),
        (0, 2, Kind::Walk),
        (2, 0, Kind::Walk),
    ];
    let edges = links
        .into_iter()
        .map(|(from, to, kind)| Edge {
            from,
            to,
            kind,
            a: polys[from as usize].center,
            b: polys[to as usize].center,
        })
        .collect();
    let junction = NavMesh::new(polys, edges);
    let route = junction.corridor(0, 1).unwrap();
    assert_eq!(route.len(), 1);
    s.push(junction.edges[route[0] as usize].kind as u8);
    let places = crate::places::Places::build(&junction, &crate::los::Walls::default(), &[]);
    s.extend([places.lanes.len() as u8, places.vantages.len() as u8]);
    for lane in &places.lanes {
        mm(lane, &mut s);
    }
    for v in &places.vantages {
        mm(&v.at, &mut s);
        mm(&v.watches, &mut s);
        s.extend_from_slice(&((v.score * 1000.).round() as i64).to_le_bytes());
    }
    let got = (crate::cache::GENERATOR, crate::autonav::fingerprint(&s));
    assert_eq!(
        got,
        (8, 0x8603e7037fa1cfc0),
        "the nav output changed: bump cache::GENERATOR and record the new pair"
    );
}

/// Four 2x2 squares in a ring around (2, 2): 0 at the origin, 1 east of
/// it, 2 north of it, 3 north-east; walkable both ways across each shared
/// side.
fn ring() -> NavMesh {
    let sq = |x: f32, y: f32| {
        Poly::new(vec![
            [x, y, 0.0],
            [x + 2.0, y, 0.0],
            [x + 2.0, y + 2.0, 0.0],
            [x, y + 2.0, 0.0],
        ])
    };
    let mut edges = Vec::new();
    let mut both = |from: u32, to: u32, a: V3, b: V3| {
        for (f, t) in [(from, to), (to, from)] {
            edges.push(Edge {
                from: f,
                to: t,
                a,
                b,
                kind: Kind::Walk,
            });
        }
    };
    both(0, 1, [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]);
    both(0, 2, [0.0, 2.0, 0.0], [2.0, 2.0, 0.0]);
    both(1, 3, [2.0, 2.0, 0.0], [4.0, 2.0, 0.0]);
    both(2, 3, [2.0, 2.0, 0.0], [2.0, 4.0, 0.0]);
    NavMesh::new(
        vec![sq(0.0, 0.0), sq(2.0, 0.0), sq(0.0, 2.0), sq(2.0, 2.0)],
        edges,
    )
}

#[test]
fn a_corridor_can_avoid_an_edge() {
    let m = ring();
    let via = |c: &[u32]| m.edges[c[0] as usize].to;
    let any = m.corridor(0, 3).unwrap();
    assert_eq!(any.len(), 2);
    // Ruling out the way through 1 goes through 2, and the other way.
    let not_1 = m.corridor_avoiding(0, 3, &|e| e.to == 1).unwrap();
    assert_eq!(via(&not_1), 2);
    let not_2 = m.corridor_avoiding(0, 3, &|e| e.to == 2).unwrap();
    assert_eq!(via(&not_2), 1);
    // Both ruled out: no way.
    assert_eq!(m.corridor_avoiding(0, 3, &|e| e.to == 1 || e.to == 2), None);
    let p = m
        .path_avoiding([0.5, 0.5, 0.0], [3.5, 3.5, 0.0], &|e| e.to == 1)
        .unwrap();
    assert_eq!(p.last().unwrap().at, [3.5, 3.5, 0.0]);
    assert!(
        p.iter()
            .all(|w| w.at[0] <= 2.0 + 1e-4 || w.at[1] >= 2.0 - 1e-4),
        "{p:?}"
    );
}

#[test]
fn the_follower_previews_a_turn_and_checks_the_foot_line() {
    let walk = |at| Waypoint {
        at,
        kind: Kind::Walk,
    };
    let path = vec![walk([2.0, 0.0, 0.0]), walk([2.0, 2.0, 0.0])];
    let mut follower = Follower::new(path, 0);
    let at = [1.6, 0.0, 0.0];
    assert_eq!(follower.corner(at), Some([2.0, 2.0, 0.0]));
    assert!(follower.pace(at) < follower.pace([0.0; 3]));
    let blocked = follower.steer_with_clearance(at, 1, |d, reach| {
        assert!(d[1] > 0.1, "{d:?}");
        assert!((reach - 0.4).abs() < 1e-4);
        false
    });
    assert_eq!(blocked.dir, [1.0, 0.0]);
    let clear = follower.steer_with_clearance(at, 2, |_, _| true);
    assert!(clear.dir[1] > 0.1);
    let mut gap = Follower::new(
        vec![
            walk([2.0, 0.0, 0.0]),
            Waypoint {
                at: [3.0, 0.0, 0.0],
                kind: Kind::Jump,
            },
        ],
        0,
    );
    assert_eq!(gap.corner(at), None);
    assert_eq!(gap.pace(at), 1.0);
    assert_eq!(
        gap.steer_with_clearance(at, 1, |_, _| panic!("no blend into a jump"))
            .dir,
        [1.0, 0.0]
    );
}

fn floor_quad(x: f32, y: f32, z: f32, w: f32, h: f32) -> Poly {
    Poly::new(vec![
        [x, y, z],
        [x + w, y, z],
        [x + w, y + h, z],
        [x, y + h, z],
    ])
}

#[test]
fn walking_beats_a_short_exposed_lift() {
    let polys = vec![
        floor_quad(0., 0., 0., 1., 1.),
        floor_quad(2.8, 0., 0., 1., 1.),
    ];
    let a = polys[0].center;
    let b = polys[1].center;
    // The ride alone plus boarding takes less time than walking. Exposure
    // makes the 2.8-unit walk preferable. Both edges share the same ends.
    let ride = Edge {
        from: 0,
        to: 1,
        a,
        b,
        kind: Kind::Lift,
    };
    let walk = Edge {
        kind: Kind::Walk,
        ..ride
    };
    assert_eq!(
        NavMesh::new(polys, vec![ride, walk])
            .corridor(0, 1)
            .unwrap(),
        [1]
    );
}

#[test]
fn short_traversals_win_over_a_longer_walking_route() {
    let polys = vec![
        floor_quad(0.0, 0.0, 0.0, 2.0, 2.0),
        floor_quad(1.0, -20.0, 0.0, 2.0, 2.0),
        floor_quad(10.0, 0.0, 0.0, 2.0, 2.0),
        floor_quad(25.0, 0.0, 0.0, 2.0, 2.0),
    ];
    for kind in [Kind::Teleporter, Kind::Lift] {
        let mesh = NavMesh::new(
            polys.clone(),
            vec![
                Edge {
                    from: 0,
                    to: 2,
                    a: polys[0].center,
                    b: polys[0].center,
                    kind: Kind::Walk,
                },
                Edge {
                    from: 2,
                    to: 3,
                    a: polys[2].center,
                    b: polys[2].center,
                    kind: Kind::Walk,
                },
                Edge {
                    from: 0,
                    to: 1,
                    a: polys[0].center,
                    b: polys[0].center,
                    kind: Kind::Walk,
                },
                Edge {
                    from: 1,
                    to: 3,
                    a: polys[1].center,
                    b: polys[3].center,
                    kind,
                },
            ],
        );
        if kind == Kind::Teleporter {
            // Walking to the entrance initially moves further from the
            // goal. An unmodified Euclidean heuristic misses the shortcut.
            assert_eq!(mesh.corridor(0, 3).unwrap(), [2, 3]);
        } else {
            let path = mesh.corridor(1, 3).unwrap();
            assert_eq!(path, [3]);
            let mut edges = mesh.edges.clone();
            // The same two corridors with a longer walking route.
            edges[0].a = [0.0, 40.0, 0.0];
            edges[0].b = edges[0].a;
            assert_eq!(
                NavMesh::new(polys.clone(), edges).corridor(0, 3).unwrap(),
                [2, 3]
            );
        }
        let bytes = mesh.to_bytes();
        assert_eq!(NavMesh::from_bytes(&bytes).unwrap().edges, mesh.edges);
    }
}

#[test]
fn high_ledge_builds_a_crouch_jump_and_waits_for_takeoff_before_crouching() {
    // Over the standing reach (0.6), within the crouched one (0.825).
    let bsp = floors_bsp(&[(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 4.0, 2.0, 0.72)]);
    let m = crate::cache::build(&bsp, &[]).unwrap();
    let edge = m
        .nav
        .edges
        .iter()
        .find(|e| e.kind == Kind::CrouchJump)
        .unwrap();
    let path = m.nav.path([1.0, 1.0, 0.0], [3.0, 1.0, 0.72]).unwrap();
    let mut f = Follower::new(path, 0);
    assert!(!f.steer([1.0, 1.0, 0.0], 1).jump);
    let start = f.steer(edge.a, 2);
    assert!(start.jump && !start.crouch);
    let airborne = [edge.a[0] + 0.1, edge.a[1], edge.a[2] + 0.1];
    assert!(!f.steer(airborne, 3).crouch);
    assert!(f.steer(airborne, 5).crouch);
    assert!(!f.steer(edge.b, 6).traversing);
}

#[test]
fn the_jump_sweep_uses_crouch_height_and_rejects_solid_obstructions() {
    let roof = floor_quad(0.42, -1.0, 0.99, 0.25, 2.0);
    let walls = Walls::from_polygons([roof.verts.as_slice()]);
    let a = [0.0; 3];
    let b = [1.0, 0.0, 0.0];
    assert!(!jump_clear(&walls, a, b, false));
    assert!(jump_clear(&walls, a, b, true));
    let wall = [
        [0.5, -1.0, 0.0],
        [0.5, 1.0, 0.0],
        [0.5, 1.0, 2.0],
        [0.5, -1.0, 2.0],
    ];
    let walls = Walls::from_polygons([wall.as_slice()]);
    assert!(!jump_clear(&walls, a, b, true));
}

/// The pre-shared-sweep sequence, spelling out the ray endpoints and
/// using the full hit query so the two sweep implementations are independent.
fn old_jump_clear(walls: &Walls, a: V3, b: V3, crouch: bool) -> bool {
    let side = sub(b, a);
    let line = [side[1], -side[0], 0.0];
    let shoulder = scale(line, 0.16 / len(line).max(1e-6));
    let at = |t: f32| {
        let p = add(a, scale(side, t));
        let rise = 1.44 * t * (1.0 - t);
        add(p, [0.0, 0.0, rise])
    };
    let height = |step| if crouch && step >= 2 { CROUCHED } else { STANDING };
    for side in [scale(shoulder, -1.0), [0.0; 3], shoulder] {
        for i in 1..=12 {
            let lo = add(side, at((i - 1) as f32 / 12.0));
            let hi = add(side, at(i as f32 / 12.0));
            if !walls.clear(add(hi, [0.0, 0.0, 0.025]), add(hi, [0.0, 0.0, height(i)])) {
                return false;
            }
            for h in [0.025, 0.28, 1.0] {
                let offset = |n| [0.0, 0.0, if h == 1.0 { height(n) } else { h }];
                if walls
                    .hit(add(lo, offset(i - 1)), add(hi, offset(i)))
                    .is_some()
                {
                    return false;
                }
            }
        }
    }
    true
}

#[test]
fn shared_jump_probes_choose_the_same_posture() {
    let a = [0.0; 3];
    let mut kinds = FxHashSet::default();
    for obstacle_x in [0.0, 0.1, 0.42, 0.55, 1.0] {
        for obstacle_z in [0.2, 0.65, 0.99, 1.5] {
            let roof = floor_quad(obstacle_x, -0.2, obstacle_z, 0.25, 0.4);
            let walls = Walls::from_polygons([roof.verts.as_slice()]);
            for b in [[1.0, 0.0, 0.0], [1.0, 0.2, 0.3], [-1.0, 0.0, 0.0]] {
                let arc = JumpArc::new(a, b);
                for try_standing in [false, true] {
                    let expected = if try_standing && old_jump_clear(&walls, a, b, false) {
                        Some(Kind::Jump)
                    } else if old_jump_clear(&walls, a, b, true) {
                        Some(Kind::CrouchJump)
                    } else {
                        None
                    };
                    kinds.insert(expected);
                    assert_eq!(
                        arc.kind(&walls, try_standing),
                        expected,
                        "{obstacle_x}, {obstacle_z}, {b:?}"
                    );
                }
            }
        }
    }
    assert_eq!(kinds.len(), 3);
}

fn jump_course(cols: usize, rows: usize) -> Bsp {
    let quads: Vec<_> = (0..rows)
        .flat_map(|y| {
            (0..cols).map(move |x| {
                let x0 = x as f32 * 2.5 - 7.0;
                let y0 = y as f32 * 2.0 - 9.0;
                let z = (x % 3) as f32 * 0.125;
                (x0, y0, x0 + 2.0, y0 + 2.0, z)
            })
        })
        .collect();
    floors_bsp(&quads)
}

#[test]
fn parallel_nav_and_places_match_serial_cache_bytes() {
    let bsp = jump_course(20, 8);
    let stamp = crate::cache::Stamp::now(1);
    let build = |count| {
        let threads = Threads { count, background: false };
        let mut data = crate::cache::build_with(&bsp, &[], threads).unwrap();
        assert!(data.nav.edges.iter().any(|e| e.kind == Kind::Jump));
        data.places = crate::places::Places::build_with(&data.nav, &data.walls, &[], threads);
        data.to_bytes(stamp)
    };
    assert_eq!(build(1), build(4));
}

/// The browser builds on the page's one thread: a build of one starts no
/// thread, so every step of it is on the caller, and its mesh, walls,
/// places and visibility grid are a threaded build's byte for byte.
#[test]
fn a_build_on_the_callers_thread_matches_a_threaded_one() {
    use std::sync::Mutex;
    let caller = std::thread::current().id();
    let on: Mutex<Vec<std::thread::ThreadId>> = Mutex::default();
    let one = Threads { count: 1, background: false };
    let order = ordered_build_chunks(10, 3, one, |r| {
        on.lock().unwrap().push(std::thread::current().id());
        r
    });
    assert_eq!(order, [0..3, 3..6, 6..9, 9..10]);
    assert_eq!(*on.lock().unwrap(), [caller; 4]);

    let bsp = jump_course(8, 5);
    let stamp = crate::cache::Stamp::now(1);
    let build = |count| {
        let threads = Threads { count, background: false };
        let mut data = crate::cache::build_with(&bsp, &[], threads).unwrap();
        data.places = crate::places::Places::build_with(&data.nav, &data.walls, &[], threads);
        let grid = crate::vis::build_with(&data.nav, &data.walls, threads);
        assert!(grid.cells() > 1);
        (data.to_bytes(stamp), grid.to_bytes(stamp))
    };
    assert_eq!(build(1), build(4));
}

/// All shared links have an independent fixture: the east side of a tile,
/// then its north side, in tile order. Outer boundary probes link nothing.
#[test]
fn tiled_floor_nav_cache_bytes_match_the_expected_mesh_and_walls() {
    use crate::cache::{MapData, Stamp};

    let cols = 18usize;
    let rows = 8usize;
    let mut quads = Vec::new();
    let mut polys = Vec::new();
    let mut edges = Vec::new();
    for y in 0..rows {
        for x in 0..cols {
            let i = (y * cols + x) as u32;
            let (x0, y0) = (2.0 * x as f32, 2.0 * y as f32);
            let (x1, y1) = (x0 + 2.0, y0 + 2.0);
            quads.push((x0, y0, x1, y1, 0.0));
            polys.push(floor_quad(x0, y0, 0.0, 2.0, 2.0));
            for (neighbor, to, a, b) in [
                (x + 1 < cols, i + 1, [x1, y0, 0.0], [x1, y1, 0.0]),
                (y + 1 < rows, i + cols as u32, [x1, y1, 0.0], [x0, y1, 0.0]),
            ] {
                if neighbor {
                    edges.push(Edge { from: i, to, a, b, kind: Kind::Walk });
                    edges.push(Edge { from: to, to: i, a, b, kind: Kind::Walk });
                }
            }
        }
    }
    let floor_triangles = polys
        .iter()
        .flat_map(|p| {
            let v = &p.verts;
            [[v[0], v[1], v[2]], [v[0], v[2], v[3]]]
        })
        .collect();
    let expected = MapData {
        walls: Walls::new(floor_triangles),
        nav: NavMesh::new(polys, edges),
        places: Default::default(),
    };
    let threads = Threads { count: 4, background: false };
    let actual = crate::cache::build_with(&floors_bsp(&quads), &[], threads).unwrap();
    let stamp = Stamp::now(1);
    assert_eq!(actual.to_bytes(stamp), expected.to_bytes(stamp));
}

#[test]
#[ignore = "synthetic cold nav build timing"]
fn nav_build_timing() {
    let bsp = jump_course(48, 30);
    for threads in [Threads { count: 1, background: false }, Threads::foreground()] {
        for attempt in 1..=3 {
            let start = timeline::host_clock::Instant::now();
            let data = crate::cache::build_with(std::hint::black_box(&bsp), &[], threads).unwrap();
            let nav = start.elapsed();
            let places = crate::places::Places::build_with(&data.nav, &data.walls, &[], threads);
            let elapsed = start.elapsed();
            std::hint::black_box(&places);
            eprintln!(
                "{} workers, run {attempt}: {} polygons, {} links, nav {:.3} s, places {:.3} s",
                threads.count,
                data.nav.polys.len(),
                data.nav.edges.len(),
                nav.as_secs_f64(),
                (elapsed - nav).as_secs_f64(),
            );
        }
    }
}

#[test]
fn a_sill_within_the_measured_jump_is_jumped_onto_standing() {
    // A sill 0.5 up and 0.3 deep beside the floor, its riser a wall: over
    // the old standing reach (0.35), which left it a crouch jump that no
    // route walk takes, and well under the jump's top (JUMP_APEX).
    let bsp = floors_bsp(&[(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 2.3, 2.0, 0.5)]);
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    let riser = [
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [2.0, 2.0, 0.5],
        [2.0, 0.0, 0.5],
    ];
    let walls = Walls::from_polygons([riser.as_slice()]);
    let one = Threads { count: 1, background: false };
    let m = NavMesh::from_collision(&pf, &Build::default(), &walls, one);
    assert_eq!(kinds(&m, 0, 1), vec![Kind::Jump]);
    assert_eq!(kinds(&m, 1, 0), vec![Kind::Drop]);
    let up = m.path([1.0, 1.0, 0.0], [2.15, 1.0, 0.5]).unwrap();
    assert!(up.iter().any(|w| w.kind == Kind::Jump), "{up:?}");
    let old = Build { max_jump_up: 0.35, ..Build::default() };
    let before = NavMesh::from_collision(&pf, &old, &walls, one);
    assert_eq!(kinds(&before, 0, 1), vec![Kind::CrouchJump]);
    // The arc's top clears the lip, and never goes over the jump's own.
    let reach = Build::default().max_jump_up;
    for dz in [0.0, 0.2, 0.35, 0.5, reach, reach + CROUCH_GAIN] {
        let lift = ledge_lift(dz);
        let top = (lift + dz).powi(2) / (4.0 * lift);
        assert!(top >= dz + LEDGE_CLEAR - 1e-4, "{dz}: {top}");
        assert!(top <= JUMP_APEX, "{dz}: {top}");
    }
    // Up to the old reach the arc is the flat one, as before.
    assert_eq!(ledge_lift(0.3), 4.0 * FLAT_JUMP_RISE);
}

#[test]
fn a_floor_running_under_a_lip_keeps_its_links_and_a_recess_under_it_has_none() {
    // Three floors in a row, x 0-2, 2-4 and 4-5. A low ceiling (z 0.6:
    // the crouched body fits, the standing one does not) covers x 2.5 to
    // 5: the middle floor's centre is under it, the end one is wholly.
    let bsp = floors_bsp(&[
        (0.0, 0.0, 2.0, 2.0, 0.0),
        (2.0, 0.0, 4.0, 2.0, 0.0),
        (4.0, 0.0, 5.0, 2.0, 0.0),
    ]);
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    let lip = floor_quad(2.5, 0.0, 0.6, 2.5, 2.0);
    let walls = Walls::from_polygons([lip.verts.as_slice()]);
    let m = NavMesh::from_collision(
        &pf,
        &Build::default(),
        &walls,
        Threads { count: 1, background: false },
    );
    assert!(!standing_clear(&walls, m.polys[1].center));
    assert!(stands_on(&walls, &m.polys[1]));
    assert!(!stands_on(&walls, &m.polys[2]));
    assert_eq!(kinds(&m, 0, 1), vec![Kind::Walk]);
    assert_eq!(kinds(&m, 1, 0), vec![Kind::Walk]);
    assert!(kinds(&m, 1, 2).is_empty());
    assert!(m.path([1.0, 1.0, 0.0], [2.3, 1.0, 0.0]).is_some());
}

#[test]
fn overhead_geometry_removes_the_standing_walk_link() {
    let bsp = floors_bsp(&[(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 4.0, 2.0, 0.05)]);
    let pf =
        pathfind::generate::generate(&bsp, 0, 0, &pathfind::generate::Options::default()).unwrap();
    let roof = floor_quad(2.0, 0.0, 0.6, 2.0, 2.0);
    let walls = Walls::from_polygons([roof.verts.as_slice()]);
    let nav = NavMesh::from_collision(
        &pf,
        &Build::default(),
        &walls,
        Threads { count: 1, background: false },
    );
    assert!(nav.path([1.0, 1.0, 0.0], [3.0, 1.0, 0.05]).is_none());
}

#[test]
fn a_vehicle_uses_the_wide_route_around_a_pedestrian_gap() {
    let polys = vec![
        floor_quad(0.0, 0.0, 0.0, 4.0, 4.0),
        floor_quad(4.0, 1.6, 0.0, 2.0, 0.8),
        floor_quad(6.0, 0.0, 0.0, 4.0, 4.0),
        floor_quad(0.0, 4.0, 0.0, 10.0, 4.0),
    ];
    let edge = |from, to, a, b| Edge {
        from,
        to,
        a,
        b,
        kind: Kind::Walk,
    };
    let nav = NavMesh::new(
        polys,
        vec![
            edge(0, 1, [4.0, 1.6, 0.0], [4.0, 2.4, 0.0]),
            edge(1, 2, [6.0, 1.6, 0.0], [6.0, 2.4, 0.0]),
            edge(0, 3, [0.0, 4.0, 0.0], [4.0, 4.0, 0.0]),
            edge(3, 2, [6.0, 4.0, 0.0], [10.0, 4.0, 0.0]),
        ],
    );
    let start = [2.0, 2.0, 0.0];
    let end = [8.0, 2.0, 0.0];
    assert_eq!(nav.corridor(0, 2).unwrap(), [0, 1]);
    let m = crate::cache::MapData {
        places: Default::default(),
        nav,
        walls: Walls::default(),
    };
    let spec = crate::vehicle::Class::Jeep.spec();
    let path = VehiclePaths::default()
        .vehicle_path(&m, 1, start, end, spec.half_width, spec.height)
        .unwrap();
    assert_eq!(path, [[2.0, 4.0, 0.0], [8.0, 4.0, 0.0], end]);
    assert!(!crate::vehicle::drive::clear(&m, spec, start, end));
    let mut route = crate::vehicle::drive::Route::new(path, end);
    assert_eq!(
        route.carrot_clear(start, |to| crate::vehicle::drive::clear(
            &m, spec, start, to
        )),
        Some([2.0, 4.0, 0.0])
    );
}

/// Two platforms joined by a narrow bridge over a gap.
fn gap_mesh() -> NavMesh {
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Poly::new(vec![
            [x0, y0, 0.0],
            [x1, y0, 0.0],
            [x1, y1, 0.0],
            [x0, y1, 0.0],
        ])
    };
    let mut edges = Vec::new();
    let mut both = |from: u32, to: u32, a: V3, b: V3| {
        for (f, t) in [(from, to), (to, from)] {
            edges.push(Edge {
                from: f,
                to: t,
                a,
                b,
                kind: Kind::Walk,
            });
        }
    };
    both(0, 1, [4.0, 3.0, 0.0], [4.0, 4.0, 0.0]);
    both(1, 2, [6.0, 3.0, 0.0], [6.0, 4.0, 0.0]);
    NavMesh::new(
        vec![
            quad(0.0, 0.0, 4.0, 4.0),
            quad(4.0, 3.0, 6.0, 4.0),
            quad(6.0, 0.0, 10.0, 4.0),
        ],
        edges,
    )
}

#[test]
fn a_detour_around_a_gap_never_shortcuts_over_it() {
    let m = gap_mesh();
    let from = [1.0, 1.0, 0.0];
    let to = [9.0, 1.0, 0.0];
    let path = m.path(from, to).unwrap();
    assert_eq!(path.last().unwrap().at, to);
    assert!(path.len() >= 3, "{path:?}");
    // Every corner over the gap's X span is on the bridge (Y 3 to 4), and
    // so is every step of the walk between them.
    for w in &path {
        assert!(
            !(3.9..6.1).contains(&w.at[0]) || w.at[1] > 2.9,
            "corner off the bridge: {w:?}"
        );
    }
    let walk = std::iter::once(&from)
        .chain(path.iter().map(|w| &w.at))
        .collect::<Vec<_>>();
    for s in walk.windows(2) {
        for k in 0..=20 {
            let t = k as f32 / 20.0;
            let (x, y) = (
                s[0][0] + (s[1][0] - s[0][0]) * t,
                s[0][1] + (s[1][1] - s[0][1]) * t,
            );
            assert!(
                !(3.9..6.1).contains(&x) || y > 2.9,
                "cutting the gap at ({x}, {y}): {path:?}"
            );
        }
    }
}

#[test]
fn a_path_over_a_drop_goes_to_its_edge_then_down() {
    let high = Poly::new(vec![
        [0.0, 0.0, 1.2],
        [4.0, 0.0, 1.2],
        [4.0, 4.0, 1.2],
        [0.0, 4.0, 1.2],
    ]);
    let low = Poly::new(vec![
        [4.0, 0.0, 0.0],
        [8.0, 0.0, 0.0],
        [8.0, 4.0, 0.0],
        [4.0, 4.0, 0.0],
    ]);
    let m = NavMesh::new(
        vec![high, low],
        vec![Edge {
            from: 0,
            to: 1,
            a: [4.0, 0.0, 1.2],
            b: [4.0, 4.0, 1.2],
            kind: Kind::Drop,
        }],
    );
    let path = m.path([1.0, 2.0, 1.2], [7.0, 2.0, 0.0]).unwrap();
    assert_eq!(path.len(), 2, "{path:?}");
    // First the edge point, on foot; then the floor below, stepping off.
    assert_eq!(path[0].kind, Kind::Walk);
    assert!((path[0].at[0] - 4.0).abs() < 1e-4, "{path:?}");
    assert!((path[0].at[2] - 1.2).abs() < 1e-4, "{path:?}");
    assert_eq!(
        path[1],
        Waypoint {
            at: [7.0, 2.0, 0.0],
            kind: Kind::Drop,
        }
    );
}

#[test]
fn a_route_follows_the_floor_corridor_to_its_own_tolerance() {
    let map = crate::cache::MapData {
        nav: floors(&[(0., 0., 2., 2., 0.), (2., 0., 4., 2., 0.)]),
        ..Default::default()
    };
    let goal = [3.5, 1.0, 0.0];
    let mut at = [0.5, 1.0, 0.0];
    let mut route = RouteWalk::new(&map, at, goal, false, 0).unwrap();
    let mut pad = crate::mind::RoutePad::default();
    let mut drove_inside_bot_radius = false;
    for tick in 0..150 {
        let Some(motion) = route.step(&map, at, tick, 0.1, 1.0).unwrap() else {
            assert!(dist(at, goal) <= 0.1);
            assert!(drove_inside_bot_radius);
            return;
        };
        drove_inside_bot_radius |= dist(at, goal) < REACHED;
        assert!(!motion.crouch && !motion.jump);
        let report = pad.report([1.0, 0.0, 0.0], tick, motion);
        assert_eq!(report.left_stick.0, 0.0);
        assert!(report.left_stick.1 > 0.0);
        at[0] += report.left_stick.1 * 0.12;
    }
    panic!("route never arrived, last position {at:?}");
}

#[test]
fn a_route_cannot_take_a_teleporter_link() {
    let polys = vec![
        floor_quad(0.0, 0.0, 0.0, 2.0, 2.0),
        floor_quad(8.0, 0.0, 0.0, 2.0, 2.0),
    ];
    let from = [1.0, 1.0, 0.0];
    let to = [9.0, 1.0, 0.0];
    let map = crate::cache::MapData {
        nav: NavMesh::new(
            polys,
            vec![Edge {
                from: 0,
                to: 1,
                a: from,
                b: to,
                kind: Kind::Teleporter,
            }],
        ),
        ..Default::default()
    };
    assert!(map.nav.path(from, to).is_some());
    assert!(matches!(RouteWalk::new(&map, from, to, false, 0), Err("no_path")));
}

#[test]
fn a_route_jump_hits_a_ledge_on_the_descending_arc() {
    // Test both an uphill jump and a long drop like the Ascension approach.
    for (ledge_z, landing_x) in [(0.20, 1.7), (-2.43, 2.47)] {
        let lower = floor_quad(-2.0, 0.0, 0.0, 3.0, 2.0);
        let ledge = floor_quad(1.25, 0.0, ledge_z, 3.0, 2.0);
        let map = crate::cache::MapData {
            nav: NavMesh::new(vec![lower.clone(), ledge.clone()], Vec::new()),
            walls: Walls::from_polygons([lower.verts.as_slice(), ledge.verts.as_slice()]),
            ..Default::default()
        };
        let from = [0.0, 1.0, 0.0];
        let goal = [landing_x, 1.0, ledge_z];
        let jump = plan_route_jump(&map, from, goal).unwrap();
        assert!(dist(jump.from, from) <= 0.1);
        assert!(jump.run_up[0] < jump.from[0]);
        assert!(jump.flight_seconds > 0.5);
        assert!(jump.speed > 0.0 && jump.speed < 5.0);
        // Fly independently in short steps until the ledge's floor height
        // is crossed on descent. The predicted takeoff speed is the input
        // to this fixture, just as it is to the real run-up.
        let dt = 1.0 / 300.0;
        let mut at = jump.from;
        let mut vz = 1.935_f32;
        for _ in 0..600 {
            at[0] += jump.dir[0] * jump.speed * dt;
            at[1] += jump.dir[1] * jump.speed * dt;
            at[2] += vz * dt;
            vz -= 5.2 * dt;
            if vz < 0.0 && at[2] <= ledge_z {
                break;
            }
        }
        assert!(ledge.contains_xy(at));
        assert!(dist(at, goal) < 0.05, "{at:?} vs {goal:?}");

        let ready = [jump.speed, 0.0, 0.0];
        assert!(!jump.launch_ready(jump.run_up, ready, 30.0));
        assert!(!jump.launch_ready(jump.from, [0.0; 3], 30.0));
        assert!(jump.launch_ready(jump.from, ready, 30.0));
    }
}

#[test]
fn a_route_jump_requires_standing_clearance_along_its_arc() {
    let floor = floor_quad(-2.0, 0.0, 0.0, 4.0, 2.0);
    let roof = floor_quad(-2.0, 0.0, 0.8, 4.0, 2.0);
    let map = crate::cache::MapData {
        nav: NavMesh::new(vec![floor.clone()], Vec::new()),
        walls: Walls::from_polygons([floor.verts.as_slice(), roof.verts.as_slice()]),
        ..Default::default()
    };
    assert!(standing_clear(&map.walls, [0.0, 1.0, 0.0]));
    assert!(plan_route_jump(&map, [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]).is_none());
}

/// A walled arena (four floors at 0) and, past its east side, a plateau
/// 1.5 up (two floors): too high to jump onto, low enough to drop off
/// into the arena. Only a superbounce gets a player up there, and no
/// bounce is a mesh link. One player start, in the arena.
fn arena_and_plateau() -> (NavMesh, V3) {
    let mut m = floors(&[
        (0.0, 0.0, 4.0, 4.0, 0.0),
        (4.0, 0.0, 8.0, 4.0, 0.0),
        (0.0, 4.0, 4.0, 8.0, 0.0),
        (4.0, 4.0, 8.0, 8.0, 0.0),
        (8.0, 0.0, 12.0, 4.0, 1.5),
        (8.0, 4.0, 12.0, 8.0, 1.5),
    ]);
    let start = [2.0, 2.0, 0.0];
    assert_eq!(m.mark_out_of_map(&[start]), 2);
    (m, start)
}

#[test]
fn floors_only_a_bounce_reaches_are_out_of_the_map() {
    let (m, _) = arena_and_plateau();
    let arena = m.locate([6.0, 6.0, 0.0], 1.0).unwrap();
    let plateau = m.locate([10.0, 6.0, 1.5], 1.0).unwrap();
    assert!(m.in_map(arena));
    assert!(!m.in_map(plateau));
    assert_eq!((m.in_map_count(), m.out_of_map_count()), (4, 2));
    // The plateau drops back into the arena; the arena never climbs it.
    let east = m.locate([6.0, 2.0, 0.0], 1.0).unwrap();
    let ledge = m.locate([10.0, 2.0, 1.5], 1.0).unwrap();
    assert_eq!(kinds(&m, ledge, east), vec![Kind::Drop]);
    assert!(kinds(&m, east, ledge).is_empty());
    assert!(m.out(arena).all(|e| m.in_map(e.to)));
}

#[test]
fn a_path_from_the_map_never_ends_or_passes_out_of_it() {
    let (m, start) = arena_and_plateau();
    let plateau = m.locate([10.0, 6.0, 1.5], 1.0).unwrap();
    let here = m.locate(start, 1.0).unwrap();
    assert_eq!(m.corridor(here, plateau), None);
    assert_eq!(m.path(start, [10.0, 2.0, 1.5]), None);
    // In the map, paths still go everywhere in it.
    assert!(m.path(start, [6.0, 6.0, 0.0]).is_some());
}

#[test]
fn a_bot_already_out_of_the_map_plans_over_it_and_back_in() {
    let (m, start) = arena_and_plateau();
    // Launched onto the plateau by a bounce: back into the arena by the drop.
    let home = m.path([10.0, 2.0, 1.5], start).unwrap();
    assert!(home.iter().any(|w| w.kind == Kind::Drop), "{home:?}");
    assert_eq!(home.last().map(|w| w.at), Some(start));
    // And across the plateau itself, as a bounce route's walk from its
    // landing does.
    assert!(m.path([10.0, 2.0, 1.5], [10.0, 6.0, 1.5]).is_some());
}

#[test]
fn goal_picking_and_places_stay_in_the_map() {
    let (m, start) = arena_and_plateau();
    for k in 0..20 {
        let i = m.nth_in_map(k).unwrap();
        assert!(m.in_map(i), "pick {k}: polygon {i}");
    }
    let mut roam = crate::roam::Roam::new(7);
    for tick in 0..50 {
        let picks = roam.candidates(start, tick, &m, &[], &[], crate::mind::Skill::Normal);
        assert!(picks.iter().all(|&(_, p)| p[0] < 8.0), "{picks:?}");
    }
    let places = crate::places::Places::build(&m, &Walls::default(), &[]);
    assert!(!places.lanes.is_empty());
    assert!(places.lanes.iter().all(|p| p[0] < 8.0), "{:?}", places.lanes);
    assert!(places.vantages.iter().all(|v| v.at[0] < 8.0));
}

#[test]
fn with_no_seed_on_the_mesh_nothing_is_out_of_the_map() {
    let (mut m, _) = arena_and_plateau();
    assert_eq!(m.mark_out_of_map(&[[100.0, 100.0, 0.0]]), 0);
    assert_eq!(m.out_of_map_count(), 0);
    assert!((0..m.polys.len() as u32).all(|i| m.in_map(i)));
    assert_eq!(m.nth_in_map(5), Some(5));
}

#[test]
fn the_out_of_map_flags_round_trip_in_the_file() {
    let (m, _) = arena_and_plateau();
    let back = NavMesh::from_bytes(&m.to_bytes()).unwrap();
    assert_eq!(back.out_of_map_count(), 2);
    assert_eq!(back, m);
    // An unknown flag bit is refused. The first polygon's flag byte comes
    // after the header (magic, version, count: 12 bytes), its vertex
    // count and its vertices.
    let mut b = m.to_bytes();
    let at = 12 + 4 + 12 * m.polys[0].verts.len();
    assert_eq!(b[at], 0);
    b[at] = 2;
    assert_eq!(NavMesh::from_bytes(&b), None);
}

#[test]
fn a_wall_standing_on_a_seam_or_a_ledge_is_not_walked_or_dropped_through() {
    let one = Threads { count: 1, background: false };
    // Two floors sharing the side x = 2, then ground 1 lower past x = 4.
    let bsp = floors_bsp(&[
        (0.0, 0.0, 2.0, 2.0, 0.0),
        (2.0, 0.0, 4.0, 2.0, 0.0),
        (4.0, 0.0, 6.0, 2.0, -1.0),
    ]);
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    let open = NavMesh::from_collision(&pf, &Build::default(), &Walls::default(), one);
    assert_eq!(kinds(&open, 0, 1), vec![Kind::Walk]);
    assert_eq!(kinds(&open, 1, 2), vec![Kind::Drop]);
    // An (invisible) wall planted on each: neither is crossed.
    let wall = |x: f32| [[x, 0.0, -1.0], [x, 2.0, -1.0], [x, 2.0, 2.0], [x, 0.0, 2.0]];
    let (seam, ledge) = (wall(2.0), wall(4.0));
    let walls = Walls::from_polygons([seam.as_slice(), ledge.as_slice()]);
    let side = ([2.0, 0.0, 0.0], [2.0, 2.0, 0.0]);
    assert!(crossing_clear(&Walls::default(), side.0, side.1, 0.0));
    assert!(!crossing_clear(&walls, side.0, side.1, 0.0));
    let walled = NavMesh::from_collision(&pf, &Build::default(), &walls, one);
    assert!(kinds(&walled, 0, 1).is_empty());
    assert!(kinds(&walled, 1, 0).is_empty());
    assert!(kinds(&walled, 1, 2).is_empty());
}

fn linked_under(quads: &[(f32, f32, f32, f32, f32)], profile: &crate::movement::MovementProfile) -> NavMesh {
    let bsp = floors_bsp(quads);
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    NavMesh::from_collision(
        &pf,
        &Build::for_profile(profile),
        &Walls::default(),
        Threads { count: 1, background: false },
    )
}

#[test]
fn the_jump_limits_follow_the_movement_profile() {
    use crate::movement::MovementProfile;
    let h2 = MovementProfile::default();
    assert_eq!(Build::for_profile(&h2).max_gap, Build::default().max_gap);
    assert_eq!(Build::for_profile(&h2).max_jump_up, Build::default().max_jump_up);
    // A floatier jump (a lower gravity, a harder push) reaches further and
    // higher; a weaker one less.
    let high = MovementProfile::new(4.0, 0.77, 2.0);
    let low = MovementProfile::new(2.2, 1.0, 2.0);
    assert!(Build::for_profile(&high).max_gap > Build::default().max_gap);
    assert!(Build::for_profile(&low).max_gap < Build::default().max_gap);
    assert!(Build::for_profile(&high).max_jump_up > Build::default().max_jump_up);
    assert!(Build::for_profile(&low).max_jump_up < Build::default().max_jump_up);
    // The step and the drop are the body's, not the jump's.
    assert_eq!(Build::for_profile(&high).step, Build::default().step);
    assert_eq!(Build::for_profile(&high).max_drop, Build::default().max_drop);
}

#[test]
fn a_gap_is_jumped_only_by_a_jump_that_clears_it() {
    use crate::movement::MovementProfile;
    let high = MovementProfile::new(4.0, 0.77, 2.0);
    let low = MovementProfile::new(2.2, 1.0, 2.0);
    // A gap of 1.0 is past Halo 2's reach (0.8) and inside the high jump's.
    let wide = [(0.0, 0.0, 2.0, 2.0, 0.0), (3.0, 0.0, 5.0, 2.0, 0.0)];
    assert!(kinds(&linked_under(&wide, &MovementProfile::default()), 0, 1).is_empty());
    assert!(kinds(&linked_under(&wide, &high), 0, 1).contains(&Kind::Jump));
    // A gap of 0.6 is Halo 2's and not the low jump's.
    let narrow = [(0.0, 0.0, 2.0, 2.0, 0.0), (2.6, 0.0, 4.6, 2.0, 0.0)];
    assert!(kinds(&linked_under(&narrow, &MovementProfile::default()), 0, 1).contains(&Kind::Jump));
    assert!(kinds(&linked_under(&narrow, &low), 0, 1).is_empty());
}

#[test]
fn a_ledge_is_jumped_onto_standing_only_by_a_jump_that_tops_it() {
    use crate::movement::MovementProfile;
    let high = MovementProfile::new(4.0, 0.77, 2.0);
    let low = MovementProfile::new(2.2, 1.0, 2.0);
    // 0.9 up is past Halo 2's jump and under the high one.
    let tall = [(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 3.0, 2.0, 0.9)];
    assert!(!kinds(&linked_under(&tall, &MovementProfile::default()), 0, 1).contains(&Kind::Jump));
    assert!(kinds(&linked_under(&tall, &high), 0, 1).contains(&Kind::Jump));
    // 0.5 up is a standing jump for Halo 2 and not for the low one.
    let sill = [(0.0, 0.0, 2.0, 2.0, 0.0), (2.0, 0.0, 2.3, 2.0, 0.5)];
    assert!(kinds(&linked_under(&sill, &MovementProfile::default()), 0, 1).contains(&Kind::Jump));
    assert!(!kinds(&linked_under(&sill, &low), 0, 1).contains(&Kind::Jump));
}

#[test]
fn a_wide_vehicle_is_refused_a_narrow_passage_a_narrow_one_takes() {
    let polys = vec![
        floor_quad(0.0, 0.0, 0.0, 4.0, 4.0),
        floor_quad(4.0, 1.6, 0.0, 2.0, 0.8),
        floor_quad(6.0, 0.0, 0.0, 4.0, 4.0),
        floor_quad(0.0, 4.0, 0.0, 10.0, 4.0),
    ];
    let edge = |from, to, a, b| Edge {
        from,
        to,
        a,
        b,
        kind: Kind::Walk,
    };
    let nav = NavMesh::new(
        polys,
        vec![
            edge(0, 1, [4.0, 1.6, 0.0], [4.0, 2.4, 0.0]),
            edge(1, 2, [6.0, 1.6, 0.0], [6.0, 2.4, 0.0]),
            edge(0, 3, [0.0, 4.0, 0.0], [4.0, 4.0, 0.0]),
            edge(3, 2, [6.0, 4.0, 0.0], [10.0, 4.0, 0.0]),
        ],
    );
    let m = crate::cache::MapData {
        places: Default::default(),
        nav,
        walls: Walls::default(),
    };
    let (start, end) = ([2.0, 2.0, 0.0], [8.0, 2.0, 0.0]);
    // A vehicle sized by its collision box (the model's half-width and
    // height), as the reader gives it: 1.2 wide, or 0.15.
    let sized = |hull: [f32; 2]| {
        let mut v = crate::vehicle::Vehicle {
            id: 1,
            class: crate::vehicle::Class::Jeep,
            position: start,
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            health: 1.0,
            alternate_fire: false,
            hull: None,
            gun: None,
            on: None,
            seats: Vec::new(),
        };
        v.hull = Some(hull);
        v.spec()
    };
    let (wide, narrow) = (sized([1.2, 1.4]), sized([0.15, 0.4]));
    let path = |spec: crate::vehicle::Spec| {
        VehiclePaths::default().vehicle_path(&m, 1, start, end, spec.half_width, spec.height)
    };
    // The wide one goes round by the open road, the narrow one straight
    // through the gap.
    assert_eq!(path(wide).unwrap(), [[2.0, 4.0, 0.0], [8.0, 4.0, 0.0], end]);
    assert_ne!(path(narrow), path(wide));
}

/// A `side` × `side` grid of 2-unit floors, and one island floor far off.
fn grid_and_island(side: usize) -> NavMesh {
    let mut quads = Vec::new();
    for i in 0..side {
        for j in 0..side {
            let (x, y) = (2.0 * i as f32, 2.0 * j as f32);
            quads.push((x, y, x + 2.0, y + 2.0, 0.0));
        }
    }
    quads.push((100.0, 100.0, 102.0, 102.0, 0.0));
    floors(&quads)
}

/// The memo of a search that ran out (`Reach`) gives the answers the
/// searches give, and a timing of the plan it saves: the micro bench for
/// docs/live/bots/notes (a failed foot plan re-asked every tick).
#[test]
fn a_reach_memo_answers_as_the_searches_do() {
    let m = grid_and_island(16);
    let island = [101.0, 101.0, 0.0];
    let start = [1.0, 1.0, 0.0];
    let far = [31.0, 31.0, 0.0];
    let mut reach = Reach::default();
    assert!(!m.ruled_out(&reach, start, island), "nothing noted yet");
    assert_eq!(m.path_noting(start, island, &mut reach), None);
    assert!(m.ruled_out(&reach, start, island));
    // A reachable goal is not ruled out, and its path is the plain one.
    assert!(!m.ruled_out(&reach, start, far));
    assert_eq!(m.path_noting(start, far, &mut reach), m.path(start, far));
    // From another start the memo says nothing.
    assert!(!m.ruled_out(&reach, [5.0, 5.0, 0.0], island));
    // Every polygon, answered from the memo, as a corridor search answers.
    let s = m.locate(start, 1.0).unwrap();
    for i in 0..m.polys.len() as u32 {
        assert_eq!(m.reaches(s, i, &mut reach), m.corridor(s, i).is_some(), "poly {i}");
    }
    // Another mesh with the same start index is not this one's.
    let other = grid_and_island(16);
    assert!(!other.ruled_out(&reach, start, island));
    reach.clear();
    assert!(!m.ruled_out(&reach, start, island));

    // The bench: the same failed plan, searched and ruled out.
    let n = 200;
    let t = std::time::Instant::now();
    for _ in 0..n {
        assert_eq!(m.path(start, island), None);
    }
    let searched = t.elapsed();
    assert_eq!(m.path_noting(start, island, &mut reach), None);
    let t = std::time::Instant::now();
    for _ in 0..n {
        assert!(m.ruled_out(&reach, start, island));
    }
    let ruled = t.elapsed();
    eprintln!(
        "bench: a failed plan over {} polygons: searched {:.1} µs, ruled out {:.2} µs",
        m.polys.len(),
        searched.as_secs_f64() * 1e6 / n as f64,
        ruled.as_secs_f64() * 1e6 / n as f64,
    );
}

#[test]
fn the_in_map_count_counts_the_flags() {
    let mut m = grid_and_island(3);
    let n = m.polys.len();
    assert_eq!((m.in_map_count(), m.out_of_map_count()), (n, 0));
    let flags: Vec<bool> = (0..n).map(|i| i % 3 == 0).collect();
    let out = flags.iter().filter(|&&o| o).count();
    m.set_out_of_map(flags);
    assert_eq!((m.in_map_count(), m.out_of_map_count()), (n - out, out));
}
