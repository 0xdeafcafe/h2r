//! Retopology, unwrap and simplification (docs/tools/mesh-edit/modeling.md,
//! "Retopology, unwrap and LODs"): manifoldness kept, face budgets met,
//! boundaries and sharp edges kept, charts that do not overlap, and LOD
//! ratios.

mod common;

use common::*;
use mesh_edit::fixtures::{self, Caps};
use mesh_edit::{FaceId, Mesh, MeshError, MeshOp, SelectMode, Skin, edge_flags, triangulate};

fn all_faces(m: &mut Mesh) {
    ok(m, MeshOp::Mode { mode: SelectMode::Face });
    ok(m, MeshOp::SelectAll);
}

fn remesh_faces(n: u32) -> MeshOp {
    MeshOp::Remesh { edge_length: None, faces: Some(n), sharp: 30.0, iterations: 5 }
}

fn remesh_length(l: f32) -> MeshOp {
    MeshOp::Remesh { edge_length: Some(l), faces: None, sharp: 30.0, iterations: 5 }
}

/// Every face a triangle, every edge on two faces: a closed manifold.
fn assert_closed(m: &Mesh) {
    for e in m.edge_ids() {
        assert_eq!(m.edge_face_count(e), 2, "{e:?} is on {} faces", m.edge_face_count(e));
    }
}

/// Every edge on one or two faces, and each vertex's faces one fan.
fn assert_manifold(m: &Mesh) {
    for e in m.edge_ids() {
        let n = m.edge_face_count(e);
        assert!(n == 1 || n == 2, "{e:?} is on {n} faces");
    }
    for v in m.vert_ids() {
        let faces = m.vert_faces(v);
        let boundary = m.vert_edges(v).into_iter().filter(|&e| m.edge_face_count(e) == 1).count();
        assert!(boundary == 0 || boundary == 2, "{v:?} has {boundary} boundary edges");
        // One fan: the faces at v connect across edges at v.
        let mut seen = vec![faces[0]];
        let mut stack = vec![faces[0]];
        while let Some(f) = stack.pop() {
            for e in m.face_edges(f) {
                if !m.edge_verts(e).contains(&v) {
                    continue;
                }
                for g in m.edge_faces(e) {
                    if !seen.contains(&g) {
                        seen.push(g);
                        stack.push(g);
                    }
                }
            }
        }
        assert_eq!(seen.len(), faces.len(), "{v:?}'s faces are not one fan");
    }
}

fn radius(m: &Mesh) -> (f32, f32) {
    m.vert_ids().map(|v| {
        let p = m.position(v);
        (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt()
    }).fold((f32::INFINITY, 0.0f32), |(lo, hi), r| (lo.min(r), hi.max(r)))
}

#[test]
fn remesh_meets_a_face_budget_and_keeps_a_sphere_closed() {
    for target in [200u32, 1200] {
        let mut m = fixtures::sphere(24, 12, 1.0);
        all_faces(&mut m);
        let r = ok(&mut m, remesh_faces(target));
        let got = m.face_count();
        assert_eq!(r.faces, got);
        let off = (got as f32 - target as f32).abs() / target as f32;
        assert!(off <= 0.10, "{got} faces for a budget of {target}");
        assert!(m.face_ids().all(|f| m.face_len(f) == 3));
        assert_closed(&m);
        assert_manifold(&m);
        assert_eq!(euler(&m), 2, "still a sphere");
        let (lo, hi) = radius(&m);
        assert!(lo > 0.95 && hi < 1.0001, "on the surface: {lo}..{hi}");
        // The result is selected.
        assert_eq!(m.selection().faces().count(), got);
    }
}

#[test]
fn remesh_evens_edge_lengths() {
    let mut m = fixtures::sphere(32, 16, 1.0);
    all_faces(&mut m);
    ok(&mut m, remesh_length(0.2));
    let lengths: Vec<f32> = m
        .edge_ids()
        .map(|e| {
            let [a, b] = m.edge_verts(e);
            let (p, q) = (m.position(a), m.position(b));
            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
        })
        .collect();
    let mean = lengths.iter().sum::<f32>() / lengths.len() as f32;
    assert!((mean - 0.2).abs() < 0.05, "mean edge {mean}");
    let within = lengths.iter().filter(|&&l| l > 0.2 * 0.5 && l < 0.2 * 1.5).count();
    assert!(within as f32 >= 0.95 * lengths.len() as f32, "{within} of {} near the length", lengths.len());
}

#[test]
fn remesh_keeps_the_boundary() {
    let mut m = fixtures::grid(4, 4, 1.0);
    all_faces(&mut m);
    ok(&mut m, remesh_length(0.3));
    assert_manifold(&m);
    assert_eq!(euler(&m), 1, "still a disc");
    let mut perimeter = 0.0;
    for e in m.edge_ids().filter(|&e| m.edge_face_count(e) == 1) {
        let [a, b] = m.edge_verts(e);
        let (p, q) = (m.position(a), m.position(b));
        for x in [p, q] {
            let on = [x[0], x[1]].iter().any(|&c| c.abs() < 1e-5 || (c - 4.0).abs() < 1e-5);
            assert!(on, "boundary vertex {x:?} off the square");
        }
        perimeter += ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
    }
    assert!((perimeter - 16.0).abs() < 1e-3, "perimeter {perimeter}");
    for corner in [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]] {
        assert!(m.vert_ids().any(|v| close3(m.position(v), corner)), "corner {corner:?} kept");
    }
    assert!(m.vert_ids().all(|v| m.position(v)[2].abs() < 1e-5), "flat");
    assert!(m.face_count() > 2 * 16, "refined: {}", m.face_count());
}

#[test]
fn remesh_keeps_sharp_edges_and_materials() {
    let mut m = fixtures::cube(2.0);
    all_faces(&mut m);
    ok(&mut m, remesh_length(0.4));
    assert_closed(&m);
    assert_eq!(euler(&m), 2);
    // Every face lies flat on one side of the cube, with that side's
    // material (-z, +z, -y, +y, -x, +x are 0 to 5).
    for f in m.face_ids() {
        let n = m.face_normal(f);
        let axis = (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs())).unwrap();
        assert!(n[axis].abs() > 0.9999, "{f:?} bends across an edge: {n:?}");
        let side = 2 * [2, 1, 0][axis] + usize::from(n[axis] > 0.0);
        assert_eq!(m.face_material(f), side as u16, "{f:?} facing {n:?}");
        for v in m.face_verts(f) {
            let p = m.position(v);
            assert!((p[axis].abs() - 1.0).abs() < 1e-5, "{p:?} off its side");
        }
    }
    for i in 0..8 {
        let corner = [0, 1, 2].map(|k| if i >> k & 1 == 1 { 1.0 } else { -1.0 });
        assert!(m.vert_ids().any(|v| close3(m.position(v), corner)), "corner {corner:?} kept");
    }
    assert!(m.face_count() > 6 * 2 * 4, "refined: {}", m.face_count());
}

#[test]
fn remesh_of_part_leaves_the_rest() {
    let mut m = fixtures::grid(6, 6, 1.0);
    // The middle two by two cells.
    let middle: Vec<u32> = [14, 15, 20, 21].to_vec();
    select(&mut m, SelectMode::Face, &middle);
    let others: Vec<(FaceId, Vec<[f32; 3]>)> = m
        .face_ids()
        .filter(|f| !middle.contains(&f.0))
        .map(|f| (f, m.face_positions(f)))
        .collect();
    ok(&mut m, remesh_length(0.25));
    assert_manifold(&m);
    assert_eq!(euler(&m), 1);
    for (f, points) in others {
        assert!(m.is_face(f));
        assert_eq!(m.face_positions(f), points, "{f:?} moved");
    }
}

#[test]
fn remesh_refuses_what_it_cannot_do() {
    let mut m = fixtures::sphere(8, 4, 1.0);
    ok(&mut m, MeshOp::Mode { mode: SelectMode::Face });
    refused(&mut m, remesh_faces(100), MeshError::NothingSelected);
    ok(&mut m, MeshOp::SelectAll);
    let both = MeshOp::Remesh { edge_length: Some(0.1), faces: Some(10), sharp: 30.0, iterations: 5 };
    assert!(matches!(m.apply(&both), Err(MeshError::BadInput(_))));
    assert!(matches!(m.apply(&remesh_length(0.0)), Err(MeshError::BadInput(_))));
    assert!(matches!(m.apply(&remesh_length(1e-4)), Err(MeshError::BadInput(_))), "too many faces");
    let mut fin = fixtures::fin();
    all_faces(&mut fin);
    let before = fin.clone();
    assert!(matches!(fin.apply(&remesh_length(0.2)), Err(MeshError::BadInput(_))));
    assert_eq!(fin, before);
}

#[test]
fn simplify_meets_lod_ratios_and_keeps_the_shape() {
    let source = {
        let mut m = fixtures::sphere(32, 16, 1.0);
        all_faces(&mut m);
        ok(&mut m, MeshOp::Triangulate);
        m
    };
    let n = source.face_count();
    for ratio in [0.5f32, 0.25, 0.125] {
        let mut m = source.clone();
        all_faces(&mut m);
        ok(&mut m, MeshOp::Simplify { ratio: Some(ratio), faces: None });
        let want = (n as f32 * ratio).round() as usize;
        let got = m.face_count();
        assert!(got.abs_diff(want) <= 2.max(want / 50), "ratio {ratio}: {got} faces, want {want}");
        assert_closed(&m);
        assert_manifold(&m);
        assert_eq!(euler(&m), 2);
        let (lo, hi) = radius(&m);
        assert!(lo > 0.85 && hi < 1.05, "ratio {ratio}: radius {lo}..{hi}");
    }
    // A face count, and a count above the mesh's, which changes nothing.
    let mut m = source.clone();
    all_faces(&mut m);
    ok(&mut m, MeshOp::Simplify { ratio: None, faces: Some(100) });
    assert!(m.face_count().abs_diff(100) <= 2);
    let mut m = source.clone();
    all_faces(&mut m);
    ok(&mut m, MeshOp::Simplify { ratio: Some(1.0), faces: None });
    assert_eq!(m.face_count(), n);
    assert!(matches!(m.apply(&MeshOp::Simplify { ratio: Some(1.5), faces: None }), Err(MeshError::BadInput(_))));
}

#[test]
fn simplify_keeps_coordinates_skins_and_the_boundary() {
    // The grid again with every vert skinned.
    let grid = fixtures::grid(8, 8, 1.0);
    let mut skinned = Mesh::new();
    let ids: Vec<_> = grid.vert_ids().map(|v| skinned.add_vert(grid.position(v), Some(Skin::rigid(3)))).collect();
    for f in grid.face_ids() {
        let mut poly = grid.face_poly(f);
        poly.verts = poly.verts.iter().map(|v| ids[v.0 as usize]).collect();
        skinned.add_face(&poly).unwrap();
    }
    let mut m = skinned;
    all_faces(&mut m);
    let n = 2 * 64;
    ok(&mut m, MeshOp::Simplify { ratio: Some(0.25), faces: None });
    assert!(m.face_count().abs_diff(n / 4) <= 2, "{} faces", m.face_count());
    assert_manifold(&m);
    assert_eq!(euler(&m), 1);
    for v in m.vert_ids() {
        assert_eq!(m.skin(v), Some(Skin::rigid(3)));
    }
    // The grid's coordinates are its position over 8: resampled exactly.
    for f in m.face_ids() {
        for (v, c) in m.face_verts(f).into_iter().zip(m.face_corners(f)) {
            let p = m.position(v);
            assert!(close(c.uv[0], p[0] / 8.0) && close(c.uv[1], p[1] / 8.0), "{:?} at {p:?}", c.uv);
        }
    }
    let perimeter: f32 = m
        .edge_ids()
        .filter(|&e| m.edge_face_count(e) == 1)
        .map(|e| {
            let [a, b] = m.edge_verts(e);
            let (p, q) = (m.position(a), m.position(b));
            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
        })
        .sum();
    assert!((perimeter - 32.0).abs() < 1e-3, "perimeter {perimeter}");
}

/// Each face's texture triangles (corner indices into the face).
fn uv_triangles(m: &Mesh) -> Vec<[[f32; 2]; 3]> {
    let mut out = Vec::new();
    for f in m.face_ids() {
        let corners = m.face_corners(f);
        for [a, b, c] in triangulate(&m.face_positions(f)) {
            out.push([corners[a].uv, corners[b].uv, corners[c].uv]);
        }
    }
    out
}

fn area2(t: &[[f32; 2]; 3]) -> f32 {
    (t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[1][1] - t[0][1]) * (t[2][0] - t[0][0])
}

/// Whether two triangles' insides overlap (by separating axes, with a
/// little slack so shared edges and corners do not count).
fn overlap(a: &[[f32; 2]; 3], b: &[[f32; 2]; 3]) -> bool {
    for tri in [a, b] {
        for k in 0..3 {
            let (p, q) = (tri[k], tri[(k + 1) % 3]);
            let axis = [q[1] - p[1], p[0] - q[0]];
            let len = (axis[0] * axis[0] + axis[1] * axis[1]).sqrt();
            if len == 0.0 {
                continue;
            }
            let project = |t: &[[f32; 2]; 3]| {
                let d: Vec<f32> = t.iter().map(|v| (v[0] * axis[0] + v[1] * axis[1]) / len).collect();
                (d.iter().copied().fold(f32::INFINITY, f32::min), d.iter().copied().fold(f32::NEG_INFINITY, f32::max))
            };
            let (alo, ahi) = project(a);
            let (blo, bhi) = project(b);
            if ahi <= blo + 1e-6 || bhi <= alo + 1e-6 {
                return false;
            }
        }
    }
    true
}

fn assert_unwrapped(m: &Mesh) {
    let tris = uv_triangles(m);
    for t in &tris {
        assert!(area2(t) > 0.0, "a flipped or flat chart triangle {t:?}");
        for p in t {
            assert!((-1e-6..=1.0 + 1e-6).contains(&p[0]) && (-1e-6..=1.0 + 1e-6).contains(&p[1]), "{p:?} outside 0 to 1");
        }
    }
    for i in 0..tris.len() {
        for j in i + 1..tris.len() {
            assert!(!overlap(&tris[i], &tris[j]), "{:?} overlaps {:?}", tris[i], tris[j]);
        }
    }
}

#[test]
fn unwrap_a_cube_into_six_charts_without_overlap() {
    let mut m = fixtures::cube(2.0);
    all_faces(&mut m);
    let counts = m.counts();
    ok(&mut m, MeshOp::UvUnwrap { angle: 66.0, margin: 0.01 });
    assert_eq!(m.counts(), counts, "topology unchanged");
    assert_eq!(m.selection().faces().count(), 6, "selection unchanged");
    assert_unwrapped(&m);
    // Six equal squares: each side its own chart, all at one scale.
    let areas: Vec<f32> = m
        .face_ids()
        .map(|f| uv_triangles_of(&m, f).iter().map(|t| area2(t) * 0.5).sum())
        .collect();
    for a in &areas {
        assert!((a - areas[0]).abs() < 1e-4 * areas[0].max(1e-6), "{areas:?}");
    }
    assert!(m.edge_ids().all(|e| m.edge_flags(e) & edge_flags::SEAM != 0), "every edge a seam");
}

fn uv_triangles_of(m: &Mesh, f: FaceId) -> Vec<[[f32; 2]; 3]> {
    let corners = m.face_corners(f);
    triangulate(&m.face_positions(f)).into_iter().map(|[a, b, c]| [corners[a].uv, corners[b].uv, corners[c].uv]).collect()
}

#[test]
fn unwrap_a_cylinder_into_discs_without_overlap() {
    for (caps, angle) in [(Caps::Fan, 66.0), (Caps::Ngon, 66.0), (Caps::Open, 180.0)] {
        let mut m = fixtures::cylinder(16, 4, 1.0, 3.0, caps);
        all_faces(&mut m);
        ok(&mut m, MeshOp::UvUnwrap { angle, margin: 0.01 });
        assert_unwrapped(&m);
        // The side is developable: every side quad keeps one scale.
        let ratios: Vec<f32> = m
            .face_ids()
            .filter(|&f| m.face_material(f) == 0)
            .map(|f| {
                let uv: f32 = uv_triangles_of(&m, f).iter().map(|t| area2(t) * 0.5).sum();
                let p = m.face_positions(f);
                let space = 0.5 * {
                    let n = mesh_edit::math::newell(&p);
                    (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
                };
                uv / space
            })
            .collect();
        let (lo, hi) = ratios.iter().fold((f32::INFINITY, 0.0f32), |(lo, hi), &r| (lo.min(r), hi.max(r)));
        assert!(hi / lo < 1.1, "{caps:?}: side scale {lo}..{hi}");
        // Not one chart per face: charts span several faces.
        let seams = m.edge_ids().filter(|&e| m.edge_flags(e) & edge_flags::SEAM != 0).count();
        assert!(seams < m.edge_count() / 2, "{caps:?}: {seams} seams of {}", m.edge_count());
    }
}

#[test]
fn unwrap_of_a_selection_leaves_other_faces() {
    let mut m = fixtures::cube(2.0);
    select(&mut m, SelectMode::Face, &[0, 1]);
    let others: Vec<_> = (2..6).map(|f| m.face_corners(FaceId(f))).collect();
    ok(&mut m, MeshOp::UvUnwrap { angle: 66.0, margin: 0.0 });
    for (f, before) in (2..6).zip(others) {
        assert_eq!(m.face_corners(FaceId(f)), before);
    }
    let mut none = fixtures::cube(1.0);
    ok(&mut none, MeshOp::Mode { mode: SelectMode::Face });
    refused(&mut none, MeshOp::UvUnwrap { angle: 66.0, margin: 0.01 }, MeshError::NothingSelected);
    all_faces(&mut none);
    assert!(matches!(none.apply(&MeshOp::UvUnwrap { angle: 0.0, margin: 0.01 }), Err(MeshError::BadInput(_))));
}

#[test]
fn new_ops_read_from_json_with_defaults() {
    let op: MeshOp = serde_json::from_str(r#"{"op":"remesh","faces":500}"#).unwrap();
    assert_eq!(op, MeshOp::Remesh { edge_length: None, faces: Some(500), sharp: 30.0, iterations: 5 });
    let op: MeshOp = serde_json::from_str(r#"{"op":"uv_unwrap"}"#).unwrap();
    assert_eq!(op, MeshOp::UvUnwrap { angle: 66.0, margin: 0.01 });
    let op: MeshOp = serde_json::from_str(r#"{"op":"simplify","ratio":0.5}"#).unwrap();
    assert_eq!(op, MeshOp::Simplify { ratio: Some(0.5), faces: None });
}

#[test]
fn a_lower_lod_takes_another_meshs_geometry_over_its_own_source() {
    let (lod, _) = Mesh::from_triangles(fixtures::cube_source(1.0)).unwrap();
    let mut high = Mesh::new();
    let src = fixtures::sphere(8, 4, 1.0);
    let ids: Vec<_> = src.vert_ids().map(|v| high.add_vert(src.position(v), Some(Skin::rigid(2)))).collect();
    for f in src.face_ids() {
        let mut poly = src.face_poly(f);
        poly.verts = poly.verts.iter().map(|v| ids[v.0 as usize]).collect();
        high.add_face(&poly).unwrap();
    }
    let out = lod.with_geometry_of(&high, |n| (n == 2).then_some(5)).unwrap();
    out.assert_valid();
    assert_eq!(out.counts(), high.counts());
    assert_eq!(out.source(), lod.source(), "exports against the lower section's source");
    assert!(out.vert_ids().all(|v| out.skin(v) == Some(Skin::rigid(5))));
    let export = out.export();
    let tris: usize = high.face_ids().map(|f| high.face_len(f) - 2).sum();
    assert_eq!(export.triangles.len(), tris, "the source's triangles are gone");
    assert!(matches!(lod.with_geometry_of(&high, |_| None), Err(MeshError::BadInput(_))));
}
