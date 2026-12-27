//! The bands over a tag as pictures (docs/apps/studio/design-standards.md,
//! "The tag document grid"): the head of a sound, which has a page of its
//! own, at 1440, 900, 720 and 520 wide, clean and with an unsaved change;
//! its Tag actions and scope chip's menus open; the bar of the Tag and
//! Model screens over the other kinds the fixtures hold; and the status
//! bar. One PNG each in `<temp>/studio-frame-shots/`
//! (`tag-head-<w>-clean.png`, `tag-head-<w>-dirty.png`,
//! `tag-actions-menu.png`, `tag-scope-menu.png`,
//! `tag-tabs-<kind>.png`, `tag-status-bar.png`).
use super::*;
use crate::app::frame::{Link, Scope};
use crate::app::{Action, App, Doc, TagAction, TagWrite};
use crate::script::{Button, Step};
use map::TagId;
use tags::registry::Registry;

/// A sound of one field, `playback_index` at `+0x6`, over the invented
/// sound (`api::sound::tests::sound_map`).
fn sound_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup snd! 0x14 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("test", "group snd! 0x14\n  0x0 pad 0x6\n  0x6 u16 playback_index\n  0x8 pad 0xc\n")
            .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// The fixtures' tag in slot 2: the sound on the sound map, the weapon
/// on the weapon map.
fn slot2() -> TagId {
    crate::app::tag_tests::weap_id()
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h2studio-tag-head-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sound_app(dir: &std::path::Path) -> App {
    let (mut app, ..) =
        crate::app::tag_tests::app_with_registry(dir, crate::api::sound::tests::sound_map(), sound_registry());
    app.audition.headless = true;
    app
}

/// Tag `id`'s page in front on `lens`, alone (World beside off), as a hop
/// from Here.
fn open(h: &mut Headless, app: &mut App, id: TagId, lens: &str) {
    app.frame.world_beside = Some(false);
    let address = app.tag_address(id).expect("the tag");
    app.frame.chain.restore(None);
    app.frame.chain.hop(Link { address, lens: lens.into(), selection: None, scope: Scope::Everywhere });
    h.frames(app, 2).unwrap();
    if app.front_doc() != Some(Doc::Tag(id)) {
        app.dispatch(Action::OpenDoc(Doc::Tag(id)));
    }
    h.frames(app, 4).unwrap();
}

/// An unsaved change to the sound's `playback_index`.
fn dirty(app: &mut App) {
    app.dispatch(Action::Tag(TagAction::Write(TagWrite {
        tag: slot2(),
        address: crate::app::tag_tests::WEAP + 6,
        bytes: 1u16.to_le_bytes().to_vec(),
        label: "playback_index".into(),
        merge: None,
    })));
    app.dispatch(Action::Tag(TagAction::Seal));
}

fn shots() -> std::path::PathBuf {
    let dir = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left)).unwrap();
    h.frames(app, 3).unwrap();
}

#[test]
fn the_sound_tags_head_at_each_width_clean_and_dirty() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for width in [1440.0, 900.0, 720.0, 520.0] {
        let Some(mut h) = super::gate::renderer([width, 800.0], 1.0) else {
            return;
        };
        let dir = temp(&format!("{width}"));
        let mut app = sound_app(&dir);
        h.frames(&mut app, 4).unwrap();
        open(&mut h, &mut app, slot2(), "primary");
        for id in ["##tag-scope", "###tag-save", "###tag-head-more", "##tag-tab-wave", "##tag-tab-data"] {
            assert!(h.scene.find(id).is_ok(), "{width}: {id} is drawn");
        }
        assert!(h.scene.find("##tag-head-unsaved").is_err(), "{width}: clean, no unsaved count");
        h.screenshot(&mut app, 4, &shots().join(format!("tag-head-{width}-clean.png"))).unwrap();

        dirty(&mut app);
        h.frames(&mut app, 3).unwrap();
        assert!(app.tags.is_changed(slot2()), "{width}: the sound has an unsaved change");
        assert!(h.scene.find("##tag-head-unsaved").is_ok(), "{width}: the unsaved count");
        h.screenshot(&mut app, 4, &shots().join(format!("tag-head-{width}-dirty.png"))).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_tag_actions_and_scope_menus_open_from_the_head() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = temp("menus");
    let mut app = sound_app(&dir);
    h.frames(&mut app, 4).unwrap();
    open(&mut h, &mut app, slot2(), "primary");
    dirty(&mut app);
    h.frames(&mut app, 3).unwrap();

    click(&mut h, &mut app, "###tag-head-more");
    for id in ["tag-act-new-tab", "tag-export", "tag-act-checkpoint"] {
        assert!(h.scene.find(id).is_ok(), "Tag actions has {id}");
    }
    h.screenshot(&mut app, 4, &shots().join("tag-actions-menu.png")).unwrap();
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();

    click(&mut h, &mut app, "##tag-scope");
    // A click outside an open menu only closes it: the first click may
    // close Tag actions, the second opens the scope's.
    if h.scene.find("tag-scope-scratch").is_err() {
        click(&mut h, &mut app, "##tag-scope");
    }
    for id in ["tag-scope-scratch", "tag-scope-new"] {
        assert!(h.scene.find(id).is_ok(), "the package menu has {id}");
    }
    // The chip shows the reach; the package menu chooses the destination.
    for id in ["tag-scope-level", "tag-scope-all"] {
        assert!(h.scene.find(id).is_err(), "no reach row in the package menu: {id}");
    }
    h.screenshot(&mut app, 4, &shots().join("tag-scope-menu.png")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn each_kinds_tab_row() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else {
        return;
    };
    // The sound: Wave first.
    let dir = temp("tabs-sound");
    let mut app = sound_app(&dir);
    h.frames(&mut app, 4).unwrap();
    open(&mut h, &mut app, slot2(), "primary");
    assert!(h.scene.find("##tag-tab-wave").is_ok(), "a sound's kind tab");
    h.screenshot(&mut app, 4, &shots().join("tag-tabs-sound.png")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    // The weapon opens on its form, under the Tag screen's bar alone, which
    // goes to its own view and back.
    let dir = temp("tabs-weapon");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    open(&mut h, &mut app, slot2(), "primary");
    assert!(h.scene.find("win:###screen-tag").is_ok(), "a weapon opens on the Tag screen");
    for id in ["###tag-lens-0", "###tag-reach", "##field-search", "##tag-view", "##tag-head-more"] {
        assert!(h.scene.find(id).is_ok(), "the Tag screen's bar has {id}");
    }
    for id in ["##tag-scope", "###tag-save", "##tag-tab-weapon", "##tag-tab-data"] {
        assert!(h.scene.find(id).is_err(), "{id} is a page's own head's");
    }
    assert_eq!(app.tag_fields.tab, crate::fields::rich::DATA_TAB, "its form");
    h.screenshot(&mut app, 4, &shots().join("tag-tabs-weapon.png")).unwrap();
    open(&mut h, &mut app, slot2(), "model");
    assert!(h.scene.find("win:###screen-model").is_ok(), "its own view is the Model screen");
    h.screenshot(&mut app, 4, &shots().join("tag-tabs-weapon-view.png")).unwrap();

    // A kind with no view of its own: Tag data first.
    let item = map::TagId(crate::app::tag_tests::weap_id().0 + 1);
    if app.shown_tags().tag(item).is_some() {
        open(&mut h, &mut app, item, "primary");
        let first = app.tag_address(item).map(|a| crate::app::frame::tag_tabs(&a)[0].0);
        assert_eq!(first, Some("data"), "a kind with no view of its own");
        h.screenshot(&mut app, 4, &shots().join("tag-tabs-item.png")).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_status_bar_says_the_selection_problems_and_live() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = temp("status");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    open(&mut h, &mut app, slot2(), "data");
    // The bar is under the form, the window's full width.
    let (bar, _) = h.scene.find("win:##status-row").expect("the status bar");
    assert!((bar[3] - bar[1] - crate::ui::kit::tokens::size::STATUS).abs() < 0.5, "{bar:?}");
    let (page, _) = h.scene.find("win:###screen-tag").expect("the form");
    assert!(bar[1] >= page[3] - 0.5, "under the form: {bar:?} {page:?}");
    h.scene.find("##status-row>###live").expect("whether the game takes the edits");
    h.screenshot(&mut app, 4, &shots().join("tag-status-bar.png")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
