//! The Package screen as a person works it: what stands in it, and what a
//! press and a typed word do.

use super::*;
use crate::app::package_share::tests::{EDIT_ITEM, package};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str, button: Button) {
    h.step(app, &Step::Click(part.to_owned(), button)).unwrap();
    frames(h, app, 3);
}

/// `test` on the page of the package `mine`, which holds one tag's changes.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let data = dir.0.join("data");
    package(&data, "", EDIT_ITEM);
    let mut app = App::new();
    app.set_data_root(data);
    app.dispatch(Action::OpenAsset { asset: "package:mine".into(), map: None });
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

#[test]
fn the_page_has_its_tools_its_cards_and_its_panes() {
    page("package-parts", |h, app| {
        for part in [
            "win:screen-package",
            "win:pane-package-about",
            "tools-package>##package-share-open",
            "tools-package>##package-send",
            "screen-package>###package-item-0",
            "pane-package-about>##package-name",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(has_keys(app));
        press(h, app, "tools-package>##package-share-open", Button::Left);
        assert!(h.scene.find("pane-package-sharing>###package-share").is_ok(), "Share shows what goes, and sends nothing");
        assert!(!app.live_account.busy());
    });
}

#[test]
fn newer_words_have_a_button_that_sends_them_and_is_gone_after() {
    const UPDATE: &str = "pane-package-sharing>###package-update";
    const SHARE: &str = "pane-package-sharing>###package-share";
    /// Frames until the pane has `part`: Live answers on a thread.
    fn wait(h: &mut Headless, app: &mut App, part: &str) {
        for _ in 0..2000 {
            frames(h, app, 1);
            if h.scene.find(part).is_ok() && !app.live_account.busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("no {part}");
    }
    page("package-words", |h, app| {
        app.live_account = crate::app::live_account::tests::admin();
        app.share_now("mine").unwrap();
        press(h, app, "tools-package>##package-share-open", Button::Left);
        wait(h, app, SHARE);
        assert!(h.scene.find(UPDATE).is_err(), "nothing is newer");

        app.dispatch(Action::PackageCommand {
            method: m::PACKAGE_SET,
            params: json!({"id": "mine", "path": "description", "value": "Better"}),
        });
        wait(h, app, UPDATE);
        assert!(h.scene.find(SHARE).is_err(), "one button does one thing");
        press(h, app, UPDATE, Button::Left);
        wait(h, app, SHARE);
        assert!(h.scene.find(UPDATE).is_err(), "Live has them");
        let (_, how) = app.live_account.shared.clone().expect("told");
        assert_eq!(how.unwrap().words, [crate::app::package_share::Part::Description]);
    });
}

#[test]
fn a_new_name_typed_in_its_field_is_the_packages() {
    page("package-name", |h, app| {
        h.step(app, &Step::Click("pane-package-about>##package-name".into(), Button::Double)).unwrap();
        h.step(app, &Step::Type("Harbour".into())).unwrap();
        frames(h, app, 2);
        assert_eq!(app.package_document.name(), Some("Mine"), "not while it is being typed");
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        frames(h, app, 3);
        assert_eq!(app.package_document.name(), Some("Harbour"));
        assert_eq!(app.package_document.receipt.as_deref(), Some("Renamed Mine to Harbour. Package ID stays mine."));
    });
}

#[test]
fn an_item_is_taken_out_from_its_menu() {
    page("package-out", |h, app| {
        press(h, app, "screen-package>###package-item-0", Button::Right);
        press(h, app, "###menu-package-item-out", Button::Left);
        let left = app.package_document.read.as_ref().unwrap()["items"].as_array().unwrap().len();
        assert_eq!(left, 0, "{:?}", app.package_document.result);
        assert!(app.data_root().join("packages/mine/edits/kit.yaml").is_file(), "its file stays");
    });
}

/// Beside a document that is not the package's own page: a press on an item
/// or on the package opens it, and a search leaves what has its words.
#[test]
fn the_package_saves_go_to_stands_beside_a_document() {
    page("package-beside", |h, app| {
        app.dispatch(Action::PackageCommand { method: m::PACKAGE_TARGET, params: json!({"id": "mine"}) });
        frames(h, app, 2);
        h.studio.shell.pick("package");
        frames(h, app, 3);
        assert!(!h.scene.windows.iter().any(|w| w.name.contains("pane-package-package")), "its own page has no second one");

        app.open_page("strings").unwrap();
        frames(h, app, 3);
        h.studio.shell.pick("package");
        frames(h, app, 3);
        assert!(h.scene.find("###package-beside").is_ok(), "the package by its name");
        assert!(h.scene.find("###package-beside-item-0").is_ok());
        press(h, app, "###package-beside-Tags", Button::Left);
        assert!(h.scene.find("###package-beside-item-0").is_err(), "its group is folded");
        press(h, app, "###package-beside-Tags", Button::Left);
        assert!(h.scene.find("###package-beside-item-0").is_ok());
        press(h, app, "###package-beside", Button::Left);
        assert_eq!(app.front_page(), Page::Doc(Doc::Package));
    });
}
