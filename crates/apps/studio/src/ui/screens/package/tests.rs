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
            "tools-package>###package-share-open",
            "tools-package>###package-send",
            "screen-package>###package-item-0",
            "pane-package-about>##package-name",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(has_keys(app));
        press(h, app, "tools-package>###package-share-open", Button::Left);
        assert!(h.scene.find("pane-package-sharing>###package-share").is_ok(), "Share shows what goes, and sends nothing");
        assert!(!app.live_account.busy());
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
