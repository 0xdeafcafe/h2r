//! The recorded load and its replay on the small built map of
//! `api::tests`, at an offset inside a larger file as in a disc image.

use super::*;
use crate::api::{
    self, method,
    tests::{THING, registry, tiny},
};
use serde_json::json;

/// The map 0x1000 bytes into an image, with padding after it.
fn image() -> (Vec<u8>, u64, u64) {
    let map = tiny();
    let mut image = vec![0xAAu8; 0x1000];
    image.extend_from_slice(&map);
    image.extend_from_slice(&[0x55; 0x200]);
    (image, 0x1000, map.len() as u64)
}

fn fields(doc: &mut WebDoc) -> serde_json::Value {
    api::call(Some(doc), method::TAG_FIELDS, &json!({ "tag": THING })).unwrap()
}

#[test]
fn the_replay_is_the_document_the_worker_loaded() {
    let (image, base, len) = image();
    let (mut loaded, ranges) = record(io::Cursor::new(image.clone()), base, len, registry()).unwrap();
    // The ranges round-trip through the buffer the worker sends.
    let sent = Ranges::decode(&ranges.encode()).unwrap();
    assert_eq!(sent, ranges);
    assert_eq!((sent.base, sent.len, sent.end), (base, len, image.len() as u64));
    // Only the map's own bytes were read, never the padding around it.
    for (o, b) in sent.runs() {
        assert!(o >= base && o + b.len() as u64 <= base + len, "{o:#x}+{}", b.len());
        assert_eq!(b, &image[o as usize..o as usize + b.len()]);
    }
    let mut replayed = replay(&sent, registry()).unwrap();
    assert_eq!(replayed.name, loaded.name);
    assert_eq!(replayed.scenario_path, loaded.scenario_path);
    assert_eq!(replayed.tags().len(), loaded.tags().len());
    assert_eq!(fields(&mut replayed), fields(&mut loaded));
}

#[test]
fn a_read_outside_the_ranges_is_refused() {
    let (image, base, len) = image();
    let (_, ranges) = record(io::Cursor::new(image), base, len, registry()).unwrap();
    let mut r = Replay::new(&ranges);
    r.seek(SeekFrom::Start(0)).unwrap();
    let err = r.read(&mut [0u8; 4]).unwrap_err();
    assert!(err.to_string().contains("not among the bytes"), "{err}");
    // At the container's end a read is the end, as a file answers it.
    r.seek(SeekFrom::End(0)).unwrap();
    assert_eq!(r.read(&mut [0u8; 4]).unwrap(), 0);
}

#[test]
fn runs_merge_where_they_touch() {
    let mut r = Ranges::default();
    r.keep(10, b"cd");
    r.keep(14, b"gh");
    r.keep(12, b"ef");
    r.keep(8, b"ab");
    r.keep(20, b"x");
    let runs: Vec<_> = r.runs().map(|(o, b)| (o, b.to_vec())).collect();
    assert_eq!(runs, [(8, b"abcdefgh".to_vec()), (20, b"x".to_vec())]);
    r.keep(9, b"ZZ");
    assert_eq!(r.at(8, 100), Some(&b"aZZdefgh"[..]));
    assert_eq!(r.at(11, 2), Some(&b"de"[..]));
    assert_eq!(r.at(16, 1), None);
    assert_eq!(r.held(), 9);
}

#[test]
fn bad_buffers_are_named() {
    assert!(Ranges::decode(b"nope").unwrap_err().contains("not a map"));
    let mut bytes = Ranges::default().encode();
    bytes[4] = 9;
    assert!(Ranges::decode(&bytes).unwrap_err().contains("version 9"));
    let mut bytes = Ranges::default().encode();
    bytes.push(0);
    assert!(Ranges::decode(&bytes).unwrap_err().contains("after the last"));
    assert!(decode_patches(b"H2RP\x01\0\0\0").unwrap_err().contains("ends early"));
}

#[test]
fn the_worker_save_writes_what_the_document_save_writes() {
    let (image, base, len) = image();
    let (_, ranges) = record(io::Cursor::new(image.clone()), base, len, registry()).unwrap();
    let mut doc = replay(&ranges, registry()).unwrap();
    for (path, value) in [("mode", json!("auto")), ("parts[1].weight", json!(4.5))] {
        api::call(Some(&mut doc), method::TAG_SET, &json!({ "tag": THING, "path": path, "value": value })).unwrap();
    }
    // What Studio sends, decoded as the worker reads it.
    let patches = decode_patches(&encode_patches(&doc.patches())).unwrap();
    assert_eq!(patches, doc.patches());
    let mut disc = Map::from_region(io::Cursor::new(image.clone()), base, len).unwrap();
    let mut by_worker = io::Cursor::new(Vec::new());
    save_patched(&mut disc, &patches, &mut by_worker).unwrap();
    let mut whole = Map::from_region(io::Cursor::new(image), base, len).unwrap();
    let mut by_doc = io::Cursor::new(Vec::new());
    doc.save(&mut whole, &mut by_doc).unwrap();
    let saved = by_worker.into_inner();
    assert_eq!(saved, by_doc.into_inner());
    // The saved map reads back with the edit and a good checksum.
    let mut back = Map::from_reader(io::Cursor::new(saved.clone())).unwrap();
    back.validate_checksum().unwrap();
    let mut again = WebDoc::load(&mut back, registry()).unwrap();
    let f = fields(&mut again);
    let mode = f["fields"].as_array().unwrap().iter().find(|r| r["name"] == "mode").unwrap();
    assert_eq!(mode["value"], json!("auto"));
}
