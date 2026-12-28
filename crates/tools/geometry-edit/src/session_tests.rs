//! The session on the invented textured map of `scenario_edit::fixture`:
//! one BSP (`id(4)`) with one cluster, the 4 by 4 floor quad, whose raw
//! block is local at `TEX_BLOCK_FILE`.
use super::*;
use crate::areas::{self, StructureAreas};
use map::{Map, RawPointer};
use mesh_edit::{MeshOp, SelectHow, SelectMode};
use scenario_edit::fixture::{self, META_FILE, TEX_BLOCK_FILE, TEX_SBSP};
use std::io::Cursor;

/// Raw data of the map itself.
struct Local(Vec<u8>);
impl RawSource for Local {
    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        if p.file != ResourceFile::Local {
            return Err(tags::Error::MissingResource(p.file));
        }
        let at = p.offset as usize;
        self.0
            .get(at..at + size as usize)
            .map(<[u8]>::to_vec)
            .ok_or(tags::Error::Invalid("raw read past the file"))
    }
}

fn cluster() -> Target {
    Target::new(TargetKind::Cluster, fixture::id(4), 0)
}

fn opened() -> (Vec<u8>, GeometrySession) {
    let bytes = fixture::fixture_with_textured_bsp();
    let mut map = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let mut s = GeometrySession::new();
    let info = s
        .open(&mut map, &mut Local(bytes.clone()), cluster())
        .unwrap();
    assert_eq!((info.verts, info.faces), (4, 2));
    assert!(info.local);
    (bytes, s)
}

fn lift(s: &mut GeometrySession, at: [f32; 3], dz: f32) -> Vec<MeshOp> {
    lift_on(s, cluster(), at, dz)
}

/// [`lift`] on `target`.
fn lift_on(s: &mut GeometrySession, target: Target, at: [f32; 3], dz: f32) -> Vec<MeshOp> {
    let mesh = s.mesh(target).unwrap();
    let v = mesh.vert_ids().find(|&v| mesh.position(v) == at).unwrap();
    let ops = vec![
        MeshOp::Select {
            ids: vec![v.0],
            how: SelectHow::Set,
        },
        MeshOp::Transform {
            matrix: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, dz],
            ],
            pivot: None,
        },
    ];
    s.apply(target, &ops, None).unwrap();
    ops
}

/// The map with `p` written, as `scenario_edit::save` writes it.
fn saved(source: &[u8], p: &Patches) -> Vec<u8> {
    let mut map = Map::from_reader(Cursor::new(source.to_vec())).unwrap();
    let mut edit = map.edit();
    for w in &p.tags {
        match w.space {
            None => edit.patch_metadata(w.address, &w.bytes).unwrap(),
            Some(space) => edit.patch_bsp(space, w.address, &w.bytes).unwrap(),
        }
    }
    for w in &p.raw {
        edit.patch_raw(w.block, w.block_size, w.offset, &w.bytes)
            .unwrap();
    }
    for a in &p.appended {
        let word = edit.append_raw(&a.bytes, a.align).unwrap().encode();
        let writes = std::iter::once(RegionWrite {
            space: a.pointer_space,
            address: a.pointer_address,
            bytes: word.to_le_bytes().to_vec(),
            was: a.old.encode().to_le_bytes().to_vec(),
        })
        .chain(a.writes.iter().cloned());
        for w in writes {
            match w.space {
                None => edit.patch_metadata(w.address, &w.bytes).unwrap(),
                Some(space) => edit.patch_bsp(space, w.address, &w.bytes).unwrap(),
            }
        }
    }
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();
    out.into_inner()
}

#[test]
fn listing_names_the_cluster_with_its_counts() {
    let bytes = fixture::fixture_with_textured_bsp();
    let mut map = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let all = crate::list(&mut map, &mut Local(bytes));
    let c = all.iter().find(|t| t.target == cluster()).unwrap();
    assert_eq!((c.vertices, c.triangles, c.parts, c.local), (4, 2, 1, true));
}

#[test]
fn an_unedited_target_writes_nothing() {
    let (_, mut s) = opened();
    s.apply(cluster(), &[MeshOp::SelectAll], None).unwrap();
    assert_eq!(s.changes().unwrap(), Patches::default());
    assert_eq!(s.check(None)[0].class, WriteClass::Unchanged);
    assert!(!s.has_changes());
}

#[test]
fn a_moved_vertex_saves_only_its_bytes_the_bounds_and_the_checksum() {
    let (source, mut s) = opened();
    lift(&mut s, [4.0, 4.0, 0.0], 1.0);
    let check = &s.check(Some(cluster()))[0];
    assert_eq!(
        (check.class, check.moved, check.refused.clone()),
        (WriteClass::InPlace, 1, None)
    );
    assert!(check.lightmap_stale > 0);
    let p = s.changes().unwrap();
    let out = saved(&source, &p);
    assert_eq!(out.len(), source.len());
    let block_len = p.raw[0].block_size as usize;
    let block = TEX_BLOCK_FILE..TEX_BLOCK_FILE + block_len;
    let cluster_bounds = META_FILE + TEX_SBSP + 0x180 + 0x54;
    let bounds = cluster_bounds..cluster_bounds + 24;
    for i in (0..out.len()).filter(|&i| out[i] != source[i]) {
        assert!(
            block.contains(&i) || bounds.contains(&i) || (0x2d0..0x2d4).contains(&i),
            "byte {i:#x} changed"
        );
    }
    // It reads back to the edited position, and the cluster's bounds hold it.
    let mut map = Map::from_reader(Cursor::new(out.clone())).unwrap();
    let render = StructureRender::read(&mut map, fixture::id(4)).unwrap();
    assert_eq!(render.clusters[0].bounds, [0.0, 4.0, 0.0, 4.0, 0.0, 1.0]);
    let section = render.clusters[0]
        .geometry
        .load(&mut Local(out), None)
        .unwrap()
        .unwrap();
    let v = section.vertices(None).unwrap();
    assert_eq!(v.positions[3], [4.0, 4.0, 1.0]);
    assert_eq!(
        v.positions[..3],
        [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]]
    );
}

/// Each patch names its section and carries the map's bytes it replaces:
/// what a live write sends as its owner and `was`.
#[test]
fn each_patch_names_its_owner_and_the_bytes_it_replaces() {
    let (source, mut s) = opened();
    lift(&mut s, [4.0, 4.0, 0.0], 1.0);
    let p = s.changes().unwrap();
    assert!(!p.raw.is_empty() && !p.tags.is_empty());
    for w in &p.raw {
        assert_eq!(w.owner, cluster());
        assert_eq!(w.was.len(), w.bytes.len());
        let at = w.block.offset as usize + w.offset as usize;
        assert_eq!(w.was, source[at..at + w.was.len()]);
        assert_ne!(w.was, w.bytes);
    }
    let mut map = Map::from_reader(Cursor::new(source.clone())).unwrap();
    for w in &p.tags {
        assert_eq!(w.was.len(), w.bytes.len());
        let space = w.space.or(map.metadata_space()).unwrap();
        let at = space.translate(w.address, w.was.len() as u32).unwrap();
        let held = map.read_file_range(at, w.was.len() as u64).unwrap();
        assert_eq!(w.was, held);
    }
}

#[test]
fn undo_and_redo_restore_the_mesh_the_log_and_the_changes() {
    let (_, mut s) = opened();
    let ops = lift(&mut s, [4.0, 4.0, 0.0], 1.0);
    let edited = s.changes().unwrap();
    assert_eq!(s.ops(cluster()), ops.as_slice());
    assert!(s.undo());
    assert_eq!(s.changes().unwrap(), Patches::default());
    assert!(s.ops(cluster()).is_empty());
    assert!(s.redo());
    assert_eq!(s.changes().unwrap(), edited);
    // A drag's steps merge into one.
    let key = 7;
    for dz in [0.25, 0.25] {
        s.apply(
            cluster(),
            &[MeshOp::Transform {
                matrix: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, dz],
                ],
                pivot: None,
            }],
            Some(key),
        )
        .unwrap();
    }
    s.seal();
    assert!(s.undo());
    assert_eq!(s.changes().unwrap(), edited);
}

#[test]
fn replaying_the_op_log_gives_the_current_mesh() {
    let (_, mut s) = opened();
    lift(&mut s, [4.0, 0.0, 0.0], -0.5);
    lift(&mut s, [0.0, 4.0, 0.0], 2.0);
    let mut replay = Mesh::clone(&s.find(cluster()).unwrap().original);
    replay.apply_all(s.ops(cluster())).unwrap();
    assert_eq!(replay.export(), s.mesh(cluster()).unwrap().export());
}

fn extrude() -> Vec<MeshOp> {
    vec![
        MeshOp::Mode {
            mode: SelectMode::Face,
        },
        MeshOp::SelectAll,
        MeshOp::ExtrudeFaces {
            offset: [0.0, 0.0, 1.0],
        },
    ]
}

fn opened_on(bytes: &[u8]) -> GeometrySession {
    let mut map = Map::from_reader(Cursor::new(bytes.to_vec())).unwrap();
    let mut s = GeometrySession::new();
    s.open(&mut map, &mut Local(bytes.to_vec()), cluster())
        .unwrap();
    s
}

#[test]
fn a_count_change_on_a_map_that_cannot_take_raw_data_is_refused_and_named() {
    // The textured map's raw data lies past its metadata.
    let (_, mut s) = opened();
    s.apply(cluster(), &extrude(), None).unwrap();
    assert_eq!(s.class(cluster()), Some(WriteClass::Grown));
    let e = s.changes().unwrap_err().to_string();
    assert!(e.contains(&cluster().id()) && e.contains("grown"), "{e}");
    assert!(s.check(None)[0].refused.is_some());
}

#[test]
fn a_grown_cluster_saves_and_reads_back_to_the_exported_mesh() {
    let source = fixture::fixture_with_textured_bsp_last();
    let mut s = opened_on(&source);
    s.apply(cluster(), &extrude(), None).unwrap();
    let check = &s.check(Some(cluster()))[0];
    assert_eq!((check.class, check.refused.clone()), (WriteClass::Grown, None));
    let export = s.mesh(cluster()).unwrap().export();
    let p = s.changes().unwrap();
    assert_eq!(p.appended.len(), 1);
    let a = &p.appended[0];
    assert_eq!(a.target, cluster());
    assert_eq!(a.old.offset as usize, TEX_BLOCK_FILE);
    let out = saved(&source, &p);

    // The saved map validates, its metadata still ends the file, and a
    // scenario block can still grow.
    let mut map = Map::from_reader(Cursor::new(out.clone())).unwrap();
    map.validate_checksum().unwrap();
    assert_eq!(map.raw_append_refusal(), None);
    let mut edit = map.edit();
    edit.append_metadata(&[0; 0x54], 16).unwrap();
    edit.write_to(&mut Cursor::new(Vec::new())).unwrap();

    // It reads back to the export: counts, positions, triangles by part.
    let render = StructureRender::read(&mut map, fixture::id(4)).unwrap();
    let g = &render.clusters[0].geometry;
    let block = g.block.block.unwrap();
    assert_ne!(block.offset as usize, TEX_BLOCK_FILE, "the old block is unreferenced");
    assert_eq!(block.offset, source.len() as u32 - 0x2200);
    assert_eq!(usize::from(g.info.total_vertex_count), export.positions.len());
    assert_eq!(usize::from(g.info.total_triangle_count), export.triangles.len());
    let section = g.load(&mut Local(out.clone()), Some(1)).unwrap().unwrap();
    let v = section.vertices(None).unwrap();
    assert_eq!(v.positions, export.positions);
    let triangles: Vec<[u32; 3]> = section
        .parts
        .iter()
        .flat_map(|p| section.part_triangles(p))
        .map(|t| t.map(u32::from))
        .collect();
    assert_eq!(triangles, export.triangles);
    assert!(section.parts.iter().all(|p| p.is_triangle_list()));
    assert_eq!(section.subparts.len(), section.parts.len());
    // The cluster's bounds hold the extruded top.
    assert_eq!(render.clusters[0].bounds[5], 1.0);
    // Nothing else names the old block.
    for c in &render.clusters {
        assert_ne!(c.geometry.block.block.map(|b| b.offset), Some(TEX_BLOCK_FILE as u32));
    }
}

#[test]
fn an_unedited_grown_target_writes_nothing_and_undo_drops_the_append() {
    let source = fixture::fixture_with_textured_bsp_last();
    let mut s = opened_on(&source);
    s.apply(cluster(), &extrude(), None).unwrap();
    assert_eq!(s.changes().unwrap().appended.len(), 1);
    assert!(s.undo());
    assert_eq!(s.changes().unwrap(), Patches::default());
}

#[test]
fn a_bucket_that_lights_scenery_leaves_the_clusters_free_to_grow() {
    let mut source = fixture::fixture_with_textured_bsp_last();
    // A flagged bucket and one reference of an object with an offset, in the
    // lightmap's spare room (its palette's tail), in the moved metadata.
    let meta = source.len() - 0x2000;
    let file = |at: usize| meta + at;
    let addr = |at: usize| fixture::META + at as u32;
    let (bucket, reference, offsets) = (
        fixture::TEX_LTMP + 0x500,
        fixture::TEX_LTMP + 0x540,
        fixture::TEX_LTMP + 0x550,
    );
    let group = fixture::TEX_LTMP + 0x110;
    source[file(bucket)..file(bucket) + 0x38].fill(0);
    source[file(bucket)] = 1;
    // No raw block of its own.
    fixture::put(&mut source, file(bucket) + 0xc, u32::MAX);
    fixture::put(&mut source, file(group) + 0x40, 1);
    fixture::put(&mut source, file(group) + 0x44, addr(bucket));
    source[file(reference)..file(reference) + 0x10].fill(0);
    fixture::put(&mut source, file(reference) + 4, 1);
    fixture::put(&mut source, file(reference) + 8, addr(offsets));
    fixture::put(&mut source, file(group) + 0x60, 1);
    fixture::put(&mut source, file(group) + 0x64, addr(reference));
    let mut s = opened_on(&source);
    // A selection exports what the untouched mesh does: nothing to refuse.
    s.apply(cluster(), &[MeshOp::SelectAll], None).unwrap();
    let check = &s.check(None)[0];
    assert_eq!((check.class, check.refused.clone()), (WriteClass::Unchanged, None));
    assert_eq!(s.changes().unwrap(), Patches::default());
    // The cluster has its own coordinates on the lightmap, so its counts can
    // change.
    s.apply(cluster(), &extrude(), None).unwrap();
    let check = &s.check(None)[0];
    assert_eq!((check.class, check.refused.clone()), (WriteClass::Grown, None));
    assert_eq!(s.changes().unwrap().appended.len(), 1);
    // A moved vertex is still in place.
    assert!(s.undo());
    lift(&mut s, [4.0, 4.0, 0.0], 1.0);
    assert!(s.changes().unwrap().appended.is_empty());
}

#[test]
fn a_definition_that_a_bucket_lights_keeps_its_counts() {
    let of = |kind, index| Target::new(kind, fixture::id(4), index);
    let lit = LitSets { unreadable: false, definitions: vec![2] };
    let why = lit_of(&lit, of(TargetKind::InstanceDef, 2)).unwrap();
    assert!(why.contains("lightmap bucket"), "{why}");
    assert!(lit_of(&lit, of(TargetKind::InstanceDef, 1)).is_none());
    assert!(lit_of(&lit, of(TargetKind::Cluster, 2)).is_none(), "a cluster's number is not a definition's");
    let unknown = LitSets { unreadable: true, ..LitSets::default() };
    assert!(lit_of(&unknown, of(TargetKind::InstanceDef, 0)).is_some());
    assert!(lit_of(&unknown, cluster()).is_none());
}

#[test]
fn a_failed_op_list_changes_nothing() {
    let (_, mut s) = opened();
    let ops = [
        MeshOp::SelectAll,
        MeshOp::SelectNone,
        MeshOp::Transform {
            matrix: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 1.0],
            ],
            pivot: None,
        },
    ];
    let e = s.apply(cluster(), &ops, None).unwrap_err();
    assert!(matches!(e, Error::Op(2, _)), "{e}");
    assert!(!s.can_undo());
    assert!(s.ops(cluster()).is_empty());
    assert_eq!(s.mesh(cluster()).unwrap().selection().len(), 0);
}

#[test]
fn a_sculpt_stroke_on_a_cluster_whose_level_collision_cannot_be_read_is_refused() {
    // The textured map's structure has no collision BSP: a stroke must
    // rebuild it (level_rebuild_tests.rs), so it is refused, by name.
    let (_, mut s) = opened();
    let stroke = MeshOp::Sculpt(mesh_edit::Stroke {
        detail: Some(0.5),
        ..mesh_edit::Stroke::dab(mesh_edit::Brush::Raise, [2.0, 2.0, 0.0], 1.5, 0.5)
    });
    let e = s.apply(cluster(), std::slice::from_ref(&stroke), None).unwrap_err();
    let Error::Refused { reason, .. } = &e else { panic!("{e}") };
    assert!(
        reason.starts_with("the structure's level collision cannot be read")
            && reason.contains("0 collision BSPs"),
        "{reason}"
    );
    assert!(s.ops(cluster()).is_empty());
    assert_eq!(s.mesh(cluster()).unwrap().vert_count(), 4);
    assert!(!s.can_undo());
    // An edit that is not a stroke still goes through.
    lift(&mut s, [4.0, 4.0, 0.0], 1.0);
}

#[test]
fn a_whole_structure_opens_with_no_active_cluster_and_closes_what_was_not_edited() {
    let bytes = fixture::fixture_with_textured_bsp();
    let mut map = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let mut s = GeometrySession::new();
    let rev = s.rev();
    let opened = s.open_structure(&mut map, &mut Local(bytes.clone()), fixture::id(4), false).unwrap();
    assert_eq!(opened, vec![cluster()]);
    assert_eq!(s.active, None, "a whole BSP has no one active cluster");
    assert!(s.rev() > rev, "the window redraws what opened");
    assert_eq!(s.mesh(cluster()).unwrap().face_count(), 2);
    // Only selected: closing the structure drops it.
    s.apply_many(&[(cluster(), vec![MeshOp::SelectAll])], None).unwrap();
    assert!(s.can_undo());
    s.close_structure(fixture::id(4));
    assert!(s.is_open(cluster()), "a selection step is an edit of the undo state: it stays");
    s.undo();
    s.close_structure(fixture::id(4));
    assert!(!s.is_open(cluster()));
}

#[test]
fn a_target_read_off_the_session_opens_as_one_read_by_it_and_never_replaces_an_open_one() {
    let bytes = fixture::fixture_with_textured_bsp();
    let read = || {
        let (map, raw) = (bytes.clone(), bytes.clone());
        // On a thread of its own, as Studio's worker reads it.
        std::thread::spawn(move || {
            let mut map = Map::from_reader(Cursor::new(map)).unwrap();
            GeometrySession::read_target(&mut map, &mut Local(raw), cluster()).unwrap()
        })
        .join()
        .unwrap()
    };
    let (_, inline) = opened();
    let mut s = GeometrySession::new();
    let info = s.open_read(read());
    assert_eq!((info.verts, info.faces, info.local), (4, 2, true));
    assert_eq!(s.active, Some(cluster()));
    assert_eq!(s.name(cluster()), inline.name(cluster()));
    // An edit made since stays: the later read only makes it active.
    lift(&mut s, [4.0, 4.0, 0.0], 1.0);
    s.active = None;
    s.open_read(read());
    assert_eq!(s.active, Some(cluster()));
    assert_eq!(s.ops(cluster()).len(), 2);
    assert_eq!(s.open_targets(), vec![cluster()]);

    let mut map = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let mut whole = GeometrySession::new();
    let reads = GeometrySession::read_structure(&mut map, &mut Local(bytes.clone()), fixture::id(4), false).unwrap();
    assert_eq!(whole.open_structure_read(reads), vec![cluster()]);
    assert_eq!(whole.active, None, "a whole BSP has no one active cluster");
}

/// A window with one thread reads a structure a few targets at a time.
#[test]
fn a_structure_is_read_part_by_part() {
    let (bytes, _) = opened();
    let mut map = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let mut raw = Local(bytes);
    let mut reader = StructureReader::new(&mut map, fixture::id(4), false).unwrap();
    assert_eq!(reader.progress(), (0, 1));
    drop(reader.read(&mut map, &mut raw, 1).unwrap());
    assert_eq!(reader.progress(), (0, 1), "what is not taken is not kept");
    let part = reader.read(&mut map, &mut raw, 1).unwrap();
    reader.take(part);
    assert_eq!(reader.progress(), (1, 1));
    let mut whole = GeometrySession::new();
    assert_eq!(whole.open_structure_read(reader.finish()), vec![cluster()]);

    let all = areas::read_areas(&mut map, &mut raw);
    let bsp = areas::structures(&map)[0];
    let areas = StructureAreas::open(&mut map, &mut raw, bsp).unwrap();
    let parts: Vec<_> = (0..areas.len()).flat_map(|n| areas.read(&mut raw, n..n + 1)).collect();
    assert_eq!(parts.len(), all.len());
    assert!(parts.iter().zip(&all).all(|(a, b)| a.target == b.target && a.tris == b.tris));
}

#[test]
fn many_steps_are_all_or_nothing() {
    let (_, mut s) = opened();
    let other = Target::new(TargetKind::Cluster, fixture::id(4), 7);
    let steps = [
        (cluster(), vec![MeshOp::SelectAll, MeshOp::Transform { matrix: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]], pivot: None }]),
        (other, vec![MeshOp::SelectAll]),
    ];
    assert!(matches!(s.apply_many(&steps, None), Err(Error::NotOpen(_))));
    assert!(s.ops(cluster()).is_empty(), "the open cluster's step was not kept either");
    assert!(!s.can_undo());
    let rev = s.rev();
    let done = s.apply_many(&steps[..1], None).unwrap();
    assert_eq!(done.len(), 1);
    assert!(s.rev() > rev);
    assert!(s.mesh(cluster()).unwrap().vert_ids().all(|v| s.mesh(cluster()).unwrap().position(v)[2] == 1.0));
}

/// The first of two parts of an invented model, a quad each, whose blocks
/// are in `file`.
fn model_in(file: map::ResourceFile, no_append: Option<&str>) -> (Target, SectionSource, GeometrySession) {
    use crate::grow::tests::{b16, descriptors, part, res, section};
    use tags::geometry::ResourceKind;

    let boxed = Compression { position: [-1.0, 1.0, -1.0, 1.0, 0.0, 2.0], texcoord: [0.0, 1.0, 0.0, 1.0] };
    let mut rows = Vec::new();
    for (x, y) in [(-32767i16, -32767i16), (32767, -32767), (-32767, 32767), (32767, 32767)] {
        for c in [x, y, -32767] {
            rows.extend(c.to_le_bytes());
        }
    }
    // A corner of the picture at each corner of the quad.
    let uvs = [[-32767i16, -32767], [32767, -32767], [-32767, 32767], [32767, 32767]];
    let uvs = uvs.iter().flatten().flat_map(|c| c.to_le_bytes()).collect();
    let resources = vec![
        res(ResourceKind::Block, 0, 0x48, part(6, 0xb, 0)),
        res(ResourceKind::Block, 8, 8, b16(&[0, 6, 0xffff, 0])),
        res(ResourceKind::Block, 0x20, 2, b16(&[0, 1, 2, 1, 3, 2])),
        res(ResourceKind::Block, 0x38, 0x20, descriptors(&[(2, 6), (0x19, 4)])),
        res(ResourceKind::VertexBuffer, 0x38, 0, rows),
        res(ResourceKind::VertexBuffer, 0x38, 1, uvs),
    ];
    let (quad, mut info) = section(MODEL_SECTION, resources);
    info.block = Some(RawPointer { file, offset: 0x8000 });
    let positions = quad.vertices(Some(&boxed)).unwrap().positions;
    let source = SectionSource::new(&quad, &info, MODEL_SECTION, positions, false).unwrap();
    let field = |address: u32| FieldAt { space: None, address };
    let record = |n: u32| RecordAt {
        at: field(0x1000 + n * MODEL_SECTION_RECORD as u32),
        bytes: vec![0; MODEL_SECTION_RECORD],
        info: MODEL_BLOCK_INFO,
        resources_at: field(0x2000 + n * 0x100),
        resources: info.resources.iter().flat_map(|r| r.encode()).collect(),
    };
    let target = Target::new(TargetKind::ModeSection, fixture::id(5), 0);
    let model = ModelSource {
        tag: target.tag,
        sections: vec![Some(source.clone()), Some(source.clone())],
        records: vec![Some(record(0)), Some(record(1))],
        compression: Some(boxed),
        box_at: Some(field(0x3000)),
        sky: false,
        lods: Vec::new(),
        node_maps: vec![Vec::new(), Vec::new()],
        rigid: vec![None, None],
        skeleton: Err("it is invented".into()),
    };
    let (mesh, _) = Mesh::from_triangles(section_source(&quad, Some(&boxed)).unwrap()).unwrap();
    let opened = Opened {
        target,
        name: "a quad".into(),
        source: Source::Model { local: file == map::ResourceFile::Local, model: Arc::new(model), section: 0 },
        original: Arc::new(mesh),
        no_append: no_append.map(str::to_owned),
    };
    let mut s = GeometrySession::new();
    s.open_read(TargetRead(opened));
    (target, source, s)
}

/// A corner of the quad.
fn corner(s: &GeometrySession, t: Target) -> [f32; 3] {
    let mesh = s.mesh(t).unwrap();
    mesh.position(mesh.vert_ids().next().unwrap())
}

#[test]
fn a_part_in_a_shared_cache_is_copied_into_the_map_as_it_is_written() {
    use map::ResourceFile::{Local, Shared};

    // What the same edit writes over a block of the map's own.
    let (t, source, mut here) = model_in(Local, None);
    let at = corner(&here, t);
    lift_on(&mut here, t, at, 0.5);
    let p = here.changes().unwrap();
    assert!(p.appended.is_empty() && !p.raw.is_empty());
    assert!(!p.from_disc, "it holds the corner that was moved");
    let mut want = source.bytes.clone();
    for w in &p.raw {
        want[w.offset as usize..][..w.bytes.len()].copy_from_slice(&w.bytes);
    }

    let (t, source, mut away) = model_in(Shared, None);
    assert!(away.changes().unwrap().is_empty());
    lift_on(&mut away, t, at, 0.5);
    assert_eq!(away.check(Some(t))[0].refused, None);
    let p = away.changes().unwrap();
    assert!(p.raw.is_empty() && p.tags.is_empty(), "the other cache is not written");
    let [a] = &p.appended[..] else { panic!("{:?}", p.appended) };
    assert_eq!((a.target, a.old, a.pointer_address), (t, source.block, 0x1000 + MODEL_BLOCK_INFO as u32));
    assert!(a.bytes == want && a.writes.is_empty() && !a.reload);
    assert!(p.from_disc, "it holds the whole part");
    away.undo();
    assert!(away.changes().unwrap().is_empty());

    // Past the model's box, the other part is written again too.
    lift_on(&mut away, t, at, -5.0);
    let p = away.changes().unwrap();
    assert!(p.raw.is_empty());
    assert_eq!(p.appended.iter().map(|a| a.target.index).collect::<Vec<_>>(), [0, 1]);

    let (t, _, mut full) = model_in(Shared, Some("it is full"));
    lift_on(&mut full, t, at, 0.5);
    assert!(full.check(Some(t))[0].refused.as_ref().is_some_and(|why| why.contains("it is full")));
    assert!(full.changes().is_err());
}

/// A part of the map's own is the disc's again where the save writes
/// vertices nobody moved.
#[test]
fn an_edit_that_writes_the_rest_of_a_model_again_is_from_the_disc() {
    let (t, _, mut s) = model_in(map::ResourceFile::Local, None);
    let at = corner(&s, t);
    lift_on(&mut s, t, at, -5.0);
    let p = s.changes().unwrap();
    assert!(p.appended.is_empty() && p.from_disc, "the box grew, so every vertex is written again");
    s.undo();
    assert!(!s.changes().unwrap().from_disc);

    // With a face taken out the block is a new one, its vertices as they were.
    let first = s.mesh(t).unwrap().face_ids().next().unwrap();
    let ops = [
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::Select { ids: vec![first.0], how: SelectHow::Set },
        MeshOp::Delete { what: mesh_edit::DeleteWhat::Faces },
    ];
    s.apply(t, &ops, None).unwrap();
    let p = s.changes().unwrap();
    assert_eq!(p.appended.len(), 1);
    assert!(!p.from_disc);
}

/// Faces moved past the box of the model's texture coordinates are saved:
/// the box grows, and the other part is written again in it.
#[test]
fn a_move_on_the_picture_past_the_models_box_grows_it() {
    let (t, source, mut s) = model_in(map::ResourceFile::Local, None);
    let slide = |by: f32| [MeshOp::SelectAll, MeshOp::UvTransform { matrix: [[0.5, 0.0, by], [0.0, 1.0, 0.0]] }];
    // Half as wide and still in the box: only this part is written.
    s.apply(t, &slide(0.25), None).unwrap();
    let p = s.changes().unwrap();
    assert!(p.tags.is_empty() && p.raw.iter().all(|w| w.owner == t) && !p.from_disc, "{:?}", p.tags);
    s.undo();

    s.apply(t, &slide(1.0), None).unwrap();
    assert_eq!(s.check(Some(t))[0].refused, None);
    let p = s.changes().unwrap();
    let mut held = floats(&[-1.0, 1.0, -1.0, 1.0, 0.0, 2.0, 0.0, 1.0, 0.0, 1.0]);
    for w in &p.tags {
        let at = (w.address - 0x3000) as usize;
        assert_eq!(held[at..at + w.was.len()], w.was);
        held[at..at + w.bytes.len()].copy_from_slice(&w.bytes);
    }
    assert_eq!(held, floats(&[-1.0, 1.0, -1.0, 1.0, 0.0, 2.0, 0.0, 1.5, 0.0, 1.0]), "across alone, and no position");
    assert!(p.from_disc, "the other part holds what nobody moved");

    // Each part as it is once saved: where its corners lie across.
    let across = |index: u32| -> Vec<f32> {
        let mut block = source.bytes.clone();
        for w in p.raw.iter().filter(|w| w.owner.index == index) {
            block[w.offset as usize..][..w.bytes.len()].copy_from_slice(&w.bytes);
        }
        let rows = source.data.resource(tags::geometry::ResourceKind::VertexBuffer, 0x38, 1).unwrap();
        // The stream's bytes are in the block as they are in the section.
        let at = source.bytes.windows(rows.len()).position(|b| b == rows).unwrap();
        block[at..at + 16].chunks(4).map(|r| (f32::from(i16::from_le_bytes([r[0], r[1]])) / 32767.0 + 1.0) * 0.75).collect()
    };
    let near = |got: Vec<f32>, want: [f32; 4]| assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-4), "{got:?} for {want:?}");
    near(across(0), [1.0, 1.5, 1.0, 1.5]);
    near(across(1), [0.0, 1.0, 0.0, 1.0]);
}

#[test]
fn a_meshs_class_is_worked_out_once_and_again_after_an_edit() {
    let (_, mut s) = opened();
    let cached = |s: &GeometrySession| {
        let c = s.classified.lock().unwrap();
        assert!(c.len() <= 1, "one entry per target");
        c.first().map(|e| e.2.clone())
    };
    assert_eq!(s.class(cluster()), Some(WriteClass::Unchanged));
    let first = cached(&s).unwrap();
    // A check and a save's collect reuse it.
    s.check(None);
    let _ = s.changes();
    assert!(Arc::ptr_eq(&first, &cached(&s).unwrap()));
    // An edit makes a new mesh: its class is worked out again.
    lift(&mut s, [4.0, 4.0, 0.0], 1.0);
    assert_eq!(s.class(cluster()), Some(WriteClass::InPlace));
    let second = cached(&s).unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    // Undo brings the first mesh back, which is worked out again (the
    // cache holds the latest mesh of each target only).
    s.undo();
    assert_eq!(s.class(cluster()), Some(WriteClass::Unchanged));
}

#[test]
fn a_wide_twin_lists_and_opens_its_sections_from_the_wgeo_tag_and_refuses_a_save() {
    // The twin writer decomposes its source (`map::build::TagSet::from_map`),
    // which takes a retail-layout map only: the floor built by `TagSet`.
    let (bytes, bsp) = fixture::fixture_with_textured_bsp_retail();
    let wide = Target::new(TargetKind::Cluster, bsp, 0);
    let mut source = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let twin = level_geo::twin::write(&mut source, None).expect("the fixture twins").bytes;
    let counts = |b: &[u8]| {
        let mut map = Map::from_reader(Cursor::new(b.to_vec())).unwrap();
        let all = crate::list(&mut map, &mut Local(b.to_vec()));
        let c = all.iter().find(|t| t.target == wide).unwrap();
        (c.vertices, c.triangles, c.parts, c.local)
    };
    assert_eq!(counts(&twin), counts(&bytes));
    assert_eq!(counts(&twin), (4, 2, 1, true));

    let mut map = Map::from_reader(Cursor::new(twin.clone())).unwrap();
    let mut s = GeometrySession::new();
    let info = s.open(&mut map, &mut Local(twin.clone()), wide).unwrap();
    assert_eq!((info.verts, info.faces), (4, 2));
    let (_, mut retail) = opened();
    assert_eq!(s.mesh(wide).unwrap().export().positions, retail.mesh(cluster()).unwrap().export().positions);

    // A moved vertex is refused at the check and the save, not written.
    lift_on(&mut s, wide, [4.0, 4.0, 0.0], 1.0);
    let check = &s.check(Some(wide))[0];
    assert_eq!(check.refused.as_deref(), Some(level_geo::store::WIDE_WRITE_REFUSAL));
    let e = s.changes().unwrap_err();
    assert_eq!(e.to_string(), format!("{}: {}", wide.id(), level_geo::store::WIDE_WRITE_REFUSAL));
    lift(&mut retail, [4.0, 4.0, 0.0], 1.0);
    assert!(retail.changes().is_ok());
}

/// A face that wears a material past the structure's list saves once the
/// material is added to it, and only what is worn is added.
#[test]
fn a_face_can_wear_a_material_the_save_adds_to_the_list() {
    let mut s = opened_on(&fixture::fixture_with_textured_bsp_last());
    let bsp = cluster().tag;
    let wear = |s: &mut GeometrySession, material| {
        let ops = [MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, MeshOp::SetMaterial { material }];
        s.apply(cluster(), &ops, None).unwrap();
    };
    wear(&mut s, 1);
    assert!(s.changes().unwrap_err().to_string().contains("outside the structure's 1 materials"));
    assert!(s.worn_materials().is_empty());
    s.add_material(bsp, [1; 0x20]);
    s.add_material(bsp, [2; 0x20]);
    let saved = s.changes().unwrap();
    assert!(saved.raw.is_empty() && saved.appended.iter().all(|a| a.reload), "a running game has it after a reload");
    assert_eq!(s.worn_materials(), [(bsp, &[[1; 0x20]][..])]);
}

/// A plainer copy whose bones are fewer than its near level's takes the ones
/// it lacks, and its save writes them.
#[test]
fn a_plainer_copy_takes_the_bones_it_lacks() {
    use mesh_edit::{Corner, Skin};

    let (high, _, mut read) = model_in(map::ResourceFile::Local, None);
    let low = Target::new(TargetKind::ModeSection, high.tag, 1);
    let Source::Model { model, .. } = read.opened.remove(0).source else { panic!("a model's part") };
    let model = Arc::into_inner(model).expect("the session let go of it");
    let bone = rig::Bone { name: None, parent: None, rest: [[0.0; 4]; 4] };
    let model = Arc::new(ModelSource {
        lods: vec![(model.box_at.unwrap(), [1, -1, -1, -1, -1, 0])],
        node_maps: vec![vec![4, 9], vec![4]],
        skeleton: Ok(vec![bone; 10]),
        ..model
    });
    // A quad whose far half follows the second bone.
    let quad = |skins: [u8; 4]| {
        let source = mesh_edit::Source {
            positions: vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
            corners: vec![Corner::default(); 4],
            skins: skins.map(|n| Some(Skin::rigid(n))).to_vec(),
            triangles: vec![[0, 1, 2], [1, 3, 2]],
            groups: vec![0; 2],
            materials: vec![0; 2],
        };
        Arc::new(Mesh::from_triangles(source).unwrap().0)
    };
    let mut s = GeometrySession::new();
    for (target, section, skins) in [(high, 0, [0, 0, 1, 1]), (low, 1, [0; 4])] {
        let source = Source::Model { local: true, model: model.clone(), section };
        s.open_read(TargetRead(Opened { target, name: "a quad".into(), source, original: quad(skins), no_append: None }));
    }

    let made = s.auto_lower_lods(high, &[1.0]).unwrap();
    assert_eq!((made[0].target, made[0].faces), (low, 2));
    assert_eq!(s.edited_bones(low), Some(&[4u8, 9][..]), "its own keeps its place");
    assert_eq!(s.edited_bones(high), None);
    let lod = s.mesh(low).unwrap().export();
    let written = s.reskin(low, &lod).unwrap().expect("it follows a bone more");
    assert_eq!(written.map, [4, 9]);
    // The level's own four vertices keep their places, with no face on them,
    // and the quad's four come after.
    let bones: Vec<u8> = written.skins.iter().map(|s| s.nodes[0]).collect();
    let (was, made) = bones.split_at(4);
    assert_eq!((was, made.len()), (&[0u8; 4][..], 4));
    assert_eq!(made.iter().filter(|&&n| n == 1).count(), 2, "the far half follows the bone it brought: {made:?}");
    assert!(lod.vert_ids[..4].iter().all(Option::is_none) && lod.vert_ids[4..].iter().all(Option::is_some));
    assert!(s.undo());
    assert_eq!(s.edited_bones(low), None, "one step of undo takes the bones too");
}

/// A plainer copy without the near level's glass takes the part, and its save
/// writes it: a Warthog's hull has parts its far copies have not.
#[test]
fn a_plainer_copy_takes_the_parts_it_lacks() {
    use crate::grow::tests::part;
    use mesh_edit::Corner;
    use tags::bytes::u16_at;
    use tags::geometry::ResourceKind;

    let (high, _, mut read) = model_in(map::ResourceFile::Local, None);
    let low = Target::new(TargetKind::ModeSection, high.tag, 1);
    let Source::Model { model, .. } = read.opened.remove(0).source else { panic!("a model's part") };
    let mut model = Arc::into_inner(model).expect("the session let go of it");
    model.lods = vec![(model.box_at.unwrap(), [1, -1, -1, -1, -1, 0])];
    // The near level draws a triangle in each of two materials, the far one
    // all of its quad in the second.
    for (n, parts) in [[part(3, 0xb, 0), part(3, 0xb, 1)].concat(), part(6, 0xb, 1)].into_iter().enumerate() {
        let section = model.sections[n].as_mut().unwrap();
        *section.data.resource_mut(ResourceKind::Block, 0, 0).unwrap() = parts;
    }
    let model = Arc::new(model);
    let quad = |groups: [u16; 2], materials: [u16; 2]| {
        let source = mesh_edit::Source {
            positions: vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
            corners: vec![Corner::default(); 4],
            skins: Vec::new(),
            triangles: vec![[0, 1, 2], [1, 3, 2]],
            groups: groups.to_vec(),
            materials: materials.to_vec(),
        };
        Arc::new(Mesh::from_triangles(source).unwrap().0)
    };
    let mut s = GeometrySession::new();
    for (target, section, original) in [(high, 0, quad([0, 1], [0, 1])), (low, 1, quad([0, 0], [1, 1]))] {
        let source = Source::Model { local: true, model: model.clone(), section };
        s.open_read(TargetRead(Opened { target, name: "a quad".into(), source, original, no_append: None }));
    }

    s.auto_lower_lods(high, &[1.0]).unwrap();
    let lod = s.mesh(low).unwrap().export();
    let mut worn: Vec<_> = lod.groups.iter().copied().zip(lod.materials.iter().copied()).collect();
    worn.sort_unstable();
    assert_eq!(worn, [(0, 1), (1, 0)], "its own part takes the second material, the brought one the first");
    assert_eq!(s.brought_parts(low).iter().map(|p| u16_at(p, 4)).collect::<Vec<_>>(), [0]);
    assert_eq!(s.check(Some(low))[0].refused, None);
    let saved = s.changes().unwrap();
    assert_eq!(saved.appended.iter().map(|a| a.target).collect::<Vec<_>>(), [low]);

    assert!(s.undo());
    assert!(s.brought_parts(low).is_empty() && !s.has_changes());
}
