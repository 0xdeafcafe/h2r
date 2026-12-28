//! The Cinematic as a person works it: what stands in it, and what a press,
//! a drag and a key do.

use dear_imgui_rs::Key;

use super::*;
use crate::app::cinematics::authored::{Pick, Template};
use crate::app::cinematics::line;
use crate::app::level_tab::LevelTab;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};
use ::workspace::cinematic::Watcher;
use ::workspace::cinematic::timeline::Kind;

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

/// `test` on the page of the invented level.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(dir.map("example")));
    assert!(app.choose_level_tab(LevelTab::Cinematics));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

/// The same with two shots of 75 ticks in it.
fn arrival(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    page(name, |h, app| {
        app.cinematic_new("The arrival", Template::TwoShot, None).unwrap();
        frames(h, app, 4);
        test(h, app);
    });
}

fn shots(app: &App) -> Vec<(u64, u32, u32)> {
    let (_, line) = own(app).expect("one of the package's is shown");
    line::clips(&line, Kind::Camera).iter().map(|c| (c.id, c.at, c.end())).collect()
}

#[test]
fn the_page_has_its_picture_its_tracks_and_its_panes() {
    arrival("cine-parts", |h, _app| {
        for part in [
            "win:screen-cinematic",
            "win:pane-cinematic-cinematic",
            "win:pane-cinematic-properties",
            "win:pane-cinematic-timeline",
            "tools-cinematic>##cine-add",
            "tools-cinematic>##cine-lock",
            "tools-cinematic>##cine-guides",
            "pane-cinematic-timeline>##cine-record",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.find("win:side-rail").is_err(), "the old rail is gone from it");
    });
}

#[test]
fn a_level_with_none_asks_how_it_starts_and_a_card_makes_one() {
    page("cine-start", |h, app| {
        let card = "screen-cinematic>##cine-start-round";
        assert!(h.scene.find(card).is_ok(), "the cards are up");
        press(h, app, card);
        assert_eq!(shots(app).len(), 4, "round a thing is four shots");
        assert!(h.scene.find(card).is_err(), "and the cards go");
        app.dispatch(Action::Undo);
        frames(h, app, 3);
        assert!(own(app).is_none(), "one step of Undo");
    });
}

#[test]
fn one_that_starts_with_nothing_keeps_the_cards_away() {
    page("cine-empty", |h, app| {
        assert!(h.scene.find("screen-cinematic>###enable-live-world").is_err(), "the chooser covers the World fallback");
        press(h, app, "screen-cinematic>###cine-start-empty");
        assert!(shots(app).is_empty());
        assert!(h.scene.find("screen-cinematic>###cine-start-round").is_err());
    });
}

#[test]
fn a_shot_picked_in_the_tree_shows_its_fields_and_moves_the_playhead() {
    arrival("cine-pick", |h, app| {
        let (second, at, _) = shots(app)[1];
        press(h, app, &format!("pane-cinematic-cinematic>###cine-row-clip-{second}"));
        assert_eq!(app.cinematics.authored.picked, Some(Pick::Clip(second)));
        assert_eq!(app.cinematics.playhead, at);
        assert_eq!(Cinematic::default().pane_title(app, PROPERTIES).as_deref(), Some("b"));
        for part in ["cine-shot-in", "cine-shot-moves", "cine-camera-look", "cine-player"] {
            assert!(h.scene.find(&format!("pane-cinematic-properties>###{part}")).is_ok(), "{part}");
        }
    });
}

#[test]
fn the_keys_go_from_shot_to_shot_and_take_away_what_is_picked() {
    arrival("cine-keys", |h, app| {
        let (first, ..) = shots(app)[0];
        app.dispatch(act(CinematicAction::Scrub(30)));
        app.dispatch(act(CinematicAction::ScrubEnd));
        press(h, app, "tools-cinematic>##cine-guides");
        assert!(app.cinematics.view.guides);
        key(h, app, Key::G);
        assert!(!app.cinematics.view.guides, "G is the same button");
        key(h, app, Key::PageDown);
        assert_eq!(app.cinematics.playhead, 75, "the next shot");
        key(h, app, Key::Home);
        assert_eq!(app.cinematics.playhead, 0);
        let was = shots(app).len();
        app.dispatch(act(CinematicAction::AuthorPick(Some(Pick::Clip(first)))));
        frames(h, app, 2);
        key(h, app, Key::Delete);
        assert_eq!(shots(app).len(), was - 1);
        app.dispatch(Action::Undo);
        frames(h, app, 2);
        assert_eq!(shots(app).len(), was, "one step of Undo");
    });
}

#[test]
fn the_picture_is_the_shot_the_level_or_both() {
    arrival("cine-see", |h, app| {
        key(h, app, Key::Key2);
        assert_eq!(app.cinematics.see, See::Level);
        let level = *app.session.camera();
        key(h, app, Key::Key1);
        assert_eq!(app.cinematics.see, See::Shot);
        key(h, app, Key::Key2);
        assert_eq!(*app.session.camera(), level, "the view of the level is where it was left");
        key(h, app, Key::Key3);
        assert!(h.scene.find("screen-cinematic>##cine-corner").is_ok(), "the shot is in the corner");
        app.choose_level_tab(LevelTab::Outliner);
        frames(h, app, 3);
        assert_eq!(*app.session.camera(), level, "and the World has it back");
    });
}

#[test]
fn what_the_player_is_meanwhile_is_picked_at_the_right() {
    arrival("cine-player", |h, app| {
        app.dispatch(act(CinematicAction::AuthorPick(None)));
        frames(h, app, 3);
        let doc = |app: &App| own(app).map(|(doc, _)| doc.clone()).unwrap();
        let bars = doc(app).watching.bars;
        press(h, app, "pane-cinematic-properties>###cine-bars");
        assert_eq!(doc(app).watching.bars, !bars);
        app.dispatch(Action::Undo);
        frames(h, app, 2);
        assert_eq!(doc(app).watching.bars, bars);
        assert_eq!(doc(app).watching.player, Watcher::default());
    });
}

#[test]
fn a_camera_dropped_on_the_window_is_a_shot_of_the_one_in_front() {
    use std::path::Path;
    let made = |app: &App| {
        let asked = app.cinematic_file_drop(Path::new("/tmp/dolly.JMA")).expect("a camera animation is taken");
        asked.into_iter().filter(|a| matches!(a, Action::Cinematic(CinematicAction::New { .. }))).count()
    };
    page("cine-drop-none", |_, app| {
        assert_eq!(made(app), 1, "with none shown it makes one");
        assert!(app.cinematic_file_drop(Path::new("/tmp/boing.wav")).is_none(), "a sound goes where it always did");
    });
    arrival("cine-drop", |_, app| {
        assert_eq!(made(app), 0, "the one that is shown takes it");
        let flag = Edit::FlagAdd { name: Some("lake".into()), position: [1.0, 2.0, 0.0], facing: [0.0; 2] };
        let index = app.cinematic_author(None, flag).unwrap();
        app.dispatch(act(CinematicAction::AuthorPick(Some(Pick::Flag(index)))));
        let asked = app.cinematic_file_drop(Path::new("/tmp/dolly.jma")).unwrap();
        let at = |a: &Action| if let Action::Cinematic(CinematicAction::ImportShot { anchor, .. }) = a { anchor.clone() } else { None };
        assert_eq!(asked.iter().find_map(at).as_deref(), Some("lake"), "at the mark that is picked");
    });
}
