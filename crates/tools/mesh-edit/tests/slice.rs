//! Slicing by a plane, mirroring, and extruding a region that goes on in
//! another mesh.

mod common;

use common::*;
use mesh_edit::seal::seal;
use mesh_edit::{EdgeId, Mesh, MeshError, MeshOp, Poly, SelectHow, SelectMode, SliceKeep, fixtures};

const O: [f32; 3] = [0.0; 3];
const UP: [f32; 3] = [0.0, 0.0, 1.0];

fn slice(keep: SliceKeep, fill: bool) -> MeshOp {
    MeshOp::Slice { point: O, normal: UP, keep, fill }
}

fn cube() -> Mesh {
    let mut m = fixtures::cube(2.0);
    ok(&mut m, MeshOp::Mode { mode: SelectMode::Face });
    ok(&mut m, MeshOp::SelectAll);
    m
}

fn heights(m: &Mesh) -> Vec<f32> {
    m.vert_ids().map(|v| m.position(v)[2]).collect()
}

/// Every face of a solid about the origin faces away from it.
fn faces_out(m: &Mesh, centre: [f32; 3]) -> bool {
    m.face_ids().all(|f| {
        let (n, c) = (m.face_normal(f), m.face_center(f));
        (0..3).map(|k| n[k] * (c[k] - centre[k])).sum::<f32>() > 0.0
    })
}

#[test]
fn a_slice_cuts_the_sides_and_selects_the_front_half() {
    let mut m = cube();
    let r = ok(&mut m, slice(SliceKeep::Both, false));
    assert_eq!(m.counts(), (12, 20, 10));
    assert!(seal(&[&m]).is_sealed());
    assert_eq!(r.new_verts.len(), 4);
    let front: Vec<f32> = m.selection().faces().map(|f| m.face_center(f)[2]).collect();
    assert_eq!(front.len(), 5);
    assert!(front.iter().all(|&z| z > 0.0));
    // The same plane again makes nothing new.
    ok(&mut m, MeshOp::SelectAll);
    ok(&mut m, slice(SliceKeep::Both, false));
    assert_eq!(m.counts(), (12, 20, 10));
}

#[test]
fn one_half_kept_is_open_until_it_is_filled() {
    for (keep, sign) in [(SliceKeep::Front, 1.0), (SliceKeep::Back, -1.0)] {
        let mut open = cube();
        ok(&mut open, slice(keep, false));
        assert_eq!(open.counts(), (8, 12, 5));
        assert_eq!(seal(&[&open]).open.len(), 4);
        assert!(heights(&open).iter().all(|&z| z * sign >= 0.0));
        let mut capped = cube();
        ok(&mut capped, slice(keep, true));
        assert_eq!(capped.counts(), (8, 12, 6));
        assert!(seal(&[&capped]).is_sealed());
        assert!(faces_out(&capped, [0.0, 0.0, 0.5 * sign]));
    }
}

#[test]
fn a_half_copied_over_makes_a_whole() {
    let mut m = cube();
    ok(&mut m, slice(SliceKeep::Front, false));
    ok(&mut m, MeshOp::Mirror { point: O, normal: UP, copy: true });
    assert_eq!(m.counts(), (12, 20, 10));
    assert!(seal(&[&m]).is_sealed());
    assert!(faces_out(&m, O));
    // Corner normals still agree with the faces they are on.
    for f in m.face_ids() {
        let n = m.face_normal(f);
        assert!(m.face_corners(f).iter().all(|c| close3(c.normal, n)));
    }
}

#[test]
fn a_copy_that_lands_on_a_face_already_there_is_that_face() {
    // The top is the same on both sides of the plane: it is its own copy.
    let across = MeshOp::Mirror { point: O, normal: [0.0, 1.0, 0.0], copy: true };
    let mut m = cube();
    let top = m.face_ids().find(|f| m.face_normal(*f)[2] > 0.9).unwrap();
    ok(&mut m, MeshOp::Select { ids: vec![top.0], how: SelectHow::Set });
    ok(&mut m, across.clone());
    assert_eq!(m.counts(), (8, 12, 6));
    assert_eq!(m.selection().faces().collect::<Vec<_>>(), [top]);
    // One side lands on the other, which is then picked with it.
    let side = m.face_ids().find(|f| m.face_normal(*f)[1] > 0.9).unwrap();
    ok(&mut m, MeshOp::Select { ids: vec![side.0], how: SelectHow::Set });
    ok(&mut m, across);
    assert_eq!(m.counts(), (8, 12, 6));
    assert_eq!(m.selection().faces().count(), 2);
    assert!(seal(&[&m]).is_sealed() && faces_out(&m, O));
}

#[test]
fn a_mirror_turns_the_piece_over_and_twice_puts_it_back() {
    let mut m = fixtures::open_box(2.0);
    let start = m.clone();
    ok(&mut m, MeshOp::Mode { mode: SelectMode::Face });
    ok(&mut m, MeshOp::SelectAll);
    let turn = MeshOp::Mirror { point: [0.0, 0.0, 1.0], normal: UP, copy: false };
    ok(&mut m, turn.clone());
    assert!(heights(&m).iter().all(|&z| (1.0..=3.0).contains(&z)));
    assert!(faces_out(&m, [0.0, 0.0, 2.0]));
    ok(&mut m, turn);
    for v in start.vert_ids() {
        assert!(close3(m.position(v), start.position(v)));
    }
}

#[test]
fn a_face_that_turns_back_is_cut_every_time_it_crosses() {
    // A U on its side: its two arms cross x = 2, its back does not.
    let points = [[0.0, 0.0], [3.0, 0.0], [3.0, 1.0], [1.0, 1.0], [1.0, 2.0], [3.0, 2.0], [3.0, 3.0], [0.0, 3.0]];
    let mut m = Mesh::new();
    let verts = points.map(|p| m.add_vert([p[0], p[1], 0.0], None)).to_vec();
    m.add_face(&Poly::new(verts)).unwrap();
    ok(&mut m, MeshOp::Mode { mode: SelectMode::Face });
    ok(&mut m, MeshOp::SelectAll);
    ok(&mut m, MeshOp::Slice { point: [2.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0], keep: SliceKeep::Front, fill: false });
    assert!(m.vert_ids().all(|v| m.position(v)[0] >= 2.0 - 1e-4));
    let area: f32 = m
        .face_ids()
        .map(|f| {
            let p = m.face_positions(f);
            (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f32>() * 0.5
        })
        .sum();
    assert!(close(area, 2.0), "two arms of one by one: {area}");
}

#[test]
fn a_plane_with_no_direction_and_no_selection_are_refused() {
    let mut m = cube();
    let flat = MeshOp::Slice { point: O, normal: O, keep: SliceKeep::Both, fill: false };
    refused(&mut m, flat, MeshError::BadInput("the plane has no direction".into()));
    ok(&mut m, MeshOp::SelectNone);
    refused(&mut m, slice(SliceKeep::Both, false), MeshError::NothingSelected);
}

#[test]
fn an_edge_split_where_the_mesh_next_door_was_cut_meets_it() {
    // Two grids that share the edge x = 0.
    let mut a = fixtures::grid(1, 1, 1.0);
    let mut b = fixtures::grid(1, 1, 1.0);
    let shared = edge(&b, 0, 2);
    let (point, normal) = ([0.0, 0.3, 0.0], [0.0, 1.0, 0.0]);
    ok(&mut a, MeshOp::Mode { mode: SelectMode::Face });
    ok(&mut a, MeshOp::SelectAll);
    ok(&mut a, MeshOp::Slice { point, normal, keep: SliceKeep::Both, fill: false });
    let cut = |m: &Mesh| {
        m.vert_ids().map(|v| m.position(v)).find(|p| p[0] == 0.0 && p[1] > 0.0 && p[1] < 1.0).unwrap()
    };
    ok(&mut b, MeshOp::SplitEdge { edge: shared, points: vec![cut(&a)] });
    assert_eq!(b.counts(), (5, 5, 1));
    assert_eq!(cut(&a).map(f32::to_bits), cut(&b).map(f32::to_bits));
    refused(&mut b, MeshOp::SplitEdge { edge: EdgeId(99), points: vec![] }, MeshError::Dead);
    let past = MeshError::BadInput("a corner to add is not between the edge's ends".into());
    let e = edge(&b, 0, 1);
    refused(&mut b, MeshOp::SplitEdge { edge: e, points: vec![[2.0, 0.0, 0.0]] }, past);
}

#[test]
fn an_extrude_across_a_seam_leaves_no_wall_on_it() {
    // One cell whose right side goes on in the cluster next door.
    let mut m = fixtures::grid(1, 1, 1.0);
    let seam = edge(&m, 1, 3);
    select(&mut m, SelectMode::Face, &[0]);
    ok(&mut m, MeshOp::ExtrudeAcross { offset: UP, seam: vec![seam] });
    // The top and three sides.
    assert_eq!(m.face_count(), 4);
    assert!(m.face_ids().all(|f| m.face_center(f)[0] < 1.0));
    // With no seam it is the plain extrude.
    let mut plain = fixtures::grid(1, 1, 1.0);
    select(&mut plain, SelectMode::Face, &[0]);
    ok(&mut plain, MeshOp::ExtrudeAcross { offset: UP, seam: Vec::new() });
    assert_eq!(plain.counts(), (8, 12, 5));
}
