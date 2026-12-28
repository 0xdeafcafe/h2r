//! `Snip` and `Mesh::piece` on a tree standing on a floor
//! (`fixtures::tree_on_grid`) and a pillar on a floor of two big cells:
//! each surgery leaves the edges as open and as manifold as they were, a
//! rim that is not a loop is refused with the mesh unchanged.

use super::*;
use crate::fixtures;
use crate::op::MeshOp;
use crate::seal::seal;
use crate::select::{SelectHow, SelectMode};

fn select(m: &mut Mesh, faces: &[FaceId]) {
    m.apply_all(&[
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::Select { ids: faces.iter().map(|f| f.0).collect(), how: SelectHow::Set },
    ])
    .unwrap();
}

fn translate(t: Vec3) -> [[f32; 4]; 3] {
    Affine::translate(t).rows
}

fn snip(to: SnipTo, t: Vec3) -> MeshOp {
    MeshOp::Snip { to, matrix: translate(t), pivot: None }
}

/// Faces lying in z = 0 and facing down: a cap left under a foot.
fn down_at_floor(m: &Mesh) -> usize {
    m.face_ids()
        .filter(|&f| m.face_normal(f)[2] < -0.99 && m.face_positions(f).iter().all(|p| p[2].abs() < 1e-4))
        .count()
}

#[test]
fn a_tree_removed_leaves_the_floor_whole() {
    let (mut m, tree, _) = fixtures::tree_on_grid();
    let floor = seal(&[&fixtures::grid(3, 3, 1.0)]);
    select(&mut m, &tree);
    m.apply(&snip(SnipTo::Remove, [0.0; 3])).unwrap();
    // Eight cells and the cap where the trunk stood; the open edges are
    // the floor's border, as before the tree.
    assert_eq!(m.face_count(), 9);
    assert_eq!(seal(&[&m]), floor);
    assert_eq!(m.selection().faces().count(), 1);
}

#[test]
fn the_piece_is_a_closed_shell_about_its_foot() {
    let (mut m, tree, _) = fixtures::tree_on_grid();
    select(&mut m, &tree);
    let (piece, pivot) = m.piece().unwrap();
    assert_eq!(pivot, [1.5, 1.5, 0.0]);
    assert_eq!(piece.face_count(), tree.len() + 1);
    assert!(seal(&[&piece]).is_sealed());
    // The foot's centre is the origin.
    let lowest = piece.vert_ids().map(|v| piece.position(v)[2]).fold(f32::INFINITY, f32::min);
    assert_eq!(lowest, 0.0);
    assert!(piece.vert_ids().all(|v| piece.position(v)[0].abs() <= 0.5));
}

#[test]
fn a_tree_moved_onto_a_cell_is_welded_into_it() {
    let (mut m, tree, _) = fixtures::tree_on_grid();
    let before = seal(&[&m]);
    select(&mut m, &tree);
    m.apply(&snip(SnipTo::Move, [-1.0, -1.0, 0.0])).unwrap();
    // Cell 0 gave way to the trunk; the old place is capped.
    assert_eq!(m.face_count(), 8 - 1 + 1 + tree.len());
    assert_eq!(seal(&[&m]), before);
    assert_eq!(down_at_floor(&m), 0);
    let lowest_x = m.face_ids().filter(|&f| m.face_center(f)[2] > 0.0).map(|f| m.face_center(f)[0]).fold(f32::INFINITY, f32::min);
    assert!(lowest_x < 0.5, "the trunk stands on cell 0");
}

#[test]
fn a_copy_in_the_air_is_a_closed_shell() {
    let (mut m, tree, top) = fixtures::tree_on_grid();
    let before = seal(&[&m]);
    select(&mut m, &tree);
    m.apply(&snip(SnipTo::Copy, [0.0, 0.0, 5.0])).unwrap();
    assert_eq!(m.face_count(), 17 + tree.len() + 1);
    assert_eq!(seal(&[&m]), before);
    // The copy is selected, its foot cap with it.
    assert_eq!(m.selection().faces().count(), tree.len() + 1);
    let shell: Vec<_> = m.selection().faces().collect();
    let cap = *shell.iter().max().unwrap();
    assert!(m.kept_foot_reason(cap).contains("plane"));
    // The nearest flat place under it is the top of the tree it was copied from.
    assert_eq!(m.flat_landing(cap, &shell), Some(m.face_center(top)));
}

#[test]
fn a_copy_inside_a_big_face_is_stitched_by_a_ring() {
    // Two 4 by 4 cells; a pillar inset into cell 0 and raised.
    let mut m = fixtures::grid(2, 1, 4.0);
    select(&mut m, &[FaceId(0)]);
    m.apply_all(&[
        MeshOp::Inset { thickness: 1.5, depth: 0.0, individual: false },
        MeshOp::ExtrudeFaces { offset: [0.0, 0.0, 2.0] },
    ])
    .unwrap();
    let pillar: Vec<FaceId> = m.face_ids().filter(|&f| m.face_center(f)[2] > 0.0).collect();
    assert_eq!(pillar.len(), 5);
    let (before, faces) = (seal(&[&m]), m.face_count());
    select(&mut m, &pillar);
    // Its foot lands inside cell 1, clear of its edges.
    m.apply(&snip(SnipTo::Copy, [4.0, 0.0, 0.0])).unwrap();
    // Cell 1 is a ring of 4 + 4 triangles round the copy's foot.
    assert_eq!(m.face_count(), faces - 1 + 8 + pillar.len());
    assert_eq!(seal(&[&m]), before);
    assert_eq!(down_at_floor(&m), 0);
    let ring = m.face_ids().filter(|&f| m.face_len(f) == 3).count();
    assert_eq!(ring, 8);
    // The ring faces up and keeps cell 1's material.
    assert!(m.face_ids().filter(|&f| m.face_len(f) == 3).all(|f| m.face_normal(f)[2] > 0.99));
}

#[test]
fn a_rim_that_is_not_a_loop_is_refused_and_nothing_changes() {
    // A corner cell of the floor: its hole would run into the border.
    let mut m = fixtures::grid(3, 3, 1.0);
    select(&mut m, &[FaceId(0)]);
    let was = m.clone();
    let e = m.apply(&snip(SnipTo::Remove, [0.0; 3])).unwrap_err();
    assert!(matches!(&e, MeshError::BadInput(why) if why.contains("not a closed loop")), "{e}");
    assert_eq!(m, was);
}

#[test]
fn snip_reads_as_json_with_defaults() {
    let op: MeshOp = serde_json::from_str(r#"{"op":"snip"}"#).unwrap();
    assert_eq!(op, MeshOp::Snip { to: SnipTo::Remove, matrix: Affine::IDENTITY.rows, pivot: None });
    let op: MeshOp = serde_json::from_str(r#"{"op":"snip","to":"copy","pivot":[1,2,3]}"#).unwrap();
    assert!(matches!(op, MeshOp::Snip { to: SnipTo::Copy, pivot: Some([1.0, 2.0, 3.0]), .. }));
}
