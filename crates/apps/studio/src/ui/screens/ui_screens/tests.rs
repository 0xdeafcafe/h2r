//! UI screens as a person works it: the pictures, the list and the pane,
//! and what a press on each does.

use super::*;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

/// One of ours with more states than one, alone in no folder.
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

fn pictures(h: &Headless) -> usize {
    h.scene.items.iter().filter(|i| i.label.contains("###ui-screen-") && i.window.contains("screen-ui-screens")).count()
}

/// Narrows the page to [`OURS`].
fn find(h: &mut Headless, app: &mut App, words: &str) {
    press(h, app, "tools-ui-screens>##ui-find", Button::Left);
    h.step(app, &Step::Type(words.into())).unwrap();
    frames(h, app, 3);
}

fn picked(app: &App) -> Option<(&str, &str)> {
    match app.ui_screens.pick.as_ref()? {
        Pick::Native { screen, state } => Some((screen, state)),
        Pick::Retail { .. } => None,
    }
}

#[test]
fn the_page_has_its_tools_its_pictures_and_its_panes() {
    page(|h, app| {
        for part in [
            "tools-ui-screens>##ui-new",
            "tools-ui-screens>##ui-states",
            "tools-ui-screens>##ui-find",
            "pane-ui-screens-list>###ui-in-ours",
            "win:pane-ui-screens-about",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(pictures(h) > 3, "{} pictures", pictures(h));
        assert!(h.scene.find("###ui-about-open").is_err(), "nothing is picked yet");
        assert_eq!(app.doc_title(Doc::Ui), "UI screens");
    });
}

#[test]
fn a_press_shows_a_screen_at_the_right_and_a_double_press_opens_it() {
    page(|h, app| {
        find(h, app, OURS);
        assert_eq!(pictures(h), 1);
        let picture = format!("screen-ui-screens>###ui-screen-{OURS}");
        let label = h.scene.items.iter().find(|i| i.label.contains(&format!("###ui-screen-{OURS}"))).unwrap().label.clone();
        let picture = label.split_once("###").map_or(picture, |(_, id)| format!("screen-ui-screens>###{id}"));
        press(h, app, &picture, Button::Left);
        assert_eq!(picked(app).unwrap().0, OURS);
        assert!(h.scene.find("win:screen-ui-screens").is_ok(), "one press only picks it");
        assert!(h.scene.find("pane-ui-screens-about>###ui-about-open").is_ok());

        press(h, app, "pane-ui-screens-about>###ui-state-1", Button::Left);
        let state = picked(app).unwrap().1.to_owned();
        assert_eq!(app.ui_screens.states().0[1].as_deref(), Some(state.as_str()));

        press(h, app, &picture, Button::Double);
        assert!(app.flat_front().is_some(), "it is open");
        assert!(h.scene.find("win:screen-ui-screens").is_err());
        assert_eq!(picked(app).unwrap(), (OURS, state.as_str()), "in the state it was picked in");
        assert_eq!(app.doc_title(Doc::Ui), format!("{OURS} / {state}"));

        app.dispatch(Action::UiBrowse(Some(Browse::root(Root::Ours))));
        frames(h, app, 3);
        assert!(h.scene.find("win:screen-ui-screens").is_ok(), "back among all of them");
    });
}

#[test]
fn a_folder_shows_what_is_in_it_and_a_pick_there_stays_in_it() {
    page(|h, app| {
        let all = pictures(h);
        let folder = crate::app::ui_screens::browse::ours_tree().tree.folders.iter().find(|f| f.count() < 12).unwrap();
        press(h, app, &format!("pane-ui-screens-list>###ui-in-ours/{}", folder.id), Button::Left);
        assert_eq!(app.ui_screens.gallery.at.as_ref().unwrap().folder, folder.id);
        let inside = pictures(h);
        assert!(inside > 0 && inside < all);
        let first = folder.all_items()[0].name.clone();
        app.dispatch(Action::UiPick(Pick::Native { screen: first.clone(), state: crate::app::ui_screens::browse::ours_tree().states[&first][0].clone() }));
        frames(h, app, 3);
        assert_eq!(pictures(h), inside, "the folder it is in is still shown");
        assert!(h.scene.find(&format!("pane-ui-screens-list>###ui-pick-{first}")).is_ok(), "and its folder is open in the list");
    });
}

#[test]
fn a_search_with_nothing_offers_the_way_back() {
    page(|h, app| {
        let all = pictures(h);
        find(h, app, "no such screen");
        assert_eq!(pictures(h), 0);
        press(h, app, "screen-ui-screens>###ui-no-match", Button::Left);
        assert_eq!(pictures(h), all);
    });
}

#[test]
fn the_games_screens_ask_for_the_disc_once() {
    page(|h, app| {
        app.dispatch(Action::UiBrowse(Some(Browse::root(Root::Retail))));
        frames(h, app, 3);
        assert_eq!(pictures(h), 0);
        press(h, app, "screen-ui-screens>###ui-no-disc", Button::Left);
        assert!(pictures(h) > 0, "its button shows ours");
    });
}

#[test]
fn it_plays_and_another_pick_stands_still() {
    page(|h, app| {
        let screens = crate::app::UiScreens::tree();
        let pick = |app: &mut App, n: usize| app.dispatch(Action::UiPick(Pick::Native { screen: screens[n].0.into(), state: screens[n].1[0].clone() }));
        pick(app, 0);
        frames(h, app, 3);
        let rest = app.ui_screens.shot().unwrap().rev;
        press(h, app, "pane-ui-screens-about>##ui-round", Button::Left);
        // Why the window goes on drawing, once the list has its pictures.
        let moves = |h: &mut Headless, app: &mut App| {
            for _ in 0..600 {
                if h.studio.busy() != Some("ui-screens") {
                    break;
                }
                frames(h, app, 1);
            }
            h.studio.busy()
        };
        assert_ne!(moves(h, app), Some("ui-screen"), "nothing moves until it is played");
        press(h, app, "pane-ui-screens-about>##ui-play", Button::Left);
        assert_eq!(moves(h, app), Some("ui-screen"), "it moves");
        assert_eq!(app.ui_screens.shot().unwrap().rev, rest, "the picture at rest is left alone");
        pick(app, 1);
        frames(h, app, 3);
        assert!(!matches!(moves(h, app), Some("ui-screen" | "ui-screens")), "the next one waits to be played");
    });
}

#[test]
fn a_changed_screen_is_said_at_the_foot_and_a_press_goes_to_it() {
    page(|h, app| {
        let screens = crate::app::UiScreens::tree();
        let pick = |app: &mut App, name: &str| {
            let state = screens.iter().find(|(n, _)| *n == name).unwrap().1[0].clone();
            app.dispatch(Action::UiPick(Pick::Native { screen: name.into(), state }));
        };
        pick(app, "kit.example");
        app.dispatch(Action::UiEdit(crate::app::ui_screens::edit::EditAction::SetText { id: "title".into(), text: "Example One".into() }));
        pick(app, "account");
        frames(h, app, 3);
        press(h, app, "##status-row>###changed", Button::Left);
        assert_eq!(picked(app).unwrap().0, "kit.example");
    });
}
