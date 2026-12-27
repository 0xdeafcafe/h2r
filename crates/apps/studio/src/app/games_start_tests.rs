//! A level started from another, over invented maps.
use super::*;
use crate::app::content_sources::{Found, source_id};
use crate::app::games::tests::source;
use crate::app::map_cards_tests::Temp;
use cmd_import::Scan;
use scenario_edit::fixture;

/// An app with a Halo 2 folder of `alpha` and the shared map, listed and
/// open.
fn app(t: &Temp) -> (App, String) {
    let disc = t.0.join("halo2");
    std::fs::create_dir_all(&disc).unwrap();
    for name in ["alpha", "shared"] {
        std::fs::write(disc.join(format!("{name}.map")), fixture::fixture()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(disc.clone()));
    let halo2 = source(Kind::Halo2Xbox, &disc.display().to_string(), &["alpha"]);
    let id = source_id(&halo2);
    app.set_content_for_shot(Found::for_test(t.0.clone(), Scan { sources: vec![halo2], unknown: vec![] }, vec![]));
    (app, id)
}

#[test]
fn a_name_the_game_can_use_comes_of_any_title() {
    let free = |_: &str| false;
    assert_eq!(map_name("Hang 'Em High 2", free), "hang_em_high_2");
    assert_eq!(map_name("  The Pit!! ", free), "the_pit");
    assert_eq!(map_name("4 Horsemen", free), "my_4_horsemen");
    assert_eq!(map_name("h\u{f6}he", free), "h_he");
    assert!(split_map_name(&map_name("Halo3 Guardian", free)).is_none(), "not a converted level's");
    let long = map_name("a level with a name that goes on for ever and ever", free);
    assert!(long.len() <= NAME && !long.ends_with('_'), "{long}");
    assert_eq!(map_name("Lockout", |n| ["lockout", "lockout_2"].contains(&n)), "lockout_3");
}

#[test]
fn a_level_started_from_another_is_a_copy_that_saves_go_to() {
    let t = Temp::new("games-start");
    let (mut app, id) = app(&t);
    assert_eq!(app.games_start_title("Alpha"), "Alpha 2");
    app.games_start(&id, "alpha", " Alpha 2 ").unwrap();
    app.wait_new_map();
    app.wait_loads();
    assert_eq!((app.opened_package(), app.loaded_map()), (Some("alpha_2"), Some("alpha_2")), "it is open");
    let dir = store::maps_dir(&app.data_root()).join("alpha_2");
    assert_eq!(app.save_target(), crate::app::SaveTarget::Package(dir.clone()));
    let text = std::fs::read_to_string(dir.join("manifest.toml")).unwrap();
    let manifest = Manifest::from_toml(&text).unwrap();
    assert_eq!((manifest.package.name.as_str(), manifest.package.copy_of.as_deref()), ("Alpha 2", Some("alpha")));
    assert!(manifest.package.studio_made() && manifest.base.derived);
    assert_eq!(std::fs::read(dir.join("alpha_2.map")).unwrap(), fixture::fixture(), "all of it");
    assert_eq!(std::fs::read(t.0.join("halo2/alpha.map")).unwrap(), fixture::fixture(), "the one it is from is only read");
    assert!(app.light_bake_verdict("alpha_2").unwrap_err().contains("is a copy of another level"), "its lighting stays");
    assert_eq!(app.games_start_title("Alpha"), "Alpha 3");
    // The same title again takes no file of the first.
    app.games_start(&id, "alpha", "Alpha 2").unwrap();
    app.wait_new_map();
    assert_eq!(app.new_map_written().map(|w| w.name.as_str()), Some("alpha_2_2"));
}

#[test]
fn what_does_not_open_starts_nothing() {
    let t = Temp::new("games-start-off");
    let (mut app, id) = app(&t);
    assert_eq!(app.games_start(&id, "alpha", "  ").unwrap_err(), "Give it a name first");
    assert!(app.games_start(&id, "beta", "Beta").is_err());
    assert!(app.games_start("gone", "alpha", "Alpha").is_err());
    let halo1 = source(Kind::Halo1Ce, "/discs/custom", &["timberland"]);
    let id = source_id(&halo1);
    app.set_content_for_shot(Found::for_test(t.0.clone(), Scan { sources: vec![halo1], unknown: vec![] }, vec![]));
    let rows = app.games_rows();
    let row = rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!(app.games_start_off(row, "timberland"), Some("It has to open first"), "it is not converted yet");
    assert!(app.new_map_running().is_none());
}
