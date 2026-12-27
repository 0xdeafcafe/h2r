//! The list of games: what is in it, how each stands, and what is done to
//! one. No disc is read: the maps are invented heads.

use std::time::Duration;

use cmd_import::{Install, Scan};

use super::*;
use crate::app::home_attention::failed_import_fixture;
use crate::app::map_cards_tests::Temp;

/// A folder at `dir` with a Custom Edition map for each of `stems`.
pub(crate) fn custom_edition(dir: &Path, stems: &[&str]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    for stem in stems {
        let mut head = vec![0u8; 0x800];
        head[0..4].copy_from_slice(b"daeh");
        head[4..8].copy_from_slice(&h1_map::CE_VERSION.to_le_bytes());
        std::fs::write(dir.join(format!("{stem}.map")), head).unwrap();
    }
    dir.to_owned()
}

pub(crate) fn source(kind: Kind, path: impl Into<PathBuf>, maps: &[&str]) -> Source {
    Source { kind, path: path.into(), maps: maps.iter().map(|m| (*m).to_owned()).collect(), bytes: 42, mtime: 1 }
}

fn app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
}

/// Halo 2 as it was converted, Halo Custom Edition and Halo 3 new.
fn three(t: &Temp) -> (App, [String; 3]) {
    let mut app = app(t);
    let sources = vec![
        source(Kind::Halo2Xbox, "/discs/halo2.iso", &["lockout"]),
        source(Kind::Halo1Ce, "/discs/custom", &["timberland"]),
        source(Kind::Halo3Xbox, "/discs/halo3.iso", &["010_jungle"]),
    ];
    let ids = [0, 1, 2].map(|n: usize| source_id(&sources[n]));
    let found = Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]);
    app.set_content_for_shot(found.with_state(Kind::Halo2Xbox, Install::UpToDate));
    (app, ids)
}

fn row(app: &mut App, id: &str) -> Row {
    let rows = app.games_rows();
    rows.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("no row {id}: {:?}", rows.iter().map(|r| &r.id).collect::<Vec<_>>())).clone()
}

#[test]
fn each_game_says_how_it_stands_and_what_it_needs_next() {
    let t = Temp::new("games-stand");
    let (mut app, [halo2, custom, halo3]) = three(&t);
    let rows = app.games_rows();
    assert_eq!(app.games_picked(&rows).map(|r| &r.id), Some(&halo2), "the first");
    assert_eq!((row(&mut app, &halo2).says(), row(&mut app, &halo2).next()), ("Ready".to_owned(), Some(Next::Open)));
    for id in [&custom, &halo3] {
        let new = row(&mut app, id);
        assert_eq!((&new.state, new.next(), new.needs()), (&State::New, Some(Next::Convert), false), "it only offers");
        assert!(new.shows(Show::All) && !new.shows(Show::Needs) && !new.shows(Show::Ready));
    }
    // Campaign Evolved is offered until a folder of it was added.
    let evolved = row(&mut app, ADD_EVOLVED);
    assert_eq!((&evolved.state, evolved.next()), (&State::Missing, Some(Next::Add)));
    assert!(row(&mut app, &halo2).fits("lockout") && !row(&mut app, &halo2).fits("sierra"));
}

#[test]
fn a_level_that_failed_is_red_until_it_is_left_alone() {
    let t = Temp::new("games-failed");
    let mut app = app(&t);
    failed_import_fixture(&mut app);
    let id = source_id(&app.content().unwrap().scan.sources[0]);
    let bad = row(&mut app, &id);
    assert_eq!((&bad.state, bad.next(), bad.failed().count()), (&State::Failed, Some(Next::Fix), 3));
    assert!(bad.needs() && bad.shows(Show::Needs));
    assert!(bad.failed().all(|l| l.why.is_some()), "each says why");
    let store = bad.store.unwrap();
    app.games_leave_alone(store, "010_jungle", false);
    assert_eq!(row(&mut app, &id).says(), "2 failed");
    app.games_leave_alone(store, "010_jungle", true);
    assert_eq!(row(&mut app, &id).says(), "3 failed", "it is counted again");
    for level in ["010_jungle", "020_base", "030_outskirts"] {
        app.games_leave_alone(store, level, false);
    }
    let alone = row(&mut app, &id);
    assert_eq!((alone.needs(), alone.next()), (false, Some(Next::Convert)));
}

#[test]
fn a_second_conversion_waits_and_says_after_what() {
    let t = Temp::new("games-queue");
    let (mut app, [_, custom, halo3]) = three(&t);
    app.install_for_test(&halo3, None);
    assert_eq!(row(&mut app, &halo3).state, State::Converting(None));
    app.games_convert(&custom, false).unwrap();
    app.games_convert(&custom, false).unwrap();
    assert_eq!(app.games_json()["waiting"], json!([custom]), "asked for twice it waits once");
    assert_eq!(row(&mut app, &custom).says(), "Next, when Halo 3 is done");
    assert_eq!(row(&mut app, &custom).next(), None);
    assert!(app.games_take_off(&halo3).is_err(), "it can't stop part way");
    app.games_take_off(&custom).unwrap();
    assert_eq!(app.games_json()["waiting"], json!([]), "off the list it is not converted");
}

#[test]
fn halo_2s_files_come_first_and_what_stands_on_them_stops_with_them() {
    let t = Temp::new("games-base");
    let (mut app, [halo2, custom, halo3]) = three(&t);
    let found = app.content().unwrap().clone().with_state(Kind::Halo2Xbox, Install::New);
    app.set_content_for_shot(found);
    app.install_for_test(&custom, None);
    app.games_convert(&halo3, false).unwrap();
    assert_eq!(app.games_json()["waiting"], json!([halo2, halo3]));
    app.games_converted(&halo2, false);
    assert_eq!(app.games_json()["waiting"], json!([halo2]), "without them it would only fail as well");
}

#[test]
fn a_game_with_no_halo_2_says_what_it_needs() {
    let t = Temp::new("games-no-halo2");
    let mut app = app(&t);
    failed_import_fixture(&mut app);
    let id = source_id(&app.content().unwrap().scan.sources[0]);
    assert!(app.games_convert(&id, false).unwrap_err().contains("Add your Halo 2 disc first"));
}

#[test]
fn a_folder_is_added_taken_off_and_put_back() {
    let t = Temp::new("games-add");
    let mut app = app(&t);
    app.set_content_folder(t.0.join("disc"));
    let folder = custom_edition(&t.0.join("mine"), &["timberland"]);
    // One of its maps stands for the folder it is in.
    app.games_add(&folder.join("timberland.map"));
    assert_eq!(app.games_adding(), Some(folder.as_path()));
    assert!(app.content_wait(Duration::from_secs(10)));
    assert_eq!((app.games_adding(), &app.games.said), (None, &None));
    let rows = app.games_rows();
    let picked = app.games_picked(&rows).unwrap().clone();
    assert_eq!((picked.kind, &picked.path), (Some(Kind::Halo1Ce), &folder), "what was added is picked");

    app.games_take_off(&picked.id).unwrap();
    assert!(app.content_wait(Duration::from_secs(10)));
    assert!(app.games_rows().iter().all(|r| r.id != picked.id));
    assert_eq!(app.games_taken_off(), 1);
    assert!(folder.join("timberland.map").is_file(), "nothing is taken off the disk");
    app.games_add(&folder);
    assert!(app.content_wait(Duration::from_secs(10)));
    assert_eq!((row(&mut app, &picked.id).state, app.games_taken_off()), (State::New, 0), "added again it is back");
}

#[test]
fn what_holds_no_game_says_so_and_does_not_stay() {
    let t = Temp::new("games-none");
    let mut app = app(&t);
    app.set_content_folder(t.0.join("disc"));
    let empty = t.0.join("holiday");
    std::fs::create_dir_all(&empty).unwrap();
    app.games_add(&empty);
    assert!(app.content_wait(Duration::from_secs(10)));
    assert!(matches!(&app.games.said, Some(Said::NoGame(path, _)) if *path == empty), "{:?}", app.games.said);
    assert!(app.games.list.now().places.is_empty());
}

#[test]
fn a_disc_that_went_away_keeps_its_row_and_can_be_found() {
    let t = Temp::new("games-gone");
    let mut app = app(&t);
    let was = PathBuf::from("/Volumes/Stick/halo3.iso");
    app.games_keep(|list| list.places.push(Place { path: was.clone(), kinds: vec![Kind::Halo3Xbox.slug().to_owned()] }));
    app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan::default(), vec![]).without(was.clone()));
    let gone = row(&mut app, &format!("gone:{}", was.display()));
    assert_eq!((gone.name.as_str(), &gone.state, gone.next(), gone.needs()), ("Halo 3", &State::Gone, Some(Next::Find), true));
    app.games_take_off(&gone.id).unwrap();
    assert!(app.games.list.now().places.is_empty() && app.games_taken_off() == 0, "it is forgotten, not left out");
}

#[test]
fn a_failure_is_a_sentence_with_what_to_do() {
    let (why, then) = failure(&["scnr levels/a: could not open bitmaps.map".to_owned()], false);
    assert!(why.contains("bitmaps.map") && then.starts_with("Put bitmaps.map beside it"), "{why} {then}");
    let (why, _) = failure(&["shader halo3\\glass: no template".to_owned()], true);
    assert!(why.contains("glass"), "{why}");
}

#[test]
fn what_was_left_out_is_by_reason_the_errors_first() {
    let lines = |all: &[&str]| all.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    let losses = lines(&["effe a\\b: no such particle.", "effe a\\c: no such particle"]);
    let errors = lines(&["shad a\\d: no template"]);
    let all = reasons(errors.iter(), losses.iter());
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[0].error && all[0].why == "No template");
    assert_eq!((all[1].error, all[1].of.len()), (false, 2), "the same reason is one, with or without its full stop");
}
