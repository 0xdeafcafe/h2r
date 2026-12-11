//! The Imports view's reads over invented store files.
use super::*;
use crate::play::testing::Temp;

const ERRORS: &str = "error\talpha\tbitm\thalo3\\a\\b\tno Halo 2 form\th3.12\n\
                      error\talpha\tshdr\thalo3\\c\tbad field\n\
                      refused\tbeta\tscnr\thalo3\\levels\\beta\n\
                      error\tbeta\tscnr\thalo3\\levels\\beta\tnot imported: the disc lacks it\n\
                      what is this\n";

#[test]
fn errors_read_per_level_and_a_refusal_counts_apart() {
    let (errors, refused) = parse_errors(ERRORS);
    assert_eq!(errors["alpha"].len(), 2);
    assert_eq!(errors["alpha"][0], "bitm halo3\\a\\b: no Halo 2 form");
    assert_eq!(errors["beta"], ["scnr halo3\\levels\\beta: not imported: the disc lacks it"]);
    assert_eq!(refused["beta"], 1);
    assert!(!refused.contains_key("alpha"));
}

#[test]
fn losses_read_by_section() {
    let text = "# Halo 3 import: conversion losses\n\n== alpha ==\nshader a: no detail map\nshader b: no glow\n\n== beta ==\nsound c: mixed down\n";
    let l = parse_losses(text);
    assert_eq!(l["alpha"], ["shader a: no detail map", "shader b: no glow"]);
    assert_eq!(l["beta"], ["sound c: mixed down"]);
}

#[test]
fn a_maps_log_is_the_lines_under_its_heading() {
    let text = "== alpha ==\none\ntwo\n== beta ==\nthree\n";
    assert_eq!(log_lines(text, Some("alpha"), 10), ["one", "two"]);
    assert_eq!(log_lines(text, Some("beta"), 10), ["three"]);
    assert!(log_lines(text, Some("gamma"), 10).is_empty());
    assert_eq!(log_lines(text, None, 2), ["== beta ==", "three"]);
}

#[test]
fn a_time_reads_as_utc() {
    // 2026-12-11 14:03:00 UTC.
    assert_eq!(stamp(1_796_997_780_000), "2026-12-11 14:03 UTC");
    assert_eq!(stamp(0), "1970-01-01 00:00 UTC");
}

/// The store's files read without being opened: a level entry, its errors,
/// the converter and the log's time.
#[test]
fn a_games_files_read_as_levels_errors_and_a_converter() {
    let t = Temp::new("imports-read");
    let dir = t.0.join("halo3");
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    std::fs::write(
        dir.join("levels/alpha.toml"),
        "stem = \"alpha\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo3\"\nscenario = \"scnr:halo3\\\\levels\\\\alpha\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("errors.txt"), ERRORS).unwrap();
    std::fs::write(dir.join("converter"), "h3.12\n").unwrap();
    std::fs::write(dir.join("import.log"), "== alpha ==\nx\n").unwrap();
    let r = read_game(&t.0, StoreGame::Halo3);
    assert_eq!(r.converter.as_deref(), Some("h3.12"));
    assert_eq!(r.levels.keys().collect::<Vec<_>>(), ["alpha"]);
    assert_eq!(r.levels["alpha"].kind, "multiplayer");
    assert_eq!(r.errors["alpha"].len(), 2);
    assert!(r.last_import_ms.is_some());
    // Halo 1's folder is not there: empty, not an error.
    let none = read_game(&t.0, StoreGame::Halo1);
    assert!(none.levels.is_empty() && none.converter.is_none() && none.last_import_ms.is_none());
}

#[test]
fn a_map_row_counts_what_the_conversion_named() {
    let row = MapRow {
        game: StoreGame::Halo3,
        stem: "alpha".into(),
        state: "converted",
        source: None,
        kind: None,
        errors: vec!["e".into()],
        losses: vec!["l1".into(), "l2".into()],
        refused: 1,
    };
    assert_eq!(row.gaps(), 4);
    let short = row.json(false);
    assert_eq!(short["gaps"], 4);
    assert_eq!(short["error"], "e");
    assert_eq!(short["loss_count"], 2);
}
