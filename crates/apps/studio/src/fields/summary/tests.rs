use super::*;
use crate::app::{App, shell_tests::Temp, tag_tests};
use scenario_edit::fixture::{INDEX, META, META_FILE, put};
use tags::registry::Registry;

/// Replace the fixture's blaster in its own slot. Leave room beyond the
/// collection for a whole built-in layout and its first list element.
fn fixture(group: [u8; 4], name: &str, registry: &'static Registry, write: impl FnOnce(&mut [u8], &Layout)) -> (Temp, App) {
    let dir = Temp::new(name);
    let mut bytes = tag_tests::map();
    let group = FourCC(group);
    let layout = registry.group(group).unwrap();
    let entry = INDEX + 32 + 4 * 12 + 2 * 16;
    put(&mut bytes, INDEX + 32 + 2 * 12, group.as_u32());
    put(&mut bytes, entry, group.as_u32());
    put(&mut bytes, entry + 8, META + 0x1300);
    put(&mut bytes, entry + 12, 0x800);
    let body = &mut bytes[META_FILE + 0x1300..][..0x800];
    body.fill(0);
    body[..layout.size as usize].copy_from_slice(&layout.blank());
    write(body, layout);
    let (app, ..) = tag_tests::app_with_registry(&dir.0, bytes, registry);
    (dir, app)
}

fn offset(layout: &Layout, name: &str) -> usize {
    layout.fields.iter().find(|f| f.name == name).unwrap().offset as usize
}

fn weapon(name: &str) -> (Temp, App) {
    fixture(*b"weap", name, Registry::builtin(), |b, l| {
        let magazines = offset(l, "magazines");
        let Kind::Block(mag) = &l.field_at(magazines as u32).unwrap().kind else { panic!("magazines") };
        put(b, magazines, 1);
        put(b, magazines + 4, META + 0x1800);
        put(b, 0x500 + offset(mag, "rounds_total_maximum"), 24 | 4 << 16);
        put(b, offset(l, "autoaim_angle"), 1f32.to_radians().to_bits());
        put(b, offset(l, "autoaim_range"), 10f32.to_bits());
    })
}

fn facts(app: &App, paths: &[&str]) -> Facts {
    let tag = tag_tests::weap_id();
    let doc = &app.tags;
    let (at, layout) = doc.resolve(tag, &[]).unwrap();
    let rows = row::rows(doc, tag, at, &layout, &PanelState::default().context(""));
    let (named, _) = row::split(&rows);
    let facts = Root { doc, tag, at, rows: &named }.facts(doc.tag(tag).unwrap().group, |_| None);
    assert_eq!(facts.tiles.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), paths);
    for path in paths {
        tag_api::field_focus(doc, tag, path).unwrap();
    }
    facts
}

#[test]
fn tag_data_summary_weapon() {
    let (_dir, app) = weapon("summary-weapon");
    let facts = facts(&app, &[
        "weapon_class", "magazines[0].rounds_loaded_maximum", "autoaim_angle",
        "magnification_levels", "triggers", "barrels",
    ]);
    assert_eq!(facts.tiles[1].value, "4 × 6");
    assert_eq!(facts.tiles[2].value, "1.00° · 10 wu");
}

#[test]
fn tag_data_summary_missing_paths_are_omitted() {
    let dir = Temp::new("summary-missing");
    let (app, ..) = tag_tests::app(&dir.0);
    let facts = facts(&app, &[]);
    assert_eq!((facts.set, facts.total), (4, 4));
}

#[test]
fn tag_data_summary_biped() {
    let (_dir, app) = fixture(*b"bipd", "summary-biped", Registry::builtin(), |b, l| {
        put(b, offset(l, "default_team"), 3);
        put(b, offset(l, "camera_field_of_view"), 70f32.to_radians().to_bits());
    });
    let facts = facts(&app, &["model", "default_team", "bounding_radius", "camera_field_of_view", "seats", "weapons"]);
    assert_eq!(facts.tiles[1].value, "Covenant");
    assert_eq!(facts.tiles[3].value, "70°");
}

#[test]
fn tag_data_summary_style() {
    let (_dir, app) = fixture(*b"styl", "summary-style", Registry::builtin(), |b, l| {
        for name in ["behaviors_1", "behaviors_2", "behaviors_3", "behaviors_5"] {
            put(b, offset(l, name), u32::MAX);
        }
        put(b, offset(l, "behaviors_4"), (1 << 14) - 1);
    });
    let facts = facts(&app, &["attitude", "combat_status_decay_options", "behaviors_1", "special_movement"]);
    assert_eq!(facts.tiles[2].value, "113 of 131");
}

#[test]
fn tag_data_summary_sound() {
    let (_dir, app) = fixture(*b"snd!", "summary-sound", Registry::builtin(), |b, l| {
        put(b, offset(l, "max_play_time"), 1350);
    });
    let facts = facts(&app, &["sound_class", "sample_rate", "encoding", "compression", "pitch_range_count", "max_play_time"]);
    assert_eq!(facts.tiles[5].value, "1350 ms");
}

#[test]
fn tag_data_summary_bitmap() {
    let (_dir, app) = fixture(*b"bitm", "summary-bitmap", Registry::builtin(), |b, l| {
        put(b, offset(l, "requested_mips"), 5);
    });
    let facts = facts(&app, &["texture_layout", "image_usage", "import_format", "requested_mips", "sequences", "images"]);
    assert_eq!(facts.tiles[3].value, "5");
}

#[test]
fn tag_data_summary_effect() {
    let (_dir, app) = fixture(*b"effe", "summary-effect", Registry::builtin(), |b, l| {
        put(b, offset(l, "never_play_distance"), 120f32.to_bits());
    });
    let facts = facts(&app, &["events", "locations", "loop_start_event", "looping_sound", "always_play_distance", "never_play_distance"]);
    assert_eq!(facts.tiles[5].value, "120 wu");
}

#[test]
fn tag_data_summary_track() {
    let (_dir, app) = fixture(*b"trak", "summary-track", Registry::builtin(), |b, l| {
        let points = offset(l, "control_points");
        put(b, points, 9);
        put(b, points + 4, META + 0x1800);
    });
    let facts = facts(&app, &["control_points"]);
    assert_eq!((facts.set, facts.total), (1, 2));
    assert_eq!(facts.tiles[0].value, "9");
}

#[test]
fn tag_data_summary_automatic_lists_references_and_four_set_scalars() {
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let reg = REGISTRY.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("automatic", "\
group trak 0x38
  0x0 tagref empty
  0x8 tagref target
  0x10 block points 0x4 align 4
    0x0 u32 index
  0x18 block paths 0x4 align 4
    0x0 u32 index
  0x20 u32 zero
  0x24 u32 a
  0x28 u32 b
  0x2c u32 c
  0x30 u32 d
  0x34 u32 e
").unwrap();
        Registry::build(&schema, &defs)
    });
    let (_dir, app) = fixture(*b"trak", "summary-automatic", reg, |b, _| {
        put(b, 8, FourCC(*b"itmc").as_u32());
        put(b, 12, scenario_edit::fixture::id(3).0);
        for at in (0x24..0x38).step_by(4) {
            put(b, at, 1);
        }
    });
    let facts = facts(&app, &["points", "paths", "target", "a", "b", "c", "d"]);
    assert_eq!((facts.set, facts.total), (6, 10));
    assert_eq!(facts.tiles[2].value, "1");
}

use crate::app::{Action, Doc, frame::{Link, Scope}};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use dear_imgui_rs::Key;

fn open(h: &mut Headless, app: &mut App) {
    let tag = tag_tests::weap_id();
    app.frame.world_beside = Some(false);
    h.studio.tags.panel.summary.open = true;
    h.step(app, &Step::Wait(4)).unwrap();
    let address = app.tag_address(tag).unwrap();
    app.frame.chain.restore(None);
    app.frame.chain.hop(Link { address, lens: "data".into(), selection: None, scope: Scope::Everywhere });
    h.step(app, &Step::Wait(2)).unwrap();
    if app.front_doc() != Some(Doc::Tag(tag)) {
        app.dispatch(Action::OpenDoc(Doc::Tag(tag)));
    }
    crate::api::Api::new().call(app, "tag.view", serde_json::json!({"tag": tag.0, "tab": "data"})).unwrap();
    h.step(app, &Step::Wait(6)).unwrap();
}

fn click(h: &mut Headless, app: &mut App, label: &str) {
    h.step(app, &Step::Click(label.into(), Button::Left)).unwrap();
}

fn landed(h: &Headless, app: &App, path: &str) {
    let panel = &h.studio.tags.panel;
    let selected = panel.selected.as_ref().unwrap();
    assert_eq!(selected.path, path);
    let focus = tag_api::field_focus(&app.tags, tag_tests::weap_id(), path).unwrap();
    assert_eq!(selected.address, focus.address);
    let index = panel.drawn.iter().position(|r| r.path == path).expect("target row drawn");
    let y = panel.drawn_y[index];
    let form = app.tag_views.live.drawn.form.unwrap();
    assert!(form[1] <= y && y < form[3], "{path} at {y} outside {form:?}");
    assert!(app.tag_views.live.scroll.form > 0.0);
}

#[test]
fn tag_data_summary_jump_opens_the_magazine_and_scrolls_to_rounds() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1100.0, 800.0], 1.0) else { return };
    let (_dir, mut app) = weapon("summary-jump");
    open(&mut h, &mut app);
    click(&mut h, &mut app, "###summary-magazines[0].rounds_loaded_maximum");
    landed(&h, &app, LOADED);
    assert!(app.tag_fields.form.is_open(tag_tests::weap_id(), "magazines"));
}

/// The facts are the cursor's as the rows are: Down reaches one, and
/// Return goes to its field.
#[test]
fn tag_data_summary_enter_reveals_an_inherited_field() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1100.0, 800.0], 1.0) else { return };
    let (_dir, mut app) = fixture(*b"bipd", "summary-enter", Registry::builtin(), |_, _| {});
    open(&mut h, &mut app);
    let tag = tag_tests::weap_id();
    let at = app.tags.resolve(tag, &[]).unwrap().0;
    h.studio.tags.panel.cursor.choose(Place::Section(at, format!("{SECTION}.model")));
    h.studio.tags.panel.cursor_from_keys();
    h.step(&mut app, &Step::Key(Key::DownArrow, 1)).unwrap();
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    h.step(&mut app, &Step::Wait(3)).unwrap();
    landed(&h, &app, "default_team");
}

#[test]
fn tag_data_summary_changed_filters_the_whole_tag() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else { return };
    let dir = Temp::new("summary-changed");
    let (mut app, ..) = tag_tests::app(&dir.0);
    let action = tag_api::set_field(&app.tags, tag_tests::weap_id(), "speed", &serde_json::json!(4.0)).unwrap();
    app.dispatch(Action::Tag(action));
    open(&mut h, &mut app);
    assert!(!app.tag_fields.changed);
    click(&mut h, &mut app, "1 changed###summary-changed");
    assert!(app.tag_fields.changed);
    assert!(!app.tag_views.live.find.hidden);
    assert!(!h.studio.tags.search_drawn.rows.is_empty());
}

#[test]
fn tag_data_summary_inherited_layer_starts_folded_and_opens_on_click() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1100.0, 800.0], 1.0) else { return };
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("layers", "\
struct item 0x4
  0x0 f32 speed
group weap 0x8
  0x0 struct item item
  0x4 u32 magnification_levels
").unwrap();
        Registry::build(&schema, &defs)
    });
    let dir = Temp::new("summary-layer");
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, tag_tests::map(), registry);
    let action = tag_api::set_field(&app.tags, tag_tests::weap_id(), "speed", &serde_json::json!(5.0)).unwrap();
    app.dispatch(Action::Tag(action));
    open(&mut h, &mut app);
    let drawn = |h: &Headless, path: &str| h.studio.tags.panel.drawn.iter().any(|d| d.path == path);
    assert!(drawn(&h, "magnification_levels"));
    assert!(!drawn(&h, "speed"));
    click(&mut h, &mut app, "Item###section-");
    assert!(drawn(&h, "speed"));
}
