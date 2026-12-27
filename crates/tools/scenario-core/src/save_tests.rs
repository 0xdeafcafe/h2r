//! The file writers: a preview copy against a kept save, on an invented
//! cache.
use super::*;
use crate::fixture::{fixture, fixture_at_end};
use crate::layout::BlockKind;
use crate::scenario::Value;

/// A directory of its own, removed on drop.
struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("scenario-edit-save-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn map(&self, name: &str, bytes: &[u8]) -> (PathBuf, MapSource) {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        (path.clone(), MapSource::file(path))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read(source: &MapSource) -> Scenario {
    Scenario::read(&mut source.open().unwrap()).unwrap()
}

#[test]
fn a_preview_copy_has_the_bytes_of_a_save() {
    let t = Temp::new("same");
    let src = fixture_at_end();
    let (path, source) = t.map("source.map", &src);
    let mut s = read(&source);
    let kept = t.0.join("kept.map");
    let preview = t.0.join("preview.map");

    // No edits: the source, byte for byte.
    save_preview(&source, &s, &preview).unwrap();
    assert_eq!(std::fs::read(&preview).unwrap(), src);

    // A patched field and a grown block, over the earlier copy.
    s.set(
        BlockKind::Weapons,
        1,
        "position",
        Value::Vec3([10.0, 11.5, 12.0]),
    )
    .unwrap();
    let e = s
        .new_entry(BlockKind::NetgameEquipment, Some(0), Some([4.0, 5.0, 6.0]))
        .unwrap();
    s.add(BlockKind::NetgameEquipment, e).unwrap();
    let n = save_as(&source, &s, &kept).unwrap();
    assert_eq!(save_preview(&source, &s, &preview).unwrap(), n);
    let bytes = std::fs::read(&preview).unwrap();
    assert_eq!(bytes, std::fs::read(&kept).unwrap());
    assert_ne!(bytes, src);
    Map::open(&preview).unwrap().validate_checksum().unwrap();
    assert!(!t.0.join("preview.map.partial").exists());
    assert_eq!(std::fs::read(&path).unwrap(), src);
}

/// A copy made over a clone of its source, of the copy before it or of
/// another file altogether is the same copy, and leaves that file alone. A
/// map that may only be read gives a copy that may be written.
#[test]
fn a_copy_has_the_same_bytes_whatever_it_shares_them_with() {
    let t = Temp::new("like");
    let (path, source) = t.map("source.map", &fixture_at_end());
    let (other, _) = t.map("other.map", &[7; 90_000]);
    let mut s = read(&source);
    let first = t.0.join("first.map");
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions).unwrap();
    PreviewSnapshot::new(&s).write(&source, &first).unwrap();
    assert!(!std::fs::metadata(&first).unwrap().permissions().readonly());
    let before = std::fs::read(&first).unwrap();

    let e = s
        .new_entry(BlockKind::NetgameEquipment, Some(0), Some([4.0, 5.0, 6.0]))
        .unwrap();
    s.add(BlockKind::NetgameEquipment, e).unwrap();
    let kept = t.0.join("kept.map");
    save_as(&source, &s, &kept).unwrap();
    let kept = std::fs::read(&kept).unwrap();
    let missing = t.0.join("missing.map");
    for like in [None, Some(&first), Some(&other), Some(&missing)] {
        let out = t.0.join("again.map");
        PreviewSnapshot::new(&s).write_like(&source, &out, like.map(PathBuf::as_path)).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), kept, "over {like:?}");
    }
    assert_eq!(std::fs::read(&first).unwrap(), before);
    assert_eq!(std::fs::read(&other).unwrap(), [7; 90_000]);
}

#[test]
fn a_preview_copy_never_writes_the_source() {
    let t = Temp::new("source");
    let src = fixture();
    let (path, source) = t.map("source.map", &src);
    let s = read(&source);
    assert!(save_preview(&source, &s, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), src);

    // The temporary file's name is the source.
    let (partial, source) = t.map("copy.map.partial", &src);
    assert!(save_preview(&source, &s, &t.0.join("copy.map")).is_err());
    assert_eq!(std::fs::read(partial).unwrap(), src);

    // A leftover link to the source is left intact.
    std::fs::hard_link(&path, t.0.join("linked.map.partial")).unwrap();
    let source = MapSource::file(&path);
    save_preview(&source, &s, &t.0.join("linked.map")).unwrap();
    assert_eq!(std::fs::read(t.0.join("linked.map.partial")).unwrap(), src);
    assert_eq!(std::fs::read(&path).unwrap(), src);
}

#[test]
fn a_failed_preview_leaves_no_partial() {
    let t = Temp::new("failed");
    let (_, source) = t.map("source.map", &fixture());
    let s = read(&source);
    // The copy is written, then cannot be renamed over a directory.
    let out = t.0.join("preview.map");
    std::fs::create_dir_all(out.join("kept")).unwrap();
    assert!(save_preview(&source, &s, &out).is_err());
    assert!(out.join("kept").is_dir());
    assert!(!t.0.join("preview.map.partial").exists());
}

#[test]
fn snapshots_are_equal_until_an_edit() {
    let t = Temp::new("snapshot-eq");
    let (_, source) = t.map("source.map", &fixture_at_end());
    let mut s = read(&source);
    let before = PreviewSnapshot::new(&s);
    assert_eq!(PreviewSnapshot::new(&s), before);
    assert_eq!(PreviewSnapshot::new(&read(&source)), before);

    let e = s
        .new_entry(BlockKind::NetgameEquipment, Some(0), Some([4.0, 5.0, 6.0]))
        .unwrap();
    s.add(BlockKind::NetgameEquipment, e).unwrap();
    let grown = PreviewSnapshot::new(&s);
    assert_ne!(grown, before);
    s.set(
        BlockKind::Weapons,
        1,
        "position",
        Value::Vec3([10.0, 11.5, 12.0]),
    )
    .unwrap();
    assert_ne!(PreviewSnapshot::new(&s), grown);
}

/// A picture's copy has the newest pixels and vertices while the save's
/// stay as they were handed over, and the revision says when to make one.
#[test]
fn a_copy_to_look_at_takes_edits_the_save_was_not_handed() {
    let t = Temp::new("snapshot-showing");
    let (_, source) = t.map("source.map", &fixture_at_end());
    let mut s = read(&source);
    let refused = |why: &str| GeometryChanges { refusal: Some(why.into()), ..Default::default() };
    assert_eq!(s.art_rev(), 0);
    s.set_geometry_changes(refused("the switch is off")).unwrap();
    s.set_geometry_changes(refused("the switch is off")).unwrap();
    assert_eq!(s.art_rev(), 1, "the same writes again are no edit");
    s.set(BlockKind::Weapons, 1, "position", Value::Vec3([10.0, 11.5, 12.0])).unwrap();
    assert_eq!(s.art_rev(), 1, "a placement is not the renderer's");

    let none = GeometryChanges::default();
    let out = t.0.join("shown.map");
    assert!(PreviewSnapshot::new(&s).write(&source, &out).is_err());
    PreviewSnapshot::showing(&s, &none, &none).write(&source, &out).unwrap();
    assert_ne!(std::fs::read(&out).unwrap(), fixture_at_end(), "the placement is in it");
    assert!(s.geometry_changes().refusal.is_some(), "the save keeps what it was handed");
    assert!(PreviewSnapshot::showing(&s, &none, &refused("locked")).write(&source, &out).is_err());
    s.set_geometry_changes(none).unwrap();
    assert_eq!(s.art_rev(), 2);
}

#[test]
fn a_snapshot_writes_what_was_taken_on_another_thread() {
    let t = Temp::new("snapshot-write");
    let src = fixture_at_end();
    let (path, source) = t.map("source.map", &src);
    let mut s = read(&source);
    s.set(
        BlockKind::Weapons,
        1,
        "position",
        Value::Vec3([10.0, 11.5, 12.0]),
    )
    .unwrap();
    let snapshot = PreviewSnapshot::new(&s);
    let kept = t.0.join("kept.map");
    let n = save_as(&source, &s, &kept).unwrap();

    // A later edit does not reach the snapshot.
    s.set(
        BlockKind::Weapons,
        1,
        "position",
        Value::Vec3([1.0, 2.0, 3.0]),
    )
    .unwrap();
    let preview = t.0.join("preview.map");
    let (from, out) = (source.clone(), preview.clone());
    let written = std::thread::spawn(move || snapshot.write(&from, &out))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(written, n);
    assert_eq!(
        std::fs::read(preview).unwrap(),
        std::fs::read(kept).unwrap()
    );

    // The writer's defences are the same from a snapshot.
    assert!(PreviewSnapshot::new(&s).write(&source, &path).is_err());
    assert_eq!(std::fs::read(path).unwrap(), src);
}

#[test]
fn a_store_map_opens_before_an_unrelated_raw_is_available() {
    use content_hash::Sha256;
    use map::ResourceFile::Local;
    use tags::repo::skeleton::{Extent, Extents, Skeleton};

    let t = Temp::new("store");
    let mut bytes = fixture();
    let len = bytes.len() as u64;
    // One extent in the padding after the metadata, away from the marker tail.
    let (start, end) = (0x3600usize, 0x3680usize);
    bytes[start..end].fill(0xa5);
    let raw = &bytes[start..end];
    let hash = Sha256::of(raw).to_string();
    let skel = Skeleton {
        len,
        ranges: vec![(0, start as u64), (end as u64, len - end as u64)],
        bytes: [&bytes[..start], &bytes[end..]].concat(),
    };
    let ext = Extents {
        file: Sha256::of(&bytes).to_string(),
        len,
        extents: vec![Extent {
            offset: start as u64,
            len: raw.len() as u64,
            hash: hash.clone(),
        }],
    };
    let root = t.0.join("raw");
    let file = StoreFile::from_parts("fixture", skel, ext, root.clone()).unwrap();
    let source = MapSource::region(t.0.join("anchor.iso"), Some((500, 10))).with_store(file);
    let scenario = read(&source);
    assert!(source.areas().unwrap().is_empty());
    assert!(source.read_base().is_err());
    let mut files = crate::scene::resource_files(&source);
    assert!(files.read(Local, start as u32, raw.len() as u32).is_err());

    let dir = root.join(&hash[..2]);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(&hash), raw).unwrap();
    assert_eq!(files.read(Local, start as u32, raw.len() as u32).unwrap(), raw);
    let out = t.0.join("copy.map");
    save_as(&source, &scenario, &out).unwrap();
    assert_eq!(std::fs::read(out).unwrap(), bytes);

    let overlaid = MapSource { bytes: Some(Arc::from([1u8, 2, 3])), ..source.clone() };
    assert!(!overlaid.is_store());
    assert_eq!(overlaid.base(), source);
    assert_eq!(overlaid.reader_region().unwrap().2, 3);
}

/// A tag to come is in the play copy when something builds it, under the id
/// the copy's palette names, with the tags it needs before it. One nothing
/// builds is left out with its placement. A kept save is refused either way.
#[test]
fn a_play_copy_holds_the_new_tags_it_is_given() {
    use crate::fixture::{fixture_with_spare_weapon, index_before_metadata};
    use crate::scenario::play_tags::PlayTags;
    use map::{FourCC, build::Block, build::new_tag_id};
    let t = Temp::new("new-tags");
    let (_, source) = t.map("source.map", &index_before_metadata(fixture_with_spare_weapon()));
    let mut s = read(&source);
    let weap = FourCC(*b"weap");
    for (path, at) in [("objects\\test\\new", 1.0), ("objects\\test\\other", 5.0)] {
        let tag = s.expect_tag(weap, path);
        let slot = s.palette_slot(tag).unwrap();
        s.add_palette(slot.kind, slot.add.unwrap()).unwrap();
        let mut entry = s.new_entry(slot.kind, None, Some([at, 2.0, 3.0])).unwrap();
        entry[..2].copy_from_slice(&slot.index.to_le_bytes());
        s.add(slot.kind, entry).unwrap();
    }
    assert_eq!(s.left_out_of_play().len(), 2);
    let before = PreviewSnapshot::new(&s);

    let first = new_tag_id(4).unwrap();
    let tags = |key: u8, blocks: usize| PlayTags {
        tags: vec![(weap, "objects\\test\\part".into()), (weap, "Objects\\Test\\New".into())],
        key: [key; 32],
        build: Arc::new(move |_| {
            let mut new = Block::new(vec![7; 0x10]);
            new.tag_ref(8, first);
            Ok([Block::new(vec![5; 8]), new].into_iter().take(blocks).collect())
        }),
    };
    s.set_play_tags(Some(tags(1, 2)));
    assert_eq!(s.left_out_of_play(), [(BlockKind::Weapons, 3)]);
    let snapshot = PreviewSnapshot::new(&s);
    assert_ne!(snapshot, before);
    let out = t.0.join("play.map");
    snapshot.write(&source, &out).unwrap();
    let mut copy = Map::open(&out).unwrap();
    copy.validate_checksum().unwrap();
    let play = Scenario::read(&mut copy).unwrap();
    assert_eq!(play.block(BlockKind::Weapons).len(), 3);
    let placed = play.object_tag(BlockKind::Weapons, 2).unwrap();
    assert_eq!(placed.id, new_tag_id(5).unwrap());
    assert_eq!(play.tags[&placed.id].name.as_deref(), Some("Objects\\Test\\New"));
    let bytes = copy.read_tag_bytes(placed.id).unwrap();
    assert_eq!((&bytes[..8], &bytes[12..]), (&[7u8; 8][..], &first.0.to_le_bytes()[..]));
    assert_eq!(copy.read_tag_bytes(first).unwrap(), [5; 8]);

    // The key says whether a copy that was made still fits.
    s.set_play_tags(Some(tags(1, 2)));
    assert_eq!(PreviewSnapshot::new(&s), snapshot);
    s.set_play_tags(Some(tags(2, 1)));
    assert_ne!(PreviewSnapshot::new(&s), snapshot);
    assert!(PreviewSnapshot::new(&s).write(&source, &out).is_err(), "one of the two was not built");
    assert!(save_as(&source, &s, &t.0.join("kept.map")).is_err());
}

/// What a carried save writes: the bytes of the save itself.
#[test]
fn carried_changes_write_the_bytes_of_a_save() {
    let t = Temp::new("carried");
    let src = fixture_at_end();
    let (_, source) = t.map("source.map", &src);
    let mut s = read(&source);
    let written = |bytes: &[u8]| {
        let mut out = Cursor::new(Vec::new());
        let n = carry::write_carried(&mut source.open().unwrap(), bytes, &mut out).unwrap();
        assert_eq!(n, out.get_ref().len() as u64);
        out.into_inner()
    };
    assert_eq!(written(&carry::carry(&s).unwrap()), src, "no edits: the source");

    let at = Value::Vec3([10.0, 11.5, 12.0]);
    s.set(BlockKind::Weapons, 1, "position", at).unwrap();
    let e = s.new_entry(BlockKind::NetgameEquipment, Some(0), Some([4.0, 5.0, 6.0])).unwrap();
    s.add(BlockKind::NetgameEquipment, e).unwrap();
    let kept = t.0.join("kept.map");
    save_as(&source, &s, &kept).unwrap();
    let carried = carry::carry(&s).unwrap();
    assert!(carry::is_carried(&carried));
    assert_eq!(written(&carried), std::fs::read(&kept).unwrap());

    // Cut short anywhere, or with more after it, it writes nothing.
    for n in 0..carried.len() {
        let mut out = Cursor::new(Vec::new());
        assert!(carry::write_carried(&mut source.open().unwrap(), &carried[..n], &mut out).is_err(), "{n}");
        assert!(out.get_ref().is_empty());
    }
    let more = [carried.as_slice(), &[0]].concat();
    assert!(carry::write_carried(&mut source.open().unwrap(), &more, &mut Cursor::new(Vec::new())).is_err());
}

/// The tag editor's changes with no scenario read.
#[test]
fn carried_tag_changes_need_no_level() {
    let t = Temp::new("carried-tags");
    let (_, source) = t.map("source.map", &fixture_at_end());
    let mut map = source.open().unwrap();
    let scenario = map.scenario().unwrap();
    let (tag, at) = (scenario.id, scenario.location.unwrap());
    let changes = Changes { patches: vec![(at.address + 8, vec![1, 2, 3, 4])], ..Changes::default() };
    let carried = carry::carry_changes(tag, at.address, at.size, changes.clone()).unwrap();
    let mut out = Cursor::new(Vec::new());
    carry::write_carried(&mut map, &carried, &mut out).unwrap();
    let mut e = map.edit();
    e.patch_metadata(at.address + 8, &[1, 2, 3, 4]).unwrap();
    let mut want = Cursor::new(Vec::new());
    e.write_to(&mut want).unwrap();
    assert_eq!(out.into_inner(), want.into_inner());

    let refused = Changes { level_refusal: Some("it names a tag the map has not got".into()), ..changes };
    let why = carry::carry_changes(tag, at.address, at.size, refused).unwrap_err().to_string();
    assert!(why.contains("names a tag"), "{why}");
}
