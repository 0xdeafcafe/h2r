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

/// The patch of a sculpted level copies the disc's corners one by one. The
/// reader a level opens with, in the browser too, lays it as any other.
#[test]
fn a_patch_with_copies_of_twelve_bytes_is_laid() {
    use content::patch::{Bps, Known, write};
    let base = fixture_at_end();
    // Rows that are not the same as the one before, so none is part of a run.
    let rows: Vec<usize> = (0..base.len() - 12).step_by(4).filter(|&i| base[i..i + 12].iter().filter(|b| **b != 0).count() > 6).take(30).collect();
    assert!(rows.len() > 4, "{} rows", rows.len());
    let (mut edited, mut known) = (base.clone(), Vec::new());
    for (i, &from) in rows.iter().rev().enumerate() {
        let at = edited.len() as u64;
        known.push(Known { at: at..at + 12, from: from as u64 });
        edited.extend_from_slice(&base[from..from + 12]);
        edited.extend([0xc1, 0xc2, 0xc3, i as u8]);
    }
    let long = Bps::parse(&write::bps(&base, &edited)).unwrap();
    let short = long.copying(&base, &known).unwrap();
    let given = Bps::parse(&short).unwrap().literals().unwrap();
    assert!(known.iter().all(|k| given.iter().all(|g| g.end <= k.at.start || k.at.end <= g.start)), "{given:?}");
    let sum = content_hash::Sha256::of(&base);
    assert!(carry::lay_patch(base.clone(), sum, &short).unwrap() == edited);
    let why = carry::lay_patch(edited, sum, &short).unwrap_err().to_string();
    assert!(why.contains("has it already"), "{why}");
}

/// A level's geometry goes to a package as a patch from the disc's map. The
/// other edits of the scenario are not in it.
#[test]
fn a_carried_geometry_edit_is_a_patch_of_its_own() {
    let t = Temp::new("carried-geometry");
    let src = fixture_at_end();
    let (_, source) = t.map("source.map", &src);
    let mut s = read(&source);
    s.set(BlockKind::Weapons, 1, "position", Value::Vec3([10.0, 11.5, 12.0])).unwrap();
    // The first payload that is not the scenario's.
    let mut map = source.open().unwrap();
    let tag = map.scenario().unwrap().id;
    let other = map.tags().iter().find(|x| x.id != tag && x.location.is_some_and(|l| l.size >= 4)).unwrap().clone();
    let at = other.location.unwrap().address;
    let was = map.read_tag_bytes(other.id).unwrap();
    let new: Vec<u8> = was[..4].iter().map(|b| !b).collect();
    let edit = GeometryChanges { patches: vec![(at, new.clone())], ..GeometryChanges::default() };
    let carried = carry::carry_geometry(&s, edit.clone()).unwrap();
    let edited = carry::edited(&src, &carried).unwrap();
    let (sum, patch) = carry::patch_between(&src, &edited, "geometry");
    assert_eq!(sum, content_hash::Sha256::of(&src));

    let mut wants = Cursor::new(Vec::new());
    carry::write_carried(&mut source.open().unwrap(), &carried, &mut wants).unwrap();
    let wants = wants.into_inner();
    assert_eq!(wants.len(), src.len());
    let made = carry::lay_patch(src.clone(), sum, &patch).unwrap();
    assert!(made == wants && edited == wants, "the patch makes the edited map");
    let why = carry::lay_patch(made.clone(), sum, &patch).unwrap_err().to_string();
    assert!(why.contains("has it already"), "{why}");
    let mut grown = src.clone();
    grown.push(0);
    let why = carry::lay_patch(grown.clone(), sum, &patch).unwrap_err().to_string();
    assert!(why.contains("another copy of the map"), "{why}");
    // One that makes the map longer is of the other format.
    let long = [&made[..], &[7; 4096]].concat();
    let (sum, patch) = carry::patch_between(&src, &long, "geometry");
    assert!(carry::lay_patch(src.clone(), sum, &patch).unwrap() == long);
    let why = [long, grown].map(|map| carry::lay_patch(map, sum, &patch).unwrap_err().to_string());
    assert!(why[0].contains("has it already") && why[1].contains("another copy"), "{why:?}");
    let mut kept = map::Map::from_reader(Cursor::new(wants)).unwrap();
    assert_eq!(kept.read_tag_bytes(other.id).unwrap()[..4], new);
    let weapon = |bytes: &[u8]| map::Map::from_reader(Cursor::new(bytes.to_vec())).unwrap().read_tag_bytes(tag).unwrap();
    assert_eq!(weapon(&made), weapon(&src), "the weapon that was moved is not in it");

    let why = GeometryChanges { refusal: Some("it is off".into()), ..edit };
    assert!(carry::carry_geometry(&s, why).unwrap_err().to_string().contains("it is off"));
}

/// The game's own geometry leaves its mark in the map it is written to, by a
/// save and by a carried one, and in the patch a package keeps.
#[test]
fn geometry_of_the_disc_marks_the_map_and_its_patch() {
    use content::disc_mark::holds;
    let t = Temp::new("marked-geometry");
    let src = fixture_at_end();
    let (_, source) = t.map("source.map", &src);
    for from_disc in [false, true] {
        let mut s = read(&source);
        let edit = GeometryChanges { from_disc, ..GeometryChanges::default() };
        let edited = carry::edited(&src, &carry::carry_geometry(&s, edit.clone()).unwrap()).unwrap();
        let (sum, patch) = carry::patch_between(&src, &edited, "geometry");
        assert_eq!((holds(&edited), holds(&patch)), (from_disc, from_disc));
        assert!(holds(&carry::lay_patch(src.clone(), sum, &patch).unwrap()) == from_disc);

        s.set_geometry_changes(edit).unwrap();
        let kept = t.0.join("kept.map");
        save_as(&source, &s, &kept).unwrap();
        assert!(std::fs::read(&kept).unwrap() == edited);
    }
}

/// The structures' lists of the decals go with a carried save too.
#[test]
fn a_carried_save_takes_a_decal_out_of_its_structure() {
    let t = Temp::new("carried-decals");
    let (bytes, _) = crate::fixture::fixture_with_decals();
    let (_, source) = t.map("source.map", &bytes);
    let mut s = read(&source);
    s.remove(BlockKind::Decals, 0).unwrap();
    let kept = t.0.join("kept.map");
    save_as(&source, &s, &kept).unwrap();
    let mut out = Cursor::new(Vec::new());
    carry::write_carried(&mut source.open().unwrap(), &carry::carry(&s).unwrap(), &mut out).unwrap();
    assert_eq!(out.into_inner(), std::fs::read(&kept).unwrap());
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

/// The rows a map's structure has, and each cluster's run of them.
fn structure_decals(path: &Path, bsp: map::TagId) -> (Vec<Row>, Vec<[u8; 4]>) {
    let mut map = Map::open(path).unwrap();
    map.validate_checksum().unwrap();
    let address = map.tag(bsp).unwrap().location.unwrap().address;
    let bytes = decal_rows::read_structure(&mut map, bsp).unwrap();
    let decals = StructureDecals::read(&TagView::new(&bytes, address)).unwrap();
    (decals.rows(), decals.runs().unwrap())
}

#[test]
fn a_saves_structure_has_the_decals_its_scenario_has() {
    let t = Temp::new("decals");
    let (bytes, bsp) = crate::fixture::fixture_with_decals();
    let (path, source) = t.map("source.map", &bytes);
    let (shipped, _) = structure_decals(&path, bsp);
    let mut s = read(&source);
    let mark = |s: &mut Scenario, normal: [f32; 3], at: [f32; 3]| {
        let mut e = s.new_entry(BlockKind::Decals, Some(0), Some(at)).unwrap();
        e[2..4].copy_from_slice(&decal_rows::turn_onto(normal).map(|b| b as u8));
        let row = decal_rows::built(e.as_slice().try_into().unwrap()).unwrap();
        s.add(BlockKind::Decals, e).unwrap();
        row
    };
    // One on a wall of the other cluster, one on the first's ceiling.
    let wall = mark(&mut s, [-1.0, 0.0, 0.0], [6.0, 0.0, 2.0]);
    let ceiling = mark(&mut s, [0.0, 0.0, -1.0], [-5.0, 0.0, 4.0]);
    let grown = t.0.join("grown.map");
    save_as(&source, &s, &grown).unwrap();
    let expected = (vec![shipped[0], ceiling, wall], vec![[0, 0, 2, 0], [2, 0, 1, 0]]);
    assert_eq!(structure_decals(&grown, bsp), expected);

    // Over that save, whose list is out of the structure: one moved, then
    // all taken off.
    let source = MapSource::file(&grown);
    let mut s = read(&source);
    s.set(BlockKind::Decals, 1, "position", Value::Vec3([-6.0, 0.0, 2.0])).unwrap();
    let moved = t.0.join("moved.map");
    save_as(&source, &s, &moved).unwrap();
    let (rows, runs) = structure_decals(&moved, bsp);
    assert_eq!((rows.len(), runs), (3, vec![[0, 0, 3, 0], [255, 255, 0, 0]]));
    assert_eq!(rows[..2], [shipped[0], ceiling]);
    assert_eq!(rows[2][0xc..], wall[0xc..]);
    for _ in 0..3 {
        s.remove(BlockKind::Decals, 0).unwrap();
    }
    let bare = t.0.join("bare.map");
    save_as(&source, &s, &bare).unwrap();
    assert_eq!(structure_decals(&bare, bsp), (vec![], vec![[255, 255, 0, 0]; 2]));
}
