//! The invented level's health: as the file has it, with a hole in its
//! floor, and with a piece the save cannot write.
use std::io::Cursor;

use map::{Map, RawPointer, ResourceFile};
use mesh_edit::{DeleteWhat, MeshOp, SelectMode};
use scenario_edit::fixture;
use tags::geometry::RawSource;

use super::*;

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

fn session() -> (GeometrySession, Target) {
    let bytes = fixture::fixture_with_textured_level();
    let t = Target::new(TargetKind::Cluster, fixture::id(4), 0);
    let mut s = GeometrySession::new();
    s.open(&mut Map::from_reader(Cursor::new(bytes.clone())).unwrap(), &mut Local(bytes), t).unwrap();
    (s, t)
}

#[test]
fn the_file_as_it_is_opens_nothing_and_is_far_from_full() {
    let (s, t) = session();
    let h = s.health(t.tag);
    assert!(h.is_well(), "{h:?}");
    assert_eq!((h.rooms, h.openings.used), (Fill { used: 1, most: 512 }, 1));
    assert!(h.faces.used > 0 && h.faces.most == 32_767);
    assert_eq!((h.fullest, h.room.used), (Some(t), 6), "two triangles");
}

#[test]
fn a_hole_is_the_edges_round_it_and_not_the_files_own_border() {
    let (mut s, t) = session();
    let hole = [
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::SelectAll,
        MeshOp::Inset { thickness: 1.0, depth: 0.0, individual: false },
        MeshOp::Delete { what: DeleteWhat::Faces },
    ];
    s.apply(t, &hole, None).unwrap();
    let h = s.health(t.tag);
    assert_eq!((h.seal.open.len(), h.seal.non_manifold.len()), (4, 0));
    assert!(!h.is_well());
    assert!(h.over().is_none(), "open, and not over anything");
    assert!(s.undo());
    assert!(s.health(t.tag).is_well());
}

#[test]
fn what_there_is_too_much_of_is_said_with_the_most_the_game_holds() {
    let h = Health { rooms: Fill { used: 600, most: MAX_ROOMS }, ..Health::default() };
    assert_eq!(h.over().unwrap(), "600 rooms: the game holds 512");
    assert!(!h.is_well());
    assert!(Fill { used: 9, most: 10 }.share() > 0.89);
}

#[test]
fn the_surface_has_a_key_that_a_selection_leaves_and_an_edit_changes() {
    let (mut s, t) = session();
    let file = s.surface_key(t.tag);
    s.apply(t, &[MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll], None).unwrap();
    assert_eq!(s.surface_key(t.tag), file);
    s.apply(t, &[MeshOp::Inset { thickness: 1.0, depth: 0.0, individual: false }], None).unwrap();
    let inset = s.surface_key(t.tag);
    assert_ne!(inset, file);
    s.apply(t, &[MeshOp::SelectNone], None).unwrap();
    assert_eq!(s.surface_key(t.tag), inset);
    assert!(s.undo() && s.undo());
    assert_eq!(s.surface_key(t.tag), file);
}
