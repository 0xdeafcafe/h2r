//! BSP surgery on the invented textured level
//! (`scenario_edit::fixture::fixture_with_textured_level`: cluster 0 is a
//! 4 by 4 floor of two triangles at z = 0 under a collision room, a portal
//! across it at x = 2). A tree is grown on it first with the collision
//! left alone (an inset square moved to x 0.5 to 1.5, y 1.5 to 2.5, and
//! raised 1), then cut with the structure in step.
use std::io::Cursor;

use collision_build::query;
use map::{Map, RawPointer, ResourceFile, TagId};
use mesh_edit::{MeshOp, SelectHow, SelectMode};
use scenario_edit::fixture;
use tags::geometry::RawSource;

use super::*;
use crate::{CollisionState, Error, GeometrySession};

struct Local(Vec<u8>);
impl RawSource for Local {
    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        if p.file != ResourceFile::Local {
            return Err(tags::Error::MissingResource(p.file));
        }
        let at = p.offset as usize;
        self.0.get(at..at + size as usize).map(<[u8]>::to_vec).ok_or(tags::Error::Invalid("raw read past the file"))
    }
}

fn structure() -> TagId {
    fixture::id(4)
}

fn cluster() -> Target {
    Target::new(TargetKind::Cluster, structure(), 0)
}

fn translate(t: [f32; 3]) -> [[f32; 4]; 3] {
    move_matrix(t, 0.0)
}

/// The cluster open with a tree on its floor, its structure then kept in
/// step; and the tree's faces.
fn with_tree() -> (GeometrySession, Vec<u32>) {
    let bytes = fixture::fixture_with_textured_level();
    let mut s = GeometrySession::new();
    let mut map = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    s.open(&mut map, &mut Local(bytes), cluster()).unwrap();
    let grow = [
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::SelectAll,
        MeshOp::Inset { thickness: 1.5, depth: 0.0, individual: false },
        MeshOp::Transform { matrix: translate([-1.0, 0.0, 0.0]), pivot: None },
        MeshOp::ExtrudeFaces { offset: [0.0, 0.0, 1.0] },
        MeshOp::SelectNone,
    ];
    s.apply(cluster(), &grow, None).unwrap();
    s.keep_collision(structure(), true);
    let mesh = s.mesh(cluster()).unwrap();
    let tree: Vec<u32> = mesh.face_ids().filter(|&f| mesh.face_center(f)[2] > 0.0).map(|f| f.0).collect();
    assert_eq!(tree.len(), 6, "a top of two triangles and four sides");
    (s, tree)
}

fn select(s: &mut GeometrySession, ids: Vec<u32>) {
    s.apply(cluster(), &[MeshOp::Select { ids, how: SelectHow::Set }], None).unwrap();
}

fn faces(s: &GeometrySession) -> usize {
    s.mesh(cluster()).unwrap().face_count()
}

/// Where a ray down from `(x, y, 2)` meets the rebuilt level.
fn floor_at(s: &GeometrySession, x: f32, y: f32) -> Option<f32> {
    let bsp = &s.level_change(structure()).expect("the surgery rebuilt the level").rebuilt.level.bsp;
    let (a, b) = ([x, y, 2.0], [x, y, -1.0]);
    query::vector(bsp, a, b).hit.map(|h| a[2] + h.t * (b[2] - a[2]))
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4)
}

#[test]
fn the_seal_checker_counts_the_floors_open_border() {
    let (s, _) = with_tree();
    let seal = s.sealed(structure());
    // The floor's four outer edges are open, as the file has them; the
    // tree stands on it with every edge shared by two faces.
    assert_eq!((seal.open.len(), seal.non_manifold.len()), (4, 0));
    assert!(seal.open.iter().all(|e| e.iter().all(|p| p[2] == 0.0)));
}

#[test]
fn copying_an_instance_keeps_the_source_and_undo_restores_the_selection() {
    let (mut s, tree) = with_tree();
    select(&mut s, tree);
    let before = s.sealed(structure());
    let count = faces(&s);
    let got = s.snip(cluster(), SnipKind::InstanceCopy, translate([1.0, 0.0, 0.0])).unwrap();
    assert_eq!(got, Snip::Instance { definition: 0, placement: 0 });
    assert_eq!(s.sealed(structure()), before);
    assert_eq!(faces(&s), count);
    let d = &s.snipped()[0];
    assert_eq!(d.mesh.face_count(), 7);
    assert!(mesh_edit::seal::seal(&[&d.mesh]).is_sealed());
    assert!(near(d.placements[0].position, [2.0, 2.0, 0.0]));
    assert!(matches!(s.changes(), Err(Error::Refused { .. })));
    assert!(s.undo());
    assert!(s.snipped().is_empty());
    assert!(s.redo());
    assert_eq!(s.snipped().len(), 1);
    assert!(s.undo());
    s.snip(cluster(), SnipKind::InstanceCopy, Affine::IDENTITY.rows).unwrap();
    assert_eq!(s.snipped()[0].mesh.face_count(), 7);
}

#[test]
fn joining_rooms_welds_the_rim_keeps_other_caps_and_tests_the_floor() {
    // Inward-facing shells. Each has a cap on each end of the X axis.
    let room = |size| {
        let cube = mesh_edit::fixtures::cube(size);
        let mut mesh = Mesh::new();
        for v in cube.vert_ids() {
            mesh.add_vert(cube.position(v), None);
        }
        for f in cube.face_ids() {
            mesh.add_face(&cube.face_poly(f).reversed()).unwrap();
        }
        Snipped {
            structure: structure(),
            from: cluster(),
            sources: Vec::new(),
            mesh: Arc::new(mesh),
            caps: vec![mesh_edit::FaceId(4), mesh_edit::FaceId(5)],
            placements: vec![Placement::at([7.0, 0.0, 1.0])],
            crossing: None,
        }
    };
    let mut s = GeometrySession::new();
    s.state.snipped.extend([room(2.0), room(2.0), room(1.0)]);
    let rev = s.rev();
    assert!(s.join_snipped((0, 1), (2, 0)).is_err(), "different sizes");
    // Both cut off a floor: a turn on the spot never brings them together.
    let down = |room: &mut Snipped| {
        let face = room.mesh.face_ids().find(|&f| room.mesh.face_normal(f)[2] < -0.99).unwrap();
        room.caps = vec![face];
    };
    let mut floors = GeometrySession::new();
    floors.state.snipped.extend([room(2.0), room(2.0)]);
    floors.state.snipped.iter_mut().for_each(down);
    let why = floors.join_snipped((0, 0), (1, 0)).unwrap_err().to_string();
    assert!(why.contains("do not face each other"), "{why}");
    assert!(s.join_snipped((0, 1), (0, 0)).is_err(), "same placement");
    assert!(s.join_snipped((0, 2), (1, 0)).is_err(), "no such cap");
    assert_eq!(s.rev(), rev);
    let rev = s.rev();
    assert!(s.check_join((0, 1), (2, 0)).is_err());
    assert_eq!(s.check_join((0, 1), (1, 1)).unwrap(), Some(true));
    assert_eq!(s.rev(), rev);
    assert_eq!(s.join_snipped((0, 1), (1, 1)).unwrap(), 3);
    let joined = &s.snipped()[3];
    assert_eq!(joined.crossing, Some(true));
    assert_eq!(joined.placements, [Placement::at([7.0, 0.0, 1.0])]);
    assert_eq!(joined.caps.len(), 2);
    assert_eq!(joined.mesh.vert_count(), 12);
    assert_eq!(joined.mesh.face_count(), 10);
    assert!(joined.mesh.face_ids().all(|f| joined.mesh.face_flags(f) & mesh_edit::face_flags::LIGHTMAP_STALE != 0));
    assert!(s.undo());
    assert_eq!(s.snipped().len(), 3);
    assert!(s.snipped().iter().all(|d| d.placements.len() == 1));
    assert!(s.redo());
    assert_eq!(s.snipped()[3].crossing, Some(true));
}

#[test]
fn a_tree_snipped_to_an_instance_leaves_the_structure_sealed() {
    let (mut s, tree) = with_tree();
    let before = s.sealed(structure());
    select(&mut s, tree);
    let got = s.snip(cluster(), SnipKind::Instance, Affine::IDENTITY.rows).unwrap();
    assert_eq!(got, Snip::Instance { definition: 0, placement: 0 });
    // The hole is capped: the floor is as open as before, no more.
    assert!(s.sealed(structure()).added_since(&before, 0).is_sealed());
    assert_eq!(s.sealed(structure()), before);
    assert_eq!(faces(&s), 10 - 6 + 1);
    // The definition is the tree closed at its foot, about the foot's centre.
    let d = &s.snipped()[0];
    assert_eq!((d.structure, d.from), (structure(), cluster()));
    assert_eq!(d.mesh.face_count(), 7);
    assert!(mesh_edit::seal::seal(&[&d.mesh]).is_sealed());
    assert!(near(d.placements[0].position, [1.0, 2.0, 0.0]), "{:?}", d.placements[0].position);
    // The level was rebuilt with it: the trunk is out of the collision.
    assert!(matches!(s.collision_state(cluster()), CollisionState::InStep { .. }));
    assert!(floor_at(&s, 1.0, 2.0).expect("the floor").abs() < 1e-3);
    // A save waits for the piece to be set into the level, by name.
    assert_eq!(s.check(Some(cluster())).remove(0).refused, None);
    let Err(Error::Refused { reason, .. }) = s.changes() else { panic!("saved without the piece") };
    assert_eq!(reason, SNIPPED_SAVE_REFUSAL);
}

#[test]
fn placed_pieces_set_into_the_level_are_its_own_faces_and_save() {
    let (mut s, tree) = with_tree();
    let before = s.sealed(structure());
    select(&mut s, tree);
    s.snip(cluster(), SnipKind::Instance, Affine::IDENTITY.rows).unwrap();
    // A second one over the floor's other half, in the air and turned.
    s.place(0, 0, move_matrix([2.0, 0.0, 0.5], 90.0), true).unwrap();
    assert_eq!((s.placed_pieces(), s.settle_refusal()), (2, None));
    assert_eq!(s.settle_pieces().unwrap(), 2);
    // The first stands in the floor as it did, the second is closed by its
    // foot.
    assert_eq!((faces(&s), s.placed_pieces()), (10 + 7, 0));
    assert_eq!(s.sealed(structure()), before);
    assert!((floor_at(&s, 1.0, 2.0).expect("the first") - 1.0).abs() < 1e-3);
    assert!((floor_at(&s, 3.0, 2.0).expect("the second") - 1.5).abs() < 1e-3);
    assert!(s.changes().is_ok(), "{:?}", s.changes().err());
    // One step: the pieces are placed ones again.
    assert!(s.undo());
    assert_eq!((faces(&s), s.placed_pieces()), (5, 2));
    assert!(s.redo());
    assert_eq!((faces(&s), s.placed_pieces()), (17, 0));
    assert_eq!(s.settle_pieces().unwrap(), 0, "nothing is left to set");
}

#[test]
fn two_pieces_in_one_place_are_not_set_into_the_level() {
    let (mut s, tree) = with_tree();
    select(&mut s, tree);
    s.snip(cluster(), SnipKind::Instance, Affine::IDENTITY.rows).unwrap();
    s.place(0, 0, Affine::IDENTITY.rows, true).unwrap();
    let count = faces(&s);
    let Err(Error::Refused { reason, .. }) = s.settle_pieces() else { panic!("they coincide") };
    assert!(reason.contains("would not stay sealed"), "{reason}");
    assert_eq!(s.settle_refusal().map(|why| why.contains(&reason)), Some(true));
    assert!(!s.surgery_refusal().unwrap().non_manifold.is_empty(), "the edges to draw");
    assert_eq!((faces(&s), s.placed_pieces()), (count, 2));
}

#[test]
fn a_copy_places_a_second_instance_and_undo_takes_each_back() {
    let (mut s, tree) = with_tree();
    select(&mut s, tree);
    s.snip(cluster(), SnipKind::Instance, Affine::IDENTITY.rows).unwrap();
    assert_eq!(s.place(0, 0, translate([0.0, 1.0, 0.0]), true).unwrap(), 1);
    let p = &s.snipped()[0].placements;
    assert_eq!(p.len(), 2);
    assert!(near(p[1].position, [1.0, 3.0, 0.0]));
    assert!(near(p[0].position, [1.0, 2.0, 0.0]), "the first stays");
    // A quarter turn about up turns forward to the left.
    s.place(0, 1, move_matrix([0.0; 3], 90.0), false).unwrap();
    assert!(near(s.snipped()[0].placements[1].basis[0], [0.0, 1.0, 0.0]));
    assert!(near(s.snipped()[0].placements[1].apply([1.0, 0.0, 0.0]), [1.0, 4.0, 0.0]));
    // A stretch along one axis is not a placement.
    let stretch = [[2.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    assert!(matches!(s.place(0, 0, stretch, false), Err(Error::Refused { .. })));
    // Undo: the turn, the copy, then the snip with its cap.
    assert!(s.undo() && s.undo());
    assert_eq!(s.snipped()[0].placements.len(), 1);
    assert!(s.undo());
    assert!(s.snipped().is_empty());
    assert_eq!(faces(&s), 10);
}

#[test]
fn a_tree_moved_within_the_structure_stays_sealed_and_collides_where_it_went() {
    let (mut s, tree) = with_tree();
    let before = s.sealed(structure());
    select(&mut s, tree);
    let got = s.snip(cluster(), SnipKind::Structure { copy: false }, translate([0.0, 0.0, 0.5])).unwrap();
    assert_eq!(got, Snip::Structure);
    assert_eq!(s.sealed(structure()), before);
    // The tree, its foot cap, and the cap over where it stood.
    assert_eq!(faces(&s), 12);
    let top = floor_at(&s, 1.0, 2.0).expect("the moved top");
    assert!((top - 1.5).abs() < 1e-3, "{top}");
    assert!(floor_at(&s, 3.0, 2.0).expect("the floor").abs() < 1e-3);
}

#[test]
fn a_copy_within_the_structure_is_stitched_into_the_floor() {
    let (mut s, tree) = with_tree();
    let before = s.sealed(structure());
    select(&mut s, tree);
    // Its foot lands inside the floor's lower ring face, clear of its edges.
    s.snip(cluster(), SnipKind::Structure { copy: true }, translate([0.0, -1.3, 0.0])).unwrap();
    assert_eq!(s.sealed(structure()), before);
    // The ring face gave way to 4 + 4 triangles round the copy's foot.
    assert_eq!(faces(&s), 10 + 6 - 1 + 8);
    let mesh = s.mesh(cluster()).unwrap();
    assert!(!mesh.face_ids().any(|f| mesh.face_normal(f)[2] < -0.99), "no cap is left under a foot");
}

#[test]
fn a_copy_in_place_cannot_seal_and_is_refused_with_its_edges() {
    let (mut s, tree) = with_tree();
    select(&mut s, tree);
    let (ops, count) = (s.ops(cluster()).len(), faces(&s));
    let e = s.snip(cluster(), SnipKind::Structure { copy: true }, Affine::IDENTITY.rows).unwrap_err();
    let Error::Refused { reason, .. } = &e else { panic!("{e}") };
    assert!(reason.contains("non-manifold") && reason.contains("nothing changed"), "{reason}");
    assert!(!s.surgery_refusal().unwrap().non_manifold.is_empty(), "the edges to draw");
    assert_eq!((s.ops(cluster()).len(), faces(&s)), (ops, count));
    assert!(s.level_change(structure()).is_none());
}

#[test]
fn a_move_whose_hole_runs_to_the_border_is_refused_with_nothing_changed() {
    let (mut s, mut tree) = with_tree();
    // The tree and the thin floor face beside it, which reaches the
    // floor's open border: the hole would not close.
    let mesh = s.mesh(cluster()).unwrap();
    let left = mesh.face_ids().find(|&f| mesh.face_center(f)[0] < 0.3).unwrap();
    tree.push(left.0);
    select(&mut s, tree);
    let (ops, count) = (s.ops(cluster()).len(), faces(&s));
    let e = s.snip(cluster(), SnipKind::Structure { copy: false }, translate([0.0, 0.0, 0.5])).unwrap_err();
    assert!(e.to_string().contains("not a closed loop"), "{e}");
    assert!(!s.surgery_refusal().unwrap().open.is_empty(), "the rim to draw");
    assert_eq!((s.ops(cluster()).len(), faces(&s)), (ops, count));
    assert!(s.level_change(structure()).is_none());
}

/// The World drew nothing where a piece was cut free, and none of the edits
/// before it: what is not saved was not shown.
#[test]
fn a_placed_piece_is_in_the_picture_where_it_stands() {
    let (mut s, tree) = with_tree();
    assert_eq!(s.changes_seen().unwrap(), s.changes().unwrap(), "with none it is what a save writes");
    assert_eq!(s.placed_stamp(), 0);
    select(&mut s, tree);
    s.snip(cluster(), SnipKind::Instance, Affine::IDENTITY.rows).unwrap();
    s.place(0, 0, move_matrix([2.0, 0.0, 0.5], 90.0), true).unwrap();
    let was = s.placed_stamp();
    let drawn = |s: &GeometrySession| {
        let p = s.changes_seen().unwrap();
        p.appended.into_iter().map(|a| (a.bytes, a.writes)).collect::<Vec<_>>()
    };
    let (now, count) = (drawn(&s), faces(&s));
    assert!(!now.is_empty() && s.changes().is_err() && s.changes_live().is_err());
    assert_eq!((faces(&s), s.placed_pieces()), (count, 2), "the draft is as it was");

    // It moves, and the picture is another one.
    s.place(0, 1, translate([0.0, 0.0, 1.0]), false).unwrap();
    assert_ne!(s.placed_stamp(), was);
    assert_ne!(drawn(&s), now);
    // Taken back it is what a save would write.
    assert!(s.undo());
    assert_eq!((s.placed_stamp(), drawn(&s)), (was, now.clone()));
    s.settle_pieces().unwrap();
    let saved: Vec<_> = s.changes().unwrap().appended.into_iter().map(|a| (a.bytes, a.writes)).collect();
    assert_eq!(saved, now);
}

#[test]
fn two_pieces_in_one_place_are_drawn_though_they_cannot_be_saved() {
    let (mut s, tree) = with_tree();
    select(&mut s, tree);
    s.snip(cluster(), SnipKind::Instance, Affine::IDENTITY.rows).unwrap();
    s.place(0, 0, Affine::IDENTITY.rows, true).unwrap();
    assert!(s.settle_refusal().is_some());
    assert!(!s.changes_seen().unwrap().appended.is_empty());
}
