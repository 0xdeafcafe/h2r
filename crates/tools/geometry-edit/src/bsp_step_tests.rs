//! Collision in step on the invented textured map with a level
//! (`scenario_edit::fixture::fixture_with_textured_level`: the 4 by 4
//! floor quad of cluster 0 at z = 0, a collision room over it, one portal
//! across it at x = 2): each edit of the floor's surface rebuilds the
//! level, a point under the moved floor is solid and a ray down meets the
//! floor where it went, a refused edit changes nothing, undo drops the
//! rebuild, and the save reads back.
use std::io::Cursor;

use collision_build::query;
use map::writer::MapEditor;
use map::{Map, RawPointer, ResourceFile, TagId};
use mesh_edit::{DeleteWhat, MergeAt, MeshOp, SelectHow, SelectMode};
use scenario_edit::fixture;
use tags::geometry::RawSource;

use super::*;
use crate::{Error, GeometrySession, Patches, level_rebuild};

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

fn open(bytes: &[u8]) -> Map<Cursor<Vec<u8>>> {
    Map::from_reader(Cursor::new(bytes.to_vec())).unwrap()
}

/// The cluster open, its structure kept in step.
fn session(bytes: &[u8]) -> GeometrySession {
    let mut s = GeometrySession::new();
    s.open(&mut open(bytes), &mut Local(bytes.to_vec()), cluster()).unwrap();
    s.keep_collision(structure(), true);
    s
}

fn up(dz: f32) -> MeshOp {
    MeshOp::Transform { matrix: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, dz]], pivot: None }
}

fn all_faces() -> [MeshOp; 2] {
    [MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll]
}

/// The rebuilt level's BSP.
fn rebuilt(s: &GeometrySession) -> tags::collision::Bsp {
    s.level_change(structure()).expect("the edit rebuilt the level").rebuilt.level.bsp.clone()
}

/// Where a ray straight down from `(x, y, 2)` meets the level, if it does.
fn floor_at(bsp: &tags::collision::Bsp, x: f32, y: f32) -> Option<f32> {
    let (a, b) = ([x, y, 2.0], [x, y, -1.0]);
    query::vector(bsp, a, b).hit.map(|h| a[2] + h.t * (b[2] - a[2]))
}

/// The map with `p` written as `scenario_edit::save` writes it.
fn saved(source: &[u8], p: &Patches) -> Vec<u8> {
    fn patch<R: std::io::Read + std::io::Seek>(
        edit: &mut MapEditor<'_, R>,
        space: Option<map::AddressSpace>,
        address: u32,
        bytes: &[u8],
    ) {
        match space {
            None => edit.patch_metadata(address, bytes).unwrap(),
            Some(space) => edit.patch_bsp(space, address, bytes).unwrap(),
        }
    }
    let mut map = open(source);
    let mut edit = map.edit();
    for w in &p.tags {
        patch(&mut edit, w.space, w.address, &w.bytes);
    }
    for w in &p.raw {
        edit.patch_raw(w.block, w.block_size, w.offset, &w.bytes).unwrap();
    }
    for a in &p.appended {
        let word = edit.append_raw(&a.bytes, a.align).unwrap().encode();
        patch(&mut edit, a.pointer_space, a.pointer_address, &word.to_le_bytes());
        for w in &a.writes {
            patch(&mut edit, w.space, w.address, &w.bytes);
        }
    }
    for g in &p.grown {
        let at = edit.append_metadata(&g.bytes, g.align).unwrap();
        let mut pair = g.count.to_le_bytes().to_vec();
        pair.extend_from_slice(&at.to_le_bytes());
        patch(&mut edit, g.pair_space, g.pair, &pair);
    }
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    out.into_inner()
}

#[test]
fn selection_and_texture_ops_do_not_touch_the_surface() {
    assert!(!changes_surface(&MeshOp::SelectAll));
    assert!(!changes_surface(&MeshOp::Mode { mode: SelectMode::Edge }));
    assert!(!changes_surface(&MeshOp::RecalcNormals));
    assert!(changes_surface(&up(1.0)));
    assert!(changes_surface(&MeshOp::Delete { what: DeleteWhat::Faces }));
    assert!(changes_surface(&MeshOp::SetMaterial { material: 1 }));
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    s.apply(cluster(), &all_faces(), None).unwrap();
    assert!(s.level_change(structure()).is_none(), "a selection rebuilds nothing");
    assert_eq!(s.collision_state(cluster()), CollisionState::File);
    assert!(s.lightmap_stale_faces(cluster()).is_empty());
}

#[test]
fn a_moved_surface_keeps_collision_when_repainted_with_a_shader_not_used_in_its_room() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    s.apply(cluster(), &all_faces(), None).unwrap();
    let material = s.selected_collision_material(structure()).expect("the floor meets a collision material");
    s.apply(cluster(), &[up(0.25)], None).unwrap();
    let before = floor_at(&rebuilt(&s), 1.0, 1.0);
    assert!(before.is_some_and(|z| (z - 0.25).abs() < 1e-3));

    // The collision compiler cannot infer the new shader's attributes
    // from this room, which used only slot zero.
    s.apply(cluster(), &[MeshOp::SetMaterial { material: 1 }], None).unwrap();
    assert_eq!(floor_at(&rebuilt(&s), 1.0, 1.0), before);
    assert_eq!(s.selected_collision_material(structure()), Some(material));
}

#[test]
fn a_moved_floor_is_where_the_level_collides_and_saves_round_trip() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    let before = s.structure_level(structure()).unwrap().level.level.bsp.clone();
    assert!((floor_at(&before, 1.0, 1.0).unwrap()).abs() < 1e-3);

    let mut ops = all_faces().to_vec();
    ops.push(up(0.25));
    s.apply(cluster(), &ops, None).unwrap();
    let bsp = rebuilt(&s);
    let z = floor_at(&bsp, 1.0, 1.0).expect("a ray down meets the moved floor");
    assert!((z - 0.25).abs() < 1e-3, "the floor collides at its new height: {z}");
    assert_eq!(query::locate(&bsp, [1.0, 1.0, 0.1]), None, "under the moved floor is solid");
    assert!(query::locate(&bsp, [1.0, 1.0, 0.5]).is_some(), "over it is open");
    assert!(matches!(s.collision_state(cluster()), CollisionState::InStep { .. }));
    assert_eq!(s.lightmap_stale_faces(cluster()).len(), 2, "both floor triangles need a bake");

    // The save, read back: the level and the floor where they were left.
    let out = saved(&src, &s.changes().unwrap());
    let back = level_rebuild::read(&mut open(&out), structure()).unwrap();
    assert_eq!(query::locate(&back.level.level.bsp, [1.0, 1.0, 0.1]), None);
    let mut again = GeometrySession::new();
    again.open(&mut open(&out), &mut Local(out.clone()), cluster()).unwrap();
    let mesh = again.mesh(cluster()).unwrap();
    assert!(mesh.vert_ids().all(|v| (mesh.position(v)[2] - 0.25).abs() < 1e-5));

    // One undo takes the move and its rebuild back.
    assert!(s.undo());
    assert!(s.level_change(structure()).is_none());
    assert_eq!(s.collision_state(cluster()), CollisionState::File);
}

#[test]
fn explicit_collision_rebuild_is_an_undoable_step_without_another_mesh_op() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    s.keep_collision(structure(), false);
    assert!(s.rebuild_collision(structure()).is_err());
    assert!(!s.can_undo());
    let mut ops = all_faces().to_vec();
    ops.push(up(0.25));
    s.apply(cluster(), &ops, None).unwrap();
    let mesh = s.mesh(cluster()).unwrap().clone();
    let revision = s.rev();
    s.rebuild_collision(structure()).unwrap();
    assert_eq!(s.rev(), revision + 1);
    assert!(std::sync::Arc::ptr_eq(&mesh, s.mesh(cluster()).unwrap()));
    assert_eq!(s.ops(cluster()).len(), ops.len());
    assert!(!s.keeps_collision(structure()));
    assert!((floor_at(&rebuilt(&s), 1.0, 1.0).unwrap() - 0.25).abs() < 1e-3);
    let out = saved(&src, &s.changes().unwrap());
    let back = level_rebuild::read(&mut open(&out), structure()).unwrap();
    assert_eq!(query::locate(&back.level.level.bsp, [1.0, 1.0, 0.1]), None);
    assert!(s.rebuild_collision(structure()).is_err(), "already current");
    assert!(s.undo());
    assert_eq!(s.collision_state(cluster()), CollisionState::Stale);
    assert!(std::sync::Arc::ptr_eq(&mesh, s.mesh(cluster()).unwrap()));
    assert!(s.redo());
    assert!(matches!(s.collision_state(cluster()), CollisionState::InStep { .. }));
}

#[test]
fn retry_cannot_replace_separately_added_collision_boxes() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    s.keep_collision(structure(), false);
    let mut ops = all_faces().to_vec();
    ops.push(up(0.25));
    s.apply(cluster(), &ops, None).unwrap();
    let level = crate::level_collision::read(&mut open(&src), structure()).unwrap();
    let solid = crate::level_collision::box_solid([0.5, 0.5, 1.0], [1.5, 1.5, 2.0], 0);
    let edit = level.add_solid(&solid, &Default::default()).unwrap();
    s.set_collision_boxes(structure(), Some(edit));
    let rev = s.rev();
    assert!(s.rebuild_collision(structure()).unwrap_err().contains("boxes"));
    assert_eq!(s.rev(), rev);
    assert!(s.collision_boxes().contains_key(&structure()));
    assert!(s.level_change(structure()).is_none());
    assert!(s.undo());
    assert!(s.collision_boxes().is_empty());
    s.rebuild_collision(structure()).unwrap();
}

#[test]
fn refused_collision_retry_keeps_the_mesh_and_redo() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    s.keep_collision(structure(), false);
    let mut ops = all_faces().to_vec();
    ops.push(MeshOp::Delete { what: DeleteWhat::Faces });
    s.apply(cluster(), &ops, None).unwrap();
    s.apply(cluster(), &[MeshOp::SelectNone], None).unwrap();
    assert!(s.undo());
    let revision = s.rev();
    let message = s.rebuild_collision(structure()).unwrap_err();
    assert!(!message.is_empty());
    assert_eq!(s.rev(), revision);
    assert!(s.level_change(structure()).is_none());
    assert_eq!(s.mesh(cluster()).unwrap().face_count(), 0);
    assert_eq!(s.collision_state(cluster()), CollisionState::Stale);
    assert!(s.redo());
    assert!(s.undo() && s.undo());
    assert_eq!(s.mesh(cluster()).unwrap().face_count(), 2);
}

#[test]
fn an_extruded_floor_collides_at_its_top() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    let mut ops = all_faces().to_vec();
    ops.push(MeshOp::ExtrudeFaces { offset: [0.0, 0.0, 0.25] });
    s.apply(cluster(), &ops, None).unwrap();
    assert!(s.mesh(cluster()).unwrap().face_count() > 2, "the sides are new faces");
    let z = floor_at(&rebuilt(&s), 1.0, 1.0).expect("a ray down meets the top");
    assert!((z - 0.25).abs() < 1e-3, "{z}");
}

#[test]
fn deleting_the_floor_under_the_portal_is_refused_and_changes_nothing() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    let mut ops = all_faces().to_vec();
    ops.push(MeshOp::Delete { what: DeleteWhat::Faces });
    let e = s.apply(cluster(), &ops, None).unwrap_err();
    // The portal's edge would hang over nothing (or the open room would
    // not compile): either way the reason is named.
    let Error::Refused { reason, .. } = &e else { panic!("{e}") };
    assert!(!reason.is_empty());
    assert!(s.ops(cluster()).is_empty());
    assert_eq!(s.mesh(cluster()).unwrap().face_count(), 2);
    assert!(s.level_change(structure()).is_none());
}

#[test]
fn a_merge_that_opens_the_floor_under_the_portal_is_refused_until_collision_is_let_go() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    let mesh = s.mesh(cluster()).unwrap();
    let at = |p: [f32; 3]| mesh.vert_ids().find(|&v| mesh.position(v) == p).unwrap().0;
    let pick = vec![at([4.0, 0.0, 0.0]), at([4.0, 4.0, 0.0])];
    let ops = [
        MeshOp::Mode { mode: SelectMode::Vert },
        MeshOp::Select { ids: pick, how: SelectHow::Set },
        MeshOp::Merge { at: MergeAt::Center },
    ];
    let e = s.apply(cluster(), &ops, None).unwrap_err();
    assert!(matches!(e, Error::Refused { .. }), "{e}");
    assert_eq!(s.mesh(cluster()).unwrap().vert_count(), 4);

    // Let go of the collision: the merge goes, and the collision is stale.
    s.keep_collision(structure(), false);
    s.apply(cluster(), &ops, None).unwrap();
    assert_eq!(s.mesh(cluster()).unwrap().vert_count(), 3);
    assert_eq!(s.collision_state(cluster()), CollisionState::Stale);
    assert!(s.level_change(structure()).is_none());
}

#[test]
fn a_drag_rebuilds_once_when_it_is_sealed() {
    let src = fixture::fixture_with_textured_level();
    let mut s = session(&src);
    s.apply(cluster(), &all_faces(), None).unwrap();
    for _ in 0..3 {
        s.apply(cluster(), &[up(0.1)], Some(7)).unwrap();
        assert_eq!(s.collision_state(cluster()), CollisionState::Pending);
        assert!(s.level_change(structure()).is_none(), "no rebuild mid-drag");
    }
    assert!(s.rebuild_collision(structure()).unwrap_err().contains("drag"));
    assert_eq!(s.collision_state(cluster()), CollisionState::Pending);
    s.seal();
    assert!(s.take_refusal().is_none());
    let z = floor_at(&rebuilt(&s), 1.0, 1.0).unwrap();
    assert!((z - 0.3).abs() < 1e-3, "{z}");
    // The drag is one undo step, its rebuild with it.
    assert!(s.undo());
    assert!(s.level_change(structure()).is_none());
    assert!(s.mesh(cluster()).unwrap().vert_ids().all(|v| s.mesh(cluster()).unwrap().position(v)[2] == 0.0));
}

#[test]
fn a_whole_bsp_opens_once_and_many_steps_are_one_undo_with_one_rebuild() {
    let src = fixture::fixture_with_textured_level();
    let mut s = GeometrySession::new();
    s.keep_collision(structure(), true);
    let opened = s.open_structure(&mut open(&src), &mut Local(src.clone()), structure(), false).unwrap();
    assert_eq!(opened, vec![cluster()]);
    // Opening again keeps what is open; no one cluster is active.
    assert_eq!(s.open_structure(&mut open(&src), &mut Local(src.clone()), structure(), false).unwrap(), opened);
    assert_eq!(s.active, None);

    // Two steps for one target are refused whole.
    let twice = [(cluster(), all_faces().to_vec()), (cluster(), vec![up(1.0)])];
    assert!(matches!(s.apply_many(&twice, None), Err(Error::Refused { .. })));
    assert!(!s.can_undo());

    let steps = [(cluster(), [all_faces().to_vec(), vec![up(0.25)]].concat())];
    let done = s.apply_many(&steps, None).unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(s.collision_state(cluster()), CollisionState::InStep { removed: s.level_change(structure()).unwrap().rebuilt.removed, added: s.level_change(structure()).unwrap().rebuilt.added });
    assert!((floor_at(&rebuilt(&s), 1.0, 1.0).unwrap() - 0.25).abs() < 1e-3);

    // A selection after it rebuilds nothing: the same change stands.
    let kept = s.level_change(structure()).unwrap() as *const _;
    s.apply_many(&[(cluster(), vec![MeshOp::SelectNone])], None).unwrap();
    assert!(std::ptr::eq(kept, s.level_change(structure()).unwrap()), "a selection-only step keeps the rebuilt level");

    // Sculpting is one target's, and the drag merges until it is sealed.
    s.apply_many(&[(cluster(), vec![MeshOp::SelectAll, up(0.25)])], Some(7)).unwrap();
    assert_eq!(s.collision_state(cluster()), CollisionState::Pending);
    // A selection merged into the drag keeps its rebuild pending.
    s.apply_many(&[(cluster(), vec![MeshOp::SelectAll])], Some(7)).unwrap();
    assert_eq!(s.collision_state(cluster()), CollisionState::Pending);
    s.apply_many(&[(cluster(), vec![up(0.25)])], Some(7)).unwrap();
    s.seal();
    assert!(s.take_refusal().is_none());
    assert!((floor_at(&rebuilt(&s), 1.0, 1.0).unwrap() - 0.75).abs() < 1e-3);
    assert!(s.undo());
    assert!((floor_at(&rebuilt(&s), 1.0, 1.0).unwrap() - 0.25).abs() < 1e-3, "the drag was one step");
}
