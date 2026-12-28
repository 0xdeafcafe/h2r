//! **Find a field** on the tag's page at the three reference windows
//! (docs/apps/studio/tag-fields.md, "Finding a field"): 900x640, where the
//! list takes the form's place, 1280x800 and 1920x1080, where it stands at
//! the form's left. Then the keys alone, nothing found, and the two rows of
//! a field's menu that reach other tags.
use super::*;
use crate::app::{Action, App, Doc};
use crate::script::{Button, Step};
use dear_imgui_rs::Key;

/// The reference windows.
const SIZES: [[f32; 2]; 3] = [[900.0, 640.0], [1280.0, 800.0], [1920.0, 1080.0]];

/// The weapon's page in front on its Tag data tab, as a hop from Here.
fn open_weapon(h: &mut Headless, app: &mut App) {
    let key = ::tags::repo::TagKey::new(map::FourCC(*b"weap"), "objects\\test\\blaster");
    app.frame.chain.restore(None);
    app.frame.chain.hop(crate::app::frame::Link {
        address: crate::app::graph::Address::tag(&key),
        lens: "data".into(),
        selection: None,
        scope: crate::app::frame::Scope::Everywhere,
    });
    h.frames(app, 2).unwrap();
    let weapon = Doc::Tag(crate::app::tag_tests::weap_id());
    if app.front_doc() != Some(weapon) {
        app.dispatch(Action::OpenDoc(weapon));
    }
    h.frames(app, 4).unwrap();
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h2studio-tag-search-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The labels of the rows found, down the list.
fn rows(h: &Headless) -> Vec<String> {
    h.scene.items.iter().filter(|i| i.label.contains("###tag-hit-")).map(|i| i.label.clone()).collect()
}

#[test]
fn a_field_found_is_gone_to_and_the_list_stays_where_there_is_room() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let dir = temp(&size[0].to_string());
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        // `value` names a field both parts hold.
        app.tag_fields.search = "value".into();
        h.frames(&mut app, 4).unwrap();
        let shots = super::frame_shots::out_dir();
        let _ = std::fs::create_dir_all(&shots);
        h.screenshot(&mut app, 2, &shots.join(format!("tag-search-{}x{}.png", size[0], size[1]))).unwrap();
        let first = rows(&h).into_iter().next().unwrap_or_else(|| panic!("{size:?}: the results are drawn"));
        let list = app.tag_views.live.drawn.found.expect("the list's pane");
        let alone = app.tag_views.live.drawn.form.is_none();
        if let Some(form) = app.tag_views.live.drawn.form {
            assert!(list[2] <= form[0], "{size:?}: the list is at the form's left: {list:?} {form:?}");
        }

        h.step(&mut app, &Step::Click(first, Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.tag_fields.search, "value", "{size:?}: the words are kept");
        assert!(app.tag_views.live.find.selected.is_some(), "{size:?}: the pick is selected");
        assert!(app.tag_views.live.drawn.form.is_some(), "{size:?}: the form is there");
        assert_eq!(app.tag_views.live.drawn.found.is_none(), alone, "{size:?}: only a list with no room beside it gives way");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_keys_walk_what_was_found_and_escape_puts_it_away() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = temp("keys");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);
    // `e` is in every field's name.
    h.step(&mut app, &Step::Click("##field-search".into(), Button::Left)).unwrap();
    h.step(&mut app, &Step::Type("e".into())).unwrap();
    h.frames(&mut app, 4).unwrap();
    assert!(rows(&h).len() > 1, "{:?}", rows(&h));

    let on = |app: &App| app.tag_views.live.find.selected.clone();
    h.step(&mut app, &Step::Key(Key::DownArrow, 1)).unwrap();
    let first = on(&app);
    assert!(first.is_some(), "Down from the box takes the first");
    h.step(&mut app, &Step::Key(Key::DownArrow, 1)).unwrap();
    assert_ne!(on(&app), first, "and then the next");
    h.step(&mut app, &Step::Key(Key::UpArrow, 1)).unwrap();
    assert_eq!(on(&app), first);
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(h.studio.tags.panel.cursor_by_keys(), "Return gives the field the keys");
    assert_eq!(app.tag_fields.search, "e", "and the list stays");

    h.step(&mut app, &Step::Click("##field-search".into(), Button::Left)).unwrap();
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(app.tag_fields.search.is_empty() && rows(&h).is_empty(), "Escape puts the list away");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nothing_found_offers_every_tag() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = temp("none");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);
    app.tag_fields.search = "zebra".into();
    h.frames(&mut app, 6).unwrap();
    assert!(rows(&h).is_empty());
    h.scene.find("tag-found-nothing").expect("the way to every tag");
    let shots = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&shots);
    h.screenshot(&mut app, 2, &shots.join("tag-search-nothing.png")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_fields_menu_reaches_other_tags() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = temp("menu");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);

    h.step(&mut app, &Step::Click("###speed-name".into(), Button::Right)).unwrap();
    h.frames(&mut app, 2).unwrap();
    h.step(&mut app, &Step::Click("###menu-copy-to".into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    let ask = h.studio.tags.panel.copy_to.clone().expect("the dialog is up");
    assert_eq!((ask.element.as_str(), ask.names), ("", vec!["speed".to_owned()]));
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(h.studio.tags.panel.copy_to.is_none(), "Escape closes it");

    h.step(&mut app, &Step::Click("###speed-name".into(), Button::Right)).unwrap();
    h.frames(&mut app, 2).unwrap();
    h.step(&mut app, &Step::Click("###menu-find-others".into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.tag_fields.search, "group:weap field:speed");
    h.scene.find("tag-found-close").expect("the list of every tag that sets it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_off_flag_is_a_find_result_and_the_form_shows_only_its_match() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else {
        return;
    };
    let dir = temp("flags");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);

    h.step(&mut app, &Step::Click("##field-search".into(), Button::Left)).unwrap();
    h.step(&mut app, &Step::Type("quiet".into())).unwrap();
    h.frames(&mut app, 3).unwrap();
    let results = rows(&h);
    assert_eq!(results.len(), 1, "{results:?}");
    let hit = "###tag-hit-*flags";
    assert!(results[0].ends_with(hit));
    h.step(&mut app, &Step::Click(hit.into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    let addr = crate::app::tag_tests::WEAP + 4;
    let flag = |key| format!("###flags-{addr:x}-{key}");
    for key in ["1", "fold"] {
        assert!(h.scene.find(&flag(key)).is_ok(), "{key}");
    }
    for key in ["0", "5"] {
        assert!(h.scene.find(&flag(key)).is_err(), "{key}");
    }

    // The box is narrowed throughout. Each row command operates on the
    // stored word, including the unnamed bits beyond the search result.
    let tag = crate::app::tag_tests::weap_id();
    for (command, bytes) in [
        ("flags-on", [0xff, 0xff]),
        ("copy-value", [0xff, 0xff]),
        ("flags-off", [0, 0]),
        ("paste", [0xff, 0xff]),
    ] {
        h.step(&mut app, &Step::Click("###flags-name".into(), Button::Right)).unwrap();
        h.step(&mut app, &Step::Click(format!("###menu-{command}"), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.tags.read(tag, addr, 2).unwrap(), bytes, "{command}: {}", h.account(&app, "###flags-name"));
        assert!(h.scene.find(&flag("5")).is_err());
    }
    let _ = std::fs::remove_dir_all(&dir);
}
