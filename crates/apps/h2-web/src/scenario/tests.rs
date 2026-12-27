//! A level recorded and opened again from what was sent, on
//! `scenario-edit`'s invented maps.

use super::*;
use crate::ranges::SentMap;
use scenario_edit::fixture;

fn registry() -> &'static Registry {
    Registry::builtin()
}

/// Files made of what was sent, as Studio has them.
fn sent(files: Vec<(String, Ranges)>) -> Arc<dyn Fs> {
    let mut fs = Overlay::new(Arc::new(MemFs::new()));
    for (name, ranges) in files {
        fs.add(&maps_path(&name), Arc::new(SentMap::new(ranges).unwrap())).unwrap();
    }
    Arc::new(fs)
}

fn files(map: &[u8]) -> Vec<(String, Arc<dyn ReadOnly>)> {
    vec![("level.map".to_owned(), Arc::new(map.to_vec()) as Arc<dyn ReadOnly>)]
}

/// Every invented level opens the same from the sent blocks as from its
/// whole file: placements, structure and status line.
#[test]
fn a_level_opens_the_same_from_what_was_sent() {
    for (what, map) in [
        ("placements", fixture::fixture()),
        ("volumes", fixture::fixture_with_volumes()),
        ("structure", fixture::fixture_with_textured_bsp()),
        ("collision", fixture::fixture_with_render_and_collision()),
        ("pathfinding", fixture::fixture_with_pathfinding()),
        ("objects", fixture::fixture_with_object_collision()),
    ] {
        let whole: Arc<dyn Fs> = {
            let mut fs = Overlay::new(Arc::new(MemFs::new()));
            fs.add(&maps_path("level.map"), Arc::new(map.clone())).unwrap();
            Arc::new(fs)
        };
        let path = maps_path("level.map");
        let want = open(whole, &path).unwrap();
        let (summary, ranges) = record(files(&map), registry()).unwrap();
        assert_eq!(summary.placements, want.markers().len(), "{what}");
        assert_eq!(summary.triangles, want.world().0.len(), "{what}");
        // Through the buffer the worker sends.
        let buffer = encode(&ranges);
        let back = decode(&buffer).unwrap();
        assert_eq!(back, ranges, "{what}");
        let fs = sent(back);
        let got = open(fs.clone(), &path).unwrap();
        assert_eq!(got.status(), want.status(), "{what}");
        assert_eq!(got.world().0.len(), want.world().0.len(), "{what}");
        assert_eq!(got.world().1, want.world().1, "{what}");
        assert_eq!(got.markers().len(), want.markers().len(), "{what}");
        assert_eq!(got.source_checksum(), want.source_checksum(), "{what}");
        // The same file serves the tag document.
        load_tags(&fs, &path, registry()).unwrap();
    }
}

/// Only the blocks that were read are sent, and a read elsewhere says so.
#[test]
fn what_nothing_read_is_not_sent() {
    let mut map = fixture::fixture();
    let used = map.len() as u64;
    // Eight blocks past the map's own bytes that no part of it names. The
    // last is read for the record a save leaves at a map's end.
    map.resize((used.next_multiple_of(BLOCK) + 8 * BLOCK) as usize, 0);
    let size = map.len() as u32;
    map[8..12].copy_from_slice(&size.to_le_bytes());
    let (summary, ranges) = record(files(&map), registry()).unwrap();
    let held: u64 = ranges.iter().map(|(_, r)| r.held()).sum();
    assert_eq!(summary.held, held);
    assert!(held < map.len() as u64, "{held} of {}", map.len());
    let file = SentMap::new(ranges[0].1.clone()).unwrap();
    let gap = used.next_multiple_of(BLOCK) + 2 * BLOCK;
    let why = file.read_at(gap, &mut [0; 4]).unwrap_err().to_string();
    assert!(why.contains("not among the bytes"), "{why}");
}

/// A shared cache beside the level is there to open, by its name.
#[test]
fn the_shared_caches_are_the_levels_siblings() {
    let map = fixture::fixture_with_textured_bsp();
    let mut all = files(&map);
    all.push(("shared.map".into(), Arc::new(fixture::fixture())));
    // The level's own file named again is not a second one.
    all.push(("LEVEL.map".into(), Arc::new(fixture::fixture())));
    let (_, ranges) = record(all, registry()).unwrap();
    let names: Vec<_> = ranges.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["level.map", "shared.map"]);
}

#[test]
fn bad_buffers_are_named() {
    assert!(decode(b"nope").unwrap_err().contains("not a level's files"));
    let mut bytes = encode(&[]);
    bytes[4] = 9;
    assert!(decode(&bytes).unwrap_err().contains("version 9"));
    let mut bytes = encode(&[]);
    bytes.push(0);
    assert!(decode(&bytes).unwrap_err().contains("after the last"));
    assert!(record(Vec::new(), registry()).unwrap_err().contains("no map"));
}

/// A level edited in the page from what was sent, written by the worker
/// from the whole file: the copy a save beside the file makes.
#[test]
fn a_level_edited_from_what_was_sent_saves_from_the_disc() {
    use scenario_edit::{BlockKind, Saved, Value};
    use std::io::Cursor;
    let map = fixture::fixture_at_end();
    let (_, ranges) = record(files(&map), registry()).unwrap();
    let mut session = open(sent(ranges), &maps_path("level.map")).unwrap();
    let edit = scenario_edit::Command::set(BlockKind::Weapons, 1, "position", Value::Vec3([10.0, 11.5, 12.0]));
    session.apply(edit).unwrap();
    assert!(session.is_dirty());
    let job = session.file_save("level.edited.map").unwrap();
    let changes = job.carried().unwrap();

    let source = || map::Map::from_reader(Cursor::new(map.clone())).unwrap();
    let mut out = Cursor::new(Vec::new());
    let n = save_carried(&mut source(), &changes, &mut out).expect("a level's changes").unwrap();
    assert!(session.landed(&job, &Saved::File(n)) && !session.is_dirty());
    let want = {
        let mut out = Cursor::new(Vec::new());
        let mut m = source();
        let mut s = scenario_edit::Scenario::read(&mut m).unwrap();
        s.set(BlockKind::Weapons, 1, "position", Value::Vec3([10.0, 11.5, 12.0])).unwrap();
        scenario_edit::save::write_patched(&mut m, &s, &mut out).unwrap();
        out.into_inner()
    };
    assert_eq!(out.into_inner(), want);
    // The tag document's own patches are another buffer.
    let patches = crate::ranges::encode_patches(&[]);
    assert!(save_carried(&mut source(), &patches, &mut Cursor::new(Vec::new())).is_none());
}
