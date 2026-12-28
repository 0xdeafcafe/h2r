//! The compiler on invented shapes: the engine's own walks against the
//! polygons it was given.

use tags::collision::Child;

use crate::fixtures::{Brute, Rng, box_portals, boxes, brute, cave, cliff, cube, hills, l_room, ramp, ruin, sheet};
use crate::query::{locate, vector};
use crate::{Error, Limits, Options, Polygon, TWO_SIDED, build, build_with, verify};

fn compile(polys: &[Polygon]) -> crate::Compiled {
    let c = build(polys).expect("compiles");
    let problems = verify::check(&c.bsp, 4);
    assert!(problems.is_empty(), "{problems:#?}");
    c
}

/// `count` random segments in `[lo, hi]`: every one the brute force can
/// call gives the same first hit (polygon and fraction) through the
/// engine's vector test, and no closed shape lets a segment into solid
/// unreported. Returns how many hit.
fn segments_match(polys: &[Polygon], lo: [f32; 3], hi: [f32; 3], seed: u64, count: usize) -> usize {
    let c = compile(polys);
    let mut rng = Rng(seed);
    let (mut called, mut hits) = (0, 0);
    for i in 0..count {
        let (a, b) = (rng.point(lo, hi), rng.point(lo, hi));
        let want = brute(polys, a, b);
        if want == Brute::Unsure {
            continue;
        }
        called += 1;
        let trace = vector(&c.bsp, a, b);
        match (want, trace.hit) {
            (Brute::Clear, None) => {}
            (Brute::Hit(t, poly), Some(h)) => {
                hits += 1;
                assert_eq!(
                    c.surface_source[h.surface], poly,
                    "segment {i} {a:?} -> {b:?}: surface {} is polygon {}, brute force hit {poly}",
                    h.surface, c.surface_source[h.surface]
                );
                assert!(
                    (f64::from(h.t) - t).abs() < 1e-4,
                    "segment {i}: t {} against {t}",
                    h.t
                );
            }
            (want, got) => panic!("segment {i} {a:?} -> {b:?}: brute force {want:?}, walk {got:?}"),
        }
        assert!(
            trace.missed.is_empty(),
            "segment {i} {a:?} -> {b:?} entered solid unreported: {:?}",
            trace.missed
        );
    }
    assert!(called > count / 2, "only {called} of {count} segments could be called");
    hits
}

#[test]
fn a_box_compiles_valid_and_walks() {
    let c = compile(&cube([-1.0; 3], [1.0; 3]));
    let b = &c.bsp;
    // Welded: eight corners, twelve edges each between two faces.
    assert_eq!((b.surfaces.len(), b.vertices.len(), b.edges.len()), (6, 8, 12));
    assert!(b.edges.iter().all(|e| e.right_surface != u16::MAX));
    assert_eq!(b.planes.len(), 6);
    // Inside is solid, outside open.
    assert_eq!(locate(b, [0.0; 3]), None);
    assert!(locate(b, [3.0, 0.0, 0.0]).is_some());
    // Each ring comes back in its input winding.
    for (s, poly) in cube([-1.0; 3], [1.0; 3]).iter().enumerate() {
        let ring = crate::query::ring(b, s);
        let k = ring.iter().position(|p| *p == poly.points[0]).expect("first corner on the ring");
        let turned: Vec<_> = (0..ring.len()).map(|i| ring[(k + i) % ring.len()]).collect();
        assert_eq!(turned, poly.points);
    }
}

#[test]
fn random_segments_match_brute_force_on_a_box() {
    let hits = segments_match(&cube([-1.0; 3], [1.0; 3]), [-3.0; 3], [3.0; 3], 1, 3000);
    assert!(hits > 100, "{hits}");
}

#[test]
fn random_segments_match_brute_force_in_a_concave_room() {
    let room = l_room();
    let hits = segments_match(&room, [-1.0, -1.0, -1.0], [5.0, 5.0, 4.0], 2, 3000);
    assert!(hits > 100, "{hits}");
    // The reflex corner's outside is solid, the room open.
    let c = compile(&room);
    assert_eq!(locate(&c.bsp, [3.0, 3.0, 1.0]), None);
    assert!(locate(&c.bsp, [1.0, 3.0, 1.0]).is_some());
    assert!(locate(&c.bsp, [3.0, 1.0, 1.0]).is_some());
}

#[test]
fn random_segments_match_brute_force_on_a_ramp() {
    let hits = segments_match(&ramp(), [-1.0, -1.0, -1.0], [5.0, 3.0, 3.0], 3, 3000);
    assert!(hits > 100, "{hits}");
}

#[test]
fn random_segments_match_brute_force_on_a_two_sided_sheet() {
    let hits = segments_match(&sheet(), [-1.0, -1.0, -1.0], [3.0, 3.0, 3.0], 4, 3000);
    assert!(hits > 100, "{hits}");
    let c = compile(&sheet());
    // No solid anywhere; both sides' leaves carry the flag.
    assert!(locate(&c.bsp, [1.0, 1.0, 0.5]).is_some());
    assert!(locate(&c.bsp, [1.0, 1.0, 1.5]).is_some());
    assert!(c.bsp.leaves.iter().all(|l| l.flags & 1 == 1));
    assert!(c.bsp.surfaces.iter().all(|s| s.flags & TWO_SIDED != 0));
}

#[test]
fn two_sided_sheets_back_to_back_are_each_seen_from_their_own_side() {
    // As the disc's levels draw an invisible cliff: every sheet twice, the
    // second wound the other way, on corners of its own.
    let mut polys = sheet();
    let up = polys.len();
    for i in 0..up {
        let mut back = polys[i].clone();
        back.points.reverse();
        polys.push(back);
    }
    let c = compile(&polys);
    assert!(c.bsp.leaves.iter().all(|l| l.flags & 1 == 1));
    let hit = |a, b| c.surface_source[vector(&c.bsp, a, b).hit.expect("a sheet is in the way").surface];
    for [x, y] in [[0.7, 0.3], [0.3, 0.7], [1.5, 0.5], [0.5, 1.5]] {
        let (above, below) = ([x, y, 2.0], [x, y, 0.0]);
        let (from_above, from_below) = (hit(above, below), hit(below, above));
        assert!(from_above < up, "({x}, {y}) from above: {from_above}");
        assert_eq!(from_below, from_above + up, "({x}, {y}) from below");
    }
    // One a side is what a tree can tell apart: a third is still refused.
    polys.push(polys[0].clone());
    assert!(matches!(build(&polys).unwrap_err(), Error::Overlap { .. }));
}

#[test]
fn a_wall_under_a_two_sided_pair_stays_solid_and_is_met_as_the_pair() {
    // A climbable box drawn round a solid one, as on Headlong.
    let mut polys = cube([-1.0; 3], [1.0; 3]);
    let mut front = polys[5].clone().two_sided();
    front.material = 1;
    let mut back = front.clone();
    back.points.reverse();
    polys.extend([front, back]);
    let c = compile(&polys);
    assert!(locate(&c.bsp, [0.1, 0.2, 0.0]).is_none(), "the box is solid");
    let hit = vector(&c.bsp, [0.1, 0.2, 3.0], [0.1, 0.2, 0.0]).hit.expect("the top");
    assert_eq!(c.surface_source[hit.surface], 6);
}

#[test]
fn a_surface_with_no_material_is_no_problem() {
    let mut polys = cube([-1.0; 3], [1.0; 3]);
    polys[2].material = crate::NO_MATERIAL;
    let bsp = build(&polys).unwrap().bsp;
    assert!(verify::invalid(&bsp, 1).is_empty());
    polys[2].material = 1;
    let bsp = build(&polys).unwrap().bsp;
    assert_eq!(verify::invalid(&bsp, 1).len(), 1);
}

#[test]
fn every_reference_is_on_its_leafs_side_and_every_centroid_walks_home() {
    // `compile` runs `verify::check`; here a broken BSP must fail it.
    let mut c = build(&l_room()).unwrap();
    assert!(verify::check(&c.bsp, 4).is_empty());
    let r = c.bsp.refs.first_mut().unwrap();
    r.plane ^= 0x8000;
    let problems = verify::check(&c.bsp, 4);
    assert!(problems.iter().any(|p| p.contains("not on its path's side")), "{problems:#?}");

    let mut c = build(&sheet()).unwrap();
    c.bsp.leaves[0].flags = 0;
    let problems = verify::check(&c.bsp, 4);
    assert!(problems.iter().any(|p| p.contains("flag bit 0")), "{problems:#?}");
}

#[test]
fn a_ring_of_twelve_is_split_into_rings_of_eight_or_fewer() {
    // A twelve-sided prism: two twelve-gon caps and twelve sides.
    let n = 12;
    let at = |k: usize, z: f32| {
        let a = k as f32 / n as f32 * std::f32::consts::TAU;
        [a.cos() * 2.0, a.sin() * 2.0, z]
    };
    let mut polys = vec![
        Polygon::new((0..n).map(|k| at(k, 1.0)).collect(), 0),
        Polygon::new((0..n).rev().map(|k| at(k, -1.0)).collect(), 0),
    ];
    for k in 0..n {
        let j = (k + 1) % n;
        polys.push(Polygon::new(vec![at(k, -1.0), at(j, -1.0), at(j, 1.0), at(k, 1.0)], 0));
    }
    let c = compile(&polys);
    assert_eq!(c.report.split, vec![0, 1]);
    assert_eq!(c.bsp.surfaces.len(), 2 * 2 + n);
    assert!((0..c.bsp.surfaces.len()).all(|s| c.bsp.surface_ring(s).len() <= 8));
    segments_match(&polys, [-3.0; 3], [3.0; 3], 5, 1500);
}

#[test]
fn a_bent_or_concave_polygon_is_triangulated_and_a_degenerate_one_dropped() {
    let mut polys = cube([-1.0; 3], [1.0; 3]);
    // The top bent: one corner lifted.
    polys[5].points[2][2] += 0.1;
    polys.push(Polygon::new(vec![[5.0, 0.0, 0.0], [5.0, 0.0, 0.0], [6.0, 0.0, 0.0]], 0));
    let c = build(&polys).unwrap();
    assert_eq!(c.report.triangulated, vec![5]);
    assert_eq!(c.report.dropped, vec![6]);
    assert_eq!(c.bsp.surfaces.len(), 5 + 2);
    assert!(verify::check(&c.bsp, 1).is_empty());
}

#[test]
fn nothing_to_compile_is_refused() {
    assert_eq!(build(&[]).unwrap_err(), Error::Empty);
    let flat = Polygon::new(vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], 0);
    assert_eq!(build(&[flat]).unwrap_err(), Error::Empty);
    let bad = Polygon::new(vec![[0.0; 3], [f32::NAN, 0.0, 0.0], [0.0, 1.0, 0.0]], 0);
    assert_eq!(build(&[bad]).unwrap_err(), Error::NonFinite(0));
}

#[test]
fn overlapping_coplanar_polygons_are_refused() {
    let mut polys = cube([-1.0; 3], [1.0; 3]);
    let top = polys[5].clone();
    polys.push(top);
    assert!(matches!(build(&polys).unwrap_err(), Error::Overlap { .. }));
}

#[test]
fn counts_past_the_packed_fields_are_refused() {
    let limited = |polys: &[Polygon], f: fn(&mut Limits)| {
        let mut opts = Options::default();
        f(&mut opts.limits);
        build_with(polys, &opts).unwrap_err()
    };
    let room = l_room();
    let n = room.len();
    let too_big = |e: Error| match e {
        Error::TooBig { what, .. } => what,
        e => panic!("{e:?}"),
    };
    assert_eq!(
        limited(&room, |l| l.surfaces = 3),
        Error::TooBig { what: "surface", value: n, max: 3 }
    );
    assert_eq!(too_big(limited(&room, |l| l.vertices = 4)), "vertex");
    assert_eq!(too_big(limited(&room, |l| l.planes = 2)), "plane");
    assert_eq!(too_big(limited(&room, |l| l.edges = 5)), "edge");
    assert_eq!(too_big(limited(&room, |l| l.nodes = 2)), "3D node");
    assert_eq!(too_big(limited(&room, |l| l.leaves = 1)), "leaf");
    assert_eq!(too_big(limited(&room, |l| l.refs = 1)), "2D reference");
    assert_eq!(too_big(limited(&room, |l| l.leaf_refs = 0)), "leaf 2D reference");
    // The sheet's open leaves each reach its four pieces through 2D nodes.
    assert!(!build(&sheet()).unwrap().bsp.nodes_2d.is_empty());
    assert_eq!(too_big(limited(&sheet(), |l| l.nodes_2d = 0)), "2D node");
    // Halo 2's limits are what its fields hold: the last leaf is not the
    // 24-bit "none", the last surface not the 2D tree's.
    let h = Limits::HALO2;
    assert_ne!(Child::Leaf(h.leaves as u32 - 1).raw24(), Child::None.raw24());
    assert_ne!(Child::Node(h.nodes as u32 - 1).raw24(), Child::None.raw24());
    assert_eq!(h.surfaces - 1, 0x7ffe);
    assert_eq!(h.planes - 1, 0x7fff);
    assert_eq!(h.leaf_refs, u8::MAX as usize);
}

#[test]
fn one_plane_serves_both_faces_of_a_thin_wall() {
    // Two boxes face to face share the plane x = 1 from both sides.
    let mut polys = cube([-1.0; 3], [1.0; 3]);
    polys.extend(cube([1.0, -1.0, -1.0], [3.0, 1.0, 1.0]));
    let c = build(&polys).unwrap();
    let on = |s: usize| (c.bsp.surfaces[s].plane & 0x7fff, c.bsp.surfaces[s].plane & 0x8000 != 0);
    let (p1, f1) = on(1); // first box's +x
    let (p2, f2) = on(6); // second box's -x
    assert_eq!(p1, p2);
    assert_ne!(f1, f2);
    assert!(verify::check(&c.bsp, 1).is_empty());
}

#[test]
fn stage_blocks_are_the_encoded_blocks_by_name() {
    let c = compile(&ramp());
    let staged = crate::coll::stage_blocks(&c.bsp);
    let names: Vec<_> = staged.iter().map(|b| b.name).collect();
    assert_eq!(names, crate::coll::BLOCK_NAMES);
    let enc = c.bsp.encode_blocks(0);
    let body: Vec<u8> = staged.iter().flat_map(|b| b.bytes.iter().copied()).collect();
    assert_eq!(&enc[tags::collision::BSP_BLOCKS_SIZE..], &body[..]);
    assert_eq!(staged[5].count as usize, c.bsp.surfaces.len());
    for (b, stride) in staged.iter().zip(tags::collision::BSP_STRIDES) {
        assert_eq!(b.bytes.len(), b.count as usize * stride, "{}", b.name);
    }
    // And they decode back to the BSP.
    let enc = c.bsp.encode_blocks(0x1000_0000);
    assert_eq!(
        tags::collision::Bsp::decode_blocks(&enc, 0x1000_0000, 0).unwrap(),
        c.bsp
    );
}

#[test]
fn a_structure_takes_references_past_sixteen_bits() {
    let past = 0x1_0000;
    assert!(matches!(
        Limits::HALO2.check("2D reference", past),
        Err(Error::TooBig { what: "2D reference", value: 0x1_0000, max: 0xffff })
    ));
    assert!(Limits::STRUCTURE.check("2D reference", past).is_ok());
    let last = tags::collision::LEAF_FIRST_LIMIT as usize - 1;
    assert!(Limits::STRUCTURE.check("2D reference", last).is_ok());
    assert!(Limits::STRUCTURE.check("2D reference", last + 1).is_err());
    // The other limits are Halo 2's.
    assert_eq!(Limits { refs: 0xffff, ..Limits::STRUCTURE }, Limits::HALO2);
}

/// Asserts the tree build gives what the reference build gives on
/// `polys` with `portals`: nodes, leaves, references, 2D nodes and every
/// kept point to the bit.
fn tree_matches_reference(polys: &[Polygon], portals: &[Vec<[f32; 3]>]) {
    let opts = Options::default();
    let prep = crate::prep::prepare(polys, portals, opts.weld).expect("prepares");
    let (mut ours, mut theirs) = (prep.clone(), prep);
    let got = crate::tree::build(&mut ours, &opts.limits).expect("builds");
    let want = crate::tree::reference::build(&mut theirs, &opts.limits).expect("reference builds");
    assert_eq!(ours.planes, theirs.planes);
    assert_eq!(got.nodes, want.nodes);
    assert_eq!(got.leaves, want.leaves);
    assert_eq!(got.refs, want.refs);
    assert_eq!(got.nodes_2d, want.nodes_2d);
    let bits = |pts: &[[f64; 3]]| -> Vec<[u64; 3]> { pts.iter().map(|p| p.map(f64::to_bits)).collect() };
    assert_eq!(got.kept.len(), want.kept.len());
    for (g, w) in got.kept.iter().zip(&want.kept) {
        assert_eq!(g.surfaces.len(), w.surfaces.len());
        for ((gp, gf), (wp, wf)) in g.surfaces.iter().zip(&w.surfaces) {
            assert_eq!(gf, wf);
            assert_eq!(bits(gp), bits(wp));
        }
        assert_eq!(g.splitters.len(), w.splitters.len());
        for ((gs, gp), (ws, wp)) in g.splitters.iter().zip(&w.splitters) {
            assert_eq!(gs, ws);
            assert_eq!(bits(gp), bits(wp));
        }
    }
}

#[test]
fn the_tree_matches_the_reference_build_on_the_fixtures() {
    for polys in [cube([0.0; 3], [1.0; 3]), l_room(), ramp(), sheet()] {
        tree_matches_reference(&polys, &[]);
    }
    let mut both = l_room();
    both.extend(cube([0.5, 0.5, 0.5], [1.5, 1.5, 1.5]));
    tree_matches_reference(&both, &[]);
}

#[test]
fn the_tree_matches_the_reference_build_on_a_level_of_boxes() {
    let polys = boxes(0x5eed_b0c5, 240);
    let c = build(&polys).expect("compiles");
    assert!(c.bsp.leaves.len() > 100, "{} leaves", c.bsp.leaves.len());
    tree_matches_reference(&polys, &[]);
    tree_matches_reference(&polys, &box_portals(240));
}

#[test]
fn the_tree_matches_the_reference_build_on_ground() {
    for polys in [hills(25), cliff(25), cave(16), ruin()] {
        tree_matches_reference(&polys, &[]);
    }
}

/// A convex polygon of 3 to 9 corners on a random plane about a random
/// centre scaled by `scale`, some corners doubled within 1e-10.
fn random_polygon(rng: &mut Rng, scale: f64) -> Vec<[f64; 3]> {
    let r = |rng: &mut Rng, lo: f32, hi: f32| f64::from(rng.range(lo, hi));
    let centre: [f64; 3] = std::array::from_fn(|_| r(rng, -1.0, 1.0) * scale);
    let n = unit([r(rng, -1.0, 1.0), r(rng, -1.0, 1.0), r(rng, -1.0, 1.0)]);
    let a = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = unit(cross(n, a));
    let v = cross(n, u);
    let count = 3 + (rng.next() % 7) as usize;
    let size = r(rng, 0.01, 3.0);
    let mut out = Vec::new();
    for i in 0..count {
        let t = (i as f64 + r(rng, 0.0, 0.8)) * std::f64::consts::TAU / count as f64;
        let p: [f64; 3] = std::array::from_fn(|k| centre[k] + size * (t.cos() * u[k] + t.sin() * v[k]));
        out.push(p);
        if rng.next() % 6 == 0 {
            out.push(p.map(|c| c + 3e-11));
        }
    }
    out
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    a.map(|c| c / l)
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A plane for `poly`: a random normal (or one on an axis) through a
/// corner or between corners, shifted by about `PLANE_EPS` or less, so
/// many corners land on the plane, near its tolerance or just past it.
fn random_plane(rng: &mut Rng, poly: &[[f64; 3]]) -> ([f64; 3], f64) {
    let r = |rng: &mut Rng, lo: f32, hi: f32| f64::from(rng.range(lo, hi));
    let n = match rng.next() % 4 {
        0 => [1.0, 0.0, 0.0],
        1 => [0.0, 0.0, -1.0],
        _ => unit([r(rng, -1.0, 1.0), r(rng, -1.0, 1.0), r(rng, -1.0, 1.0)]),
    };
    let eps = crate::geom::PLANE_EPS;
    let dists: Vec<f64> = poly.iter().map(|p| crate::geom::dot(n, *p)).collect();
    let pick = dists[(rng.next() as usize) % dists.len()];
    let base = match rng.next() % 5 {
        0 => pick,
        1 => (pick + dists[(rng.next() as usize) % dists.len()]) / 2.0,
        2 => dists.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        3 => dists.iter().copied().fold(f64::INFINITY, f64::min),
        _ => pick + r(rng, -1.0, 1.0) * 3.0,
    };
    let shift = [0.0, eps, -eps, eps * 0.999_999, -eps * 1.000_001, 2e-4, -2e-4, r(rng, -3e-4, 3e-4)];
    (n, base + shift[(rng.next() as usize) % shift.len()])
}

#[test]
fn split_and_clip_match_the_reference_to_the_bit() {
    use crate::geom::{self, reference};
    let bits = |pts: &[[f64; 3]]| -> Vec<[u64; 3]> { pts.iter().map(|p| p.map(f64::to_bits)).collect() };
    let mut rng = Rng(0x5911_7c11);
    let mut spare = Vec::new();
    for i in 0..20_000 {
        let scale = [1.0, 100.0, 5000.0][i % 3];
        let poly = random_polygon(&mut rng, scale);
        let (n, d) = random_plane(&mut rng, &poly);
        let (f, b) = geom::split(&poly, n, d);
        let (rf, rb) = reference::split(&poly, n, d);
        assert_eq!(bits(&f), bits(&rf), "front {i}");
        assert_eq!(bits(&b), bits(&rb), "back {i}");
        for side in [false, true] {
            let want = reference::clip(&poly, n, d, side);
            assert_eq!(bits(&geom::clip(&poly, n, d, side)), bits(&want), "clip {i}");
            geom::clip_into(&poly, n, d, side, &mut spare);
            assert_eq!(bits(&spare), bits(&want), "clip_into {i}");
        }
    }
}

#[test]
fn the_box_test_agrees_with_extent() {
    use crate::geom::{self, Bounds, Class};
    let mut rng = Rng(0xb0c5_e5e5);
    let (mut decided, mut near) = (0, 0);
    for i in 0..50_000 {
        let scale = [1.0, 100.0, 5000.0][i % 3];
        let poly = random_polygon(&mut rng, scale);
        let (n, d) = random_plane(&mut rng, &poly);
        let bounds = Bounds::of(&poly);
        let exact = geom::class(&poly, n, d);
        assert_eq!(bounds.class(&poly, n, d), exact, "{i}");
        let (lo, hi) = geom::extent(&poly, n, d);
        match bounds.side(n, d) {
            Some(true) => {
                decided += 1;
                assert!(lo > geom::PLANE_EPS && exact == Class::Front, "{i}: {lo} {hi}");
            }
            Some(false) => {
                decided += 1;
                assert!(hi < -geom::PLANE_EPS && exact == Class::Back, "{i}: {lo} {hi}");
            }
            None => {}
        }
        if lo.abs() <= 2.0 * geom::PLANE_EPS || hi.abs() <= 2.0 * geom::PLANE_EPS {
            near += 1;
        }
    }
    assert!(decided > 1_000, "the box decided only {decided}");
    assert!(near > 1_000, "only {near} polygons near their plane");
}

#[test]
fn settled_polygons_clip_to_themselves() {
    use crate::geom::{self, Bounds};
    let bits = |pts: &[[f64; 3]]| -> Vec<[u64; 3]> { pts.iter().map(|p| p.map(f64::to_bits)).collect() };
    let mut rng = Rng(0x5e77_1ed0);
    for i in 0..20_000 {
        let poly = random_polygon(&mut rng, [1.0, 100.0][i % 2]);
        let (n, d) = random_plane(&mut rng, &poly);
        let Some(side) = Bounds::of(&poly).side(n, d) else { continue };
        assert!(geom::clip(&poly, n, d, !side).is_empty(), "{i}");
        if geom::settled(&poly) {
            assert_eq!(bits(&geom::clip(&poly, n, d, side)), bits(&poly), "{i}");
        }
        let cut = geom::clip(&poly, n, d, side);
        assert_eq!(geom::settled_cut(&cut), geom::settled(&cut), "{i}");
    }
}
