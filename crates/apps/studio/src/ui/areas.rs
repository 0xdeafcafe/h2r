//! The BSP area picker (docs/editor/modeling.md, "Picking an area"): the
//! open map's structure BSPs, each with its clusters and instanced
//! geometry by friendly name and face count. Picking a row selects the
//! area and frames the camera on it, without clicking in 3D; in the
//! geometry mode it also opens the area for editing. The Outliner and the
//! Inspector's Modeling section draw the same list (`id` keeps their
//! widget ids apart); the commands are `Action::Area`, the same as the
//! agent API's `area.select`.

use dear_imgui_rs::{TreeNodeFlags, Ui};
use geometry_edit::areas::{AreaRow, faces_label};

use crate::app::bsp_areas::AreaAction;
use crate::app::{Action, App};

pub(super) fn picker(ui: &Ui, app: &mut App, id: &str, actions: &mut Vec<Action>) {
    if !app.session.is_open() {
        return;
    }
    let groups = app.bsp_groups();
    if groups.is_empty() {
        return;
    }
    if !ui.collapsing_header(format!("BSP areas##{id}-areas"), TreeNodeFlags::DEFAULT_OPEN) {
        return;
    }
    let selected = app.areas.selected;
    ui.text_disabled(match selected.and_then(|t| app.areas.chip(t)) {
        Some(chip) => format!("{} · {chip}", app.areas.mode.label()),
        None => format!("{} · pick an area below or click one in the viewport", app.areas.mode.label()),
    });
    let many = groups.len() > 1;
    for g in groups.iter() {
        let holds = selected.is_some_and(|t| t.tag == g.tag);
        let node = ui
            .tree_node_config(format!("{id}-bsp-{:08x}", g.tag.0))
            .label(format!("{} · {}", g.label, faces_label(g.faces())))
            .default_open(!many || holds)
            .push();
        let Some(_node) = node else {
            continue;
        };
        let mut rows = |title: &str, rows: &[AreaRow]| {
            if rows.is_empty() {
                return;
            }
            if many || !g.instances.is_empty() {
                ui.text_disabled(title);
            }
            for r in rows {
                let on = selected == Some(r.target);
                if ui
                    .selectable_config(format!("{}##{id}-{}", r.label, r.target.id()))
                    .selected(on)
                    .build()
                {
                    actions.push(Action::Area(AreaAction::Select(Some(r.target))));
                }
                if !r.local && ui.is_item_hovered() {
                    ui.set_item_tooltip("In a shared cache: shown, not saved.");
                }
            }
        };
        rows("Clusters", &g.clusters);
        rows("Instanced geometry", &g.instances);
    }
}
