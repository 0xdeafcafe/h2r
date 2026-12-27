//! The page as a person works it: the list, the pictures, the bar everything
//! is drawn by and the three views, and what a press on each does.

use super::*;
use crate::app::menus::Size;
use crate::app::menus::moments::Moment;
use crate::app::screen_kit::ui_kit::input::Input;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use dear_imgui_rs::Key;

/// One of ours with more states than one.
const OURS: &str = "signin-code";

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str, button: Button) {
    h.step(app, &Step::Click(part.to_owned(), button)).unwrap_or_else(|e| panic!("{part}: {e}"));
    frames(h, app, 3);
}

/// `test` on the page, with no disc.
fn page(test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(None);
    app.open_page("ui").unwrap();
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

fn find(h: &mut Headless, app: &mut App, words: &str) {
    press(h, app, "pane-menus-screens>##menus-find", Button::Left);
    h.step(app, &Step::Type(words.into())).unwrap();
    frames(h, app, 3);
}

fn picked(app: &App) -> Option<(&str, &str)> {
    match app.ui_screens.pick.as_ref()? {
        Pick::Native { screen, state } => Some((screen, state)),
        Pick::Retail { .. } => None,
    }
}

fn pick(app: &mut App, name: &str) {
    app.dispatch(Action::Menus(MenusAction::Pick(Front::Ours(name.to_owned()))));
}

#[test]
fn the_page_has_one_large_and_everything_round_it() {
    page(|h, app| {
        assert!(app.menus_picked().is_some(), "the first one a player meets");
        for part in [
            "tools-menus>##menus-view-0",
            "tools-menus>##ui-new",
            "screen-menus>##menus-size",
            "screen-menus>##menus-language",
            "screen-menus>##menus-ids-1",
            "pane-menus-screens>###menus-place-main-menu",
            "pane-menus-screens>###menus-place-hud",
            "win:pane-menus-properties",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.items.iter().any(|i| i.label.contains("###menus-plate-")), "the others of its place");
        assert_eq!(app.doc_title(Doc::Ui), "Menus and HUD");
    });
}

#[test]
fn a_press_shows_a_screen_large_and_a_double_press_opens_it() {
    page(|h, app| {
        find(h, app, OURS);
        let row = format!("pane-menus-screens>###menus-pick-{OURS}");
        press(h, app, &row, Button::Left);
        assert_eq!(picked(app).unwrap().0, OURS);
        assert_eq!(app.menus_view(), View::Screens, "one press only picks it");

        press(h, app, "pane-menus-properties>###ui-state-1", Button::Left);
        let state = picked(app).unwrap().1.to_owned();
        assert_eq!(app.ui_screens.states().0[1].as_deref(), Some(state.as_str()));

        press(h, app, &row, Button::Double);
        assert_eq!(app.menus_open(), Some(Front::Ours(OURS.into())), "it is open");
        assert_eq!(picked(app).unwrap(), (OURS, state.as_str()), "in the state it was picked in");

        press(h, app, "tools-menus>##menus-view-1", Button::Left);
        assert_eq!(app.menus_view(), View::Screens);
        assert_eq!(app.menus_picked(), Some(Front::Ours(OURS.into())), "it is still the one picked");
    });
}

#[test]
fn a_search_with_nothing_offers_the_way_back() {
    page(|h, app| {
        find(h, app, "no such screen");
        // The HUDs are read once their place is open, so it stands.
        press(h, app, "pane-menus-screens>##menus-find", Button::Left);
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        frames(h, app, 3);
        assert!(h.scene.items.iter().any(|i| i.label.contains("###menus-pick-")), "every screen is listed again");
    });
}

#[test]
fn the_size_and_the_words_are_kept_from_one_screen_to_the_next() {
    page(|h, app| {
        press(h, app, "screen-menus>##menus-size", Button::Left);
        press(h, app, "###menus-size-21:9", Button::Left);
        assert_eq!(app.menus.size, Size::Wide);
        press(h, app, "screen-menus>##menus-ids-1", Button::Left);
        assert!(app.menus.ids);
        pick(app, OURS);
        frames(h, app, 3);
        assert_eq!((app.menus.size, app.menus.ids), (Size::Wide, true));
        app.dispatch(Action::Menus(MenusAction::View(View::Design)));
        frames(h, app, 3);
        assert!(h.scene.find("screen-menus>##menus-size").is_ok(), "the same bar is over it");
        assert_eq!(app.menus.size, Size::Wide);
    });
}

#[test]
fn the_page_of_the_huds_says_so_where_there_are_none() {
    page(|h, app| {
        app.open_page("hud").unwrap();
        frames(h, app, 4);
        assert_eq!(app.menus_view(), View::Screens);
        assert!(h.scene.find("win:screen-menus").is_ok());
        assert!(app.menus_open().is_none(), "nothing empty is open");
    });
}

#[test]
fn it_plays_and_another_pick_stands_still() {
    page(|h, app| {
        pick(app, "account");
        frames(h, app, 3);
        let rest = app.ui_screens.shot().unwrap().rev;
        press(h, app, "pane-menus-timeline>##ui-round", Button::Left);
        // Why the window goes on drawing, once the small pictures are there.
        let moves = |h: &mut Headless, app: &mut App| {
            for _ in 0..600 {
                if h.studio.busy() != Some("menus") {
                    break;
                }
                frames(h, app, 1);
            }
            h.studio.busy()
        };
        assert_ne!(moves(h, app), Some("menus-moment"), "nothing moves until it is played");
        press(h, app, "pane-menus-timeline>##ui-play", Button::Left);
        assert_eq!(moves(h, app), Some("menus-moment"), "it moves");
        assert!(app.menus.play.on && app.menus.play.shows);
        assert_eq!(app.ui_screens.shot().unwrap().rev, rest, "the picture at rest is left alone");
        pick(app, OURS);
        frames(h, app, 3);
        assert!(!matches!(moves(h, app), Some("menus-moment" | "menus")), "the next one waits to be played");
    });
}

#[test]
fn another_moment_is_picked_and_rest_is_one_press_away() {
    page(|h, app| {
        pick(app, "account");
        frames(h, app, 3);
        app.menus.play.pick(Moment::Close);
        app.menus.play.hold(0.1);
        frames(h, app, 2);
        assert!(h.studio.busy() != Some("menus-moment"), "it is held");
        press(h, app, "pane-menus-timeline>##ui-rest", Button::Left);
        assert!(!app.menus.play.shows);
        let motion = app.menus_motion(&Front::Ours("account".into())).unwrap();
        assert!(motion.fixed.is_some() && motion.length > 0.0, "the kit's code has its times");
        assert!(motion.lines.iter().any(|l| l.id == "pane"), "{:?}", motion.lines);
    });
}

#[test]
fn the_menus_are_gone_through_with_the_keys() {
    page(|h, app| {
        pick(app, "account");
        frames(h, app, 3);
        press(h, app, "screen-menus>##menus-walk", Button::Left);
        assert!(app.menus.walk.on);
        app.dispatch(Action::Menus(MenusAction::Take(Front::Ours(OURS.into()))));
        frames(h, app, 120);
        assert_eq!(app.menus_picked(), Some(Front::Ours(OURS.into())), "the first one closes, and the next is there");
        app.dispatch(Action::Menus(MenusAction::Press(Input::B)));
        frames(h, app, 120);
        assert_eq!(app.menus_picked(), Some(Front::Ours("account".into())), "and back");
        press(h, app, "screen-menus>##menus-walk-end", Button::Left);
        assert!(!app.menus.walk.on);
    });
}

#[test]
fn a_changed_screen_is_said_at_the_foot_and_a_press_goes_to_it() {
    page(|h, app| {
        pick(app, "kit.example");
        app.dispatch(Action::UiEdit(crate::app::ui_screens::edit::EditAction::SetText { id: "title".into(), text: "Example One".into() }));
        pick(app, "account");
        frames(h, app, 3);
        press(h, app, "##status-row>###changed", Button::Left);
        assert_eq!(picked(app).unwrap().0, "kit.example");
    });
}

#[test]
fn a_search_takes_every_word() {
    assert!(fits("Main menu", "menu main") && fits("x", " "));
    assert!(!fits("Main menu", "main lobby"));
}
