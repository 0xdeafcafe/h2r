//! The states that draw the glyphs the fonts have in place of the ones
//! they lack (`ui_text_uses_only_glyphs_the_fonts_have`), one PNG each in
//! `<temp>/studio-frame-shots/glyph-*.png`: the save receipt's ok, warning
//! and fail lines (check, alert triangle, close), a kept point in
//! the History pane (its pin), the inspector asking about shared bytes (copy),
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

/// The weapon's page in front on its `lens` tab.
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
fn the_save_receipt_shows_its_ok_warning_and_fail_lines() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else { return };
    let dir = temp("receipt");
    let (mut app, ..) = crate::app::tag_tests::app(&dir);
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app, "data");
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
    shot(&mut h, &mut app, "receipt");
    for id in ["Show in Changes", "Export map", "Save again", "tag-receipt-close"] {
        assert!(drew(&h, id), "the receipt band draws {id}");
    }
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
fn the_inspector_asks_about_shared_bytes() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    // Tall, so the placement's Properties reach its Referenced tag.
    let Some(mut h) = super::gate::renderer([1280.0, 1600.0], 1.0) else { return };
    let dir = temp("shared");
    let (mut app, ..) = crate::app::tag_tests::opened_with_registry(&dir, crate::app::tag_tests::map(), crate::app::tag_tests::registry());
    h.frames(&mut app, 4).unwrap();
    app.dispatch(Action::Select(Some((scenario_edit::BlockKind::Weapons, 0))));
    h.frames(&mut app, 4).unwrap();
    let (tag, _) = app
        .session
        .scenario()
        .and_then(|s| crate::app::tag_api::placement_root(s, scenario_edit::BlockKind::Weapons, 0))
        .expect("the fixture's first weapon has a tag");
    let action = crate::app::tag_doc::TagAction::SetString { tag, address: 0, text: "x".into(), label: "name".into() };
    let why = format!(
        "{} 0x40 is in data this tag shares with objects\\test\\blaster_twin, objects\\test\\blaster_old: an edit here changes them too",
        crate::app::tag_doc::SHARED_PREFIX
    );
    assert!(app.hold_shared(crate::app::edit_target::TagsOf::Open, &action, &why));
    h.frames(&mut app, 2).unwrap();
    if !drew(&h, "inspector-shared-both") && h.scene.find("Referenced tag").is_ok() {
        h.step(&mut app, &Step::Click("Referenced tag".into(), Button::Left)).unwrap();
        h.frames(&mut app, 4).unwrap();
    }
    shot(&mut h, &mut app, "shared-inspector");
    assert!(drew(&h, "inspector-shared-both"), "the inspector asks Edit both");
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
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1280.0, 800.0], 1.0) else { return };
    let dir = temp("table");
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir, ten_parts(), crate::app::tag_tests::registry());
    h.frames(&mut app, 4).unwrap();
    open_weapon(&mut h, &mut app, "data");
    // The tag's page has a view of its own from here.
    let shown = crate::fields::table::View { table: true, ..Default::default() };
    app.tag_fields.form.set_table(crate::app::tag_tests::weap_id(), "parts", shown);
    app.tag_fields.form.set_open(crate::app::tag_tests::weap_id(), "parts", true);
    h.frames(&mut app, 4).unwrap();
    let head = |h: &Headless| h.scene.items.iter().find(|i| i.label.contains("Value") && i.label.contains("##head")).map(|i| i.label.clone());
    let value = head(&h).expect("the table's Value column");
    // Twice: ascending, then descending.
    for _ in 0..2 {
        let label = head(&h).unwrap_or_else(|| value.clone());
        h.step(&mut app, &Step::Click(label, Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
    }
    shot(&mut h, &mut app, "table-sorted");
    let label = head(&h).expect("the Value column");
    assert!(label.contains('\u{2193}') || label.contains('\u{2191}'), "the sorted column has its arrow: {label}");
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
/// time, so open-ended items on its timeline (the legend's `~`), its
/// Script events unfolded on that event (`>`); then a scene with actors,
/// one possessed (`• live`).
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

    // The late event: the playhead on it, Script events unfolded, the row
    // in view; the legend over the tracks says what open-ended means.
    app.cinematic_select(&late_scene).unwrap();
    let i = app.cinematics.row().and_then(|r| r.timeline.events.iter().position(|e| e.after_open)).unwrap();
    let tick = app.cinematics.row().map(|r| r.timeline.events[i].tick).unwrap();
    super::cine_shots::call(&mut app, "cinematic.scrub", serde_json::json!({"name": late_scene, "tick": tick}));
    h.frames(&mut app, 6).unwrap();
    if !drew(&h, "##cine-event-") {
        h.step(&mut app, &Step::Click("Script events".into(), Button::Left)).unwrap();
        h.frames(&mut app, 4).unwrap();
    }
    shot(&mut h, &mut app, "late-event");
    assert!(drew(&h, "##tl-legend-open"), "{late_scene}: the legend for open-ended items");
    assert!(drew(&h, &format!("##cine-event-{i}")), "{late_scene}: its late event's row");

    // A possessed actor.
    app.cinematic_select(&cast).unwrap();
    super::cine_shots::call(&mut app, "cinematic.scrub", serde_json::json!({"name": cast, "tick": 0}));
    let actor = app.cinematics.piece().and_then(|p| p.actors.first()).map(|a| a.name.clone()).unwrap();
    app.cinematics.possessed =
        Some(crate::app::cinematics::take::Possession { actor: actor.clone(), unit: "e1230004".into(), ai: false });
    h.frames(&mut app, 6).unwrap();
    // The outline's Actors come after the scenes: scroll down to them.
    for _ in 0..30 {
        if h.scene.find(&format!("##doc-actor-{actor}")).is_ok_and(|(r, _)| r[3] < 1000.0 - 300.0) {
            break;
        }
        let Ok((r, _)) = h.scene.find("win:##cine-outline") else { break };
        h.mouse([(r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5], false);
        h.step(&mut app, &Step::Wheel(-3.0)).unwrap();
        h.frames(&mut app, 1).unwrap();
    }
    shot(&mut h, &mut app, "live");
    assert!(drew(&h, &format!("##doc-actor-{actor}")), "{cast}: the actor's row");
    app.cinematics.possessed = None;
    let _ = std::fs::remove_dir_all(&dir);
    drop(turn);
}
