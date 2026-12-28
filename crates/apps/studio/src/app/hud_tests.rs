//! The HUD tool's commands without a window, over `hud_edit`'s invented
//! map (no game data).
use std::path::PathBuf;

use hud_edit::{Mode, Value, WidgetKey, WidgetKind};

use crate::app::{Action, Answer, App, ToolKind};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(tag: &str) -> (Temp, PathBuf, App) {
    let dir = std::env::temp_dir().join(format!("h2studio-hud-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hudtest.map");
    std::fs::write(&path, hud_edit::fixture::build().0).unwrap();
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.dispatch(Action::OpenSource(path.clone()));
    app.dispatch(Action::SetTool(ToolKind::Hud));
    app.dispatch(Action::HudOpenMap("hudtest".into()));
    (Temp(dir), path, app)
}

const STRAY: WidgetKey = WidgetKey {
    kind: WidgetKind::Bitmap,
    index: 2,
};

#[test]
fn a_map_opens_with_its_first_hud_shown() {
    let (_t, _, mut app) = open("open");
    let s = app.hud.session.as_ref().unwrap();
    assert_eq!(s.huds.len(), 2);
    assert_eq!(s.hud().unwrap().name, "invented\\hud\\player");
    assert!(app.title().contains("hudtest"), "{}", app.title());
    // Clicking the panel's pixels finds it; the warning names the stray.
    assert_eq!(
        app.hud.widget_at([60.0, 410.0]),
        Some(WidgetKey {
            kind: WidgetKind::Bitmap,
            index: 0
        })
    );
    assert_eq!(app.hud.widget_at([300.0, 300.0]), None);
    let shot = app.hud.shot().unwrap();
    assert!(shot.findings.iter().any(|f| f.widgets.contains(&(0, STRAY))));
}

#[test]
fn hidden_counts_keep_their_placement_but_cannot_be_picked_on_the_picture() {
    let (_t, _, mut app) = open("gated");
    let count = WidgetKey { kind: WidgetKind::Text, index: 0 };
    let at = [66.0, 48.0];
    assert!(app.hud.state.gate);
    assert_eq!(app.hud.widget_at(at), Some(count));
    let mut st = app.hud.state.clone();
    st.grenade = hud_edit::state::Grenade::Plasma;
    app.dispatch(Action::HudState(Box::new(st.clone())));
    assert_eq!(app.hud.widget_at(at), None);
    let shot = app.hud.shot().unwrap();
    let hidden = shot.picture.placed.iter().find(|p| p.key == count).unwrap();
    assert!(!hidden.drawn && hidden.rect.is_some());
    st.gate = false;
    app.dispatch(Action::HudState(Box::new(st)));
    assert_eq!(app.hud.widget_at(at), Some(count));
}

#[test]
fn a_loose_hud_map_keeps_its_local_source_and_uses_the_disc_fallback() {
    let (temp, path, mut app) = open("shared-fallback");
    let disc = temp.0.join("halo2");
    let maps = disc.join("maps");
    std::fs::create_dir_all(maps.join("fonts")).unwrap();
    std::fs::write(maps.join("shared.map"), b"shared cache fixture").unwrap();
    std::fs::write(maps.join("fonts/font_table.txt"), b"fixture.font\n").unwrap();
    app.set_halo2_fallback(Some(disc));
    app.dispatch(Action::HudOpenMap("hudtest".into()));
    let session = app.hud.session.as_ref().unwrap();
    assert_eq!(session.source.path, path);
    assert_eq!(session.source.region, None);
    assert_eq!(session.source.shared, Some(maps.clone()));
    assert!(session.fonts_found(), "the HUD must look for fonts at its shared-cache source");

    // An explicit shared source takes priority over the application's default,
    // while resolved package bytes and their save location stay unchanged.
    let own = scenario_edit::MapSource {
        bytes: Some(std::sync::Arc::from(&b"local bytes"[..])),
        ..scenario_edit::MapSource::file(&path).with_shared(Some(maps))
    };
    assert_eq!(app.hud_source(own.clone()), own);
}

#[test]
fn opening_a_loose_hud_map_retains_the_previously_opened_retail_source() {
    let (temp, path, mut app) = open("remember-shared-source");
    let maps = temp.0.join("retail-maps");
    std::fs::create_dir_all(maps.join("fonts")).unwrap();
    std::fs::write(maps.join("shared.map"), hud_edit::fixture::build().0).unwrap();
    std::fs::write(maps.join("fonts/font_table.txt"), b"fixture.font\n").unwrap();
    // This is the ordinary source.open/startup --disc flow, without a card
    // or preview call explicitly configuring set_halo2_fallback.
    app.dispatch(Action::OpenSource(maps.clone()));
    assert_eq!(app.halo2_fallback, Some(maps.clone()));
    app.dispatch(Action::OpenSource(path.clone()));
    app.dispatch(Action::HudOpenMap("hudtest".into()));
    let session = app.hud.session.as_ref().unwrap();
    assert_eq!(session.source.path, path);
    assert_eq!(session.source.region, None);
    assert_eq!(session.source.shared, Some(maps));
    assert!(session.fonts_found());
}

#[test]
fn play_resolves_the_retained_disc_after_opening_a_derived_map() {
    let (temp, path, mut app) = open("remember-play-disc");
    let disc = temp.0.join("retail-disc");
    let maps = disc.join("maps");
    std::fs::create_dir_all(&maps).unwrap();
    std::fs::write(disc.join("DEFAULT.XBE"), b"invented executable").unwrap();
    std::fs::write(maps.join("shared.map"), hud_edit::fixture::build().0).unwrap();
    app.dispatch(Action::OpenSource(maps));
    app.dispatch(Action::OpenSource(path.clone()));
    assert_eq!(app.play_disc(), Some(disc));
    assert_eq!(app.source().and_then(crate::play::launch::source_disc), None,
        "using the retained disc does not turn the derived map into a retail map");
    assert!(matches!(app.source(), Some(editor_core::MapSource::Loose(file)) if file == &path));
}

#[test]
fn a_drag_is_one_undo_step_and_marks_the_tool_dirty() {
    let (_t, _, mut app) = open("drag");
    app.dispatch(Action::HudSelect(Some(STRAY)));
    for (i, x) in [41, 45, 60].into_iter().enumerate() {
        app.dispatch(Action::HudMove(STRAY, (x, -48), i > 0));
    }
    assert!(app.tool_dirty(ToolKind::Hud));
    assert!(app.title().starts_with("* "), "{}", app.title());
    assert_eq!(app.hud.offset(STRAY), Some((60, -48)));
    assert!(app.can_undo());
    app.dispatch(Action::Undo);
    assert_eq!(app.hud.offset(STRAY), Some((40, -48)));
    assert!(!app.tool_dirty(ToolKind::Hud));
    app.dispatch(Action::Redo);
    assert_eq!(app.hud.offset(STRAY), Some((60, -48)));
    // A field edit, then the state: half screen shows the half offsets.
    app.dispatch(Action::HudSet(STRAY, "anchor".into(), Value::Int(3), false));
    assert_eq!(app.hud.session.as_ref().unwrap().history().count(), 2);
    let mut st = app.hud.state.clone();
    st.mode = Mode::Half;
    app.dispatch(Action::HudState(Box::new(st)));
    assert_eq!(app.hud.offset(STRAY), Some((20, -24)));
}

#[test]
fn opening_another_map_asks_about_unsaved_edits_and_save_as_writes() {
    let (t, _, mut app) = open("save");
    app.dispatch(Action::HudMove(STRAY, (40, -60), false));
    app.dispatch(Action::HudOpenMap("hudtest".into()));
    assert_eq!(app.pending_tool(), Some(ToolKind::Hud));
    let out = t.0.join("out.map");
    app.resolve(Answer::SaveAs(out.clone()));
    assert!(out.exists());
    assert!(!app.tool_dirty(ToolKind::Hud));
    assert!(app.pending().is_none(), "the open went ahead");
    // The saved map opens with the edit.
    app.dispatch(Action::OpenSource(out));
    app.dispatch(Action::HudOpenMap("out".into()));
    assert_eq!(app.hud.offset(STRAY), Some((40, -60)));
}

/// The generic field panel's writes are HUD edits: the widget changes,
/// the field panel's document shows it, one undo puts both back, and a
/// write outside the widget's record is refused.
#[test]
fn tag_data_panel_writes_are_hud_edits() {
    use crate::app::TagWrite;
    let (_t, _, mut app) = open("panel");
    app.dispatch(Action::HudSelect(Some(STRAY)));
    let s = app.hud.session.as_ref().unwrap();
    let hud = s.current.unwrap();
    let at = s.hud().unwrap().widget(STRAY).unwrap().address;
    // The registry names the stray's element from the nhdt definition.
    let (element, layout) = app.hud.fields.resolve(hud, &[(0x08, 2)]).unwrap();
    assert_eq!(element, at);
    let anchor = layout.fields.iter().find(|f| f.offset == 0x1c).unwrap();
    // Which layout came back, and what the built-in registry has there,
    // when the name is not the definition's.
    let builtin = tags::registry::Registry::builtin()
        .group(map::FourCC(*b"nhdt"))
        .and_then(|l| l.field_at(0x08))
        .and_then(|f| match &f.kind {
            tags::registry::Kind::Block(c) => Some((c.name.clone(), c.field_at(0x1c)?.name.clone())),
            _ => None,
        });
    assert_eq!(
        (anchor.name.as_str(), anchor.named),
        ("anchor", true),
        "layout {:?} of a tag of group {:?}; the built-in nhdt bitmap block: {builtin:?}; \
         this build's definitions have nhdt: {}",
        layout.name,
        app.hud.fields.tag(hud).map(|t| t.group),
        tags::defs::Defs::builtin().group(map::FourCC(*b"nhdt")).is_some()
    );
    let write = |address: u32, bytes: Vec<u8>| {
        Action::HudWrite(TagWrite {
            tag: hud,
            address,
            bytes,
            label: "offset_full".into(),
            merge: Some(1),
        })
    };
    app.dispatch(write(at + 0x34, 12i16.to_le_bytes().to_vec()));
    assert_eq!(app.hud.offset(STRAY), Some((12, -48)));
    assert_eq!(app.hud.fields.read(hud, at + 0x34, 2).unwrap(), 12i16.to_le_bytes());
    assert!(app.tool_dirty(ToolKind::Hud));
    assert!(app.can_undo());
    app.dispatch(Action::Undo);
    assert_eq!(app.hud.offset(STRAY), Some((40, -48)));
    assert_eq!(app.hud.fields.read(hud, at + 0x34, 2).unwrap(), 40i16.to_le_bytes());
    assert!(!app.tool_dirty(ToolKind::Hud));
    // Outside every widget: refused, logged, nothing changes.
    app.dispatch(write(at + 0x1000, vec![1]));
    assert!(!app.tool_dirty(ToolKind::Hud));
}

/// A finding on the HUD shown is one row of Problems and the same text the
/// HUD's own list draws; the header's count is the rows of the HUD tool.
#[test]
fn a_hud_finding_is_one_problems_row_with_the_huds_text() {
    use crate::api::checks::{CHECKS, ContentCheck};
    use crate::app::Doc;
    let (_t, _, mut app) = open("problems");
    let run = CHECKS.iter().find(|c| c.name == "hud.check").unwrap().run;
    let only_hud = [ContentCheck { area: "hud", name: "hud.check", run }];
    app.refresh_problems_over(Some("hud"), &only_hud);
    let texts: Vec<String> = app.hud.shot().unwrap().findings.iter().map(|f| f.text.clone()).collect();
    assert!(!texts.is_empty());
    let rows: Vec<String> = app.problems.of(Some("hud")).map(|p| p.message.clone()).collect();
    let mut sorted = texts.clone();
    sorted.sort();
    let mut got = rows.clone();
    got.sort();
    assert_eq!(got, sorted);
    assert_eq!(app.doc_problem_count(Doc::Hud), texts.len());
}
