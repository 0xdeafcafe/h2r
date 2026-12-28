//! The states that draw the glyphs the fonts have in place of the ones
//! they lack (`ui_text_uses_only_glyphs_the_fonts_have`), one PNG each in
//! `<temp>/studio-frame-shots/glyph-*.png`: a partial save in Changes
//! (error and more), a kept point in
//! the History pane (its pin), the tag form asking about shared bytes (copy),
//! a sorted element table (the arrows), and on disc cutscenes an unfolded
//! event row at least at its time (`>`) under the timeline's legend for
//! open-ended items (`~`), and a possessed actor (`• live`). Each
//! test asserts only that its state was drawn; the pictures are for a
//! person to judge. The cutscene states need `disc/halo2.iso` or
//! `$H2_DISC`; without it that test passes without a look.
use super::*;
use crate::app::tag_changes::SaveReceipt;
use crate::app::{Action, App, Doc};
use crate::script::{Button, Step};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h2studio-glyph-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn shot(h: &mut Headless, app: &mut App, name: &str) -> std::path::PathBuf {
    let dir = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("glyph-{name}.png"));
    h.screenshot(app, 4, &path).unwrap();
    eprintln!("{}", path.display());
    path
}

fn drew(h: &Headless, part: &str) -> bool {
    h.scene.items.iter().any(|i| i.label.contains(part))
}

/// The weapon's page in front with the requested view.
fn open_weapon(h: &mut Headless, app: &mut App, lens: &str) {
    app.frame.world_beside = Some(false);
    let key = ::tags::repo::TagKey::new(map::FourCC(*b"weap"), "objects\\test\\blaster");
    app.frame.chain.restore(None);
    app.frame.chain.hop(crate::app::frame::Link {
        address: crate::app::graph::Address::tag(&key),
        lens: lens.into(),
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

#[test]
fn the_save_outcome_opens_the_partial_save_actions_in_changes() {
    use super::package_shots::click;

    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else { return };
    let dir = temp("receipt");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app, "data");
    app.frame.aside_folded = true;
    app.set_save_receipt(SaveReceipt {
        package: "tag-b".into(),
        reach: "this map only".into(),
        applied: 3,
        skipped: vec!["p-0003 (speed of weap:blaster): expected 0, map has 4".into()],
        needs_export: vec!["weap:blaster parts: grown".into()],
        failed: vec!["weap:blaster mode: the package is read-only".into()],
        elsewhere: vec!["also changed by tag-a (2)".into()],
        change: None,
    });
    h.frames(&mut app, 2).unwrap();
    assert!(h.scene.find("###tag-last-save").is_err());
    click(&mut h, &mut app, "##status-row>###tag-save-outcome");
    assert!(!app.frame.aside_folded);
    h.scene.find("win:###pane-tag-changes").expect("the foot opens Changes");
    assert!(drew(&h, "Saved 3 changes · 1 skipped · 1 to export · 1 failed###tag-last-save"));
    click(&mut h, &mut app, "###tag-last-save");
    shot(&mut h, &mut app, "receipt");
    for action in ["skipped", "export", "retry", "close"] {
        assert!(drew(&h, &format!("###menu-tag-receipt-{action}")), "the last save offers {action}");
    }
    assert!(!drew(&h, "###menu-tag-receipt-history"), "no journal entry to open");
    click(&mut h, &mut app, "###menu-tag-receipt-close");
    assert!(!drew(&h, "###menu-tag-receipt-close"));
    assert!(drew(&h, "###tag-last-save"), "closing the list preserves the outcome");
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

#[test]
fn a_kept_point_shows_in_the_history_pane() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else { return };
    let dir = temp("checkpoint");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    let weapon = crate::app::tag_tests::weap_id();
    app.checkpoint_add(weapon, "before the recoil pass").unwrap();
    app.frame.aside_folded = false;
    open_weapon(&mut h, &mut app, "data");
    h.step(&mut app, &Step::Click("###tag-below-3".into(), Button::Left)).unwrap();
    shot(&mut h, &mut app, "checkpoint");
    assert!(drew(&h, "tag-point-before the recoil pass"), "the point's row");
    assert!(drew(&h, "tag-history-back"), "the button that puts it back");
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

#[test]
fn the_tag_form_asks_about_shared_bytes() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else { return };
    let dir = temp("shared");
    let (mut app, ..) = crate::app::tag_tests::opened_with_registry(&dir, crate::app::tag_tests::map(), crate::app::tag_tests::registry());
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app, "data");
    let tag = crate::app::tag_tests::weap_id();
    let action = crate::app::tag_doc::TagAction::SetString { tag, address: 0, text: "x".into(), label: "name".into() };
    let why = format!(
        "{} 0x40 is in data this tag shares with objects\\test\\blaster_twin, objects\\test\\blaster_old: an edit here changes them too",
        crate::app::tag_doc::SHARED_PREFIX
    );
    assert!(app.hold_shared(crate::app::edit_target::TagsOf::Open, &action, &why));
    h.frames(&mut app, 2).unwrap();
    shot(&mut h, &mut app, "shared-form");
    assert!(drew(&h, "Edit all###tag-shared-both"), "the form warns about both neighbours");
    assert!(drew(&h, "###tag-shared-cancel"));
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

/// [`crate::app::tag_tests::map`] with ten parts, so the list opens as its
/// table: the weapon grows into the free bytes before the next tag.
fn ten_parts() -> Vec<u8> {
    use scenario_edit::fixture::{self, META_FILE, put};
    let mut b = crate::app::tag_tests::map();
    let n = 10usize;
    let tags = fixture::INDEX + 32 + 4 * 12;
    put(&mut b, tags + 2 * 16 + 12, (0x10 + n * 0xc) as u32);
    let w = META_FILE + 0x1100;
    put(&mut b, w + 8, n as u32);
    for i in 0..n {
        let p = w + 0x10 + i * 0xc;
        put(&mut b, p, map::FourCC(*b"itmc").as_u32());
        put(&mut b, p + 4, u32::MAX);
        put(&mut b, p + 8, ((i * 7) % 10) as u32);
    }
    b
}

#[test]
fn a_sorted_element_table_marks_its_column() {
    use crate::app::tag_tests;
    use crate::fields::table::{self, Sort, SortBy};

    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else { return };
    let dir = temp("table");
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir, ten_parts(), crate::app::tag_tests::registry());
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app, "data");
    // The tag's page has a view of its own from here.
    let tag = tag_tests::weap_id();
    let path = "parts";
    let shown = table::View { table: true, ..Default::default() };
    app.tag_fields.form.set_table(tag, path, shown);
    app.tag_fields.form.set_open(tag, path, true);
    h.frames(&mut app, 4).unwrap();
    let parts = crate::app::tag_structure::list(app.shown_tags(), tag, path).unwrap();
    let column = table::default_columns(&parts.child).iter().position(|name| name == "value").unwrap();
    // Index and Title precede the fixture's field columns.
    let value = format!("##head{}", column + 2);
    // Twice: ascending, then descending.
    for descending in [false, true] {
        h.step(&mut app, &Step::Click(value.clone(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.tag_fields.form.table(tag, path).sort, Some(Sort { by: SortBy::Field("value".into()), descending }));
    }
    shot(&mut h, &mut app, "table-sorted");
    let item = h.scene.items.iter().find(|i| i.label.ends_with(&value)).expect("the Value column");
    assert!(item.label.contains('\u{2193}'), "the sorted column has its descending arrow: {}", item.label);
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}

/// Per scene: its events at least at their time, its lines and calls at
/// least at theirs (the timeline's open-ended items), and its actors.
fn late(app: &mut App, scene: &str) -> Option<(usize, usize, usize)> {
    app.cinematic_select(scene).ok()?;
    let events = app.cinematics.row().map_or(0, |r| r.timeline.events.iter().filter(|e| e.after_open).count());
    let p = app.cinematics.piece()?;
    let items = p.lines.iter().filter(|l| l.after_open).count() + p.calls.iter().filter(|c| c.after_open).count();
    Some((events, items, p.actors.len()))
}

/// On the disc's 01b_spacestation: a scene with an event at least at its
/// time, so bars on its timeline that say about; then a scene with actors,
/// one possessed.
#[test]
fn a_cutscene_shows_open_ended_items_a_late_event_and_a_live_actor() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(iso) = super::cine_shots::disc() else { return };
    let dir = temp("cine");
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let paths = super::cine_shots::extract(&iso, &dir, &["01b_spacestation"]);
    let Some(mut h) = super::gate::renderer([1600.0, 1000.0], 1.0) else { return };
    let mut app = super::cine_shots::open(&mut h, &dir, paths[0].as_deref().expect("01b_spacestation on the disc"));
    let mut seen = Vec::new();
    let (mut late_scene, mut cast) = (None, None);
    for scene in super::cine_shots::scenes(&app) {
        let Some((events, items, actors)) = late(&mut app, &scene) else { continue };
        seen.push(format!("{scene}: {events} late events, {items} open-ended items, {actors} actors"));
        if late_scene.is_none() && events > 0 && items > 0 {
            late_scene = Some(scene.clone());
        }
        if cast.is_none() && actors > 0 {
            cast = Some(scene.clone());
        }
    }
    let late_scene = late_scene.unwrap_or_else(|| panic!("no 01b scene with a late event: {seen:#?}"));
    let cast = cast.unwrap_or_else(|| panic!("no 01b scene with actors: {seen:#?}"));

    // The late event, with the playhead on it.
    app.cinematic_select(&late_scene).unwrap();
    let i = app.cinematics.row().and_then(|r| r.timeline.events.iter().position(|e| e.after_open)).unwrap();
    let tick = app.cinematics.row().map(|r| r.timeline.events[i].tick).unwrap();
    super::cine_shots::call(&mut app, "cinematic.scrub", serde_json::json!({"name": late_scene, "tick": tick}));
    h.frames(&mut app, 6).unwrap();
    shot(&mut h, &mut app, "late-event");

    // A possessed actor.
    app.cinematic_select(&cast).unwrap();
    super::cine_shots::call(&mut app, "cinematic.scrub", serde_json::json!({"name": cast, "tick": 0}));
    let actor = app.cinematics.piece().and_then(|p| p.actors.first()).map(|a| a.name.clone()).unwrap();
    app.cinematics.possessed =
        Some(crate::app::cinematics::take::Possession { actor: actor.clone(), unit: "e1230004".into(), ai: false });
    h.frames(&mut app, 6).unwrap();
    shot(&mut h, &mut app, "live");
    assert!(drew(&h, &format!("{actor}###cine-row-person-0")), "{cast}: the actor's row");
    app.cinematics.possessed = None;
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}
