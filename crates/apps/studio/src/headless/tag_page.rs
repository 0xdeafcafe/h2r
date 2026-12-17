//! The tag page at the three reference windows (docs/apps/studio/tag-editing.md,
//! "The tag sheet"): 900x640, 1280x800 and 1920x1080. The form's first
//! row near the top, the panes side by side and apart, each its own
//! scrolling window, the drawer's buttons with counts on a narrow page,
//! the path bar naming the top row after a wheel scroll, and the layout
//! gate clean; then each tab's own view, and Back to where a reference was
//! followed from. One PNG each in `<temp>/studio-frame-shots/`.
use super::*;
use crate::app::{Action, App, Doc, NavAction};
use crate::script::Step;
use crate::ui::tags::layout::{Class, GRIP};

/// The reference windows.
const SIZES: [[f32; 2]; 3] = [[900.0, 640.0], [1280.0, 800.0], [1920.0, 1080.0]];

/// The weapon's page in front on its Tag data tab, as a hop from Here.
fn open_weapon(h: &mut Headless, app: &mut App) {
    // The page alone at the reference width: World beside off.
    app.frame.world_beside = Some(false);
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
    let dir = std::env::temp_dir().join(format!("h2studio-tag-page-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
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

        // The width class follows the page; the panes stand side by side,
        // a grip apart, each a window of its own that scrolls alone.
        let bar = view.drawn.path_bar.expect("the path bar is drawn");
        let class = Class::of(bar[2] - bar[0]);
        assert_eq!(view.class, class.id(), "{size:?}");
        let form = view.drawn.form.expect("the form pane");
        let mut beside: Vec<[f32; 4]> = [view.drawn.outline, Some(form), view.drawn.second, view.drawn.aside].into_iter().flatten().collect();
        beside.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for pair in beside.windows(2) {
            assert!(pair[0][2] + GRIP <= pair[1][0] + 0.5, "{size:?}: panes overlap: {beside:?}");
        }
        for r in &beside {
            assert!(r[1] >= bar[3] - 0.5, "{size:?}: a pane starts under the path bar: {r:?} {bar:?}");
            assert!(r[2] <= size[0] + 0.5 && r[3] <= size[1] + 0.5, "{size:?}: a pane runs off the window: {r:?}");
        }
        let panes = ["##tag-form", "##tag-outline", "##tag-aside"];
        for id in panes.iter().take(beside.len()) {
            let own = format!("{id}_");
            let names: Vec<&str> = h.scene.windows.iter().filter(|w| w.name.rsplit('/').next().is_some_and(|n| n.contains(&own))).map(|w| w.name.as_str()).collect();
            let windows = names.len();
            assert!(windows <= 1, "{size:?}: {id} is one window, drawn {windows} times: {names:?}");
        }
        assert!(h.scene.windows.iter().any(|w| w.name.contains("##tag-form")), "{size:?}: the form scrolls in its own window");
        match class {
            Class::Narrow => {
                assert!(view.drawn.outline.is_none() && view.drawn.aside.is_none(), "{size:?}: {view:?}");
                // This weapon has a section and a list to jump between.
                h.scene.find("###tag-path-sections").expect("Jump to replaces the outline");
                // The aside's parts are buttons with counts that open the
                // drawer, clear of the tabs; the tag's changes are its
                // Changes tab alone.
                let links = h.scene.find("tag-drawer-links").expect("the Links button");
                assert!(h.scene.find("tag-drawer-changes").is_err(), "{size:?}: Changes is a tab, not a drawer part");
                let preview = h.scene.items.iter().find(|i| i.label.contains("tag-drawer-preview")).expect("the Preview button");
                let tabs_end = h.scene.items.iter().filter(|i| i.label.starts_with("##tag-tab-")).map(|i| i.rect[2]).fold(0.0, f32::max);
                assert!(preview.rect[0] >= tabs_end, "{size:?}: the drawer's buttons start at {} over the tabs ending at {tabs_end}", preview.rect[0]);
                let label = h.scene.items.iter().find(|i| i.label.contains("tag-drawer-links")).map(|i| i.label.clone()).unwrap_or_default();
                assert!(label.starts_with("Links") || label.contains("##tag-drawer-links"), "{label}");
                h.mouse(links.1, false);
                h.step(&mut app, &Step::Click("tag-drawer-links".into(), crate::script::Button::Left)).unwrap();
                h.frames(&mut app, 2).unwrap();
                let open = app.tag_views.live.drawn.drawer.expect("the drawer opens");
                // The drawer stays on the page edge when the form reaches its cap.
                assert!((open[2] - bar[2]).abs() <= 0.5 && open[0] >= form[0], "drawer: {open:?} {bar:?}");
                h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
                h.frames(&mut app, 2).unwrap();
                assert!(app.tag_views.live.drawer.is_none(), "Escape closes the drawer");
            }
            Class::Medium | Class::Wide => {
                assert!(view.drawn.outline.is_some(), "{size:?}: the outline column");
                assert!(h.scene.find("tag-drawer-links").is_err(), "{size:?}: no drawer buttons beside an aside");
            }
        }

        // A wheel over the form: with nothing selected, the path bar reads
        // the kind name alone, never a place nobody picked.
        h.mouse([(form[0] + form[2]) * 0.5, (form[1] + form[3]) * 0.5], false);
        h.step(&mut app, &Step::Wheel(-6.0)).unwrap();
        h.frames(&mut app, 3).unwrap();
        let view = &app.tag_views.live;
        let top = view.top_row.clone().expect("a top row");
        assert!(h.studio.tags.panel.drawn.iter().any(|d| d.path == top), "the top row is drawn");
        let place: Vec<String> = crate::ui::tags::path_bar_trail(app.shown_tags(), crate::app::tag_tests::weap_id(), &top, false);
        assert_eq!(view.path_bar, place, "{size:?}: the path bar reads the kind name");
        assert_eq!(view.path_bar.len(), 1, "{size:?}: the kind name alone: {:?}", view.path_bar);
        assert!(h.scene.find("###tag-path-0").is_err(), "{size:?}: no crumbs with nothing selected");
        assert!(h.scene.find("tag-path-bar-copy").is_err(), "{size:?}: no Copy with nothing selected");
        assert!(h.studio.tags.panel.selected.is_none(), "{size:?}: nothing is selected until the author picks");

        // A click on a row's label selects it, and the bar names its path.
        let label = h
            .scene
            .items
            .iter()
            .find(|i| i.label.ends_with("##label") && i.window.contains("##tag-form"))
            .map(|i| (i.label.clone(), i.rect))
            .expect("a row's label");
        h.mouse([(label.1[0] + label.1[2]) * 0.5, (label.1[1] + label.1[3]) * 0.5], false);
        h.step(&mut app, &Step::Click(label.0.clone(), crate::script::Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        let picked = h.studio.tags.panel.selected.as_ref().map(|s| s.path.clone()).expect("the click selects the row");
        let named: Vec<String> = crate::ui::tags::path_bar_trail(app.shown_tags(), crate::app::tag_tests::weap_id(), &picked, true);
        assert_eq!(app.tag_views.live.path_bar, named, "{size:?}: the path bar names the selected field");
        assert!(h.scene.find("tag-path-bar-copy").is_ok(), "{size:?}: Copy path beside a selected field");

        // One left edge: the first tab's words and the path bar's first
        // crumb stand on it (a tab's hit area reaches half its 16 pt gap
        // left of its words, a crumb's hover fill its own padding); on a
        // narrow page **Jump to** stands there instead.
        let tab = h.scene.find("##tag-tab-weapon").map(|(r, _)| r);
        let crumb = h.scene.find("###tag-path-0").map(|(r, _)| r);
        if let (Ok(tab), Ok(crumb), false) = (tab, crumb, class == Class::Narrow) {
            let compact = crate::theme::Density::Compact.space().bar_control_pad;
            assert!(
                ((tab[0] + crate::theme::GROUP_GAP * 0.5) - (crumb[0] + compact)).abs() < 0.5,
                "{size:?}: the tabs and the crumbs share one edge: {tab:?} {crumb:?}"
            );
        }

        // The gate's geometry checks, on the page's own windows.
        let items = h.scene.items.clone();
        let windows = h.scene.windows.clone();
        let mine = |w: &str| ["##bench-head", "##tag-"].iter().any(|n| w.contains(n));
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
    if h.scene.find("Speed##label").is_ok() {
        h.step(&mut app, &Step::Click("Speed##label".into(), crate::script::Button::Left)).unwrap();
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

/// A tag with nowhere to go (one section, no list) has no outline: the
/// form takes its column up to 800, the section on the path bar's edge, and the path
/// bar reads the kind name alone, then the section and the field once one
/// is selected. One PNG each for it and the weapon in
/// `<temp>/studio-frame-shots/` (`tag-page-flat-1280x800.png`).
#[test]
fn a_tag_with_one_section_has_no_outline_and_one_edge() {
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
    assert!(view.drawn.outline.is_none(), "no outline for one section: {:?}", view.drawn);
    assert!(h.scene.find("###tag-path-sections").is_err(), "no jump menu for a single destination");
    assert_eq!(view.path_bar.len(), 1, "the kind name alone: {:?}", view.path_bar);
    let at = h.scene.find("Speed##label").expect("Speed is drawn").1;
    h.mouse(at, false);
    h.step(&mut app, &Step::Click("Speed##label".into(), crate::script::Button::Left)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert_eq!(app.tag_views.live.path_bar.len(), 2, "the section and the field: {:?}", app.tag_views.live.path_bar);
    let rect = |label: &str| h.scene.find(label).map(|(r, _)| r).unwrap_or_else(|_| panic!("{label} is drawn"));
    let (speed, mode, crumb) = (rect("Speed##label"), rect("Mode##label"), rect("###tag-path-0"));
    let compact = crate::theme::Density::Compact.space();
    // A selectable's rectangle may take half the item spacing each side.
    let half = compact.item_spacing[0] * 0.5;
    // The section starts at the edge, with 8 pt beside the rows.
    let edge = crumb[0] + compact.bar_control_pad + 8.0 + crate::ui::controls::sheet::LEAD;
    let crumbs: Vec<(String, [f32; 4])> = h.scene.items.iter().filter(|i| i.label.contains("tag-path")).map(|i| (i.label.clone(), i.rect)).collect();
    assert!((speed[0] - edge).abs() <= half + 0.5, "the labels share the section inset: {speed:?} {crumb:?} {crumbs:?}");
    assert!((speed[0] - mode[0]).abs() < 0.5);
    // One control x; a number 96 wide, a choice up to 280.
    let (number, choice) = (rect("##v-0"), rect("Off###choose-0"));
    assert!((number[0] - choice[0]).abs() < 0.5, "one value column: {number:?} {choice:?}");
    assert!(((number[2] - number[0]) - crate::ui::controls::sheet::S).abs() < 0.5, "a number is 96: {number:?}");
    let end = rect("Auto###choose-2")[2];
    assert!(end - choice[0] <= crate::ui::controls::sheet::VALUE + 0.5, "no value runs the page: {choice:?}");
    assert!(choice[2] - choice[0] < number[2] - number[0], "short choices fit their names: {choice:?}");
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

/// The Bytes lens at a wide, a medium and a narrow window
/// (docs/apps/studio/bytes-lens.md, "Layout"): its toolbar's controls
/// drawn, the grid in a pane of its own with the field tree and the
/// inspector beside it where they fit, and the gate's geometry checks
/// clean on the lens's windows. One PNG each in
/// `<temp>/studio-frame-shots/` (`bytes-lens-<w>x<h>.png`).
#[test]
fn the_bytes_lens_lays_out_at_each_width() {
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
        h.screenshot(&mut app, 4, &shots.join(format!("bytes-lens-{}x{}.png", size[0], size[1]))).unwrap();
        for id in ["###bytes-diff", "###bytes-big"] {
            assert!(h.scene.find(id).is_ok(), "{size:?}: the toolbar draws {id}");
        }
        let has = |name: &str| h.scene.windows.iter().any(|w| w.name.contains(name));
        assert!(has("##bytes-grid"), "{size:?}: the grid's pane");
        assert!(has("##bytes-side"), "{size:?}: a side pane");
        if size[0] >= 1920.0 {
            assert!(has("##bytes-tree"), "{size:?}: the field tree beside the grid");
        }
        let items = h.scene.items.clone();
        let windows = h.scene.windows.clone();
        let found: Vec<String> = crate::layout_check::check(&items, &windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &windows))
            .filter(|f| f.window.contains("##bytes-"))
            .map(|f| f.line())
            .collect();
        assert!(found.is_empty(), "{size:?}: {found:#?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    drop(turn);
}

#[test]
fn bytes_structure_and_inspector_show_the_same_float_at_each_precision() {
    use scenario_edit::fixture::{META_FILE, putf};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut missing = Vec::new();
    for size in [[1440.0, 900.0], [1100.0, 760.0]] {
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
        h.screenshot(&mut app, 6, &shots.join(format!("bytes-structure-float-{w}x{height}.png"))).unwrap();
        if h.scene.find("##bytes-node-0").is_err() {
            missing.push(format!("{size:?}: Structure's speed field"));
        }

        let inspector = "###bytes-side-1";
        if h.scene.find(inspector).is_ok()
            && let Err(error) = h.step(&mut app, &Step::Click(inspector.into(), crate::script::Button::Left))
        {
            missing.push(format!("{size:?}: {error}"));
        }
        h.screenshot(&mut app, 4, &shots.join(format!("bytes-inspector-float-{w}x{height}.png"))).unwrap();
        if h.scene.find("##bytes-kv-copy-value").is_err() {
            missing.push(format!("{size:?}: Inspector's Value row"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(missing.is_empty(), "{missing:?}");
}

/// The side panel folds to its rail and back (docs/apps/studio/design-standards.md,
/// "The tag document grid"): its fold stands on the panel's top edge;
/// folded, the form grows to 800 at most, the rail stays at the right
/// edge and its top lines up with the form. Its unfold
/// brings the panel back at its width. Speed fits beside its label in
/// both widths, at the label edge for that width.
#[test]
fn folding_the_side_panel_frees_its_width_for_the_body() {
    use crate::ui::tags::layout::RAIL;
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    // Leave a medium page beside the library. At 1280 the aside is a drawer.
    let size = [1440.0, 900.0];
    let Some(mut h) = super::gate::renderer(size, 1.0) else {
        return;
    };
    let dir = temp("fold");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    app.frame.aside_folded = false;
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app);
    let check_number = |h: &Headless, form: [f32; 4]| {
        let label = h.scene.find("Speed##label").unwrap().0;
        let number = h.scene.find("##tag-form>##v-0").unwrap().0;
        let edge = if form[2] - form[0] < 720.0 { 208.0 } else { 248.0 };
        assert!((number[0] - form[0] - edge).abs() < 0.5, "control column: {form:?} {number:?}");
        assert!(number[1] < label[3] && number[3] > label[1], "beside: {label:?} {number:?}");
    };
    let open = app.tag_views.live.drawn;
    let bar = open.path_bar.expect("the path bar");
    assert_eq!(Class::of(bar[2] - bar[0]), Class::Medium, "the page beside the library");
    let (form, aside) = (open.form.expect("the form"), open.aside.expect("the side panel on a medium page"));
    check_number(&h, form);
    assert!(open.rail.is_none(), "no rail beside an open panel: {open:?}");
    let (fold, _) = h.scene.find("##tag-aside-fold").expect("the fold on the panel's head");
    let offset = crate::ui::tags::grid::head_inset(fold[3] - fold[1]);
    assert!((fold[1] - aside[1] - offset).abs() < 0.5, "the fold follows the preview head: {fold:?} {aside:?}");
    assert!(fold[2] <= aside[2] + 0.5 && fold[0] >= aside[0], "inside the panel: {fold:?} {aside:?}");

    h.step(&mut app, &Step::Click("##tag-aside-fold".into(), crate::script::Button::Left)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(app.frame.aside_folded, "the fold is the user's setting");
    let folded = app.tag_views.live.drawn;
    let shots = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&shots);
    h.screenshot(&mut app, 4, &shots.join("tag-page-folded-1280x800.png")).unwrap();
    assert!(folded.aside.is_none(), "folded: {folded:?}");
    let rail = folded.rail.expect("the rail");
    let wide = folded.form.expect("the form");
    check_number(&h, wide);
    assert!((rail[2] - rail[0] - RAIL).abs() < 0.5 && (rail[2] - aside[2]).abs() < 0.5, "the rail at the right edge: {rail:?}");
    assert!((rail[1] - wide[1]).abs() < 0.5, "the rail's top on the form's: {rail:?} {wide:?}");
    assert!(wide[2] + GRIP <= rail[0] + 0.5, "the form stops before the rail: {wide:?} {rail:?}");
    // Folding gives the form only the room it can use, up to 800.
    assert_eq!(wide[0], form[0]);
    assert!(wide[2] > form[2], "folding widens the form: {form:?} {wide:?}");
    assert!((wide[2] - wide[0] - (rail[0] - GRIP - wide[0]).min(800.0)).abs() < 1.0, "{form:?} {wide:?}");
    for id in ["##tag-aside-unfold", "##tag-rail-preview", "##tag-rail-links", "##tag-rail-history"] {
        let (r, _) = h.scene.find(id).unwrap_or_else(|_| panic!("{id} on the rail"));
        assert!(r[0] >= rail[0] - 0.5 && r[2] <= rail[2] + 0.5, "{id} inside the rail: {r:?} {rail:?}");
    }
    h.step(&mut app, &Step::Click("##tag-aside-unfold".into(), crate::script::Button::Left)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(!app.frame.aside_folded);
    let back = app.tag_views.live.drawn;
    assert_eq!(back.aside.map(|a| a[2] - a[0]), Some(aside[2] - aside[0]), "the panel comes back at its width");
    assert_eq!(back.form, Some(form), "unfolding restores the form");
    check_number(&h, form);
    assert!(back.rail.is_none());
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

/// Tag data's toolbar and Compare (docs/apps/studio/tag-editing.md,
/// "Finding a field" and "Compare"): the toolbar at 1440, 900 and 560
/// (its filters folded into `⋯`); an
/// unsaved change to Speed compared with Saved and then with Disc, each
/// showing the other value and a Revert, and the Revert putting it back.
/// One PNG each in `<temp>/studio-frame-shots/`
/// (`tagdata-toolbar-<w>.png`, `tagdata-compare-saved.png`,
/// `tagdata-compare-disc.png`).
#[test]
fn the_toolbar_and_compare_at_1440_and_900() {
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
        let shown: &[&str] = if w < 700 {
            // Narrow: Unnamed and the lists' buttons in `⋯`.
            &["##field-search", "filter-changed", "tag-compare", "tag-toolbar-more"]
        } else {
            &["##field-search", "filter-changed", "filter-unnamed", "tag-compare"]
        };
        for id in shown {
            assert!(h.scene.find(id).is_ok(), "{w}: the toolbar has {id}");
        }
        h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join(format!("tagdata-toolbar-{w}.png"))).unwrap();
        if w < 700 {
            let at = h.scene.find("tag-toolbar-more").unwrap().1;
            h.mouse(at, false);
            h.step(&mut app, &Step::Click("tag-toolbar-more".into(), crate::script::Button::Left)).unwrap();
            h.frames(&mut app, 3).unwrap();
            h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join(format!("tagdata-toolbar-{w}-menu.png"))).unwrap();
        }
        if w != 1440 {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        // An unsaved change, then Compare with Saved: the old value and a
        // Revert beside the row.
        app.dispatch(Action::Tag(crate::app::TagAction::Write(crate::app::TagWrite {
            tag: crate::app::tag_tests::weap_id(),
            address: crate::app::tag_tests::WEAP,
            bytes: 7.5f32.to_le_bytes().to_vec(),
            label: "speed".into(),
            merge: None,
        })));
        app.dispatch(Action::Tag(crate::app::TagAction::Seal));
        // A changed row offers reset even before Compare is switched on.
        h.frames(&mut app, 3).unwrap();
        let reset = h.scene.find("compare-revert").expect("reset beside the changed field").0;
        let dots = h.scene.items.iter().find(|i| i.label.contains("##row-more") && i.rect[1] == reset[1])
            .expect("the changed field keeps its menu").rect;
        assert_eq!(reset[2], dots[0], "the two action slots touch without overlapping");
        app.tag_fields.compare = Compare::Saved;
        h.frames(&mut app, 4).unwrap();
        assert!(h.scene.find("compare-revert").is_ok(), "Compare Saved: a Revert beside the changed row");
        h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join("tagdata-compare-saved.png")).unwrap();
        app.tag_fields.compare = Compare::Disc;
        h.frames(&mut app, 4).unwrap();
        assert!(h.scene.find("compare-revert").is_ok(), "Compare Disc: a Revert beside the changed row");
        h.screenshot(&mut app, 4, &super::frame_shots::out_dir().join("tagdata-compare-disc.png")).unwrap();
        let at = h.scene.find("compare-revert").unwrap().1;
        h.mouse(at, false);
        h.step(&mut app, &Step::Click("compare-revert".into(), crate::script::Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("compare-revert").is_err(), "Revert puts the disc's value back");
        let _ = std::fs::remove_dir_all(&dir);
    }
    drop(turn);
}
