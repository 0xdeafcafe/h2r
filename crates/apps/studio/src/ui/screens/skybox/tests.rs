//! The Skybox as a person works it: what stands in it, and what a press and
//! a key do.

use dear_imgui_rs::Key;

use super::*;
use crate::app::Action;
use crate::app::level_tab::LevelTab;
use crate::app::sky_list::Item;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

const SKY_WITH_MOON: &str = "golden evening";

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

/// `test` on the page of the invented level, with a sky that has a moon.
fn page(name: &str, sky: Option<&str>, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(dir.map("example")));
    if sky.is_some() {
        app.level_sky_start(sky).unwrap();
    }
    assert!(app.choose_level_tab(LevelTab::Sky));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

/// The id of the preset's moon.
fn moon(app: &App) -> String {
    let moon = app.level_sky().unwrap().layers.iter().find(|l| matches!(l.kind, sky_edit::Kind::Moon(_)));
    moon.expect("the preset has one").id.clone()
}

fn hidden(app: &App, id: &str) -> bool {
    app.level_sky().unwrap().layer(id).unwrap().hidden
}

#[test]
fn ground_samples_leave_the_clock_alone_until_pressed() {
    page("ground-clock", Some(SKY_WITH_MOON), |h, app| {
        env::set_playing(app, false).unwrap();
        env::set_hour(app, 9.0).unwrap();
        app.sky_screen.pane = Some("day");
        frames(h, app, 4);
        assert!((app.sky_hour() - 9.0).abs() < 0.01);
        press(h, app, "pane-skybox-day>##ground-3");
        assert!((app.sky_hour() - 18.0).abs() < 0.01);
        assert!(h.scene.find("pane-skybox-day>##ground-0").is_ok());
        press(h, app, "pane-skybox-day>##sky-ground-settings");
        assert!(h.scene.find("##day-sun").is_ok() && h.scene.find("##day-wind").is_ok());
    });
}

#[test]
fn the_page_has_its_picture_its_list_its_numbers_and_its_day() {
    page("sky-parts", Some(SKY_WITH_MOON), |h, app| {
        for part in ["win:screen-skybox", "win:pane-skybox-layers", "win:pane-skybox-picked", "win:pane-skybox-pieces", "pane-skybox-pieces>###skybox-compact-day"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        // The full day and the whole sky's numbers are a tab away.
        assert_eq!(app.front_page(), Page::Sky);
    });
}

#[test]
fn a_level_with_the_sky_it_was_made_with_says_so_in_each_pane() {
    page("sky-made-with", None, |h, app| {
        assert!(app.level_sky().is_none());
        assert!(h.scene.find("win:screen-skybox").is_ok());
        // No key of the page does anything to what is not there.
        for k in [Key::H, Key::Delete, Key::K, Key::LeftBracket] {
            key(h, app, k);
        }
        assert!(app.level_sky().is_none());
    });
}

#[test]
fn what_is_picked_shows_its_numbers() {
    page("sky-picked", Some(SKY_WITH_MOON), |h, app| {
        let id = moon(app);
        app.sky_pick(vec![Item::Layer(id.clone())]);
        frames(h, app, 4);
        for field in ["size", "tint", "strength"] {
            let part = format!("pane-skybox-picked>###sky-{id}-{field}");
            assert!(h.scene.find(&part).is_ok(), "{part}");
        }
    });
}

#[test]
fn a_key_hides_what_is_picked_and_undo_shows_it_in_one_step() {
    page("sky-hide", Some(SKY_WITH_MOON), |h, app| {
        let id = moon(app);
        app.sky_pick(vec![Item::Layer(id.clone())]);
        frames(h, app, 2);
        assert!(picture::label(app).is_some());
        key(h, app, Key::H);
        assert!(hidden(app, &id));
        assert_eq!(picture::label(app), None, "nothing in the picture has the name");
        app.dispatch(Action::Undo);
        frames(h, app, 2);
        assert!(!hidden(app, &id));
        assert!(picture::label(app).is_some());
    });
}

#[test]
fn the_history_pane_walks_the_same_steps_as_the_sky_tool() {
    page("sky-history", Some(SKY_WITH_MOON), |h, app| {
        let id = moon(app);
        app.sky_pick(vec![Item::Layer(id.clone())]);
        frames(h, app, 2);
        let before = app.level_sky().cloned();
        key(h, app, Key::H);
        let after = app.level_sky().cloned();
        assert_ne!(before, after);
        app.sky_screen.pane = Some("history");
        frames(h, app, 3);
        press(h, app, "###skybox-history-Undo-0");
        assert_eq!(app.level_sky(), before.as_ref());
        press(h, app, "###skybox-history-Redo-0");
        assert_eq!(app.level_sky(), after.as_ref());
    });
}

#[test]
fn a_key_is_put_at_the_hour_and_a_full_stop_goes_a_quarter_on() {
    page("sky-key", Some(SKY_WITH_MOON), |h, app| {
        let id = moon(app);
        app.sky_pick(vec![Item::Layer(id.clone())]);
        env::set_hour(app, 21.0).unwrap();
        frames(h, app, 2);
        key(h, app, Key::K);
        let at = app.sky_hour();
        let keyed = |app: &App| app.level_sky().unwrap().dials(at).iter().filter(|d| d.name.starts_with(&*id) && !d.keys.is_empty()).count();
        assert!(keyed(app) > 0);
        key(h, app, Key::Period);
        assert!((app.sky_hour() - at - QUARTER).abs() < 1e-3, "{} from {at}", app.sky_hour());
    });
}

#[test]
fn tab_is_the_sky_from_outside_and_the_keys_of_the_hands_are_theirs() {
    page("sky-hands", Some(SKY_WITH_MOON), |h, app| {
        assert!(app.sky_screen.from == From::Level);
        for (k, hand) in [(Key::W, Hand::Move), (Key::E, Hand::Turn), (Key::R, Hand::Size), (Key::Q, Hand::Pick)] {
            key(h, app, k);
            assert!(app.sky_screen.hand == hand, "{k:?}");
        }
        app.sky_screen.from = From::Outside;
        frames(h, app, 3);
        assert!(h.scene.find("win:screen-skybox").is_ok(), "it is drawn from outside");
    });
}

#[test]
fn the_window_opens_on_the_sky_that_was_asked_for_and_escape_changes_nothing() {
    page("sky-open", Some(SKY_WITH_MOON), |h, app| {
        let was = app.level_sky().cloned();
        app.sky_shelf.open = Some("example".to_owned());
        frames(h, app, 4);
        assert!(h.scene.find("win:###skybox-open-window").is_ok(), "it is open");
        key(h, app, Key::Escape);
        assert!(h.scene.find("win:###skybox-open-window").is_err(), "it is closed");
        assert_eq!(app.level_sky().cloned(), was);
    });
}

#[test]
fn a_key_brings_the_pieces_up_in_the_foot() {
    page("sky-pieces", Some(SKY_WITH_MOON), |h, app| {
        key(h, app, Key::A);
        assert!(h.scene.find("win:pane-skybox-pieces").is_ok());
    });
}

#[test]
fn the_panes_a_call_can_name_are_the_ones_there_are_and_each_comes_in_front() {
    let ids: Vec<&str> = Skybox::default().panes(&App::new()).iter().map(|p| p.id).collect();
    assert_eq!(ids, crate::app::sky_screen::PANES);
    page("sky-view", Some(SKY_WITH_MOON), |h, app| {
        for pane in crate::app::sky_screen::PANES {
            app.sky_screen.pane = Some(pane);
            frames(h, app, 3);
            assert!(h.scene.find(&format!("win:pane-skybox-{pane}")).is_ok(), "{pane}");
            assert_eq!(app.sky_screen.pane, None, "it is asked for once");
        }
        app.sky_screen.window_ask = Some(true);
        frames(h, app, 4);
        assert!(app.sky_screen.window && h.scene.find("win:###skybox-open-window").is_ok(), "it is open");
        app.sky_screen.window_ask = Some(false);
        frames(h, app, 3);
        assert!(!app.sky_screen.window && h.scene.find("win:###skybox-open-window").is_err(), "it is closed");
    });
}

#[test]
fn clouds_a_level_does_not_have_are_let_go_of() {
    page("sky-clouds", Some(SKY_WITH_MOON), |h, app| {
        app.sky_pick(vec![Item::Volume]);
        frames(h, app, 3);
        assert!(!app.sky_picked().has(&Item::Volume));
        assert!(app.clouds_held().is_none());
    });
}
