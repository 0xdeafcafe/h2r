//! The Changes screen as a person works it: what stands in it, and what a
//! press and a key do.

use super::*;
use crate::app::graph::tests::Temp;
use crate::app::patch_store::SCRATCH;
use crate::headless::package_shots::changes_app;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: K) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

fn patch(id: &str) -> RowKey {
    RowKey::Patch(id.into())
}

/// `test` on Unsorted, which holds two changes of a tag and a script. Saves
/// go to `br`, which loads beside it. Its changes are a list here: the cards
/// are tested on a package's own page.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let t = Temp::new(name);
    let mut app = changes_app(&t);
    app.open_page("packages").unwrap();
    app.changes_show(SCRATCH).unwrap();
    app.changes_page.list = true;
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

fn there(h: &Headless, parts: &[&str]) {
    for part in parts {
        assert!(h.scene.find(part).is_ok(), "{part}");
    }
}

#[test]
fn the_page_has_its_packages_its_changes_and_its_tools() {
    page("changes-parts", |h, app| {
        there(
            h,
            &[
                "win:screen-changes",
                "win:pane-changes-packages",
                "win:pane-changes-properties",
                "tools-changes>##changes-find",
                "tools-changes>##changes-view-2",
                "changes-packs>##changes-pack-br",
                "changes-table>##changes-row-p-0001-0",
                "changes-table>##changes-row-item:rules/slayer_pro.rules",
            ],
        );
        assert_eq!(context(app), Some(Context::Changes));
        assert!(app.changes_page.picked().is_empty());
        there(h, &["pane-changes-properties>##changes-pack-band"]);
        press(h, app, "tools-changes>##changes-list");
        there(h, &["win:changes-cards", "win:pane-changes-compare"]);
        assert!(h.scene.find("tools-changes>##changes-view-3").is_err(), "what it is made of is on its own page");
    });
}

#[test]
fn a_press_and_the_arrows_pick_and_a_switch_turns_the_change_off() {
    page("changes-pick-page", |h, app| {
        press(h, app, "changes-table>##changes-row-p-0001-0");
        assert_eq!(app.changes_page.lead(), Some(&patch("p-0001")));
        key(h, app, K::DownArrow);
        assert_eq!(app.changes_page.lead(), Some(&patch("p-0002")));
        key(h, app, K::O);
        assert!(!app.patches_read(SCRATCH).unwrap()[1].on, "it is off");
        key(h, app, K::O);
        assert!(app.patches_read(SCRATCH).unwrap()[1].on);
        key(h, app, K::Escape);
        assert!(app.changes_page.picked().is_empty());
        key(h, app, K::Key3);
        assert_eq!(app.changes_page.view, View::Levels);
    });
}

#[test]
fn changes_move_to_the_package_picked() {
    page("changes-move-page", |h, app| {
        press(h, app, "changes-table>##changes-row-p-0002-0");
        key(h, app, K::M);
        press(h, app, "##changes-move-to-lockout-night");
        press(h, app, "##changes-move-ok");
        assert_eq!(app.patches_read(SCRATCH).unwrap().len(), 1);
        assert_eq!(app.patches_read("lockout-night").unwrap().len(), 1);
    });
}

#[test]
fn a_change_taken_out_is_put_back_from_the_history() {
    page("changes-out-page", |h, app| {
        press(h, app, "changes-table>##changes-row-p-0002-0");
        press(h, app, "tools-changes>##changes-take-out");
        assert_eq!(app.patches_read(SCRATCH).unwrap().len(), 1);
        press(h, app, "tools-changes>##changes-view-1");
        there(h, &["win:pane-changes-did", "changes-rows>##changes-did-0"]);
        press(h, app, "tools-changes>##changes-undo-it");
        assert_eq!(app.patches_read(SCRATCH).unwrap().len(), 2, "the newest save is the one that is open");
        assert!(app.changes_entry().is_some_and(|e| e.change.reverts.is_some()), "the change that undid it is open");
    });
}

#[test]
fn a_package_is_shown_switched_off_and_ordered() {
    page("changes-packs-page", |h, app| {
        press(h, app, "changes-packs>##changes-pack-br");
        assert_eq!(app.changes_package(), "br");
        let yours = |app: &App| Pack::all(app).iter().filter(|p| p.local).map(|p| p.id.clone()).collect::<Vec<_>>();
        let was = yours(app);
        // Away from the end it is at, and back.
        let mut tools = ["pane-changes-packages>##changes-later", "pane-changes-packages>##changes-earlier"];
        if was.last().is_some_and(|id| id == "br") {
            tools.reverse();
        }
        press(h, app, tools[0]);
        assert_ne!(yours(app), was);
        press(h, app, tools[1]);
        assert_eq!(yours(app), was, "there and back");
        press(h, app, "pane-changes-properties>##changes-pack-switch");
        assert!(app.package_set().listed.iter().any(|l| l.id == "br" && !l.on));
    });
}

#[test]
fn a_level_that_skips_a_change_says_why() {
    page("changes-levels-page", |h, app| {
        press(h, app, "tools-changes>##changes-view-2");
        app.changes_page.find = "05a".into();
        frames(h, app, 3);
        press(h, app, "changes-levels>##changes-level-05a-0");
        assert_eq!(app.changes_page.lead(), Some(&patch("p-0001")));
        there(h, &["pane-changes-properties>##changes-skips"]);
        app.changes_page.find = "no such thing".into();
        frames(h, app, 3);
        press(h, app, "##changes-everything");
        assert!(app.changes_page.find.is_empty());
    });
}
