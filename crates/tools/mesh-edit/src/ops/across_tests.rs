//! A cut where no ring of four-sided faces runs: a plane through each face
//! it meets, which is what cuts a disc level.

use crate::fixtures::{self, Caps};
use crate::math::{cross, length, sub};
use crate::{EdgeId, Mesh, MeshError, MeshOp, OpResult, PlaneStart, SelectMode, VertId};

fn ok(m: &mut Mesh, op: MeshOp) -> OpResult {
    let result = m.apply(&op).unwrap_or_else(|e| panic!("{op:?} failed: {e}"));
    m.assert_valid();
    result
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn close3(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| close(a[i], b[i]))
}

fn edge(m: &Mesh, a: u32, b: u32) -> EdgeId {
    m.find_edge(VertId(a), VertId(b)).unwrap_or_else(|| panic!("no edge {a}-{b}"))
}

/// V - E + F.
fn euler(m: &Mesh) -> i64 {
    let (v, e, f) = m.counts();
    v as i64 - e as i64 + f as i64
}

/// The corner at `p`.
fn at(m: &Mesh, p: [f32; 3]) -> u32 {
    m.vert_ids().find(|&x| close3(m.position(x), p)).unwrap_or_else(|| panic!("no corner at {p:?}")).0
}

/// All its faces made triangles, as a disc's are.
fn triangles(mut m: Mesh) -> Mesh {
    ok(&mut m, MeshOp::Mode { mode: SelectMode::Face });
    ok(&mut m, MeshOp::SelectAll);
    ok(&mut m, MeshOp::Triangulate);
    m
}

fn all_triangles(m: &Mesh) -> bool {
    m.face_ids().all(|f| m.face_len(f) == 3)
}

fn area(m: &Mesh) -> f32 {
    m.face_ids()
        .map(|f| {
            let p = m.face_positions(f);
            (1..p.len() - 1).map(|i| 0.5 * length(cross(sub(p[i], p[0]), sub(p[i + 1], p[0])))).sum::<f32>()
        })
        .sum()
}

#[test]
fn a_cut_goes_across_triangles_from_the_picked_side_to_the_far_one() {
    let mut m = triangles(fixtures::grid(3, 1, 1.0));
    // The end of the strip: the cut runs down its length.
    let e = edge(&m, at(&m, [0.0; 3]), at(&m, [0.0, 1.0, 0.0]));
    let y = if m.position(m.edge_verts(e)[0])[1] == 0.0 { 0.25 } else { 0.75 };
    let kinds: Vec<_> = m.face_ids().map(|f| (m.face_material(f), m.face_group(f))).collect();
    let r = ok(&mut m, MeshOp::LoopCut { edge: e, cuts: 1, factor: 0.25 });
    // Four sides standing across and three diagonals.
    assert_eq!(r.new_verts.len(), 7);
    assert_eq!(m.face_count(), 6 * 3);
    assert!(all_triangles(&m), "a cut triangle is triangles");
    assert!(close(area(&m), 3.0));
    assert_eq!(euler(&m), 1);
    assert!(r.new_verts.iter().all(|&v| close(m.position(v)[1], y)));
    assert_eq!(m.selection().mode(), SelectMode::Edge);
    assert_eq!(m.selection().edges().count(), 6);
    assert!(m.face_ids().all(|f| kinds.contains(&(m.face_material(f), m.face_group(f)))));
    // The same cut beside it works again.
    let rest = edge(&m, at(&m, [0.0, y, 0.0]), at(&m, [0.0, if y < 0.5 { 1.0 } else { 0.0 }, 0.0]));
    ok(&mut m, MeshOp::LoopCut { edge: rest, cuts: 1, factor: 0.5 });
    assert_eq!(m.selection().edges().count(), 9);
    assert!(all_triangles(&m));
    assert!(close(area(&m), 3.0));
}

/// The new corners have what the whole face had there.
#[test]
fn a_cut_across_triangles_keeps_coordinates_normals_and_material() {
    let mut m = triangles(fixtures::cylinder(8, 1, 1.0, 2.0, Caps::Open));
    ok(&mut m, MeshOp::SetMaterial { material: 7 });
    let e = edge(&m, 0, 8);
    let r = ok(&mut m, MeshOp::LoopCut { edge: e, cuts: 1, factor: 0.25 });
    // Round the tube and back: eight sides and eight diagonals.
    assert_eq!(r.new_verts.len(), 16);
    assert_eq!(m.selection().edges().count(), 16);
    assert_eq!(euler(&m), 0);
    let z = m.position(r.new_verts[0])[2];
    for f in m.face_ids().collect::<Vec<_>>() {
        assert_eq!(m.face_material(f), 7);
        let poly = m.face_poly(f);
        for (k, &x) in poly.verts.iter().enumerate() {
            if !r.new_verts.contains(&x) {
                continue;
            }
            let (c, p) = (poly.corners[k], m.position(x));
            assert!(close(p[2], z));
            assert!(close(c.uv[1], z / 2.0), "uv {:?}", c.uv);
            assert!(close(c.lightmap[1], z / 4.0), "lightmap {:?}", c.lightmap);
            assert!(close(length(c.normal), 1.0));
            assert!(c.normal[0] * p[0] + c.normal[1] * p[1] > 0.9, "normal {:?} at {p:?}", c.normal);
        }
    }
}

#[test]
fn several_cuts_across_triangles_are_spaced_evenly() {
    let mut m = triangles(fixtures::cube(2.0));
    let lo = m.vert_ids().map(|v| m.position(v)[2]).fold(f32::INFINITY, f32::min);
    let upright = m.edge_ids().find(|&e| {
        let [a, b] = m.edge_verts(e).map(|v| m.position(v));
        close(a[0], b[0]) && close(a[1], b[1])
    });
    ok(&mut m, MeshOp::LoopCut { edge: upright.unwrap(), cuts: 3, factor: 0.5 });
    assert!(all_triangles(&m));
    assert!(crate::seal::seal(&[&m]).is_sealed());
    assert!(close(area(&m), 24.0));
    let picked: Vec<f32> = m.selection().edges().map(|e| m.position(m.edge_verts(e)[0])[2]).collect();
    for z in [0.5, 1.0, 1.5] {
        // Two for each of the four sides, one a triangle.
        assert_eq!(picked.iter().filter(|&&p| close(p, lo + z)).count(), 8, "at {z}: {picked:?}");
    }
}

/// Right through corners that are there, and along sides that are there:
/// no sliver is made, and the cut goes on past them.
#[test]
fn a_cut_through_a_corner_goes_on_past_it() {
    let sheet = || triangles(fixtures::grid(2, 2, 1.0));
    let mut m = sheet();
    ok(&mut m, MeshOp::CutAcross { normal: [0.0, 1.0, 0.0], cuts: vec![PlaneStart { point: [0.0, 1.0, 0.0], from: vec![[0.0, 1.0, 0.0]] }] });
    assert_eq!(m.counts(), sheet().counts());
    assert_eq!(m.selection().edges().count(), 2, "the two sides in line are the cut");
    // Aslant, through the middle corner.
    let mut m = sheet();
    ok(&mut m, MeshOp::CutAcross { normal: [1.0, -2.0, 0.0], cuts: vec![PlaneStart { point: [1.0, 1.0, 0.0], from: vec![[0.0, 0.5, 0.0]] }] });
    assert!(all_triangles(&m));
    assert!(close(area(&m), 4.0));
    assert!(m.vert_ids().any(|v| close3(m.position(v), [2.0, 1.5, 0.0])), "the cut stopped at the corner");
    let short = m.edge_ids().map(|e| m.edge_verts(e).map(|v| m.position(v))).any(|[a, b]| close3(a, b));
    assert!(!short, "a corner beside the corner");
}

/// A sheet under the one that is cut stays whole.
#[test]
fn a_cut_takes_only_the_faces_it_comes_to() {
    let mut m = triangles(fixtures::grid(2, 1, 1.0));
    ok(&mut m, MeshOp::Duplicate { offset: [0.0, 0.0, 3.0] });
    let e = edge(&m, at(&m, [0.0; 3]), at(&m, [0.0, 1.0, 0.0]));
    let r = ok(&mut m, MeshOp::LoopCut { edge: e, cuts: 1, factor: 0.5 });
    assert!(r.new_verts.iter().all(|&v| close(m.position(v)[2], 0.0)));
    let nowhere = MeshOp::CutAcross { normal: [0.0, 1.0, 0.0], cuts: vec![PlaneStart { point: [0.5; 3], from: vec![[9.0; 3]] }] };
    let before = m.clone();
    assert_eq!(m.apply(&nowhere).unwrap_err(), MeshError::NothingToCut);
    assert_eq!(m, before);
}

/// Where three faces meet on one edge the cut stops, and the faces past it
/// get the corner, so nothing opens.
#[test]
fn a_cut_stops_at_an_edge_with_three_faces_and_leaves_no_gap() {
    let mut m = triangles(fixtures::fin());
    let spine = m.edge_ids().find(|&e| m.edge_face_count(e) == 3).expect("the fin's spine");
    let way = |m: &Mesh, e| {
        let [a, b] = m.edge_verts(e).map(|v| m.position(v));
        sub(b, a)
    };
    let along = way(&m, spine);
    let open = |m: &Mesh| m.edge_ids().filter(|&e| m.edge_face_count(e) == 1).count();
    let outer = m.edge_ids().find(|&e| e != spine && length(cross(way(&m, e), along)) < 1e-4);
    let was = open(&m);
    ok(&mut m, MeshOp::LoopCut { edge: outer.unwrap(), cuts: 1, factor: 0.5 });
    assert!(all_triangles(&m));
    assert_eq!(open(&m), was + 1, "only the side it started at became two");
}

/// A triangle that gained a corner on one side has four, and no ring.
#[test]
fn a_triangle_with_a_corner_on_its_side_is_not_a_ring() {
    let mut m = triangles(fixtures::grid(1, 1, 1.0));
    let e = edge(&m, at(&m, [0.0; 3]), at(&m, [0.0, 1.0, 0.0]));
    ok(&mut m, MeshOp::SplitEdge { edge: e, points: vec![[0.0, 0.5, 0.0]] });
    let half = edge(&m, at(&m, [0.0; 3]), at(&m, [0.0, 0.5, 0.0]));
    assert!(!m.has_cut_ring(half));
    ok(&mut m, MeshOp::LoopCut { edge: half, cuts: 1, factor: 0.5 });
    assert!(close(area(&m), 1.0));
}
