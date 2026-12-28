//! Bridge and Fill on triangles, as a level from the disc is made of: a
//! doorway through a wall, and an opening closed again.
use crate::fixtures::cube;
use crate::math::{dot, length, newell, sub};
use crate::seal::seal;
use crate::{DeleteWhat, EdgeId, FaceId, Mesh, MeshOp, SelectHow, SelectMode};

/// A solid of triangles, and its faces that look along x, by side.
fn wall() -> (Mesh, [Vec<FaceId>; 2]) {
    let mut m = cube(2.0);
    m.apply_all(&[MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, MeshOp::Triangulate, MeshOp::SelectNone]).unwrap();
    let facing = |x: f32| m.face_ids().filter(|&f| m.face_normal(f)[0] * x > 0.9).collect::<Vec<_>>();
    let sides = [facing(1.0), facing(-1.0)];
    assert_eq!(sides.each_ref().map(Vec::len), [2, 2]);
    (m, sides)
}

/// Opens `faces` inside a rim, and gives an edge of the opening.
fn open(m: &mut Mesh, faces: &[FaceId]) -> EdgeId {
    m.apply_all(&[
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::Select { ids: faces.iter().map(|f| f.0).collect(), how: SelectHow::Set },
        MeshOp::Inset { thickness: 0.2, depth: 0.0, individual: false },
    ])
    .unwrap();
    let inner: Vec<_> = m.selection().faces().collect();
    let rim: Vec<EdgeId> = inner.iter().flat_map(|&f| m.face_edges(f)).collect();
    m.apply(&MeshOp::Delete { what: DeleteWhat::Faces }).unwrap();
    rim.into_iter().find(|&e| m.is_edge(e) && m.edge_face_count(e) == 1).expect("an opening")
}

/// Every new face looks at the line through the middle of the wall.
fn lines_the_way_through(m: &Mesh, band: &[FaceId], middle: [f32; 3]) {
    for &f in band {
        let c = m.face_center(f);
        let to = sub([c[0], middle[1], middle[2]], c);
        assert!(dot(m.face_normal(f), to) > 0.0, "{f:?} at {c:?} faces into the wall");
    }
}

fn is_closed(m: &Mesh) -> bool {
    seal(&[m]).is_sealed()
}

#[test]
fn a_doorway_goes_through_a_wall_of_triangles() {
    let (mut m, [front, back]) = wall();
    assert!(is_closed(&m));
    let (a, b) = (open(&mut m, &front), open(&mut m, &back));
    assert!(!is_closed(&m));
    let made = m.apply(&MeshOp::Bridge { a, b }).unwrap().new_faces;
    assert_eq!(made.len(), 4, "a quad for each side of the two openings");
    assert!(is_closed(&m));
    lines_the_way_through(&m, &made, [0.0; 3]);
}

#[test]
fn a_doorway_joins_openings_with_other_numbers_of_corners() {
    let (mut m, [front, back]) = wall();
    let (a, b) = (open(&mut m, &front), open(&mut m, &back[..1]));
    let before = m.face_count();
    let made = m.apply(&MeshOp::Bridge { a, b }).unwrap().new_faces;
    assert_eq!(made.len(), 4 + 3, "a triangle for each side of either opening");
    assert_eq!(m.face_count(), before + 7);
    assert!(made.iter().all(|&f| m.face_len(f) == 3 && length(newell(&m.face_positions(f))) > 1e-4));
    assert!(is_closed(&m));
}

#[test]
fn a_filled_opening_is_closed_and_looks_the_way_the_wall_did() {
    let (mut m, [front, _]) = wall();
    m.apply_all(&[
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::Select { ids: front.iter().map(|f| f.0).collect(), how: SelectHow::Set },
        MeshOp::SetMaterial { material: 7 },
    ])
    .unwrap();
    let e = open(&mut m, &front);
    let mut rim = vec![e];
    while let Some(next) = m.edge_ids().find(|e| m.edge_face_count(*e) == 1 && !rim.contains(e)) {
        rim.push(next);
    }
    assert_eq!(rim.len(), 4);
    let ids = rim.iter().map(|e| e.0).collect();
    m.apply_all(&[MeshOp::Mode { mode: SelectMode::Edge }, MeshOp::Select { ids, how: SelectHow::Set }]).unwrap();
    let made = m.apply(&MeshOp::Fill { verts: None }).unwrap().new_faces;
    assert_eq!(made.len(), 1);
    assert!(is_closed(&m));
    assert!(m.face_normal(made[0])[0] > 0.99, "{:?}", m.face_normal(made[0]));
    assert_eq!(m.face_material(made[0]), 7);
}
