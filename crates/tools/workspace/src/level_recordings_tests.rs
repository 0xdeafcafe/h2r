//! Invented recordings: said, laid over their map again and built into it.
use super::*;
use crate::tests::{base, cc, pkg, target};
use content::level_doc::{LevelDoc, file};
use map::build::TagPayload;

const SCENARIO: &str = "invented\\scenarios\\tiny";

fn recorded(name: &str, stream: &[u8]) -> Recorded {
    Recorded { name: name.into(), version: 4, control_version: 1, ticks: 30, stream: stream.to_vec() }
}

/// A map with three recordings, one of them empty.
fn original() -> Vec<u8> {
    let rows = [recorded("arrive", &[1, 2, 3, 4, 5, 6, 7, 8]), recorded("empty", &[]), recorded("leave", &[9; 12])];
    let mut block = build::Block::zeroed(rows.len() * ELEMENT);
    for (i, r) in rows.iter().enumerate() {
        put(&mut block.bytes[i * ELEMENT..(i + 1) * ELEMENT], &recording(r));
        if !r.stream.is_empty() {
            block.block((i * ELEMENT + PAIR) as u32, r.stream.len() as u32, build::Block::new(r.stream.clone()));
        }
    }
    let mut root = build::Block::zeroed(0x3e0);
    root.block(ROOT, rows.len() as u32, block);
    let mut set = base();
    set.add_group(cc(b"scnr"), None, None);
    set.scenario = set.add_tag(cc(b"scnr"), SCENARIO, TagPayload::Built(root)).unwrap();
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    set.build().unwrap().0
}

fn read(bytes: &[u8]) -> Block {
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes.to_vec())).unwrap();
    hs::recording::read_block(&mut map).unwrap()
}

fn package(doc: Option<RecordingsDoc>) -> crate::Loaded {
    let mut level = LevelDoc::blank("tiny", &format!("scnr:{SCENARIO}"), 1);
    level.recordings = doc;
    let text = level.to_toml().unwrap();
    pkg("mine", &[], &[("level", &file("tiny"), None, "[\"tiny\"]")], &[(&file("tiny"), text.as_bytes())])
}

#[test]
fn the_levels_recordings_are_in_the_built_map() {
    let original = original();
    let source = read(&original);
    assert_eq!(said(&source, &entries(&source)).unwrap(), None);
    // One grows and is another take, one gets its first bytes, one goes.
    let mut now = entries(&source);
    now.pop();
    now[0].element[..NAME].fill(0);
    now[0].element[..5].copy_from_slice(b"fresh");
    now[0].element[CONTROL] = 3;
    (now[0].stream, now[0].ticks) = ([[7u8; 40], [8; 40]].concat(), 80);
    now[1].stream = vec![5, 6];
    let doc = said(&source, &now).unwrap().unwrap();
    assert_eq!(laid(&source, &doc).unwrap(), now, "the editor has its own entries again");
    let mut map = map::Map::from_reader(std::io::Cursor::new(original.clone())).unwrap();
    assert_eq!(lay(&mut map, &doc).unwrap(), changes(&source, &now).unwrap());

    let package = package(Some(doc.clone()));
    assert!(crate::check_package(&package).is_empty());
    let build = |map: &[u8]| crate::build_map(map, std::slice::from_ref(&package), &target());
    let built = build(&original).unwrap().0;
    let rows: Vec<_> = now.iter().map(Entry::recorded).collect();
    assert_eq!(read(&built).rows, rows);
    assert!(built == build(&original).unwrap().0, "built twice, the same");

    // Built already, the map is not the one the level was edited over.
    assert!(laid(&read(&built), &doc).is_err());
    let e = build(&built).unwrap_err();
    assert!(e.contains("the recordings are not those"), "{e}");
}

#[test]
fn every_recording_can_go() {
    let original = original();
    let doc = said(&read(&original), &[]).unwrap();
    let built = crate::build_map(&original, &[package(doc)], &target()).unwrap().0;
    assert!(read(&built).rows.is_empty());
}

#[test]
fn a_stream_past_what_one_holds_is_refused() {
    let source = read(&original());
    let mut now = entries(&source);
    now[0].stream = vec![3; MAX_STREAM + 1];
    let doc = said(&source, &now).unwrap().unwrap();
    assert!(laid(&source, &doc).unwrap_err().contains("recording arrive"));
}
