//! The `skin` item on an invented mainmenu: no disc bytes.

use std::io::Cursor;

use ::game::ui_kit::inject;
use content::package::MapScope;
use map::Map;
use tags::ui::{MapSource, UiTag, check::check_map};

use super::*;
use crate::tests::pkg;

const NAME: &str = "ui\\list_skins\\ours\\wide";

fn skin_text(index: Option<i16>, from: &str, name: &str) -> String {
    let index = index.map_or(String::new(), |i| format!("index: {i}\n"));
    format!("name: '{name}'\nfrom: '{from}'\n{index}arrows:\n  up: [224, 46]\n  down: [224, -272]\n")
}

fn package(files: &[(&str, String)]) -> Loaded {
    let items: Vec<(&str, &str, Option<&str>, &str)> = files
        .iter()
        .map(|(path, _)| ("skin", *path, None, "mainmenu"))
        .collect();
    let bytes: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(path, text)| (*path, text.as_bytes()))
        .collect();
    pkg("skins", &[], &items, &bytes)
}

fn target() -> Target<'static> {
    Target {
        name: "mainmenu",
        scope: MapScope::Mainmenu,
    }
}

/// The invented menu's skins as the shared globals list them, and the
/// arrows bytes of the skin tag at each of the last indices.
fn skins_of(map: &[u8]) -> (usize, Vec<(String, [i16; 4])>) {
    let mut m = Map::from_reader(Cursor::new(map.to_vec())).unwrap();
    let wigl = m
        .tags()
        .iter()
        .find(|t| t.group == tags::ui::SHARED_GLOBALS)
        .unwrap()
        .id;
    let globals = match MapSource::new(&mut m).decode_tag(wigl).unwrap().tag {
        UiTag::SharedGlobals(g) => g,
        other => panic!("{other:?}"),
    };
    let named: Vec<(String, [i16; 4])> = globals
        .skins
        .iter()
        .rev()
        .take(2)
        .map(|r| {
            let id = r.id.expect("the skin is a tag");
            let name = m
                .tags()
                .iter()
                .find(|t| t.id == id)
                .and_then(|t| t.name.clone())
                .unwrap();
            let b = m.read_tag_bytes(id).unwrap();
            let i = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
            (name, [i(0xc), i(0xe), i(0x10), i(0x12)])
        })
        .collect();
    (globals.skins.len(), named)
}

#[test]
fn a_skin_item_adds_a_skin_after_the_maps_own() {
    let base = inject::fixture::menu();
    let (before, _) = skins_of(&base);
    let p = package(&[("skins/wide.yaml", skin_text(None, "ui\\skin", NAME))]);
    let (built, report) = build_map(&base, std::slice::from_ref(&p), &target()).unwrap();
    assert_eq!(report.added.len(), 1);
    let (after, last) = skins_of(&built);
    assert_eq!(after, before + 1);
    // The new skin is the last: our name, the arrows we gave; the one
    // before it is the map's own, unchanged.
    assert_eq!(last[0], (NAME.to_owned(), [224, 46, 224, -272]));
    assert_eq!(last[1].0, "ui\\skin");
    assert_eq!(last[1].1, [0, 0, 0, 0]);
    let mut m = Map::from_reader(Cursor::new(built.clone())).unwrap();
    m.validate_checksum().unwrap();
    assert_eq!(check_map(&mut m).failures, Vec::<String>::new());

    // A second skin takes the next index.
    let two = package(&[
        ("skins/a.yaml", skin_text(None, "ui\\skin", "ui\\list_skins\\ours\\a")),
        ("skins/b.yaml", skin_text(None, "ui\\skin", "ui\\list_skins\\ours\\b")),
    ]);
    let (built, _) = build_map(&base, &[two], &target()).unwrap();
    let (after, last) = skins_of(&built);
    assert_eq!(after, before + 2);
    assert_eq!(last[0].0, "ui\\list_skins\\ours\\b");
    assert_eq!(last[1].0, "ui\\list_skins\\ours\\a");
}

#[test]
fn a_skin_that_cannot_be_built_stops_by_name() {
    let base = inject::fixture::menu();
    let (before, _) = skins_of(&base);
    // The index the file wants is the map's count: right, then wrong.
    let right = package(&[(
        "skins/wide.yaml",
        skin_text(Some(before as i16), "ui\\skin", NAME),
    )]);
    build_map(&base, &[right], &target()).unwrap();
    let wrong = package(&[(
        "skins/wide.yaml",
        skin_text(Some(before as i16 + 1), "ui\\skin", NAME),
    )]);
    let e = build_map(&base, &[wrong], &target()).unwrap_err();
    assert!(e.contains("it would be skin") && e.contains(&before.to_string()), "{e}");
    // A skin the map lacks, and a name it already has.
    let lacking = package(&[("skins/wide.yaml", skin_text(None, "ui\\nowhere", NAME))]);
    let e = build_map(&base, &[lacking], &target()).unwrap_err();
    assert!(e.contains("no skin tag ui\\nowhere"), "{e}");
    // (`ui\\frame` is a bitmap: a name is taken per group.)
    let taken = package(&[("skins/wide.yaml", skin_text(None, "ui\\skin", "ui\\skin"))]);
    assert!(build_map(&base, &[taken], &target()).is_err());
}
