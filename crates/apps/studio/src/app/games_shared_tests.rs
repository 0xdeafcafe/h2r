//! A missing shared map copied in, over invented levels.
use std::path::PathBuf;

use super::*;
use crate::app::content_sources::{Found, source_id};
use crate::app::games::tests::source;
use crate::app::map_cards_tests::Temp;
use cmd_import::{Install, Kind, Scan};
use h1_map::ResourceKind;
use h1_map::bitmap::{IMAGE_LEN, IMAGES};
use h1_map::testing::{Opts, build, resource_map};

const FLOOR: &str = "levels\\test\\tiny\\bitmaps\\floor";

/// A list with one Custom Edition level, which failed for want of its
/// `bitmaps.map`: the app, the source's id and its folder.
fn app(t: &Temp) -> (App, Found, String, PathBuf) {
    let custom = t.0.join("custom");
    std::fs::create_dir_all(&custom).unwrap();
    std::fs::write(custom.join("Tiny.map"), build(&Opts { ce: true, ..Opts::default() }).file).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let store = ::content::store::tags_root(&app.data_root()).join("halo1");
    std::fs::create_dir_all(&store).unwrap();
    let why = format!("Tiny.map: needs bitmaps.map (1 bitmap tags) in one folder; none has them (looked in {})", custom.display());
    std::fs::write(store.join("errors.txt"), format!("error\ttiny\tscnr\ttiny\t{why}\n")).unwrap();
    app.imports_forget();
    let sources = vec![source(Kind::Halo2Xbox, "/discs/halo2.iso", &["lockout"]), source(Kind::Halo1Ce, &custom, &["Tiny"])];
    let id = source_id(&sources[1]);
    let look = || Found::for_test(t.0.join("disc"), Scan { sources: sources.clone(), unknown: vec![] }, vec![]).with_state(Kind::Halo2Xbox, Install::UpToDate);
    app.set_content_for_shot(look());
    (app, look(), id, custom)
}

#[test]
fn the_levels_are_tried_again_once_a_look_has_the_file() {
    let t = Temp::new("games-copy-in");
    let (mut app, mut look, id, custom) = app(&t);
    let from = t.0.join("halo/maps");
    std::fs::create_dir_all(&from).unwrap();
    let pictures = resource_map(ResourceKind::Bitmaps, &[(FLOOR, vec![0u8; IMAGES + h1_map::BLOCK_LEN + IMAGE_LEN])]).0;
    std::fs::write(from.join("bitmaps.map"), &pictures).unwrap();

    app.install_for_test("something else", None);
    app.games_copy_in(&id, &t.0.join("halo")).unwrap();
    assert_eq!(app.games_copying(), Some("bitmaps.map"));
    assert!(app.games_copy_in(&id, &from).unwrap_err().contains("Another"));
    app.wait_games_shared();
    assert_eq!(std::fs::read(custom.join("bitmaps.map")).unwrap(), pictures);
    assert!(app.games_copying().is_some(), "the look is older than the file");
    look.began = Instant::now();
    app.set_content_for_shot(look);
    app.poll_games_shared();
    assert!(app.games_copying().is_none() && app.games.said.is_none());
    assert_eq!(app.games_json()["waiting"], serde_json::json!([id]), "it is tried when the other is done");
}

#[test]
fn what_is_not_the_right_file_is_said_and_nothing_is_tried() {
    let t = Temp::new("games-copy-wrong");
    let (mut app, _, id, custom) = app(&t);
    let from = t.0.join("halo");
    std::fs::create_dir_all(&from).unwrap();
    app.games_copy_in(&id, &from).unwrap();
    app.wait_games_shared();
    assert!(matches!(&app.games.said, Some(Said::NotCopied(why)) if why.contains("There is no bitmaps.map")), "{:?}", app.games.said);
    assert!(app.games_copying().is_none() && !custom.join("bitmaps.map").exists());
    assert!(app.games_copy_in(&id, &t.0.join("nowhere")).unwrap_err().contains("nothing at"));
    let image = t.0.join("halo.iso");
    std::fs::write(&image, b"").unwrap();
    assert!(app.games_copy_in(&id, &image).unwrap_err().contains("Open the image"));
    let halo2 = app.games_rows()[0].id.clone();
    assert!(app.games_copy_in(&halo2, &from).is_err(), "it lacks nothing");
}

#[test]
fn a_lacked_file_that_is_dropped_goes_in_beside_its_level() {
    let t = Temp::new("games-copy-drop");
    let (mut app, _, id, custom) = app(&t);
    app.open_page("games").unwrap();
    let from = t.0.join("halo");
    std::fs::create_dir_all(&from).unwrap();
    let pictures = resource_map(ResourceKind::Bitmaps, &[(FLOOR, vec![0u8; IMAGES + h1_map::BLOCK_LEN + IMAGE_LEN])]).0;
    std::fs::write(from.join("bitmaps.map"), &pictures).unwrap();
    app.take_file(from.join("bitmaps.map"));
    assert_eq!((app.games_copying(), app.games_adding()), (Some("bitmaps.map"), None), "its folder is no new game");
    app.wait_games_shared();
    assert_eq!(std::fs::read(custom.join("bitmaps.map")).unwrap(), pictures);
    let rows = app.games_rows();
    assert_eq!(app.games_picked(&rows).map(|r| &r.id), Some(&id), "its game is the one looked at");
}
