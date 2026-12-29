//! The `strings` item on an invented map: no disc bytes.
use std::io::Cursor;

use map::build::{Block, RawRef, TagPayload, TagSet};
use map::{CacheType, Map};
use tags::localization::{Language, Localization, StringId};

use super::*;
use crate::tests::{cc, pkg};
use crate::{Loaded, Target, build};

const HELLO: u32 = 0x0500_0001;
const BYE: u32 = 0x0300_0002;

fn target() -> Target<'static> {
    Target {
        name: "tiny",
        scope: content::package::MapScope::Multiplayer,
    }
}

/// An index row list over texts laid one after another.
fn table(rows: &[(u32, &str)]) -> (Vec<u8>, Vec<u8>) {
    let (mut index, mut blob) = (Vec::new(), Vec::new());
    for (id, text) in rows {
        index.extend(id.to_le_bytes());
        index.extend((blob.len() as u32).to_le_bytes());
        blob.extend(text.as_bytes());
        blob.push(0);
    }
    (index, blob)
}

/// A map whose globals hold an English table of two rows and a Japanese
/// table of one.
fn map_with_locales() -> TagSet {
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
    set.add_group(cc(b"matg"), None, None);
    set.add_group(cc(b"scnr"), None, None);
    let mut globals = Block::zeroed(0x284);
    for (language, rows) in [
        (0usize, vec![(HELLO, "Hello"), (BYE, "Bye")]),
        (1, vec![(HELLO, "こんにちは")]),
    ] {
        let (index, blob) = table(&rows);
        let at = 0x188 + language * 0x1c;
        globals
            .put_u32(at + 0x08, rows.len() as u32)
            .put_u32(at + 0x0c, blob.len() as u32);
        let index = set.add_raw(index, 4);
        let blob = set.add_raw(blob, 4);
        globals
            .raw((at + 0x10) as u32, RawRef::Local(index))
            .raw((at + 0x14) as u32, RawRef::Local(blob));
    }
    set.globals = set
        .add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(globals))
        .unwrap();
    set.scenario = set
        .add_tag(
            cc(b"scnr"),
            "invented\\scenarios\\tiny",
            TagPayload::Built(Block::zeroed(0x3e0)),
        )
        .unwrap();
    set
}

fn locales(set: &TagSet) -> Localization {
    let (bytes, _) = set.build().unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    Localization::read(&mut map).unwrap()
}

fn package(text: &str) -> Loaded {
    pkg(
        "words",
        &[],
        &[("strings", "strings/tiny.yaml", None, "all")],
        &[("strings/tiny.yaml", text.as_bytes())],
    )
}

fn over(id: u32, language: Language, text: &str) -> Override {
    Override {
        id: StringId(id),
        language,
        text: text.to_owned(),
    }
}

#[test]
fn a_strings_file_round_trips_icons_and_all() {
    let list = vec![
        over(BYE, Language::Japanese, "さよなら"),
        over(HELLO, Language::English, "Press \u{e123} to start\nline two: \"quoted\""),
        over(HELLO, Language::German, ""),
    ];
    let text = write(&list).unwrap();
    let mut want = list.clone();
    want.sort_by_key(|o| (o.language as u8, o.id.0));
    assert_eq!(parse(&text).unwrap(), want);
    // The same overrides are the same file, in any order.
    let mut reversed = list;
    reversed.reverse();
    assert_eq!(write(&reversed).unwrap(), text);
    assert_eq!(write(&[]).unwrap(), "");
}

#[test]
fn a_strings_file_names_what_is_wrong() {
    let id = "0x05000001";
    for (text, says) in [
        ("strings: [{id: nope, language: en, text: x}]", "string id"),
        (&format!("strings: [{{id: '{id}', language: xx, text: x}}]"), "language"),
        (&format!("strings: [{{id: '{id}', language: en, text: x, more: 1}}]"), "more"),
        (
            &format!(
                "strings: [{{id: '{id}', language: en, text: x}}, {{id: '{id}', language: en, text: y}}]"
            ),
            "twice",
        ),
    ] {
        let why = parse(text).unwrap_err();
        assert!(why.contains(says), "{text}: {why}");
    }
    assert_eq!(parse_id("0x05000001").unwrap(), StringId(HELLO));
    assert_eq!(parse_id("83886081").unwrap(), StringId(HELLO));
}

#[test]
fn an_override_changes_the_text_of_its_language_only() {
    let mut set = map_with_locales();
    let yaml = write(&[over(HELLO, Language::English, "Hi \u{e123}")]).unwrap();
    let report = build(&mut set, &[package(&yaml)], &target(), None).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let l = locales(&set);
    assert_eq!(
        l.first_text(StringId(HELLO), Language::English).as_deref(),
        Some("Hi \u{e123}")
    );
    assert_eq!(l.first_text(StringId(BYE), Language::English).as_deref(), Some("Bye"));
    assert_eq!(
        l.first_text(StringId(HELLO), Language::Japanese).as_deref(),
        Some("こんにちは")
    );
    assert_eq!(l.table(Language::English).entries().len(), 2);
}

#[test]
fn two_items_and_two_languages_all_land() {
    let mut set = map_with_locales();
    let first = write(&[over(HELLO, Language::English, "One")]).unwrap();
    let second = write(&[
        over(BYE, Language::English, "Two"),
        over(HELLO, Language::Japanese, "三"),
    ])
    .unwrap();
    let a = package(&first);
    let b = pkg(
        "more",
        &[],
        &[("strings", "strings/tiny.yaml", None, "all")],
        &[("strings/tiny.yaml", second.as_bytes())],
    );
    build(&mut set, &[a, b], &target(), None).unwrap();
    let l = locales(&set);
    assert_eq!(l.first_text(StringId(HELLO), Language::English).as_deref(), Some("One"));
    assert_eq!(l.first_text(StringId(BYE), Language::English).as_deref(), Some("Two"));
    assert_eq!(l.first_text(StringId(HELLO), Language::Japanese).as_deref(), Some("三"));
}

#[test]
fn a_key_the_map_lacks_is_skipped_with_a_note() {
    let mut set = map_with_locales();
    let yaml = write(&[
        over(0x0900_0009, Language::English, "nobody"),
        over(HELLO, Language::French, "no french rows"),
    ])
    .unwrap();
    let report = build(&mut set, &[package(&yaml)], &target(), None).unwrap();
    assert_eq!(report.skipped.len(), 2, "{:?}", report.skipped);
    assert!(report.skipped[0].contains("0x09000009"), "{:?}", report.skipped);
    assert_eq!(
        locales(&set)
            .first_text(StringId(HELLO), Language::English)
            .as_deref(),
        Some("Hello")
    );
}

#[test]
fn a_strings_item_with_a_tag_or_bad_text_fails_its_check() {
    let bad = pkg(
        "bad",
        &[],
        &[("strings", "strings/tiny.yaml", Some("matg:globals\\globals"), "all")],
        &[("strings/tiny.yaml", b"strings: []")],
    );
    assert!(crate::check_package(&bad)[0].what.contains("adds no tag"));
    let broken = package("strings: [{id: '0x1'}]");
    assert!(!crate::check_package(&broken).is_empty());
    assert!(crate::check_package(&package("strings: []")).is_empty());
}

/// The game makes the main menu's list of levels longer elsewhere and leaves
/// the old one's bytes in the globals. Its words can still be changed.
#[test]
fn globals_with_a_list_left_behind_are_laid_out_anew() {
    use crate::build::Unpin;
    let mut set = map_with_locales();
    let id = set.globals;
    let Some(TagPayload::Built(globals)) = set.tag_mut(id).map(|t| &mut t.payload) else {
        panic!("the globals are built");
    };
    globals.bytes.extend([0x5a; 0x100]);
    let (bytes, _) = set.build().unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    crate::MapUnpin::new(&mut map).unwrap().tree(id).unwrap();
}
