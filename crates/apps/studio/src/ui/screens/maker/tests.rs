//! The Make page as a person works it, over the invented textured map: its
//! floor is a picture 4 by 4 pixels, and the pictures come from the fake
//! source.

use std::sync::Arc;
use std::time::Duration;

use scenario_edit::fixture;

use super::*;
use crate::app::commands::catalogue::{self, CATALOGUE, Menu};
use crate::app::graph::tests::Temp;
use crate::app::tag_tests;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::imagegen::fake::FakeSource;
use crate::script::{Button as Press, Step};

const FLOOR: &str = r"levels\test\bitmaps\floor";
const MAKE: &str = "tools-maker>##maker-three";
const KEEP: &str = "pane-maker-about>##maker-keep";

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Press::Left)).unwrap_or_else(|e| panic!("{part}: {e}"));
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

fn has(h: &Headless, part: &str) -> bool {
    h.scene.find(part).is_ok()
}

// The same choice collapses to a menu when the other tools need the room.
fn from_code(h: &mut Headless, app: &mut App, current: &str, index: usize) {
    let segment = format!("tools-maker>{current}###maker-view-{index}");
    if !has(h, &segment) {
        press(h, app, &format!("tools-maker>Start: {current}###maker-view"));
    }
    press(h, app, "###maker-view-4");
    assert_eq!(app.maker.ui.route, Route::Code);
}

/// `test` with the page in front, over the map or over nothing.
fn page(name: &str, open: bool, test: impl FnOnce(&mut Headless, &mut App, &Temp)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new(name);
    let mut app = if open {
        std::fs::create_dir_all(t.path("map")).unwrap();
        let map = fixture::fixture_with_textured_bsp();
        tag_tests::app_with_registry(&t.path("map"), map, tags::registry::Registry::builtin()).0
    } else {
        let mut app = App::new();
        app.set_data_root(t.path("data"));
        app
    };
    app.imagegen.set_root(t.path("jobs"));
    app.imagegen.set_source(Arc::new(FakeSource::new()));
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    app.open_page("make").unwrap();
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app, &t);
}

#[test]
fn the_page_key_opens_it_and_the_keys_change_the_maker() {
    page("maker-keys", false, |h, app, _| {
        assert!(has_keys(app) && app.maker.ui.open);
        assert_eq!(app.maker.ui.route, Route::File);
        key(h, app, Key::Key1);
        assert!(has(h, "win:pane-maker-about") && has(h, MAKE));
        assert!(!has(h, "##maker-own"), "there is no level to pick from");
        press(h, app, MAKE);
        assert!(app.maker.sets.is_empty(), "it wants a picture");
        key(h, app, Key::Key2);
        assert_eq!(app.maker.ui.view, View::Code);
        assert!(has(h, "pane-maker-about>##maker-script") && !has(h, MAKE));
        key(h, app, Key::Key1);
        assert_eq!(app.maker.ui.view, View::Like);
        from_code(h, app, "Like another", 3);
        app.make_picture_open(None, false).unwrap();
        frames(h, app, 3);
        assert!(with_references(app) && !has(h, MAKE));
        assert!(!has(h, "###maker-view-0") && !has(h, "###maker-view-mode-0"));
        let (_, menu) = h.scene.find("tools-maker>Start: From words###maker-view").unwrap();
        let ([_, _, right, _], _) = h.scene.find("win:###screen-maker").unwrap();
        assert!(right - menu[0] <= size::FORM_LABEL_W);
        from_code(h, app, "From words", 2);
        key(h, app, Key::Key1);
        assert!(with_references(app) && !has(h, MAKE));
        key(h, app, Key::Key3);
        assert_eq!(app.maker.ui.route, Route::File);
    });
}

#[test]
fn three_are_made_like_one_and_the_picked_one_is_kept_with_the_keys() {
    page("maker-like", true, |h, app, _| {
        app.maker.ui.like = Some((FLOOR.into(), 0));
        key(h, app, Key::Key1);
        frames(h, app, 3);
        assert!(has(h, "##maker-own"));
        press(h, app, KEEP);
        assert!(app.maker.sets.is_empty(), "there is nothing to keep");

        press(h, app, MAKE);
        assert!(app.maker.ui.said.is_none(), "{:?}", app.maker.ui.said);
        let jobs = app.maker.sets.last().unwrap().jobs.clone();
        assert_eq!(jobs.len(), 3);
        for id in jobs {
            assert!(app.imagegen.wait(id, Duration::from_secs(20)));
        }
        frames(h, app, 4);
        let set = app.maker.sets.last().unwrap();
        assert!(set.sheet.is_some(), "they are put beside the game's own as they come: {:?}", set.sheet_error);

        // The second is picked with the keys, and goes in a package that is
        // made for it, under the name that is offered.
        key(h, app, Key::RightArrow);
        key(h, app, Key::K);
        assert!(app.maker.ui.said.is_none(), "{:?}", app.maker.ui.said);
        let kept = app.maker.sets.last().unwrap().kept.as_ref().expect("it is kept");
        assert_eq!(kept["tag"], format!(r"halo2\user\unsorted-00000001\{FLOOR}_like"));
    });
}

#[test]
fn a_script_runs_only_with_a_name_and_a_place() {
    page("maker-code", false, |h, app, t| {
        key(h, app, Key::Key2);
        press(h, app, "tools-maker>##maker-run");
        assert!(app.maker.runs.is_empty() && app.maker.ui.said.is_none(), "it is off without a name");
        press(h, app, "pane-maker-about>##maker-name");
        h.step(app, &Step::Type("badge".into())).unwrap();
        frames(h, app, 2);
        press(h, app, "tools-maker>##maker-run");
        assert!(app.maker.runs.is_empty() && app.maker.ui.said.is_none(), "and without a script");
        press(h, app, "pane-maker-about>##maker-script");
        h.step(app, &Step::Type(t.path("none.go").display().to_string())).unwrap();
        frames(h, app, 2);
        press(h, app, "tools-maker>##maker-run");
        assert!(app.maker.runs.is_empty());
        if cfg!(target_os = "macos") {
            assert!(matches!(app.maker.ui.said, Some(Err(_))), "there is no such script");
        }
    });
}

#[test]
fn the_librarys_new_lists_every_kind_there_is_to_make() {
    page("maker-new", true, |h, app, _| {
        app.frame.tags_home.objects = false;
        app.show_library(None);
        frames(h, app, 4);
        h.step(app, &Step::Click("##library-filter".into(), Press::Left)).unwrap();
        frames(h, app, 2);
        h.step(app, &Step::Click("##library-new".into(), Press::Right)).unwrap();
        frames(h, app, 3);
        let kinds = CATALOGUE.iter().filter(|d| d.menu == Menu::File && d.group == "New");
        let missing: Vec<&str> = kinds.map(|d| d.id).filter(|id| !has(h, &format!("###menu-{id}"))).collect();
        assert!(missing.is_empty(), "{missing:?}");
        app.open_page("home").unwrap();
        let from_code = catalogue::action(app, catalogue::get("new-code")).unwrap();
        app.dispatch(from_code);
        assert!(has_keys(app));
        assert_eq!(app.maker.ui.view, View::Code);
    });
}

#[test]
fn dropping_a_file_waits_for_keep_and_opens_the_saved_picture() {
    page("maker-stage", false, |h, app, t| {
        let (_, choose) = h.scene.find("##make-staged-choose").unwrap();
        let ([left, top, right, bottom], _) = h.scene.find("win:###screen-maker").unwrap();
        assert!((choose[0] - (left + right) * 0.5).abs() < size::ROW);
        assert!(choose[1] > top + size::TOOLBAR && choose[1] < bottom);
        assert!(!has(h, "##make-staged-zoom") && !has(h, "##staged-keep"));
        assert!(!has(h, "##maker-shelf-package"));
        let path = t.path("Relay Paint.png");
        std::fs::write(&path, bitmap_edit::encode_png(4, 4, &[55, 100, 240, 160].repeat(16)).unwrap()).unwrap();
        app.take_file(path);
        frames(h, app, 4);
        assert!(has(h, "##make-staged-channel-1"));
        let (_, fit) = h.scene.find("##make-staged-fit").unwrap();
        assert!((fit[0] - right).abs() < size::TOOLBAR);
        let (_, details) = h.scene.find("###staged-details").unwrap();
        let (_, source) = h.scene.find("###staged-source").unwrap();
        let (_, checks) = h.scene.find("###staged-checks").unwrap();
        assert!(details[1] < source[1] && source[1] < checks[1]);
        assert!(has(h, "pane-maker-about>##staged-keep"));
        assert_eq!(app.staged_target().unwrap(), r"textures\relay_paint");
        assert!(!t.path("data/packages/scratch").exists());
        key(h, app, Key::Key2);
        key(h, app, Key::Key3);
        assert!(app.new_asset.staged.is_some());
        key(h, app, Key::K);
        assert!(app.new_asset.staged.is_none());
        let doc = app.visible_doc().unwrap();
        let own = app.own_picture(doc).unwrap();
        assert_eq!(own.tag, r"bitm:halo2\user\unsorted-00000001\textures\relay_paint");
        assert!(t.path("data/packages/scratch").join(own.source).is_file());
        assert_eq!(app.doc_title(doc), "relay_paint");
        assert!(!has(h, "pane-maker-about>##staged-keep"));
    });
}
