//! Exercise the real strip, options, icon list, canvas and inspector.

use super::super::tests::{frames, page, press};
use crate::app::menus::kit::{Ask, IconTo, Tab};
use crate::app::menus::{MenusAction, View};
use crate::app::pieces::Front;
use crate::app::screen_kit::ui_kit::views::{OptionValue, Options};
use crate::app::{Action, App};
use crate::headless::Headless;
use crate::script::{Button, Step};
use dear_imgui_rs::Key;

fn open(h: &mut Headless, app: &mut App, screen: &str) {
    app.dispatch(Action::Menus(MenusAction::Pick(Front::Ours(screen.into()))));
    app.dispatch(Action::Menus(MenusAction::View(View::Design)));
    app.menus.kit = Some(Ask { tab: Tab::Icons, name: Some("crown".into()) });
    frames(h, app, 12);
}

#[test]
fn the_strip_tries_options_before_replacing_the_layout() {
    page(|h, app| {
        open(h, app, "layout.list");
        let doc = |app: &mut App| app.ui_screens.edit.ours.doc("layout.list").unwrap().clone();
        let was = doc(app);
        assert!(h.scene.find("##menus-kit-icon-crown").is_ok());
        press(h, app, "###menus-strip-list", Button::Left);
        press(h, app, "###kit-try-place", Button::Left);
        press(h, app, "###menu-kit-try-place-1", Button::Left);
        let options: Options = [("place".into(), OptionValue::Choice("left".into()))].into_iter().collect();
        assert_eq!(doc(app), was, "the preview has no side effects");
        assert!(app.ui_screens.sample("list", &options).is_some());
        // Returning through the strip keeps the same trial.
        press(h, app, "##menus-kit-2", Button::Left);
        press(h, app, "###menus-strip-list", Button::Left);
        assert!(h.scene.find("Left column###kit-try-place").is_ok());
        press(h, app, "###menus-kit-use-view", Button::Left);
        assert_eq!(doc(app).options, options);
        assert!(h.scene.find("Left column###kit-open-place").is_ok());
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(doc(app), was);
    });
}

fn carry(h: &mut Headless, app: &mut App) {
    h.step(app, &Step::Move("##menus-kit-icon-crown".into())).unwrap();
    h.step(app, &Step::Down).unwrap();
    h.step(app, &Step::Move("##hud".into())).unwrap();
}

#[test]
fn a_header_drop_previews_cancels_and_commits_once() {
    page(|h, app| {
        open(h, app, "clankers");
        let doc = |app: &mut App| app.ui_screens.edit.ours.doc("clankers").unwrap().clone();
        let was = doc(app);
        assert!(app.menus.header_trial.as_ref().is_some_and(|(_, _, name)| name == "crown"));
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        frames(h, app, 3);
        assert!(app.menus.header_trial.is_none());
        assert_eq!(doc(app), was);
        carry(h, app);
        let trial = app.menus.icon_preview.as_ref().unwrap().target.as_ref().unwrap();
        assert_eq!(trial.to, IconTo::Header);
        assert!(trial.replaces.is_some());
        for field in ["ink", "size", "source", "destination", "outgoing"] {
            assert!(h.scene.find(&format!("###menus-kit-icon-{field}-name")).is_ok(), "{field}");
        }
        assert_eq!(doc(app), was);
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        h.step(app, &Step::Up).unwrap();
        assert_eq!(doc(app), was);
        assert!(app.menus.icon_preview.is_none());
        carry(h, app);
        h.step(app, &Step::Up).unwrap();
        assert_eq!(doc(app).settings.unwrap().icon.as_deref(), Some("crown"));
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(doc(app), was);
    });
}

#[test]
fn dropping_on_a_page_without_a_view_leaves_it_alone() {
    page(|h, app| {
        open(h, app, "kit.example");
        let doc = |app: &mut App| app.ui_screens.edit.ours.doc("kit.example").unwrap().clone();
        let was = doc(app);
        carry(h, app);
        assert!(app.menus.icon_preview.as_ref().unwrap().target.is_err());
        assert!(h.scene.find("###menus-kit-icon-destination-name").is_err());
        h.step(app, &Step::Up).unwrap();
        assert_eq!(doc(app), was);
    });
}

#[test]
fn going_between_views_parts_and_icons_moves_nothing_over_the_list() {
    use crate::ui::screens::steady::{Sides, hold};
    page(|h, app| {
        open(h, app, "layout.list");
        hold(h, app, &Sides {
            window: "pane-menus-design-kit", switch: "menus-kit", count: 3,
            shared: &["##menus-kit-icon-settings"], last: Some("##menus-kit-icon-settings"),
        });
    });
}
