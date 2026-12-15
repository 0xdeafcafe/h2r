//! The World pick in the side panel (docs/apps/studio/world-pick.md): the
//! Inspector's head names what a click in the World picked, its facts and
//! its links, over the picked tag's editable chain (`inspector::draw`); the
//! Outliner lists it with what is under it, a row each, and a row's click
//! selects that one instead.

use agent_proto_render::PickRecord;
use dear_imgui_rs::Ui;

use super::controls;
use crate::app::bsp_areas::AreaAction;
use crate::app::{Action, App};
use crate::theme;

/// Facts in one label column: `(label, value)`.
fn facts(ui: &Ui, rows: &[(&str, String)]) {
    let labels: Vec<(&str, &str)> = rows.iter().map(|(l, _)| (*l, "")).collect();
    let column = controls::section_column(ui, &labels);
    for (label, value) in rows {
        controls::fact_row(ui, label, "", value, column, None);
    }
}

/// The Inspector's head for the World pick. True when it drew and the
/// pick has no tag, so nothing else follows it.
pub(super) fn inspector_head(ui: &Ui, app: &mut App) -> bool {
    let Some(p) = app.world_picked().cloned() else {
        return false;
    };
    let r = &p.record;
    theme::section(ui, "Picked in the World");
    controls::note(ui, &p.source.label, Some(theme::TEXT));
    let mut rows: Vec<(&str, String)> = Vec::new();
    rows.push(("Kind", r.pick_kind().map_or_else(|| r.kind.clone(), |k| k.noun().to_owned())));
    if let Some(s) = &r.shader {
        rows.push(("Shader", s.clone()));
    }
    if let Some(d) = &r.definition {
        rows.push(("Tag", d.clone()));
    }
    if let Some((d, n)) = p.source.definition {
        rows.push(("Definition", format!("{d}, {n} placement{}", if n == 1 { "" } else { "s" })));
    }
    if let Some(part) = r.part {
        rows.push(("Part", part.to_string()));
    }
    if let Some(s) = &r.source {
        rows.push(("Made by", s.clone()));
    }
    if let Some(n) = r.placement {
        rows.push(("Placement", n.to_string()));
    }
    if let Some(o) = &r.owner {
        rows.push(("On object", o.clone()));
    }
    if let Some(m) = r.marker {
        rows.push(("Marker", m.to_string()));
    }
    if r.transparent {
        rows.push(("Drawn", "transparent".into()));
    }
    rows.push(("Pick ID", r.key.clone()));
    facts(ui, &rows);
    if let Some(t) = p.source.area {
        if controls::action(ui, "Edit geometry", "world-pick-edit") {
            app.dispatch(Action::Area(AreaAction::Edit(t)));
        }
        ui.same_line();
        if controls::action(ui, "Frame", "world-pick-frame") {
            app.frame_area(t);
        }
    }
    let named = r.shader.as_ref().or(r.definition.as_ref());
    if p.source.tag.is_none() {
        match named {
            Some(name) => controls::note(
                ui,
                &format!("{name} is not a tag of this map: a shared cache holds it, or the map was rebuilt since"),
                None,
            ),
            None => controls::note(ui, "No tag stands behind it", None),
        }
    }
    p.source.tag.is_none()
}

/// The Outliner's rows for the World pick: the picked record, then what is
/// under it; a click selects a row.
pub(super) fn outliner_rows(ui: &Ui, app: &mut App) {
    let Some(p) = app.world_picked().cloned() else {
        return;
    };
    theme::group_header(ui, "In the World");
    let all: Vec<PickRecord> = std::iter::once(p.record.clone()).chain(p.under.iter().cloned()).collect();
    let mut chosen = None;
    for (i, r) in all.iter().enumerate() {
        let label = if i == 0 { p.source.label.as_str() } else { r.label.as_str() };
        let clicked = ui.selectable_config(format!("{label}###world-pick-{}", r.key)).selected(i == 0).build();
        if clicked && i > 0 {
            chosen = Some(i);
        }
    }
    if let Some(i) = chosen {
        let record = all[i].clone();
        let under = all.into_iter().filter(|r| r.key != record.key).collect();
        app.select_world_pick(record, under);
    }
}
