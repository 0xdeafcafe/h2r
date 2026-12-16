//! The strings step's pieces on invented rows.

use std::collections::BTreeMap;

use h1_store::key::Game;
use h1_store::{LevelKind, Outcome, Source, SourceKind, Store};
use map::FourCC;
use tags::repo::{Body, TagKey, TagSource};

use super::{StringStep, halo2_text, list_tag};

fn rows(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter().map(|(n, t)| ((*n).to_owned(), (*t).to_owned())).collect()
}

#[test]
fn halo_3_button_codes_become_halo_2_ones_and_the_rest_are_counted() {
    let mut unmapped = BTreeMap::new();
    // The interaction prompt's code is Halo 2's action; A and B stay.
    assert_eq!(halo2_text("Hold \u{e445} to drive Mongoose", &mut unmapped), "Hold \u{e448} to drive Mongoose");
    assert_eq!(halo2_text("\u{e100} Select    \u{e101} Back", &mut unmapped), "\u{e100} Select    \u{e101} Back");
    assert_eq!(halo2_text("\u{e443} Jump, \u{e447} Melee", &mut unmapped), "\u{e446} Jump, \u{e44a} Melee");
    assert!(unmapped.is_empty());
    // Team Broadcast has no Halo 2 action: dropped and counted.
    assert_eq!(halo2_text("\u{e448} Team Broadcast \u{e448}", &mut unmapped), " Team Broadcast ");
    assert_eq!(unmapped, BTreeMap::from([('\u{e448}', 2)]));
    let step = StringStep { rows: 3, unmapped, missing: vec![r"objects\vehicles\mongoose\mongoose: mongoose_flip".into()], ..StringStep::default() };
    let line = step.line();
    assert!(line.contains("3 English rows") && line.contains("U+E448 x2") && line.contains("mongoose_flip"), "{line}");
}

#[test]
fn a_stored_string_list_carries_its_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let source = Source { kind: SourceKind::Disc, stem: "salvation".into(), level: LevelKind::Multiplayer, file: None };
    let key = TagKey::new(FourCC(*b"unic"), r"halo3\ui\hud\hud_messages");
    let want = rows(&[("mongoose_enter_driver", "Hold \u{e448} to drive Mongoose"), ("mongoose_flip", "Hold \u{e448} to flip Mongoose")]);
    let b = list_tag(key.clone(), &want).unwrap();
    assert_eq!(store.put_built(&source, crate::h3_store_import::CONVERTER, &b).unwrap(), Outcome::New);

    let stored = TagSource::read(store.repo(), &key).unwrap().unwrap();
    let Body::Tree(t) = &stored.body else { panic!("alias") };
    // Halo 2's `unic`: the English range [0, 2) a level build moves.
    assert_eq!(i16::from_le_bytes([t.nodes[0].bytes[0x12], t.nodes[0].bytes[0x13]]), 2);
    assert!(stored.references().is_empty());
    let hash = payload_hash(&stored);
    let payload = store.repo().raw_by_hash(&hash).unwrap();
    assert_eq!(tag_writers::locales::rows_of(&payload).unwrap(), want);

    assert!(list_tag(key, &rows(&[("x", "\u{1f600}")])).is_err());
}

/// The hash of the payload a level build reads (`level_store::payload_of`:
/// the last resource no field names), in hex.
fn payload_hash(tag: &tags::repo::LooseTag) -> String {
    let Body::Tree(t) = &tag.body else { panic!("alias") };
    tags::repo::hex(&t.raws.last().expect("a payload").hash)
}
