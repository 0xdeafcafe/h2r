//! The tag page at the three reference windows (docs/apps/studio/tag-editing.md,
//! "The tag sheet"): 900x640, 1280x800 and 1920x1080. The form's first
//! row near the top, the panes side by side and apart, the bar's crumbs
//! with nothing selected and with a field, and the layout
//! gate clean; then each tab's own view, and Back to where a reference was
//! followed from. One PNG each in `<temp>/studio-frame-shots/`.
use super::*;
use crate::app::{Action, App, Doc, NavAction};
use crate::script::Step;
use crate::ui::tags::layout::Class;

/// The reference windows.
const SIZES: [[f32; 2]; 3] = [[900.0, 640.0], [1280.0, 800.0], [1920.0, 1080.0]];

/// The weapon's page in front on its Tag data tab, as a hop from Here.
fn open_weapon(h: &mut Headless, app: &mut App) {
    open_tag(h, app, *b"weap", "objects\\test\\blaster", crate::app::tag_tests::weap_id());
}

/// The same, of the tag `id`.
fn open_tag(h: &mut Headless, app: &mut App, group: [u8; 4], path: &str, id: map::TagId) {
    // The page alone at the reference width: World beside off.
    app.frame.world_beside = Some(false);
    let key = ::tags::repo::TagKey::new(map::FourCC(group), path);
    app.frame.chain.restore(None);
    app.frame.chain.hop(crate::app::frame::Link {
        address: crate::app::graph::Address::tag(&key),
        lens: "data".into(),
        selection: None,
        scope: crate::app::frame::Scope::Everywhere,
    });
    h.frames(app, 2).unwrap();
    let doc = Doc::Tag(id);
    if app.front_doc() != Some(doc) {
        app.dispatch(Action::OpenDoc(doc));
    }
    h.frames(app, 4).unwrap();
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h2studio-tag-page-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The same invented weapon at the drawing's width and at the narrow limit.
#[test]
fn studio_tag_page_2x() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in [[1440.0, 900.0], [900.0, 640.0]] {
        let Some(mut h) = super::gate::renderer(size, 2.0) else { return };
        let dir = temp(&format!("{}-2x", size[0]));
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        let path = super::frame_shots::out_dir().join(format!("tag-page-{}x{}-2x.png", size[0], size[1]));
        h.screenshot(&mut app, 4, &path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn tag_view_opens_the_trial_without_starting_it() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ..) = crate::app::tag_tests::app(dir.path());
    open_weapon(&mut h, &mut app);
    let mut api = crate::api::Api::new();
    let request = serde_json::json!({"tag": r"weap:objects\test\blaster", "preview": "fire"});
    api.call(&mut app, studio_proto::method::TAG_VIEW, request).unwrap();
    h.frames(&mut app, 5).unwrap();
    assert!(h.scene.find("screen-tag>###tag-try-launch").is_ok());
    assert!(app.pairing.trying.on.is_none());
}

#[test]
fn expand_trial_keeps_the_weapon_and_range_options() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ..) = crate::app::tag_tests::app(dir.path());
    open_weapon(&mut h, &mut app);
    let doc = app.front_doc();
    press(&mut h, &mut app, "pane-tag-preview>###tag-preview-tab-2");
    // The preview draws its tools before it handles the picked tab.
    h.frames(&mut app, 1).unwrap();
    assert!(h.scene.find("pane-tag-preview>###tag-try-launch").is_ok());
    press(&mut h, &mut app, "pane-tag-preview>##expand-trial");
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.front_doc(), doc);
    assert!(h.scene.find("screen-tag>###tag-try-launch").is_ok());
    let effects = app.pairing.trial_options.effects;
    press(&mut h, &mut app, "screen-tag>##tag-try-options");
    // Dear ImGui draws a menu's first frame hidden to measure it, under its
    // button. This button is at the window's foot, so the next one has the
    // menu over it.
    h.frames(&mut app, 3).unwrap();
    let there = h.account(&app, "###tag-range-effects");
    press(&mut h, &mut app, "###tag-range-effects");
    assert_ne!(app.pairing.trial_options.effects, effects, "before the press {there}\nafter it {}", h.account(&app, "###tag-range-effects"));
    assert!(h.scene.find("screen-tag>##expand-trial").is_ok());
}

#[test]
fn the_tag_page_lays_out_at_each_reference_window() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let dir = temp(&format!("{}", size[0]));
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        let shots = super::frame_shots::out_dir();
        let _ = std::fs::create_dir_all(&shots);
        h.screenshot(&mut app, 4, &shots.join(format!("tag-page-{}x{}.png", size[0], size[1]))).unwrap();
        let view = app.tag_views.live.clone();
        let drawn = h.studio.tags.drawn.clone();

        // The first section starts within 180 points of the page's top.
        let first = drawn.first_row.expect("the form drew its rows");
        assert!(first - drawn.top <= 180.0, "{size:?}: the first row is {} points down: {drawn:?}", first - drawn.top);

        // The form fills the document under the bar, in a window of its
        // own that scrolls alone.
        let bar = view.drawn.path_bar.expect("the bar is drawn");
        assert_eq!(view.class, Class::of(bar[2] - bar[0]).id(), "{size:?}");
        let form = view.drawn.form.expect("the form pane");
        assert!(form[1] >= bar[3] - 0.5, "{size:?}: the form starts under the bar: {form:?} {bar:?}");
        assert!(form[2] <= size[0] + 0.5 && form[3] <= size[1] + 0.5, "{size:?}: the form runs off the window: {form:?}");
        let forms = h.scene.windows.iter().filter(|w| w.name.rsplit('/').next().is_some_and(|n| n.contains("##tag-form_"))).count();
        assert_eq!(forms, 1, "{size:?}: the form scrolls in one window");
        // The library at its left, the preview over the changes at its right.
        let [library, preview, changes] = ["win:###pane-tag-library", "win:###pane-tag-preview", "win:###pane-tag-changes"].map(|p| h.scene.find(p).unwrap_or_else(|_| panic!("{size:?}: {p}")).0);
        assert!(library[2] <= form[0] && form[2] <= preview[0] + 0.5, "{size:?}: {library:?} {form:?} {preview:?}");
        assert!(preview[3] <= changes[1] + 0.5 && (preview[0] - changes[0]).abs() < 0.5, "{size:?}: {preview:?} {changes:?}");

        // A wheel over the form: with nothing selected, the path bar reads
        // the kind and name, never a place nobody picked.
        h.mouse([(form[0] + form[2]) * 0.5, (form[1] + form[3]) * 0.5], false);
        h.step(&mut app, &Step::Wheel(-6.0)).unwrap();
        h.frames(&mut app, 3).unwrap();
        let view = &app.tag_views.live;
        let top = view.top_row.clone().expect("a top row");
        assert!(h.studio.tags.panel.drawn.iter().any(|d| d.path == top), "the top row is drawn");
        let place: Vec<String> = crate::ui::tags::path_bar_trail(app.shown_tags(), crate::app::tag_tests::weap_id(), &top, false);
        assert_eq!(view.path_bar, place, "{size:?}: the path bar reads the tag's name");
        assert_eq!(view.path_bar.len(), 2, "{size:?}: kind and name: {:?}", view.path_bar);
        assert!(h.scene.find("###tag-path-crumb-2").is_err(), "{size:?}: no way down with nothing selected");
        assert!(h.studio.tags.panel.selected.is_none(), "{size:?}: nothing is selected until the author picks");

        // A click on a row's label selects it, and the bar names its path.
        let label = h
            .scene
            .items
            .iter()
            .find(|i| i.label.ends_with("-name") && i.window.contains("##tag-form"))
            .map(|i| (i.label.clone(), i.rect))
            .expect("a row's label");
        h.mouse([(label.1[0] + label.1[2]) * 0.5, (label.1[1] + label.1[3]) * 0.5], false);
        h.step(&mut app, &Step::Click(label.0.clone(), crate::script::Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        let picked = h.studio.tags.panel.selected.as_ref().map(|s| s.path.clone()).expect("the click selects the row");
        let named: Vec<String> = crate::ui::tags::path_bar_trail(app.shown_tags(), crate::app::tag_tests::weap_id(), &picked, true);
        assert_eq!(app.tag_views.live.path_bar, named, "{size:?}: the path bar names the selected field");
        assert!(app.tag_views.live.path_bar.len() > 1, "{size:?}: the way down to it: {named:?}");
        // The bar's parts keep clear of one another, whatever its width.
        let mut parts: Vec<(String, [f32; 4])> = h
            .scene
            .items
            .iter()
            .filter(|i| ["tag-path-crumb-", "tag-reach", "##field-search", "##tag-view"].iter().any(|p| i.label.contains(p)))
            .filter(|i| i.rect[1] >= bar[1] - 0.5 && i.rect[3] <= bar[3] + 0.5)
            .map(|i| (i.label.clone(), i.rect))
            .collect();
        parts.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        for pair in parts.windows(2) {
            assert!(pair[0].1[2] <= pair[1].1[0] + 0.5, "{size:?}: {pair:?}");
        }

        // The gate's geometry checks, on the page's own windows.
        let items = h.scene.items.clone();
        let windows = h.scene.windows.clone();
        let mine = |w: &str| ["-tag", "##tag-"].iter().any(|n| w.contains(n));
        let found: Vec<String> = crate::layout_check::check(&items, &windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &windows))
            .filter(|f| mine(f.window.as_str()))
            .map(|f| f.line())
            .collect();
        assert!(found.is_empty(), "{size:?}: {found:#?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    drop(turn);
}

/// Two tabs: each keeps its own search and open element; a tab brought
/// back finds them as it left them.
#[test]
fn two_tabs_keep_their_own_view() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else {
        return;
    };
    let dir = crate::app::shell_tests::Temp::new("tag-page-tabs");
    let mut app = crate::app::shell_tests::app(&dir.0);
    let weap = crate::app::tag_tests::weap_id();
    app.dispatch(Action::OpenDoc(Doc::Tag(weap)));
    h.frames(&mut app, 4).unwrap();
    app.tag_fields.search = "speed".into();
    app.tag_fields.form.set_open(weap, "parts", true);
    app.tag_fields.form.set_element(weap, "parts", 1);
    h.frames(&mut app, 3).unwrap();
    let weapon_view = app.tag_views.live.address.clone();
    // A second tag in a tab of its own: an empty query, nothing open.
    let kit = crate::app::shell_tests::kit_id();
    app.dispatch(Action::OpenDoc(Doc::Tag(kit)));
    h.frames(&mut app, 4).unwrap();
    assert_ne!(app.tag_views.live.address, weapon_view, "the kit's view is in front");
    assert!(app.tag_fields.search.is_empty(), "a second tab has an empty query");
    assert_eq!(app.tag_fields.form.element(weap, "parts"), 0);
    let parked = app.tag_views.parked(&weapon_view).expect("the weapon's view is parked");
    assert_eq!(parked.settings.search, "speed");
    app.tag_fields.search = "kit".into();
    h.frames(&mut app, 2).unwrap();
    // Back to the weapon's tab: its search and element as it left them.
    app.dispatch(Action::FocusDoc(Doc::Tag(weap)));
    h.frames(&mut app, 4).unwrap();
    assert_eq!(app.tag_views.live.address, weapon_view);
    assert_eq!(app.tag_fields.search, "speed");
    assert_eq!(app.tag_fields.form.element(weap, "parts"), 1);
    drop(turn);
}

/// Open a reference, follow it, come Back: the tag, its lens, the selected
/// row and the form's scroll are as they were.
#[test]
fn back_restores_the_tag_lens_selection_and_scroll() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else {
        return;
    };
    let dir = crate::app::shell_tests::Temp::new("tag-page-back");
    let mut app = crate::app::shell_tests::app(&dir.0);
    let weap = crate::app::tag_tests::weap_id();
    app.dispatch(Action::OpenDoc(Doc::Tag(weap)));
    h.frames(&mut app, 4).unwrap();
    app.dispatch(Action::Navigate(NavAction::Go { tag: weap, path: Some("parts[0].item".into()), element: None }));
    h.frames(&mut app, 3).unwrap();
    if h.scene.find("###speed-name").is_ok() {
        h.step(&mut app, &Step::Click("###speed-name".into(), crate::script::Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
    }
    let lens = app.frame.chain.current().map(|l| l.lens.clone());
    let selected = h.studio.tags.panel.selected.as_ref().map(|s| s.path.clone());
    let scroll = app.tag_views.live.scroll.form;
    let location = app.nav_location();
    // Follow the reference to the kit.
    let kit = crate::app::shell_tests::kit_id();
    let tag = app.tags.tag(kit).unwrap();
    let asset = format!("tag:{}:{}", ::tags::defs::fourcc_text(tag.group), tag.name);
    app.dispatch(Action::OpenAsset { asset, map: None });
    h.frames(&mut app, 4).unwrap();
    assert_eq!(app.front_doc(), Some(Doc::Tag(kit)));
    assert!(h.studio.tags.panel.selected.as_ref().is_none_or(|s| s.tag != weap), "the kit's view has its own selection");
    // Back.
    app.dispatch(Action::Navigate(NavAction::Back));
    h.frames(&mut app, 5).unwrap();
    assert_eq!(app.front_doc(), Some(Doc::Tag(weap)));
    assert_eq!(app.nav_location(), location);
    assert_eq!(app.frame.chain.current().map(|l| l.lens.clone()), lens, "the lens");
    assert_eq!(h.studio.tags.panel.selected.as_ref().map(|s| s.path.clone()), selected, "the selection");
    assert!((app.tag_views.live.scroll.form - scroll).abs() <= 1.0, "the scroll: {} then {scroll}", app.tag_views.live.scroll.form);
    drop(turn);
}

/// The weapon of `app/tag_tests.rs` with no named list: one section and
/// nothing else, a sound's shape.
fn flat_registry() -> &'static ::tags::registry::Registry {
    static R: std::sync::OnceLock<::tags::registry::Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = ::tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n",
        )
        .unwrap();
        let mut defs = ::tags::defs::Defs::default();
        defs.parse_into("test", "group weap 0x10\n  0x0 f32 speed\n  0x4 flags16 flags bits=loud|quiet\n  0x6 enum16 mode values=off|on|auto\n  0x8 pad 0x8\n")
            .unwrap();
        ::tags::registry::Registry::build(&schema, &defs)
    })
}

/// A tag of one section and no list: the bar reads its name alone, then the
/// section and the field once one is selected. One PNG in
/// `<temp>/studio-frame-shots/` (`tag-page-flat-1280x800.png`).
#[test]
fn a_tag_with_one_section_has_one_edge() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let size = [1280.0, 800.0];
    let Some(mut h) = super::gate::renderer(size, 1.0) else {
        return;
    };
    let dir = temp("flat");
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir, crate::app::tag_tests::map(), flat_registry());
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);
    let shots = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&shots);
    h.screenshot(&mut app, 4, &shots.join("tag-page-flat-1280x800.png")).unwrap();
    let view = app.tag_views.live.clone();
    assert_eq!(view.path_bar.len(), 2, "kind and name: {:?}", view.path_bar);
    let at = h.scene.find("###speed-name").expect("Speed is drawn").1;
    h.mouse(at, false);
    h.step(&mut app, &Step::Click("###speed-name".into(), crate::script::Button::Left)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert_eq!(app.tag_views.live.path_bar.len(), 3, "the tag, the section and the field: {:?}", app.tag_views.live.path_bar);
    let rect = |label: &str| h.scene.find(label).map(|(r, _)| r).unwrap_or_else(|_| panic!("{label} is drawn"));
    let (speed, mode) = (rect("###speed-name"), rect("###mode-name"));
    assert!((speed[0] - mode[0]).abs() < 0.5);
    // One value column, whatever a field holds.
    let (number, choice) = (rect("##v-0"), rect("###choice"));
    assert!((number[0] - choice[0]).abs() < 1.0, "one value column: {number:?} {choice:?}");
    assert!(choice[2] - choice[0] <= crate::ui::kit::form::sheet::VALUE + 0.5, "no value runs the page: {choice:?}");
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

/// A tag's bytes at a wide, a medium and a narrow window
/// (docs/apps/studio/bytes-lens.md, "Layout"): the search in the bar, the
/// fields beside the grid, what they mean in the pane, and the gate's
/// geometry checks clean on its windows. One PNG each in
/// `<temp>/studio-frame-shots/` (`tag-bytes-<w>x<h>.png`).
#[test]
fn a_tags_bytes_lay_out_at_each_width() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in [[1920.0, 1080.0], [1280.0, 800.0], [900.0, 640.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let dir = temp(&format!("bytes-{}", size[0]));
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        let c = app.frame.chain.cursor.expect("the weapon's link");
        app.frame.chain.links[c].lens = "bytes".into();
        h.frames(&mut app, 4).unwrap();
        let shots = super::frame_shots::out_dir();
        let _ = std::fs::create_dir_all(&shots);
        h.screenshot(&mut app, 4, &shots.join(format!("tag-bytes-{}x{}.png", size[0], size[1]))).unwrap();
        assert!(h.scene.find("##bytes-search").is_ok(), "{size:?}: Find bytes in the bar");
        let has = |name: &str| h.scene.windows.iter().any(|w| w.name.contains(name));
        assert!(has("##tag-bytes-rows"), "{size:?}: the bytes");
        if size[0] >= 1280.0 {
            assert!(has("##tag-bytes-tree"), "{size:?}: the fields beside the bytes");
            assert!(has("##tag-bytes-side"), "{size:?}: what they mean");
        }
        let items = h.scene.items.clone();
        let windows = h.scene.windows.clone();
        let found: Vec<String> = crate::layout_check::check(&items, &windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &windows))
            .filter(|f| f.window.contains("##tag-bytes-"))
            .map(|f| f.line())
            .collect();
        assert!(found.is_empty(), "{size:?}: {found:#?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    drop(turn);
}

/// A row of the fields picks its bytes, and what they read as is typed over
/// in the pane: Return writes them, Escape does not.
#[test]
fn a_field_of_the_bytes_reads_as_a_number_that_is_typed_over() {
    use dear_imgui_rs::Key;
    use scenario_edit::fixture::{META_FILE, putf};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut missing = Vec::new();
    for size in [[1440.0, 900.0], [1280.0, 760.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let [w, height] = size;
        let dir = temp(&format!("bytes-float-{w}"));
        let mut source = crate::app::tag_tests::map();
        putf(&mut source, META_FILE + 0x1100, 0.4125);
        let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir, source, crate::app::tag_tests::registry());
        open_weapon(&mut h, &mut app);
        let c = app.frame.chain.cursor.expect("the weapon's link");
        app.frame.chain.links[c].lens = "bytes".into();
        let shots = super::frame_shots::out_dir();
        std::fs::create_dir_all(&shots).unwrap();
        h.frames(&mut app, 6).unwrap();
        let speed = |app: &App| {
            let bytes = app.shown_tags().read(crate::app::tag_tests::weap_id(), crate::app::tag_tests::WEAP, 4).unwrap();
            f32::from_le_bytes(bytes.try_into().unwrap())
        };
        let mut steps = |h: &mut Headless, app: &mut App, steps: &[Step]| {
            for step in steps {
                if let Err(error) = h.step(app, step) {
                    missing.push(format!("{size:?}: {error}"));
                }
                h.frames(app, 3).unwrap();
            }
        };
        let click = |id: &str| Step::Click(id.into(), crate::script::Button::Left);
        steps(&mut h, &mut app, &[click("###tag-bytes-node-0"), click("##tag-bytes-f32")]);
        h.screenshot(&mut app, 4, &shots.join(format!("tag-bytes-number-{w}x{height}.png"))).unwrap();
        let over = |words: &str, end: Key| [Step::Key(Key::End, 1), Step::Key(Key::Backspace, 12), Step::Type(words.into()), Step::Key(end, 1)];
        steps(&mut h, &mut app, &over("7", Key::Escape));
        assert_eq!(speed(&app), 0.4125, "{size:?}: Escape leaves it");
        steps(&mut h, &mut app, &[click("##tag-bytes-f32")]);
        steps(&mut h, &mut app, &over("0.75", Key::Enter));
        assert_eq!(speed(&app), 0.75, "{size:?}: Return writes it");
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(missing.is_empty(), "{missing:?}");
}

/// The panes at the right fold away and come back (Alt+Cmd+0), and the form
/// has their room meanwhile.
#[test]
fn folding_the_side_panes_frees_their_width_for_the_form() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = temp("fold");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    app.frame.aside_folded = false;
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);
    let beside = |h: &Headless| {
        let label = h.scene.find("###speed-name").unwrap().0;
        let number = h.scene.find("##tag-form>##v-0").unwrap().0;
        assert!(number[1] < label[3] && number[3] > label[1], "Speed is beside its label: {label:?} {number:?}");
        number
    };
    let form = app.tag_views.live.drawn.form.expect("the form");
    let number = beside(&h);
    assert!(h.scene.find("win:###pane-tag-changes").is_ok());
    app.frame.aside_folded = true;
    h.frames(&mut app, 2).unwrap();
    let wide = app.tag_views.live.drawn.form.expect("the form");
    assert!(h.scene.find("win:###pane-tag-changes").is_err(), "folded");
    assert!(h.scene.find("win:###pane-tag-library").is_ok(), "the library stays");
    assert!(wide[0] == form[0] && wide[2] > form[2], "folding widens the form: {form:?} {wide:?}");
    assert_eq!(beside(&h)[0], number[0], "the values keep their column");
    let shots = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&shots);
    h.screenshot(&mut app, 4, &shots.join("tag-page-folded-1440x900.png")).unwrap();
    app.frame.aside_folded = false;
    h.frames(&mut app, 2).unwrap();
    assert_eq!(app.tag_views.live.drawn.form, Some(form), "and back");
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

/// Tag data's path bar and Compare (docs/apps/studio/tag-editing.md, "The
/// path bar" and "Compare"): the bar at 1440, 900 and 560 with the menu of
/// what the form shows; an unsaved change to Speed set beside Saved and
/// then Disc, each showing what it was, and a press on that putting it
/// back. One PNG each in `<temp>/studio-frame-shots/`
/// (`tagdata-bar-<w>.png`, `tagdata-bar-<w>-menu.png`,
/// `tagdata-compare-saved.png`, `tagdata-compare-disc.png`).
#[test]
fn the_path_bar_and_compare_at_1440_and_900() {
    use crate::fields::Compare;
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in [[1440.0, 900.0], [900.0, 640.0], [560.0, 640.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let dir = temp(&format!("toolbar-{}", size[0]));
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        let w = size[0] as u32;
        for id in ["###tag-path-crumb-0", "###tag-reach", "##field-search", "##tag-view"] {
            assert!(h.scene.find(id).is_ok(), "{w}: the path bar has {id}");
        }
        h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join(format!("tagdata-bar-{w}.png"))).unwrap();
        h.step(&mut app, &Step::Click("##tag-view".into(), crate::script::Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        for row in ["###menu-tag-view-changed", "###menu-tag-view-unnamed", "###menu-tag-compare-disc", "###menu-tag-expand-all"] {
            assert!(h.scene.find(row).is_ok(), "{w}: {row} in the menu");
        }
        h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join(format!("tagdata-bar-{w}-menu.png"))).unwrap();
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        if w != 1440 {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        // An unsaved change: what it was, after its field.
        app.dispatch(Action::Tag(crate::app::TagAction::Write(crate::app::TagWrite {
            tag: crate::app::tag_tests::weap_id(),
            address: crate::app::tag_tests::WEAP,
            bytes: 7.5f32.to_le_bytes().to_vec(),
            label: "speed".into(),
            merge: None,
        })));
        app.dispatch(Action::Tag(crate::app::TagAction::Seal));
        // A changed row says so even before Compare is switched on.
        h.frames(&mut app, 3).unwrap();
        let (was, field) = (h.scene.find("###speed-was").expect("what it was, beside the changed field").0, h.scene.find("##v-0").unwrap().0);
        assert!(was[0] >= field[2], "{field:?} {was:?}");
        app.tag_fields.compare = Compare::Saved;
        h.frames(&mut app, 4).unwrap();
        assert!(h.scene.find("###speed-was").is_ok(), "Compare Saved: what the changed row was");
        h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join("tagdata-compare-saved.png")).unwrap();
        app.tag_fields.compare = Compare::Disc;
        h.frames(&mut app, 4).unwrap();
        assert!(h.scene.find("###speed-was").is_ok(), "Compare Disc: what the changed row was");
        h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join("tagdata-compare-disc.png")).unwrap();
        h.step(&mut app, &Step::Click("###speed-was".into(), crate::script::Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("###speed-was").is_err(), "a press puts the disc's value back");
        let _ = std::fs::remove_dir_all(&dir);
    }
    drop(turn);
}

/// What a tag has from the kinds it is made from starts folded under its
/// own fields, and a press on its name opens it.
#[test]
fn an_inherited_section_starts_folded_and_opens_on_a_press() {
    use tags::registry::Registry;
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        let text = "struct item 0x4\n  0x0 f32 speed\ngroup weap 0x8\n  0x0 struct item item\n  0x4 u32 magnification_levels\n";
        defs.parse_into("layers", text).unwrap();
        Registry::build(&schema, &defs)
    });
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1100.0, 800.0], 1.0) else {
        return;
    };
    let dir = temp("layers");
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir, crate::app::tag_tests::map(), registry);
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);
    let drawn = |h: &Headless, path: &str| h.studio.tags.panel.drawn.iter().any(|d| d.path == path);
    assert!(drawn(&h, "magnification_levels"));
    assert!(!drawn(&h, "speed"));
    let item = format!("###section-{:x}-item", crate::app::tag_tests::WEAP);
    h.step(&mut app, &Step::Click(item, crate::script::Button::Left)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(drawn(&h, "speed"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Press and let go of `target`: the frame it was let go in is the last
/// one drawn.
fn press(h: &mut Headless, app: &mut App, target: &str) {
    h.aim(target).unwrap();
    h.frames(app, 2).unwrap();
    for down in [true, false] {
        h.button(dear_imgui_rs::MouseButton::Left, down);
        h.frames(app, 1).unwrap();
    }
}

/// A string ID says how many places use it, and its open icon lists them:
/// a rename asked for there takes the list's place and gives it back. The
/// list and the window are up in the frame that asks for them, and nothing
/// here reads the level: a thread counts the uses.
#[test]
fn a_string_opens_what_uses_it() {
    use crate::script::Button::Left;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else {
        return;
    };
    let dir = temp("strings");
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir, crate::app::tag_tests::map(), crate::app::tag_tests::names_registry());
    let weapon = crate::app::tag_tests::weap_id();
    for (path, name) in [("label", "gunner"), ("marker", "gunner_enter"), ("parts[1].attach_to", "gunner")] {
        let set = crate::app::tag_api::set_field(&app.tags, weapon, path, &serde_json::json!(name)).unwrap();
        app.dispatch(Action::Tag(set));
    }
    let scans = || crate::app::string_ids::SCANS.with(std::cell::Cell::get);
    let before = scans();
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);

    press(&mut h, &mut app, "##tag-form>##v-pick#0");
    assert!(h.scene.find("###string-0").is_ok(), "the list is up at once");
    h.frames(&mut app, 3).unwrap();
    assert!(h.scene.find("###string-0").is_ok(), "and stays, typed in");
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(h.scene.find("###string-0").is_err());
    press(&mut h, &mut app, "##tag-form>##v-open#0");
    assert!(h.scene.find("###string-ids-ok").is_ok(), "the window is up at once");

    for _ in 0..500 {
        if !app.tags.string_uses_kept().counting {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.frames(&mut app, 4).unwrap();
    h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join("tag-string-ids.png")).unwrap();
    assert!(h.scene.find("Use gunner###string-ids-ok").is_ok(), "the window of every string, on the field's own");
    assert!(h.scene.find("###string-ids-use-1").is_ok(), "both fields that use it");
    assert!(h.scene.find("###string-ids-use-2").is_err());

    h.step(&mut app, &Step::Click("###string-ids-rename-it".into(), Left)).unwrap();
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.find("###string-ids-rename-ok").is_ok() && h.scene.find("###string-ids-ok").is_err(), "the rename is in its place");
    h.step(&mut app, &Step::Click("###string-ids-rename-cancel".into(), Left)).unwrap();
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.find("###string-ids-ok").is_ok(), "the list is back");

    // A press on a place that uses it goes there.
    h.step(&mut app, &Step::Click("###string-ids-use-1".into(), Left)).unwrap();
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.find("###string-ids-ok").is_err());
    h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join("tag-string-used.png")).unwrap();
    assert_eq!(scans(), before, "nothing drawn read the level");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A controller's sticks fly the Preview's picture, its buttons are shown
/// while they do, and it flies nothing while a game has it. In Steer in 3D
/// the same sticks move the marker.
#[test]
fn a_controller_flies_the_preview() {
    use dear_imgui_rs::Key;

    use crate::ui::kit::pad::{Has, give};
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else {
        return;
    };
    let dir = temp("pad");
    let map = crate::api::anim::tests::anim_map_parts(true, true, &["gun"], &|_, _| ());
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir, map, tags::registry::Registry::builtin());
    let (mode, name) = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"mode").map(|t| (t.id, t.name.clone())).unwrap();
    h.frames(&mut app, 4).unwrap();
    open_tag(&mut h, &mut app, *b"mode", &name, mode);
    let was = app.model_view.state.orbit;

    // A game has it: the sticks do nothing here.
    give(Has::Game);
    h.stick(Key::GamepadRStickRight, 1.0);
    h.frames(&mut app, 6).unwrap();
    assert_eq!(app.model_view.state.orbit, was);

    give(Has::Studio);
    h.frames(&mut app, 3).unwrap();
    let turned = app.model_view.state.orbit;
    assert!(turned.yaw < was.yaw, "the right stick looks to the right");
    let from = turned.held.expect("a stick holds the view");
    h.stick(Key::GamepadLStickUp, 1.0);
    h.stick(Key::GamepadR2, 1.0);
    h.frames(&mut app, 6).unwrap();
    let now = app.model_view.state.orbit;
    let to = now.held.expect("and goes on holding it");
    assert!(to.distance < from.distance, "the left goes nearer");
    assert!(to.target[2] > from.target[2], "the right trigger slides the view upwards");
    assert_eq!(now.on, was.on, "sliding keeps the box the view frames");
    let shots = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&shots);
    h.screenshot(&mut app, 4, &shots.join("tag-preview-controller.png")).unwrap();

    // Let go of, it stays where it is; A shows it whole.
    for key in [Key::GamepadRStickRight, Key::GamepadLStickUp, Key::GamepadR2] {
        h.stick(key, 0.0);
    }
    h.frames(&mut app, 3).unwrap();
    let rests = app.model_view.state.orbit;
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.model_view.state.orbit, rests);
    h.stick(Key::GamepadFaceDown, 1.0);
    h.frames(&mut app, 2).unwrap();
    h.stick(Key::GamepadFaceDown, 0.0);
    h.frames(&mut app, 2).unwrap();
    assert_eq!(app.model_view.state.orbit, was);

    // The dialog takes it, and the picture under it stays put.
    const FIELD: &str = "marker_groups[0].markers[0].translation";
    let place = app.steer_place(mode, FIELD).unwrap();
    let stood = app.steer_read(&place).unwrap();
    h.studio.tags.panel.steer = Some((mode, FIELD.to_owned()));
    h.frames(&mut app, 5).unwrap();
    h.stick(Key::GamepadLStickUp, 1.0);
    h.frames(&mut app, 6).unwrap();
    h.stick(Key::GamepadLStickUp, 0.0);
    h.frames(&mut app, 2).unwrap();
    assert_eq!(app.model_view.state.orbit, was);
    h.stick(Key::GamepadFaceDown, 1.0);
    h.frames(&mut app, 3).unwrap();
    h.stick(Key::GamepadFaceDown, 0.0);
    h.frames(&mut app, 3).unwrap();
    assert!(h.scene.find("###tag-steer-ok").is_err(), "A keeps it");
    assert!(app.steer_read(&place).unwrap().at != stood.at, "the left stick moved it");
    give(Has::Nobody);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **Steer in 3D**: a marker is dragged over its model, put back, looked
/// through and kept. Keep is one undo step and Escape writes nothing.
#[test]
fn a_marker_is_steered_over_its_model() {
    use dear_imgui_rs::Key;

    use crate::script::Button::Left;
    const FIELD: &str = "marker_groups[0].markers[0].translation";
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else {
        return;
    };
    let dir = temp("steer");
    let map = crate::api::anim::tests::anim_map_parts(true, true, &["gun"], &|_, _| ());
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir, map, tags::registry::Registry::builtin());
    let (mode, name) = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"mode").map(|t| (t.id, t.name.clone())).unwrap();
    h.frames(&mut app, 4).unwrap();
    open_tag(&mut h, &mut app, *b"mode", &name, mode);
    let place = app.steer_place(mode, FIELD).unwrap();
    let was = app.steer_read(&place).unwrap();
    let steps = app.shown_tags().undo_len();
    let shots = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&shots);
    let open = |h: &mut Headless, app: &mut App| {
        h.studio.tags.panel.steer = Some((mode, FIELD.to_owned()));
        h.frames(app, 5).unwrap();
        assert!(h.scene.find("###tag-steer-ok").is_ok(), "the dialog is up");
    };
    let drag = |h: &mut Headless, app: &mut App, from: &str, by: [f32; 2]| {
        h.step(app, &Step::Hover(from.into())).unwrap();
        let [x, y] = h.scene.find(from).unwrap().1;
        for step in [Step::Down, Step::Move(format!("{},{}", x + by[0], y + by[1])), Step::Up, Step::Wait(3)] {
            h.step(app, &step).unwrap();
        }
    };

    // Moved, then Escape: nothing is written.
    open(&mut h, &mut app);
    h.screenshot(&mut app, 4, &shots.join("tag-steer-outside.png")).unwrap();
    drag(&mut h, &mut app, "##tag-steer-move", [60.0, 20.0]);
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(h.scene.find("###tag-steer-ok").is_err(), "Escape closes it");
    assert_eq!((app.steer_read(&place).unwrap(), app.shown_tags().undo_len()), (was, steps));

    // Moved and put back, then Keep: it is where it was, so no step.
    open(&mut h, &mut app);
    drag(&mut h, &mut app, "##tag-steer-move", [60.0, 20.0]);
    h.step(&mut app, &Step::Click("###tag-steer-back".into(), Left)).unwrap();
    h.step(&mut app, &Step::Click("###tag-steer-ok".into(), Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!((app.steer_read(&place).unwrap(), app.shown_tags().undo_len()), (was, steps));

    // The corner looks through it: a drag turns it, the wheel goes ahead.
    open(&mut h, &mut app);
    h.step(&mut app, &Step::Click("##tag-steer-sees".into(), Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    drag(&mut h, &mut app, "###tag-steer-through", [80.0, 0.0]);
    h.step(&mut app, &Step::Wheel(2.0)).unwrap();
    h.screenshot(&mut app, 4, &shots.join("tag-steer-through.png")).unwrap();
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(h.scene.find("###tag-steer-ok").is_err(), "Return keeps it");
    let now = app.steer_read(&place).unwrap();
    assert!(now.at != was.at && now.turn != was.turn, "{now:?}");
    assert!((now.at[2] - was.at[2]).abs() < 1e-3, "level still: {now:?}");
    assert_eq!(app.shown_tags().undo_len(), steps + 1);
    app.shown_tags_mut().undo();
    assert_eq!(app.steer_read(&place).unwrap(), was);
    let _ = std::fs::remove_dir_all(&dir);
}
