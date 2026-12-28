//! What makes a level unchanged (docs/games/h1/asset-store.md, "What makes
//! a level unchanged"), on invented tags.

use h1_store::{Converter, Held, LevelEntry, LevelKind, Outcome, Recipe, SourceKind, Store};
use tags::repo::TagKey;

use super::{g, h, k, open, src, tag};

fn recipe(converter: &str) -> Recipe {
    Recipe::new().with("the level's map", b"map").with("the converters", converter.as_bytes())
}

/// A store holding level `a10`: its scenario names one bitmap, a copy of
/// its own beside `b30`'s main file.
fn with_level() -> (tempfile::TempDir, Store, TagKey, TagKey) {
    let (d, mut s) = open();
    let (a10, b30) = (src(SourceKind::Disc, "a10"), src(SourceKind::Disc, "b30"));
    let (scnr, bitm) = (h1_store::key::key(g(b"scnr"), "levels\\a10\\a10").unwrap(), k("sky"));
    s.put(&b30, 1, &tag(&bitm, 1, &[]), h(1)).unwrap();
    let Outcome::Variant(copy) = s.put(&a10, 1, &tag(&bitm, 2, &[]), h(2)).unwrap() else {
        panic!("a10's own copy");
    };
    s.put(&a10, 1, &tag(&scnr, 3, &[&bitm]), h(3)).unwrap();
    s.add_level(LevelEntry {
        stem: "a10".into(),
        kind: LevelKind::Campaign,
        source: SourceKind::Disc,
        sandbox: "halo1".into(),
        scenario: scnr.clone(),
        variants: [(bitm.clone(), copy)].into(),
        info: Default::default(),
    })
    .unwrap();
    (d, s, scnr, bitm)
}

#[test]
fn a_level_made_from_the_same_things_is_unchanged_after_the_store_opens_again() {
    let (_d, mut s, ..) = with_level();
    assert_eq!(s.level_held("a10", &recipe("1")), Held::New, "in the store, with no record of what made it");
    s.level_made("a10", recipe("1"));
    s.put_level_clouds("a10", Some("clouds: 1")).unwrap();
    s.level_made("a10", recipe("1"));
    s.commit().unwrap();
    let again = Store::open(s.root()).unwrap();
    assert_eq!(again.level_held("a10", &recipe("1")), Held::Unchanged);
    assert_eq!(again.level_held("b30", &recipe("1")), Held::New);
}

#[test]
fn a_part_that_changed_comes_or_goes_is_named() {
    let (_d, mut s, ..) = with_level();
    s.level_made("a10", recipe("1"));
    assert_eq!(s.level_held("a10", &recipe("2")), Held::Changed(vec!["the converters".into()]));
    let more = recipe("1").with("its menu text", b"x");
    assert_eq!(s.level_held("a10", &more), Held::Changed(vec!["its menu text".into()]));
    let less = Recipe::new().with("the converters", b"1");
    assert_eq!(s.level_held("a10", &less), Held::Changed(vec!["the level's map".into()]));
    assert_ne!(s.level_held("a10", &Recipe::new()), Held::Unchanged, "no recipe is never the same");
}

#[test]
fn a_level_with_an_error_or_a_file_gone_is_not_unchanged() {
    let (_d, mut s, scnr, bitm) = with_level();
    s.put_level_clouds("a10", Some("clouds: 1")).unwrap();
    s.level_made("a10", recipe("1"));
    let copy = s.level("a10").unwrap().variants[&bitm].clone();
    for (path, named) in [
        (s.repo().path_of(&scnr, None), scnr.to_string()),
        (s.repo().path_of(&bitm, Some(&copy)), bitm.to_string()),
        (h1_store::level_dir(&s.root().join("halo1"), "a10").join(h1_store::CLOUDS_FILE), h1_store::CLOUDS_FILE.to_owned()),
    ] {
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(s.level_held("a10", &recipe("1")), Held::Missing(named), "{}", path.display());
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(s.level_held("a10", &recipe("1")), Held::Unchanged);
    }
    s.record_error("a10", &bitm, "no").unwrap();
    assert_eq!(s.level_held("a10", &recipe("1")), Held::Errors);
    // Nor is one that ended with errors recorded as made.
    s.level_made("a10", recipe("1"));
    s.clear_errors(&bitm);
    assert_eq!(s.level_held("a10", &recipe("1")), Held::New);
}

#[test]
fn a_line_cut_off_part_way_is_a_level_to_convert() {
    let (_d, mut s, ..) = with_level();
    s.level_made("a10", recipe("1"));
    s.commit().unwrap();
    let file = s.root().join("halo1/recipes");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, &text[..text.len() - 9]).unwrap();
    assert_eq!(Store::open(s.root()).unwrap().level_held("a10", &recipe("1")), Held::New);
}

/// A Halo PC level reads the disc's copies, so a disc level converted since
/// moves what it is made from; another Halo PC level's tags do not.
#[test]
fn the_discs_tags_have_a_state_of_their_own() {
    let (_d, mut s) = open();
    s.put(&src(SourceKind::Disc, "a10"), 1, &tag(&k("a"), 1, &[]), h(1)).unwrap();
    let before = s.disc_state(LevelKind::Multiplayer);
    s.put(&src(SourceKind::Pc, "infinity"), 1, &tag(&k("b"), 1, &[]), h(2)).unwrap();
    assert_eq!(s.disc_state(LevelKind::Multiplayer), before);
    s.put(&src(SourceKind::Disc, "b30"), 1, &tag(&k("a"), 2, &[]), h(3)).unwrap();
    assert_ne!(s.disc_state(LevelKind::Multiplayer), before);
}

fn made(converters: &str) -> Recipe {
    Recipe::new().with("its map", b"map").with_converters(converters)
}

#[test]
fn a_converter_that_was_raised_is_named_and_the_others_are_not() {
    let (_d, mut s, ..) = with_level();
    s.level_made("a10", made("26.68.53"));
    assert_eq!(s.level_held("a10", &made("26.68.53")), Held::Unchanged);
    for (raised, c) in [("27.68.53", Converter::Assets), ("26.69.53", Converter::Objects), ("26.68.54", Converter::Level)] {
        assert_eq!(s.level_held("a10", &made(raised)), Held::Changed(vec![c.part().into()]));
    }
}

#[test]
fn an_older_recipe_with_one_version_for_all_is_that_version_of_each() {
    let (_d, mut s, ..) = with_level();
    s.set_converter("26.68.53").unwrap();
    s.level_made("a10", Recipe::new().with("its map", b"map").with("the converters", b"26.68.53"));
    s.commit().unwrap();
    let again = Store::open(s.root()).unwrap();
    assert_eq!(again.level_held("a10", &made("26.68.53")), Held::Unchanged);
    assert_eq!(again.level_held("a10", &made("26.69.53")), Held::Changed(vec![Converter::Objects.part().into()]));
    // One made under another version than the store's is not guessed at.
    s.set_converter("26.67.53").unwrap();
    assert!(matches!(Store::open(s.root()).unwrap().level_held("a10", &made("26.68.53")), Held::Changed(_)));
}

#[test]
fn a_step_is_named_by_the_parts_it_reads() {
    let objects = Converter::Objects.part();
    let step = |text: &str, without: &[&str]| made(text).step("assets", without).unwrap();
    assert_eq!(step("26.68.53", &[objects]), step("26.69.53", &[objects]));
    assert_ne!(step("26.68.53", &[]), step("26.69.53", &[]));
    assert_ne!(step("26.68.53", &[objects]), step("27.68.53", &[objects]));
    assert_ne!(made("1").step("assets", &[]), made("1").step("objects", &[]));
    assert_eq!(Recipe::new().step("assets", &[]), None);
}

/// A tag whose file is gone is made again and its file written.
#[test]
fn a_copy_that_is_gone_is_written_again() {
    let (_d, mut s, _, bitm) = with_level();
    let copy = s.level("a10").unwrap().variants[&bitm].clone();
    let path = s.repo().path_of(&bitm, Some(&copy));
    let lines = s.entries(&bitm).len();
    std::fs::remove_file(&path).unwrap();
    let a10 = src(SourceKind::Disc, "a10");
    assert_eq!(s.put(&a10, 1, &tag(&bitm, 2, &[]), h(2)).unwrap(), Outcome::Variant(copy));
    assert!(path.is_file());
    assert_eq!(s.entries(&bitm).len(), lines);
}
