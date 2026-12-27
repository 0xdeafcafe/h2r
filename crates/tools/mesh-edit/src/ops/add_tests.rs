//! `AddPiece` with the tree of `fixtures::tree_on_grid`: taken off the
//! floor as `Mesh::piece` takes it, and put back into it.

use super::*;
use crate::fixtures;
use crate::math;
use crate::ops::{Affine, SnipTo};
use crate::seal::seal;
use crate::select::{SelectHow, SelectMode};

/// The floor with the tree gone, the tree about its foot, the face that
/// closes its foot, and where it stood.
fn apart() -> (Mesh, Mesh, FaceId, Vec3) {
    let (mut m, tree, _) = fixtures::tree_on_grid();
    m.apply_all(&[
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::Select { ids: tree.iter().map(|f| f.0).collect(), how: SelectHow::Set },
    ])
    .unwrap();
    let (piece, pivot) = m.piece().unwrap();
    let foot = piece.face_ids().find(|&f| piece.face_normal(f)[2] < -0.99).unwrap();
    m.apply(&MeshOp::Snip { to: SnipTo::Remove, matrix: Affine::IDENTITY.rows, pivot: None }).unwrap();
    (m, piece, foot, pivot)
}

fn at(piece: &Mesh, foot: FaceId, to: Vec3) -> MeshOp {
    piece.as_piece(&[foot], |p| math::add(p, to), |d| d)
}

#[test]
fn a_piece_put_back_where_it_stood_closes_the_floor_round_it() {
    let (mut m, piece, foot, pivot) = apart();
    let floor = seal(&[&m]);
    m.apply(&at(&piece, foot, pivot)).unwrap();
    // Its foot and the cap over the hole both went.
    assert_eq!(m.face_count(), 8 + piece.face_count() - 1);
    assert_eq!(seal(&[&m]), floor);
    assert_eq!(m.selection().faces().count(), piece.face_count() - 1, "the piece is selected");
    assert!(m.validate().is_ok());
}

#[test]
fn a_piece_in_the_air_stays_a_closed_shell_with_its_surface() {
    let (mut m, piece, foot, _) = apart();
    let (floor, faces) = (seal(&[&m]), m.face_count());
    // A quarter turn about up.
    let turn = |d: Vec3| [-d[1], d[0], d[2]];
    m.apply(&piece.as_piece(&[foot], |p| math::add(turn(p), [0.0, 0.0, 5.0]), turn)).unwrap();
    assert_eq!((m.face_count(), seal(&[&m])), (faces + piece.face_count(), floor));
    let old: Vec<Poly> = piece.face_ids().map(|f| piece.face_poly(f)).collect();
    let new: Vec<Poly> = m.selection().faces().map(|f| m.face_poly(f)).collect();
    for (a, b) in old.iter().zip(&new) {
        assert_eq!((a.material, a.group), (b.material, b.group));
        assert!(b.flags & face_flags::LIGHTMAP_STALE != 0 && b.src.is_none());
        for (x, y) in a.corners.iter().zip(&b.corners) {
            assert_eq!((x.uv, turn(x.normal), y.src), (y.uv, y.normal, None));
        }
    }
}

#[test]
fn a_piece_that_makes_no_sense_is_refused_and_the_op_reads_back() {
    let (mut m, piece, foot, pivot) = apart();
    let was = m.clone();
    let op = at(&piece, foot, pivot);
    assert_eq!(serde_json::from_str::<MeshOp>(&serde_json::to_string(&op).unwrap()).unwrap(), op);
    let MeshOp::AddPiece { points, faces } = op else { unreachable!() };
    for bad in [
        MeshOp::AddPiece { points: points.clone(), faces: Vec::new() },
        MeshOp::AddPiece { points: points[..2].to_vec(), faces: faces.clone() },
        MeshOp::AddPiece { points: vec![[f32::NAN; 3]; points.len()], faces },
    ] {
        assert!(matches!(m.apply(&bad), Err(MeshError::BadInput(_))));
        assert_eq!(m, was);
    }
}
