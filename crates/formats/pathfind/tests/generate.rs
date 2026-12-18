//! Generator, comparison and block-tree tests on invented collision
//! geometry. The disc test at the end is #[ignore] and reads the user's own
//! disc (H2_DISC or disc/halo2.iso); nothing from it is stored.
use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
use map::{CacheType, FourCC, Map};
use pathfind::compare::compare;
use pathfind::generate::{Options, generate, generate_with_surfaces, surface_edges};
use pathfind::geom::{V3, is_convex_xy, newell};
use std::io::Cursor;

#[path = "../examples/common/disc.rs"]
#[allow(dead_code)]
mod disc;
use tags::collision::{Bsp, Edge, Plane, Surface, Vertex};
use tags::geometry::TagView;
use tags::pathfinding::{PathfindingData, Ref, RefTarget};

/// A collision BSP from polygons, with edges shared the way the engine's
/// ring rule expects: an edge's left surface walks it start -> end.
fn bsp_from(points: &[V3], polys: &[&[u16]]) -> Bsp {
    let mut bsp = Bsp {
        vertices: points
            .iter()
            .map(|&p| Vertex { point: p, edge: 0 })
            .collect(),
        ..Bsp::default()
    };
    let mut ring_edges: Vec<Vec<usize>> = Vec::new();
    for (s, poly) in polys.iter().enumerate() {
        let pts: Vec<V3> = poly.iter().map(|&i| points[usize::from(i)]).collect();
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
                    bsp.edges.push(Edge {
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

/// Two floor squares sharing an edge, a wall, a 63° slope, and a separate
/// raised floor square.
fn level() -> Bsp {
    let p = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [2.0, 0.0, 1.0],
        [2.0, 1.0, 1.0],
        [-1.0, 0.0, -2.0],
        [-1.0, 1.0, -2.0],
        [5.0, 5.0, 3.0],
        [6.0, 5.0, 3.0],
        [6.0, 6.0, 3.0],
        [5.0, 6.0, 3.0],
    ];
    bsp_from(
        &p,
        &[
            &[0, 1, 2, 3],
            &[1, 4, 5, 2],
            &[5, 4, 6, 7],
            &[0, 3, 9, 8],
            &[10, 11, 12, 13],
        ],
    )
}

#[test]
fn ring_observer_sees_nonwalkable_surfaces_in_collision_order() {
    let mut bsp = level();
    let invalid = Surface { first_edge: u16::MAX, ..bsp.surfaces[0] };
    bsp.surfaces.push(invalid);
    let opts = Options::default();
    let expected: Vec<_> = (0..bsp.surfaces.len())
        .filter_map(|surface| surface_edges(&bsp, surface))
        .collect();
    let mut rings = Vec::new();
    let data = generate_with_surfaces(&bsp, 0, 0, &opts, |ring| rings.push(ring.to_vec())).unwrap();
    assert_eq!(data, generate(&bsp, 0, 0, &opts).unwrap());
    assert_eq!(expected.len(), 5);
    assert_eq!(rings, expected);
    assert_eq!(data.sectors.len(), 3);
}

#[test]
fn walkable_surfaces_become_linked_sectors() {
    let bsp = level();
    assert!(bsp.validate(1).is_empty(), "{:?}", bsp.validate(1));
    let pf = generate(&bsp, 3, 0xdead_beef, &Options::default()).unwrap();
    assert_eq!(pf.sectors.len(), 3, "two floor squares and the raised one");
    assert_eq!(pf.refs.len(), bsp.surfaces.len());
    assert_eq!(pf.refs[0].target(), RefTarget::Sector(0));
    assert_eq!(pf.refs[1].target(), RefTarget::Sector(1));
    assert_eq!(pf.refs[2], Ref::NONE, "wall");
    assert_eq!(pf.refs[3], Ref::NONE, "63 degree slope");
    assert_eq!(pf.refs[4].target(), RefTarget::Sector(2));
    // 4 + 4 + 4 edges, one shared.
    assert_eq!(pf.links.len(), 11);
    let two_sided: Vec<_> = pf
        .links
        .iter()
        .filter(|l| l.left_sector != u16::MAX && l.right_sector != u16::MAX)
        .collect();
    assert_eq!(two_sided.len(), 1);
    assert_eq!(
        (two_sided[0].left_sector, two_sided[0].right_sector),
        (0, 1)
    );
    assert!(pf.validate(Some(bsp.surfaces.len())).is_empty());
    assert_eq!(pf.instance_refs, vec![0xffff; 3]);
    assert_eq!(pf.checksum, 0xdead_beef);
    for s in 0..pf.sectors.len() {
        let poly: Vec<V3> = pf
            .sector_polygon(s)
            .unwrap()
            .iter()
            .map(|&v| pf.vertices[v])
            .collect();
        assert_eq!(poly.len(), 4);
        assert!(
            is_convex_xy(&poly, true),
            "sector {s} is convex and CCW from above"
        );
    }
    // The shared floor is one component; the raised square is apart.
    let c = pathfind::compare::components(&pf);
    assert_eq!(c[0], c[1]);
    assert_ne!(c[0], c[2]);
}

#[test]
fn slope_limit_is_an_option() {
    let bsp = level();
    let steep = Options {
        min_normal_z: 0.4,
        ..Options::default()
    };
    let pf = generate(&bsp, 0, 0, &steep).unwrap();
    assert_eq!(pf.sectors.len(), 4);
    assert_eq!(pf.refs[3].target(), RefTarget::Sector(2));
    assert!(pf.validate(Some(bsp.surfaces.len())).is_empty());
}

#[test]
fn comparing_with_itself_is_perfect_and_a_hole_is_seen() {
    let bsp = level();
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    let m = compare(&bsp, &pf, &pf);
    assert_eq!(m.coverage(), 1.0);
    assert_eq!(m.excess(), 0.0);
    assert_eq!((m.misplaced_a, m.misplaced_b), (0, 0));
    assert_eq!(m.reach_agreement(), 1.0);
    assert_eq!(m.connect_both, 1);

    // Drop the second floor square's ref: its area is retail-only.
    let mut holed = pf.clone();
    holed.refs[1] = Ref::NONE;
    let m = compare(&bsp, &pf, &holed);
    assert!((m.coverage() - 2.0 / 3.0).abs() < 1e-6, "{}", m.coverage());
}

/// Lay a `Block` tree out the way the builder documents it, by putting it in
/// a built map and reading the BSP back through `map::Map`.
fn round_trip(pf: &PathfindingData) -> PathfindingData {
    let cc = |s: &[u8; 4]| FourCC(*s);
    let mut set = TagSet::new(CacheType::Campaign, "pf", "invented\\scenarios\\pf");
    for g in [b"matg", b"scnr", b"sbsp", b"ltmp"] {
        set.add_group(cc(g), None, None);
    }
    set.strings = vec![Some(String::new())];
    let globals = set
        .add_tag(
            cc(b"matg"),
            "globals\\globals",
            TagPayload::Built(Block::zeroed(0x40)),
        )
        .unwrap();
    let scenario = set
        .add_tag(cc(b"scnr"), "invented\\scenarios\\pf", TagPayload::Empty)
        .unwrap();
    let mut sbsp = Block::zeroed(0x240);
    sbsp.block(0xc4, 1, pathfind::build::element(pf).unwrap());
    let bsp = set
        .add_tag(cc(b"sbsp"), "invented\\pf", TagPayload::Built(sbsp))
        .unwrap();
    let lightmap = set
        .add_tag(
            cc(b"ltmp"),
            "invented\\pf",
            TagPayload::Built(Block::zeroed(0x10)),
        )
        .unwrap();
    let section = set.add_bsp(bsp, Some(lightmap));
    let mut d = Block::zeroed(0x44);
    for (o, field) in [
        (0, BspField::FileOffset),
        (4, BspField::Size),
        (8, BspField::Address),
    ] {
        d.fixup(o, FixupKind::Bsp { section, field });
    }
    d.tag_id(0x14, bsp).tag_id(0x1c, lightmap);
    let mut scen = Block::zeroed(0x3e0);
    scen.block(0x210, 1, d);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scen);
    set.scenario = scenario;
    set.globals = globals;
    let (bytes, _) = set.build().unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let location = map.tag(bsp).unwrap().location.unwrap();
    let payload = map.read_tag_bytes(bsp).unwrap();
    let native = PathfindingData::from_sbsp(&TagView::new(&payload, location.address)).unwrap();
    let read = PathfindingData::read(&mut map, bsp).unwrap();
    assert_eq!(read, native);
    read.expect("pathfinding element present")
}

#[test]
fn generated_data_survives_the_map_builder() {
    let bsp = level();
    let pf = generate(&bsp, 2, 0x1234_5678, &Options::default()).unwrap();
    let back = round_trip(&pf);
    assert_eq!(back, pf);
    assert!(back.validate(Some(bsp.surfaces.len())).is_empty());
}

#[test]
fn trimming_keeps_the_chosen_sectors_and_their_rings() {
    use pathfind::trim::{NONE, keep_sectors};
    let bsp = level();
    let pf = generate(&bsp, 2, 9, &Options::default()).unwrap();
    assert_eq!(pf.sectors.len(), 3);
    // Keeping everything changes nothing.
    assert_eq!(keep_sectors(&pf, &[true; 3]).unwrap().0, pf);
    // Drop the second floor square (surface 1).
    let (kept, sector_of) = keep_sectors(&pf, &[true, false, true]).unwrap();
    assert_eq!(sector_of, [0, NONE, 1]);
    let problems = kept.validate(Some(bsp.surfaces.len()));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(kept.sectors.len(), 2);
    // The first square's four sides and the raised square's four; the
    // dropped square's own three sides and four corners go.
    assert_eq!(kept.links.len(), 8);
    assert_eq!(kept.vertices.len(), 8);
    // The side the two squares shared is one-sided now, its dropped side
    // looping on itself.
    let shared: Vec<_> = kept
        .links
        .iter()
        .enumerate()
        .filter(|(_, l)| (l.left_sector, l.right_sector) == (0, NONE))
        .collect();
    assert!(!shared.is_empty());
    for (i, l) in shared {
        assert_eq!(usize::from(l.reverse_link), i);
    }
    // One ref per collision surface; the dropped square's is none.
    assert_eq!(kept.refs.len(), pf.refs.len());
    assert_eq!(kept.refs[0], Ref::sector(0));
    assert_eq!(kept.refs[1], Ref::NONE);
    assert_eq!(kept.refs[4], Ref::sector(1));
    assert_eq!(kept.instance_refs, pf.instance_refs);
    assert_eq!(kept.checksum, 9);
    assert_eq!(round_trip(&kept), kept);
    // Every flag cleared leaves no sectors and every ref none.
    let (none, _) = keep_sectors(&pf, &[false; 3]).unwrap();
    assert!(none.sectors.is_empty() && none.links.is_empty() && none.vertices.is_empty());
    assert!(none.refs.iter().all(|&r| r == Ref::NONE));
    // A flag per sector, and generated data only.
    assert!(keep_sectors(&pf, &[true; 2]).is_err());
}

/// A `w` by `h` grid of unit floor squares at height `z(x, y)` per cell
/// corner, every square sharing its sides with its neighbours.
fn grid(w: u16, h: u16, z: impl Fn(u16, u16) -> f32) -> Bsp {
    let mut points = Vec::new();
    for y in 0..=h {
        for x in 0..=w {
            points.push([f32::from(x), f32::from(y), z(x, y)]);
        }
    }
    let at = |x: u16, y: u16| y * (w + 1) + x;
    let polys: Vec<Vec<u16>> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| vec![at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)])
        .collect();
    let refs: Vec<&[u16]> = polys.iter().map(Vec::as_slice).collect();
    bsp_from(&points, &refs)
}

/// What generated data costs in tag memory (pathfinding.md, "Trimming"):
/// the parts merging changes.
fn bytes(pf: &PathfindingData) -> usize {
    8 * pf.sectors.len() + 16 * pf.links.len() + 12 * pf.vertices.len() + 4 * pf.refs.len()
}

/// Every sector's polygon is convex and counter-clockwise from above, and
/// every surface's ref finds a sector holding the surface's middle.
fn sound(pf: &PathfindingData, bsp: &Bsp) {
    let problems = pf.validate(Some(bsp.surfaces.len()));
    assert!(problems.is_empty(), "{problems:?}");
    for s in 0..pf.sectors.len() {
        let poly: Vec<V3> = pf
            .sector_polygon(s)
            .unwrap()
            .iter()
            .map(|&v| pf.vertices[v])
            .collect();
        assert!(poly.len() <= pathfind::merge::MAX_RING, "sector {s}");
        assert!(is_convex_xy(&poly, true), "sector {s}");
    }
    for (surface, r) in pf.refs.iter().enumerate() {
        let RefTarget::Sector(s) = r.target() else { continue };
        let ring = surface_edges(bsp, surface).unwrap();
        let mid = ring.iter().fold([0.0f32; 2], |m, &(_, v)| {
            let p = bsp.vertices[v].point;
            [m[0] + p[0] / ring.len() as f32, m[1] + p[1] / ring.len() as f32]
        });
        assert_eq!(pf.sector_for_surface(surface, mid[0], mid[1]), Some(s));
        let poly: Vec<V3> = pf
            .sector_polygon(s as usize)
            .unwrap()
            .iter()
            .map(|&v| pf.vertices[v])
            .collect();
        assert!(pathfind::geom::contains_xy(&poly, mid[0], mid[1]), "surface {surface}");
    }
}

#[test]
fn coplanar_neighbours_merge_into_one_convex_sector() {
    use pathfind::merge::coplanar;
    let bsp = grid(3, 3, |_, _| 0.0);
    let pf = generate(&bsp, 0, 7, &Options::default()).unwrap();
    assert_eq!((pf.sectors.len(), pf.links.len()), (9, 24));
    let (merged, sector_of) = coplanar(&pf).unwrap();
    // One 3 by 3 square: its twelve unit sides, the twelve corners on
    // them; the twelve inner sides and four inner corners go.
    assert_eq!(merged.sectors.len(), 1);
    assert_eq!(merged.links.len(), 12);
    assert_eq!(merged.vertices.len(), 12);
    assert_eq!(sector_of, [0; 9]);
    assert!(merged.refs.iter().all(|&r| r == Ref::sector(0)));
    assert!(merged.links.iter().all(|l| l.right_sector == pathfind::trim::NONE));
    sound(&merged, &bsp);
    assert_eq!(merged.checksum, 7);
    assert_eq!(round_trip(&merged), merged);
    assert_eq!(bytes(&pf) - bytes(&merged), 8 * 8 + 16 * 12 + 12 * 4);
    // Merging again changes nothing.
    assert_eq!(coplanar(&merged).unwrap().0, merged);
}

#[test]
fn a_merge_stops_at_a_bend_a_concave_union_and_the_ring_cap() {
    use pathfind::merge::{MAX_RING, coplanar};
    // The two floor squares of `level` merge; the raised square stays.
    let bsp = level();
    let pf = generate(&bsp, 3, 0, &Options::default()).unwrap();
    let (merged, sector_of) = coplanar(&pf).unwrap();
    assert_eq!(sector_of, [0, 0, 1]);
    assert_eq!(merged.sectors.len(), 2);
    sound(&merged, &bsp);
    // A crease: the east half rises at 10 degrees, so the halves stay apart.
    let rise = 10f32.to_radians().tan();
    let bsp = grid(4, 1, |x, _| if x > 2 { (f32::from(x) - 2.0) * rise } else { 0.0 });
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    let (merged, sector_of) = coplanar(&pf).unwrap();
    assert_eq!(sector_of, [0, 0, 1, 1]);
    sound(&merged, &bsp);
    // An L of three squares: two merge, the third would make it concave.
    let points = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [2.0, 1.0, 0.0],
        [0.0, 2.0, 0.0],
        [1.0, 2.0, 0.0],
    ];
    let bsp = bsp_from(&points, &[&[0, 1, 4, 3], &[1, 2, 5, 4], &[3, 4, 7, 6]]);
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    let (merged, _) = coplanar(&pf).unwrap();
    assert_eq!(merged.sectors.len(), 2);
    sound(&merged, &bsp);
    // A long strip: each merged sector stays within the ring cap.
    let bsp = grid(20, 1, |_, _| 0.0);
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    let (merged, sector_of) = coplanar(&pf).unwrap();
    assert!(merged.sectors.len() > 1);
    assert!(merged.sectors.len() < pf.sectors.len());
    // Merged sectors are runs of the strip, in order.
    assert!(sector_of.windows(2).all(|w| w[1] == w[0] || w[1] == w[0] + 1));
    assert_eq!(MAX_RING, 16);
    sound(&merged, &bsp);
    assert!(bytes(&merged) < bytes(&pf));
    // Trimmed data with a hole merges around it.
    let bsp = grid(3, 3, |_, _| 0.0);
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    let mut keep = [true; 9];
    keep[4] = false;
    let (trimmed, _) = pathfind::trim::keep_sectors(&pf, &keep).unwrap();
    let (merged, _) = coplanar(&trimmed).unwrap();
    assert!(merged.sectors.len() >= 2 && merged.sectors.len() < 8);
    sound(&merged, &bsp);
}

#[test]
fn the_builder_refuses_undescribed_children() {
    let bsp = level();
    let mut pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    pf.object_refs
        .push(vec![0; PathfindingData::OBJECT_REF_SIZE]);
    assert!(pathfind::build::element(&pf).is_err());
    pf.object_refs.clear();
    pf.user_hints[0][0x18] = 1;
    assert!(pathfind::build::element(&pf).is_err());
}

#[test]
fn malformed_rings_are_skipped_not_walked_forever() {
    let mut bsp = level();
    // Break surface 0's ring: its first edge now points at a stranger.
    let e = usize::from(bsp.surfaces[0].first_edge);
    bsp.edges[e].forward_edge = bsp.surfaces[4].first_edge;
    let pf = generate(&bsp, 0, 0, &Options::default()).unwrap();
    assert_eq!(pf.sectors.len(), 2);
    assert_eq!(pf.refs[0], Ref::NONE);
    assert!(pf.validate(Some(bsp.surfaces.len())).is_empty());
}

/// Retail levels: generated data is valid and covers the retail walkable
/// area. Run with `cargo test -p pathfind -- --ignored`.
#[test]
#[ignore = "reads the user's own disc"]
fn retail_levels_are_covered() {
    for (name, min_coverage) in [
        ("01a_tutorial", 0.99),
        ("03a_oldmombasa", 0.99),
        ("05a_deltaapproach", 0.99),
    ] {
        let mut map = disc::open_map(name).unwrap();
        let n = disc::scenario_bsps(&mut map).unwrap().len();
        for i in 0..n {
            let (bsp, retail, _, _) = disc::load_bsp(&mut map, i).unwrap();
            let Some(retail) = retail else { continue };
            assert!(
                retail
                    .sectors
                    .iter()
                    .enumerate()
                    .all(|(s, _)| retail.sector_ring(s).is_some())
            );
            let g = generate(
                &bsp,
                retail.instance_refs.len(),
                retail.checksum,
                &Options::default(),
            )
            .unwrap();
            assert!(
                g.validate(Some(bsp.surfaces.len())).is_empty(),
                "{name} {i}"
            );
            let m = compare(&bsp, &retail, &g);
            assert!(m.coverage() >= min_coverage, "{name} {i}: {}", m.coverage());
            assert_eq!(m.misplaced_b, 0, "{name} {i}");
            assert_eq!(round_trip(&g), g);
        }
    }
}

#[test]
fn cutting_a_two_sided_link_makes_two_one_sided_links_and_keeps_both_rings() {
    use pathfind::trim::{NONE, cut_links};
    // Three squares in a row: two shared sides.
    let bsp = grid(3, 1, |_, _| 0.0);
    let pf = generate(&bsp, 0, 4, &Options::default()).unwrap();
    assert_eq!(pf.sectors.len(), 3);
    assert_eq!(pf.links.len(), 10);
    let two_sided: Vec<usize> = (0..pf.links.len())
        .filter(|&i| pf.links[i].left_sector != NONE && pf.links[i].right_sector != NONE)
        .collect();
    assert_eq!(two_sided.len(), 2);

    // Nothing flagged changes nothing, and a flag on a one-sided link is ignored.
    assert_eq!(cut_links(&pf, &vec![false; pf.links.len()]), pf);
    let one_sided = (0..pf.links.len()).find(|i| !two_sided.contains(i)).unwrap();
    let mut only = vec![false; pf.links.len()];
    only[one_sided] = true;
    assert_eq!(cut_links(&pf, &only), pf);

    // Cut the first shared side.
    let mut cut = vec![false; pf.links.len()];
    cut[two_sided[0]] = true;
    let cut_pf = cut_links(&pf, &cut);
    assert_eq!(cut_pf.links.len(), 11);
    assert_eq!(cut_pf.vertices, pf.vertices);
    assert_eq!(cut_pf.sectors.len(), 3);
    assert_eq!(cut_pf.refs, pf.refs);
    let problems = cut_pf.validate(Some(bsp.surfaces.len()));
    assert!(problems.is_empty(), "{problems:?}");
    // Both sectors still walk the same polygon they did.
    for s in 0..3 {
        assert_eq!(cut_pf.sector_polygon(s), pf.sector_polygon(s), "sector {s}");
    }
    // The cut side is two links now, each with one sector and the old
    // vertices; the unused side loops on the link itself.
    let old = pf.links[two_sided[0]];
    let left = cut_pf.links[two_sided[0]];
    let right = cut_pf.links[10];
    assert_eq!((left.left_sector, left.right_sector), (old.left_sector, NONE));
    assert_eq!((right.left_sector, right.right_sector), (NONE, old.right_sector));
    for l in [left, right] {
        assert_eq!((l.vertex1, l.vertex2), (old.vertex1, old.vertex2));
    }
    assert_eq!(usize::from(left.reverse_link), two_sided[0]);
    assert_eq!(usize::from(right.forward_link), 10);
    // The other shared side is untouched.
    assert_eq!(cut_pf.links[two_sided[1]], pf.links[two_sided[1]]);
    assert_eq!(round_trip(&cut_pf), cut_pf);

    // Cutting every link leaves no two-sided link and closed rings.
    let all = cut_links(&pf, &vec![true; pf.links.len()]);
    assert_eq!(all.links.len(), 12);
    assert!(all.links.iter().all(|l| (l.left_sector == NONE) != (l.right_sector == NONE)));
    let problems = all.validate(Some(bsp.surfaces.len()));
    assert!(problems.is_empty(), "{problems:?}");
    for s in 0..3 {
        assert_eq!(all.sector_polygon(s), pf.sector_polygon(s), "sector {s}");
    }
}

#[test]
fn corridor_keeps_a_native_round_trip_and_separates_stacked_floors() {
    use pathfind::corridor::{from_quads, walk};
    use pathfind::trim::cut_links;

    let quad = |x: f32, a, b| [[x, -1., a], [x + 4., -1., b], [x + 4., 1., b], [x, 1., a]];
    let surfaces = [
        quad(28., 0., 0.),
        quad(32., 0., 0.),
        quad(36., 0., 2.),
        quad(40., 2., 2.),
        quad(40., 0., 0.),
    ];
    let pf = from_quads(&surfaces).unwrap();
    assert_eq!(round_trip(&pf), pf);
    assert_eq!(pf.links.len(), 17);
    assert_eq!(pf.sector_for_surface(3, 42., 0.), Some(3));
    assert_eq!(pf.sector_for_surface(4, 42., 0.), Some(4));
    assert_eq!(walk(&pf, &[0, 1, 2, 3], 1.1).unwrap(), [0, 1, 2, 3]);
    assert_eq!(walk(&pf, &[3, 2, 1, 0], 1.1).unwrap(), [3, 2, 1, 0]);
    assert!(walk(&pf, &[3, 4], 1.1).is_err());
    assert!(walk(&pf, &[0, 1], 2.1).is_err());

    // A cleanly cut portal leaves every ring valid. Connectivity must
    // actually be checked, even when the table passes validation.
    let cut: Vec<_> = pf
        .links
        .iter()
        .map(|l| l.left_sector == 1 && l.right_sector == 2)
        .collect();
    let split = cut_links(&pf, &cut);
    assert!(split.validate(Some(5)).is_empty());
    assert!(walk(&split, &[0, 1, 2, 3], 1.1).is_err());
    assert!(walk(&split, &[3, 2, 1, 0], 1.1).is_err());

    let mut missing = pf;
    missing.refs[2] = Ref::NONE;
    assert!(walk(&missing, &[0, 1, 2, 3], 1.1).is_err());
}

#[test]
fn corridor_rejects_bad_support_and_never_welds_a_gap() {
    use pathfind::corridor::{from_quads, walk};

    let a = [[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]];
    let b = a.map(|[x, y, z]| [x + 2., y, z + 0.001]);
    let separated = from_quads(&[a, b]).unwrap();
    assert!(walk(&separated, &[0, 1], 1.).is_err());
    assert!(from_quads(&[a, a]).is_err());
    let mut bad = a;
    bad[3][2] = 0.25;
    assert!(from_quads(&[bad]).is_err());
    bad[3][2] = f32::NAN;
    assert!(from_quads(&[bad]).is_err());
    assert!(from_quads(&[a.map(|[x, y, _]| [x, y, 2. * x])]).is_err());
}

#[test]
fn incursion_rebases_every_flight_and_rejects_a_severed_portal() {
    use pathfind::incursion::{OFFSETS, append, flight, tables};
    let mut pad = level();
    let prefix = pad.clone();
    append(&mut pad).unwrap();
    assert_eq!(&pad.edges[..prefix.edges.len()], prefix.edges.as_slice());
    assert_eq!(
        &pad.vertices[..prefix.vertices.len()],
        prefix.vertices.as_slice()
    );
    assert_eq!(pad.surfaces.len(), prefix.surfaces.len() + 240);
    assert_eq!(pad.edges.len(), prefix.edges.len() + 820);
    let pf = round_trip(&tables(&pad, 19).unwrap());
    let mut used = std::collections::HashSet::new();
    for index in 1..=4 {
        for y in OFFSETS {
            let f = flight(&pf, index, y).unwrap();
            assert!(
                f.surfaces
                    .iter()
                    .all(|&s| usize::from(s) >= prefix.surfaces.len())
            );
            assert!(f.sectors.iter().all(|&s| used.insert(s)));
        }
    }
    assert_eq!(used.len(), 200);
    for index in 1..=4 {
        let join = pathfind::incursion::join(&pf, index).unwrap();
        assert_eq!(
            usize::from(join.surfaces[0]),
            prefix.surfaces.len() + 200 + 2 * usize::from(index - 1)
        );
        assert!(join.sectors.iter().all(|&s| used.insert(s)));
        let [a, b] = join.surfaces.map(usize::from);
        for route in [[a, b], [b, a]] {
            assert!(pathfind::corridor::walk(&pf, &route, 2.).is_ok());
            assert!(pathfind::corridor::walk(&pf, &route, 2.01).is_err());
        }
        let cut = pf.links.iter().map(|l| {
            [l.left_sector, l.right_sector] == join.sectors
        }).collect::<Vec<_>>();
        let broken = pathfind::trim::cut_links(&pf, &cut);
        assert!(pathfind::incursion::join(&broken, index).is_err());
        assert!(flight(&broken, index, 23).is_ok());
    }
    let f = flight(&pf, 4, -62).unwrap();
    let cut = pf
        .links
        .iter()
        .map(|link| link.left_sector == f.sectors[1] && link.right_sector == f.sectors[2])
        .collect::<Vec<_>>();
    let broken = pathfind::trim::cut_links(&pf, &cut);
    assert!(flight(&broken, 4, -62).is_err());
    assert!(flight(&broken, 1, 23).is_ok());
    pad.surfaces.last_mut().unwrap().flags = 1;
    assert!(tables(&pad, 19).is_err());
}

#[test]
fn incursion_beaches_have_one_local_portal_and_mirrored_posts_after_the_roads() {
    use pathfind::incursion::{append, beach, beach_index, beach_posts, tables};
    let mut pad = level();
    let first = pad.surfaces.len() + 208;
    append(&mut pad).unwrap();
    let pf = round_trip(&tables(&pad, 19).unwrap());
    for (i, y) in [(0, 56), (5, -56), (1, 23), (2, i32::MIN)] {
        assert!(beach_index(i, y).is_none());
        assert!(beach_posts(i, y).is_err());
        assert!(beach(&pf, i, y).is_err());
    }
    let mut used = std::collections::HashSet::new();
    for i in 1..=4 {
        for y in [56, -56] {
            let b = beach(&pf, i, y).unwrap();
            let ordinal = 2 * usize::from(i - 1) + usize::from(y < 0);
            assert_eq!(beach_index(i, y), Some(ordinal));
            let west = first + 2 * ordinal;
            assert_eq!(b.surfaces.map(usize::from), [west, west + 1]);
            assert!(b.sectors.iter().all(|&s| used.insert(s)));
            let x = 352. + 256. * f32::from(i - 1);
            let side = y.signum() as f32;
            assert_eq!(
                b.posts,
                [
                    [x - 4., side * 382., 2.5],
                    [x + 4., side * 382., 2.5],
                    [x - 2.5, side * 379.5, 2.5],
                    [x + 2.5, side * 379.5, 2.5],
                ]
            );
            for (j, [u, v, z]) in b.posts.into_iter().enumerate() {
                let q = b.quads[j % 2];
                assert!(u > q[0][0] && u < q[1][0] && v > q[0][1] && v < q[3][1]);
                assert!(q.iter().all(|corner| corner[2] == z));
            }
            let cut = pf
                .links
                .iter()
                .map(|l| [l.left_sector, l.right_sector] == b.sectors)
                .collect::<Vec<_>>();
            assert_eq!(cut.iter().filter(|&&c| c).count(), 1);
            let broken = pathfind::trim::cut_links(&pf, &cut);
            assert!(beach(&broken, i, y).is_err());
            assert!(beach(&broken, i, -y).is_ok());
            // A legal portal on the opposite bank must not pass binding.
            let mut swapped = pf.clone();
            let other = beach(&pf, i, -y).unwrap();
            for j in 0..2 {
                swapped.refs.swap(west + j, usize::from(other.surfaces[j]));
            }
            assert!(beach(&swapped, i, y).is_err());
        }
    }
    assert_eq!(used.len(), 16);
}

#[test]
fn incursion_camps_follow_every_beach_with_one_portal_on_the_patch_seam() {
    use pathfind::incursion::{
        BEACHES, CAMP_Z, append, beach, camp, camp_index, camp_posts, tables,
    };
    let mut pad = level();
    let first = pad.surfaces.len() + 208 + 2 * BEACHES;
    append(&mut pad).unwrap();
    let pf = round_trip(&tables(&pad, 19).unwrap());
    for (i, y) in [(0, 56), (5, -56), (1, 23), (2, i32::MIN)] {
        assert!(camp_index(i, y).is_none());
        assert!(camp_posts(i, y).is_err());
        assert!(camp(&pf, i, y).is_err());
    }
    let mut used = std::collections::HashSet::new();
    for i in 1..=4 {
        for y in [56, -56] {
            let b = beach(&pf, i, y).unwrap();
            let c = camp(&pf, i, y).unwrap();
            let ordinal = camp_index(i, y).unwrap();
            assert_eq!(c.surfaces.map(usize::from), [first + 2 * ordinal, first + 2 * ordinal + 1]);
            assert!(b.sectors.iter().chain(&c.sectors).all(|&s| used.insert(s)));
            // The quads meet on a patch seam and stay in one patch row.
            let x = 352. + 256. * f32::from(i - 1);
            assert_eq!(c.quads[0][1][0], x + 32.);
            assert_eq!((c.quads[0][1][0] / 32.).fract(), 0.);
            let side = y.signum() as f32;
            let rows: Vec<_> = c.quads[0].iter().map(|q| (q[1] / 32.).floor()).collect();
            assert!(rows.iter().all(|&r| r == (side * 416.5 / 32.).floor()), "{rows:?}");
            // Guards stand on the seaward half, nearer the landing.
            assert!(c.posts[0][1].abs() < c.posts[2][1].abs());
            for (j, [u, v, z]) in c.posts.into_iter().enumerate() {
                assert_eq!(z, CAMP_Z);
                let q = c.quads[j % 2];
                assert!(u > q[0][0] + 0.5 && u < q[1][0] - 0.5);
                assert!(v > q[0][1] + 0.5 && v < q[3][1] - 0.5);
                assert!(q.iter().all(|corner| corner[2] == z));
            }
            let cut = pf
                .links
                .iter()
                .map(|l| [l.left_sector, l.right_sector] == c.sectors)
                .collect::<Vec<_>>();
            assert_eq!(cut.iter().filter(|&&c| c).count(), 1);
            let broken = pathfind::trim::cut_links(&pf, &cut);
            assert!(camp(&broken, i, y).is_err());
            assert!(beach(&broken, i, y).is_ok());
        }
    }
    assert_eq!(used.len(), 32);
}
#[test]
fn corridor_refuses_guest_overflow_before_mutating_the_pad() {
    let mut pad = level();
    pad.planes.resize(0x8000, Plane([0., 0., 1., 0.]));
    let before = pad.clone();
    assert!(pathfind::incursion::append(&mut pad).is_err());
    assert_eq!(pad, before);
}
