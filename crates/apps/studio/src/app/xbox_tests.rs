//! The export and the check for the original Xbox, on the invented map. No
//! game data.
use ::content::package::Kind;
use scenario_edit::fixture::{fixture, fixture_retail};

use super::super::level_file::tests::Temp;
use super::super::package_doc;
use super::*;

/// Package `mine`, which saves of the open level go to, with a file of ours.
fn with_an_item(t: &Temp, app: &App) {
    let dir = t.package("mine");
    std::fs::write(dir.join("notes.txt"), "of this build").unwrap();
    package_doc::relock(&dir).unwrap();
    package_doc::ensure_items(&t.data(), "mine", &[(Kind::Data, "notes.txt".into(), None)]).unwrap();
    package_doc::relock(&dir).unwrap();
    app.packages_changed();
}

fn done(app: &App) -> &Made {
    match app.xbox_state() {
        State::Done(made) => made,
        State::Failed(why) => panic!("{why}"),
        State::Working => panic!("it is still being made"),
    }
}

#[test]
fn a_level_is_written_for_the_original_xbox_with_words_beside_it() {
    let t = Temp::with("xbox-export", &fixture_retail());
    let mut app = t.open();
    with_an_item(&t, &app);
    app.ask_xbox_export();
    assert!(app.xbox.asks && app.xbox.exporting(), "{:?}", app.status().map(|s| s.text().to_owned()));
    assert!(app.activity().iter().any(|t| t.key == "xbox"));
    app.wait_xbox();
    let made = done(&app);
    assert!(made.check.fits(), "{:?}", made.check.rows);
    assert!(!made.of_disc);
    let told: Vec<_> = made.check.of(Fate::LeftOut).map(|r| r.place.clone()).collect();
    assert_eq!(told, [Place::Item { package: "mine".into(), index: 0 }], "{:?}", made.check.rows);

    let out = t.data().join(app.xbox_save_name());
    assert!(out.ends_with("example_xbox.map"), "{}", out.display());
    let written = app.write_xbox(&out).unwrap();
    let bytes = std::fs::read(&written.file).unwrap();
    assert_eq!(bytes.len(), written.bytes);
    let survey = ::tags::cache_export::survey_map(&bytes, map::CacheTarget::Xbox).unwrap();
    assert!(survey.is_clean() && survey.refused.is_empty());
    let words = std::fs::read_to_string(&written.beside).unwrap();
    assert!(words.contains("Tag memory: ") && words.contains("notes"), "{words}");
    assert!(!disc_mark::holds(words.as_bytes()));

    // The file is let go of with the window.
    app.leave_xbox_export();
    assert!(app.write_xbox(&out).unwrap_err().contains("not made yet"));
}

/// A level with the disc in it goes to its maker's own Xbox, and the words
/// beside the file have the mark.
#[test]
fn a_marked_level_says_so_beside_the_file() {
    let mut level = fixture_retail();
    let end = level.len() - disc_mark::MARK.len();
    level[end..].copy_from_slice(&disc_mark::MARK);
    assert!(::content::repair_checksum(&mut level));
    let t = Temp::with("xbox-marked", &level);
    let mut app = t.open();
    assert!(app.open_map_stays(Way::Export).is_some());
    app.begin_xbox().unwrap();
    app.wait_xbox();
    assert!(done(&app).of_disc);
    let written = app.write_xbox(&t.data().join("own.map")).unwrap();
    assert!(written.of_disc);
    assert!(disc_mark::holds(&std::fs::read(&written.beside).unwrap()));
}

#[test]
fn the_check_lists_its_rows_in_problems_while_it_is_on() {
    let t = Temp::with("xbox-check", &fixture_retail());
    let mut app = t.open();
    with_an_item(&t, &app);
    app.refresh_problems_over(Some(AREA), &[]);
    assert_eq!(app.problems.of(Some(AREA)).count(), 0);
    assert!(app.problems.skipped.iter().any(|v| v["why"].as_str().unwrap().contains("Xbox is off")));

    app.watch_xbox(true);
    app.wait_xbox();
    let rows: Vec<Problem> = app.problems.of(Some(AREA)).cloned().collect();
    let left = rows.iter().find(|p| p.code == "xbox.left_out").expect("the item");
    assert_eq!((left.asset.as_deref(), left.severity), (Some("item:mine:0"), Severity::Note));
    assert!(rows.iter().any(|p| p.code == "xbox.size" && p.message.starts_with("Tag memory: ")));
    assert!(rows.iter().all(|p| p.severity == Severity::Note), "what is left out is no fault of the level's");
    assert!(done(&app).bytes.is_none(), "the check keeps no file");
    // Read again, the list is the same: the level did not change.
    app.refresh_problems_over(Some(AREA), &[]);
    assert_eq!(app.problems.of(Some(AREA)).count(), rows.len());

    app.watch_xbox(false);
    assert_eq!(app.problems.of(Some(AREA)).count(), 0);
}

#[test]
fn a_row_says_where_it_opens() {
    let row = |place: Place| problem("left_out", Severity::Note, "x".into(), "x", &place);
    assert_eq!(row(Place::Tag("bitm:a\\b".into())).asset.as_deref(), Some("tag:bitm:a\\b"));
    assert_eq!(row(Place::Script("day".into())).field.as_deref(), Some("script day"));
    assert_eq!(row(Place::Placements(Some(11))).field.as_deref(), Some("placements"));
    assert_eq!(row(Place::Map).field, None);
}

#[test]
fn a_level_that_changed_since_is_made_again() {
    let t = Temp::with("xbox-again", &fixture_retail());
    let mut app = t.open();
    app.begin_xbox().unwrap();
    app.wait_xbox();
    let out = t.data().join("late.map");
    app.write_xbox(&out).unwrap();
    app.session
        .apply(scenario_edit::Command::set(
            scenario_edit::BlockKind::NetgameFlags,
            0,
            "position",
            scenario_edit::Value::Vec3([5.0, 3.0, 3.0]),
        ))
        .unwrap();
    assert!(app.write_xbox(&out).unwrap_err().contains("changed since"));
    app.begin_xbox().unwrap();
    assert!(app.xbox.exporting());
    app.wait_xbox();
    app.write_xbox(&out).unwrap();
}

#[test]
fn with_no_level_open_there_is_nothing_to_export() {
    let mut app = App::new();
    assert_eq!(app.xbox_export_off(), Some("Open a level first"));
    app.ask_xbox_export();
    assert!(!app.xbox.asks);
    // A map whose index is not laid out as retail's is refused with why.
    let mut level = fixture();
    assert!(::content::repair_checksum(&mut level));
    let t = Temp::with("xbox-odd", &level);
    let mut app = t.open();
    app.begin_xbox().unwrap();
    app.wait_xbox();
    let State::Failed(why) = app.xbox_state() else {
        panic!("the non-retail index was accepted");
    };
    assert!(why.contains("index not at the retail base"), "{why}");
}

/// The World's switch makes the file and hands it to the game, and a level
/// that changed since is made again.
#[test]
fn the_switch_plays_the_file_the_export_would_write() {
    let t = Temp::with("xbox-play", &fixture_retail());
    let mut app = t.open();
    app.pairing.requests.clear();
    assert_eq!(app.plays_as(), PlayAs::This);
    app.set_plays_as(PlayAs::Xbox).unwrap();
    // The export's window going leaves what the game waits for.
    app.leave_xbox_export();
    app.wait_xbox();
    app.poll_xbox();
    let [Request::StartXbox(map)] = app.pairing.requests.as_slice() else { panic!("{:?}", app.pairing.requests) };
    let bytes = std::fs::read(map.dir().join("example.map")).unwrap();
    let survey = ::tags::cache_export::survey_map(&bytes, map::CacheTarget::Xbox).unwrap();
    assert!(survey.is_clean() && survey.refused.is_empty());
    assert!(done(&app).bytes.is_none(), "the game has its own copy");

    app.pairing.requests.clear();
    app.xbox_started();
    assert!(app.xbox_plays() && app.xbox_plays_this());
    assert_eq!(app.xbox_picture(), None);
    app.set_xbox_screen(true);
    assert_eq!(app.xbox_picture(), Some([640, 480]));
    app.session
        .apply(scenario_edit::Command::set(
            scenario_edit::BlockKind::NetgameFlags,
            0,
            "position",
            scenario_edit::Value::Vec3([5.0, 3.0, 3.0]),
        ))
        .unwrap();
    assert!(!app.xbox_plays_this());

    app.set_plays_as(PlayAs::This).unwrap();
    assert_eq!(app.pairing.requests, [Request::EndGame]);
    app.xbox_ended();
    assert_eq!(app.xbox_picture(), None);
}

#[test]
fn both_names_of_the_switch_fit_and_are_read_back() {
    for a in PlayAs::ALL {
        assert_eq!(PlayAs::parse(a.id()), Some(a));
        assert!(a.does().chars().count() <= 90, "{}", a.does());
    }
    assert_eq!(PlayAs::parse("both"), None);
    let mut app = App::new();
    assert!(app.set_plays_as(PlayAs::Xbox).unwrap_err().contains("Open a level"));
    assert_eq!(app.plays_as(), PlayAs::This);
}

#[test]
fn export_targets_share_a_window_and_a_refusal_opens_problems() {
    use crate::app::frame::Drawer;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1100.0, 760.0], 1.0) else { return };
    let t = Temp::with("xbox-targets", &fixture_retail());
    let mut app = t.open();
    with_an_item(&t, &app);
    let out = t.data().join(app.xbox_save_name());
    app.ask_game_export();
    h.frames(&mut app, 4).unwrap();
    assert!(app.xbox.this_game && h.scene.find("###xbox-problems").is_err());
    let xbox = Step::Click("###export-target-1".into(), Button::Left);
    h.step(&mut app, &xbox).unwrap();
    app.wait_xbox();
    h.frames(&mut app, 4).unwrap();
    assert!(done(&app).bytes.is_some() && h.scene.find("###xbox-left_out").is_ok());
    h.step(&mut app, &Step::Click("###export-target-0".into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(app.xbox.this_game && done(&app).bytes.is_none());
    assert!(h.scene.find("###xbox-left_out").is_err());

    h.step(&mut app, &xbox).unwrap();
    app.wait_xbox();
    // Give this small fixture a stopping finding without allocating an oversized level.
    let made = app.xbox.last.as_mut().unwrap().made.as_mut().unwrap();
    made.bytes = None;
    made.check.rows.push(::workspace::xbox::Row {
        fate: Fate::Stops, what: "Tag memory".into(), why: "too large".into(), place: Place::Map,
    });
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.find("###xbox-stops").is_ok());
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(!app.xbox.asks && app.xbox_watched());
    assert_eq!(app.frame.drawer, Some(Drawer::Problems));
    assert!(!out.exists());
}
