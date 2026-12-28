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
fn a_log_knows_its_levels_and_the_lines_that_went_wrong() {
    let (errors, _) = parse_errors(ERRORS);
    let text = "started\n== alpha ==\nalpha: 3 s; level NOT listed (2 error(s))\n  bitm:halo3\\a\\b: no Halo 2 form\n  hud 0 errors\n== beta ==\n  error scnr:x: why\n  row 4\n";
    let lines = log_all(text, &errors);
    let bad: Vec<usize> = (0..lines.len()).filter(|n| lines[*n].bad).collect();
    assert_eq!(bad, [2, 3, 6], "what the store says went wrong, not every line with the word in it");
    assert_eq!(lines[0].level, None);
    assert!(lines[1].head && lines[1].words == "alpha");
    assert_eq!(lines[7].level.as_deref(), Some("beta"));
}

#[test]
fn the_log_has_how_long_a_level_took_beside_its_heading() {
    let lines = log_all("== alpha ==\n  took 312.4 s\nalpha: fine\n== beta ==\nbeta: fine\n", &BTreeMap::new());
    let said: Vec<(&str, &str)> = lines.iter().map(|l| (l.words.as_str(), l.time.as_str())).collect();
    assert_eq!(said, [("alpha", "5:12"), ("alpha: fine", ""), ("beta", ""), ("beta: fine", "")]);
}

#[test]
fn each_line_of_the_log_has_the_time_it_came() {
    let text = "# log\n  at 1796997780\n== alpha ==\n  at 1796997792\n  took 12.0 s\nalpha: fine\n";
    let lines = log_all(text, &BTreeMap::new());
    let said: Vec<(&str, &str)> = lines.iter().map(|l| (l.words.as_str(), l.time.as_str())).collect();
    assert_eq!(said, [("# log", ""), ("alpha", "0:12"), ("alpha: fine", "")], "a line that says when is no line of its own");
    // The zone of the machine the test runs on: only the seconds are certain.
    assert!(lines[0].at.is_empty() && lines[1].at.ends_with(":00") && lines[2].at.ends_with(":12"), "{lines:?}");
    assert_eq!(lines[1].at.len(), 8);
    assert_eq!(log_lines(text, Some("alpha"), 10), ["  took 12.0 s", "alpha: fine"]);
}

#[test]
fn a_time_reads_in_the_local_zone_with_no_zone_suffix() {
    // The zone of the machine the test runs on: only the shape is certain.
    let at = stamp(1_796_997_780_000);
    assert_eq!(at.len(), 16, "{at}");
    assert!(at.starts_with("2026-12-1"), "{at}");
    assert!(!at.contains("UTC"), "{at}");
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
        title: "Alpha".into(),
        group: Group::Multiplayer,
        from: None,
        state: "converted",
        source: None,
        kind: None,
        errors: vec!["e".into()],
        losses: vec!["l1".into(), "l2".into()],
        refused: 1,
        current: false,
        deleted: None,
    };
    assert_eq!(row.gaps(), 4);
    let short = row.json(false);
    assert_eq!(short["gaps"], 4);
    assert_eq!(short["error"], "e");
    assert_eq!(short["loss_count"], 2);
}

fn gap_row(state: &'static str, errors: &[&str], losses: &[&str], refused: usize) -> MapRow {
    MapRow {
        game: StoreGame::Halo3,
        stem: "alpha".into(),
        title: "Alpha".into(),
        group: Group::Multiplayer,
        from: None,
        state,
        source: None,
        kind: None,
        errors: errors.iter().map(|s| (*s).to_owned()).collect(),
        losses: losses.iter().map(|s| (*s).to_owned()).collect(),
        refused,
        current: false,
        deleted: None,
    }
}

#[test]
fn gaps_group_by_tag_kind_errors_first_and_biggest_first() {
    let row = gap_row(
        "converted",
        &["beam halo3\\a: thick", "bitm halo3\\b: no form", "bitm halo3\\c: no form"],
        &["shader x: no glow", "plain: no colon head"],
        0,
    );
    let groups = row.gap_groups();
    let kinds: Vec<(&str, &str, usize)> = groups.iter().map(|g| (g.severity, g.kind.as_str(), g.items.len())).collect();
    assert_eq!(kinds, [("error", "bitm", 2), ("error", "beam", 1), ("left_out", "other", 1), ("left_out", "shader", 1)]);
    assert_eq!(groups[0].items[0], "halo3\\b: no form");
    assert_eq!(row.json(false)["gap_groups"][0], json!({"kind": "bitm", "severity": "error", "count": 2}));
}

#[test]
fn a_map_that_only_left_things_out_is_not_a_problem() {
    assert!(!gap_row("converted", &[], &["l1", "l2"], 0).is_problem());
    assert!(gap_row("converted", &["bitm a: x"], &[], 0).is_problem());
    assert!(gap_row("converted", &[], &[], 1).is_problem());
    assert!(gap_row("not_converted", &[], &[], 0).is_problem());
}

#[test]
fn the_summary_adds_up_states_and_gaps_by_severity() {
    let rows = [
        gap_row("converted", &["bitm a: x"], &["l1", "l2"], 0),
        gap_row("converted", &[], &["l3"], 2),
        gap_row("not_converted", &[], &[], 0),
        gap_row("failed", &["scnr b: y"], &[], 0),
    ];
    let s = Summary::of(&rows);
    assert_eq!((s.converted, s.not_converted, s.failed), (2, 1, 1));
    assert_eq!((s.errors, s.refused, s.left_out, s.with_gaps), (2, 2, 3, 3));
    assert_eq!(s.json()["gaps"], json!({"errors": 2, "refused": 2, "left_out": 3}));
}

#[test]
fn a_sources_state_is_what_the_store_holds_of_it() {
    // The installer's dry run says `new` for a source whose maps the store holds.
    assert_eq!(source_state("new", 30, 30), "converted");
    assert_eq!(source_state("new", 30, 28), "partial");
    assert_eq!(source_state("new", 30, 0), "not_converted");
    assert_eq!(source_state("stale", 30, 30), "stale");
    assert_eq!(source_state("installing", 30, 30), "converting");
    assert_eq!(source_state("new", 0, 0), "not_converted");
}

/// The log ends by saying how the import went, under a heading of its own and
/// not under the last level's.
#[test]
fn a_log_ends_with_how_the_import_went() {
    let text = "== a10 ==\na10: unchanged\n== after the levels ==\nHalo 1: 9 levels unchanged, 1 level could not be converted\n";
    let lines = log_all(text, &BTreeMap::new());
    let last = lines.last().unwrap();
    assert_eq!((last.level.as_deref(), last.bad), (Some("after the levels"), true));
    assert_eq!(log_lines(text, Some("a10"), 9), ["a10: unchanged"]);
    let good = log_all("== after the levels ==\nHalo 1: nothing new, all 29 levels were already converted\n", &BTreeMap::new());
    assert!(!good.last().unwrap().bad);
}
