//! Levels deleted and had back, over an invented store: its levels have no
//! tags, so the lists and the files are looked at, not the room they take
//! (`h1_store`'s own tests do that).
use cmd_import::{Install, Kind, Scan};

use super::*;
use crate::app::content_sources::{Found, source_id};
use crate::app::games::tests::{source, stored};
use crate::app::games::{State, What};
use crate::app::map_cards_tests::Temp;

const ALL: [&str; 3] = ["guardian", "chill", "zanzibar"];

/// Halo 3 with three converted levels, and Halo 2 to stand on.
fn app(t: &Temp) -> (App, String) {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.games.away.disk = Some(100 << 30);
    let sources = vec![source(Kind::Halo2Xbox, "/discs/halo2.iso", &["lockout"]), source(Kind::Halo3Xbox, "/discs/halo3.iso", &ALL)];
    let id = source_id(&sources[1]);
    let found = Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]);
    app.set_content_for_shot(found.with_state(Kind::Halo2Xbox, Install::UpToDate).with_state(Kind::Halo3Xbox, Install::UpToDate));
    stored(&mut app, StoreGame::Halo3, "1", &ALL, &[]);
    (app, id)
}

fn row(app: &mut App, id: &str) -> Row {
    app.games_rows().iter().find(|r| r.id == id).unwrap().clone()
}

fn states(app: &mut App, id: &str) -> Vec<LevelState> {
    let row = row(app, id);
    ALL.iter().map(|l| row.level(l).unwrap().state).collect()
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|l| (*l).to_owned()).collect()
}

const HELD: LevelState = LevelState::Deleted { held: true };
const GONE: LevelState = LevelState::Deleted { held: false };

#[test]
fn a_deleted_level_is_in_no_list_until_it_is_had_back() {
    let t = Temp::new("away-undo");
    let (mut app, id) = app(&t);
    app.games_delete(&id, &names(&["guardian", "chill"]), false).unwrap();
    assert_eq!(states(&mut app, &id), [HELD, HELD, LevelState::Opens]);
    let after = row(&mut app, &id);
    assert_eq!((after.state.clone(), after.held_words().as_str(), after.failed().count()), (State::Ready, "2 levels", 0));
    assert!(!app.store_holds(StoreGame::Halo3, "guardian"), "nothing opens it");
    app.games_undo_delete(&id).unwrap();
    assert_eq!(states(&mut app, &id), [LevelState::Opens; 3]);
    assert!(app.games_undo_delete(&id).unwrap_err().contains("gone"));
}

#[test]
fn undo_is_of_the_last_then_of_all_that_is_left() {
    let t = Temp::new("away-last");
    let (mut app, id) = app(&t);
    app.games_delete(&id, &names(&["guardian"]), false).unwrap();
    app.games_delete(&id, &names(&["chill"]), false).unwrap();
    app.games_undo_delete(&id).unwrap();
    assert_eq!(states(&mut app, &id), [HELD, LevelState::Opens, LevelState::Opens]);
    // As after ick was started again, which knows of no last one.
    app.games_undo_delete(&id).unwrap();
    assert_eq!(states(&mut app, &id), [LevelState::Opens; 3]);
}

#[test]
fn what_can_not_go_is_said_and_nothing_goes() {
    let t = Temp::new("away-refused");
    let (mut app, id) = app(&t);
    app.store_loaded = Some("halo3_guardian".into());
    assert!(app.games_delete(&id, &names(&["chill", "guardian"]), false).unwrap_err().contains("is open"));
    assert!(app.games_delete(&id, &names(&["nowhere"]), false).is_err());
    assert!(app.games_delete(&id, &[], false).is_err());
    let halo2 = app.games_rows()[0].id.clone();
    assert!(app.games_delete(&halo2, &names(&["lockout"]), false).is_err(), "the disc's own");
    app.install_for_test(&id, None);
    let busy = row(&mut app, &id);
    assert!(app.games_delete_off(&busy).unwrap().contains("being converted"));
    assert!(app.games_free_off().is_some());
    assert_eq!(states(&mut app, &id), [LevelState::Opens; 3]);
}

#[test]
fn freed_levels_are_converted_again_when_they_are_asked_for() {
    let t = Temp::new("away-free");
    let (mut app, id) = app(&t);
    app.games_delete(&id, &names(&ALL), false).unwrap();
    app.games_free_room(&id).unwrap();
    assert!(app.games_freeing() && app.games_undo_delete(&id).is_err(), "it can't stop part way");
    app.wait_games_away();
    assert!(!app.games_freeing());
    assert_eq!(app.games.said, None);
    assert_eq!(states(&mut app, &id), [GONE; 3]);
    assert!(app.games_undo_delete(&id).is_err() && app.games_free_room(&id).is_err());
    assert_eq!(row(&mut app, &id).state, State::New);
    app.install_for_test("something else", None);
    app.games_convert(&id, What::rest()).unwrap();
    assert_eq!(app.games_waiting().collect::<Vec<_>>(), [id.as_str()]);
}

#[test]
fn converting_a_level_that_is_still_there_puts_it_back() {
    let t = Temp::new("away-back");
    let (mut app, id) = app(&t);
    app.games_delete(&id, &names(&ALL), false).unwrap();
    app.games_convert(&id, What::levels(["guardian"])).unwrap();
    assert_eq!(states(&mut app, &id), [LevelState::Opens, HELD, HELD]);
    app.games_delete(&id, &names(&["guardian"]), false).unwrap();
    app.games_convert(&id, What::rest()).unwrap();
    assert_eq!(states(&mut app, &id), [LevelState::Opens; 3], "all of it was deleted, so all of it is asked for");
    assert_eq!(app.games_waiting().count(), 0, "and there is nothing to do");
    assert!(app.content_progress().is_none());
}

#[test]
fn a_full_disk_takes_the_room_back() {
    let t = Temp::new("away-full");
    let (mut app, id) = app(&t);
    app.games_delete(&id, &names(&["guardian"]), false).unwrap();
    assert!(app.games_low_room().is_none() && !app.games_room_first());
    app.games.away.disk = Some(10 << 30);
    app.games.away.looked = None;
    app.wait_games_away();
    assert_eq!(states(&mut app, &id)[0], HELD, "room enough while nothing converts");
    assert!(app.games_room_first(), "a conversion waits for it");
    app.wait_games_away();
    assert_eq!(states(&mut app, &id)[0], GONE);
    assert!(!app.games_room_first(), "there is no more to give back");

    app.games_delete(&id, &names(&["chill"]), false).unwrap();
    app.games.away.disk = Some(1 << 30);
    app.games.away.looked = None;
    app.wait_games_away();
    assert_eq!(states(&mut app, &id)[1], GONE, "a disk this full is given it at once");
}

#[test]
fn the_room_is_worked_out_once_for_a_store() {
    let t = Temp::new("away-room");
    let (mut app, _) = app(&t);
    let some = names(&["chill", "guardian"]);
    assert_eq!(app.games_room(StoreGame::Halo3, &some), Room::Working);
    app.wait_games_away();
    assert!(matches!(app.games_room(StoreGame::Halo3, &some), Room::Takes(_)));
    assert!(matches!(app.games_room(StoreGame::Halo3, &names(&["zanzibar"])), Room::Takes(_)), "with no more to read");
}
