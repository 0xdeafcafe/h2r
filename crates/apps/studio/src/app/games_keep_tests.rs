//! Where the converted levels are kept, over an invented store.
use super::*;
use crate::app::map_cards_tests::Temp;

/// A data root with something converted, and an empty folder.
fn app(t: &Temp) -> (App, PathBuf) {
    let (data, big) = (t.0.join("data"), t.0.join("big"));
    std::fs::create_dir_all(data.join("tags/halo3")).unwrap();
    std::fs::write(data.join("tags/repo.txt"), "h2 tag repository\n").unwrap();
    std::fs::write(data.join("tags/halo3/index"), "").unwrap();
    std::fs::create_dir_all(&big).unwrap();
    let mut app = App::new();
    app.set_data_root(data);
    (app, big)
}

#[test]
fn they_are_moved_and_had_back() {
    let t = Temp::new("keep-move");
    let (mut app, big) = app(&t);
    assert_eq!((app.games_keeping(), app.games_kept().elsewhere), (Keeping::Still, false));
    app.games_keep_in(Some(&big)).unwrap();
    assert!(app.games_moving() && matches!(app.games_keeping(), Keeping::Moving { .. }));
    assert!(app.games_store_off().unwrap().contains("being moved"), "nothing is converted meanwhile");
    assert!(app.games_keep_in(None).is_err() && app.games_keep_leave().is_err());
    app.wait_games_keep();
    assert_eq!((app.games_keeping(), app.games_kept().elsewhere, app.games_store_off()), (Keeping::Still, true, None));
    assert_eq!(app.games_keep_json()["moving"], Value::Null);
    app.games_keep_in(None).unwrap();
    app.wait_games_keep();
    assert!(!app.games_kept().elsewhere);
}

#[test]
fn a_move_that_did_not_end_is_offered_after_ick_was_closed() {
    let t = Temp::new("keep-paused");
    let (mut app, big) = app(&t);
    keep::begin(&app.data_root(), Some(&big)).unwrap();
    let Keeping::Paused { to, why: None, cleared: false } = app.games_keeping() else { panic!("{:?}", app.games_keeping()) };
    assert!(to.ends_with(keep::FOLDER));
    assert!(app.games_keep_off().is_some() && app.games_store_off().is_none(), "levels can be converted meanwhile");
    app.games_keep_on().unwrap();
    app.wait_games_keep();
    assert!(app.games_kept().elsewhere);

    keep::begin(&app.data_root(), None).unwrap();
    app.games_keep_look();
    app.games_keep_leave().unwrap();
    assert!(app.games_kept().elsewhere && app.games_keeping() == Keeping::Still);
}

#[test]
fn a_folder_that_is_away_stops_what_would_write_there_until_it_is_found() {
    let t = Temp::new("keep-away");
    let (mut app, big) = app(&t);
    app.games_keep_in(Some(&big)).unwrap();
    app.wait_games_keep();
    let renamed = t.0.join("renamed");
    std::fs::rename(&big, &renamed).unwrap();
    app.games_keep_look();
    assert!(matches!(app.games_keeping(), Keeping::Away(_)));
    assert!(app.games_store_off().unwrap().contains("can't be reached"));
    assert!(app.games_keep_off().is_some());
    assert!(app.games_keep_found(&t.0).is_err());
    app.games_keep_found(&renamed).unwrap();
    assert_eq!((app.games_keeping(), app.games_store_off()), (Keeping::Still, None));
}

#[test]
fn how_long_is_left_goes_by_the_pace_so_far() {
    let secs = Duration::from_secs;
    assert_eq!(pace(secs(5), 100, 100), None, "too soon to say");
    assert_eq!(pace(secs(60), 0, 100), None);
    assert_eq!(pace(secs(60), 100, 300), Some(secs(180)));
}
