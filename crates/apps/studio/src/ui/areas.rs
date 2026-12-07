//! The BSP area picker (docs/tools/mesh-edit/modeling.md, "Picking an area"): the
//! open map's structure BSPs, each with its clusters and instanced
//! geometry by friendly name and face count. Picking a row selects the
//! area and frames the camera on it, without clicking in 3D; in the
//! geometry mode it also opens the area for editing. The viewport and the
//! Inspector's Modeling section draw the same list (`id` keeps their
//! widget ids apart); the commands are `Action::Area`, the same as the
//! agent API's `area.select`.

use dear_imgui_rs::{MouseButton, Ui};
use geometry_edit::areas::{AreaRow, faces_label};

use crate::app::bsp_areas::AreaAction;
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::ViewportView;

pub(super) fn bsp_picker(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>) {
    let groups = app.bsp_groups();
    if groups.is_empty() {
        return;
    }
    let label = app.areas.selected
        .and_then(|target| groups.iter().find(|group| group.tag == target.tag))
        .map_or_else(|| "BSPs".to_owned(), |group| format!("BSP: {}", group.label));
    let label = super::controls::fit_text(ui, &label, (ui.content_region_avail()[0] - 36.0).max(28.0));
    super::controls::same_line_if_fits(ui, &label);
    if let Some(_popup) = super::controls::menu(ui, &label, "viewport-bsps", "Find and open geometry") {
        bsp_list(ui, app, viewport, actions);
    }
}

/// The BSP list: a rich row per BSP to switch to (several BSPs) and the
/// switch volume, then the area picker.
pub(super) fn bsp_list(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>) {
    use super::controls::{self, MenuItem, MenuRow};
    #[derive(Clone)]
    enum Pick {
        Bsp(geometry_edit::Target),
        Volume,
    }
    let groups = app.bsp_groups();
    if groups.len() > 1 {
        let mut rows: Vec<MenuRow<Pick>> = vec![MenuRow::group("Switch BSP")];
        for group in groups.iter() {
            let Some(row) = group.clusters.first().or_else(|| group.instances.first()) else { continue };
            let explain = format!("{} clusters, {}", group.clusters.len(), faces_label(group.faces()));
            rows.push(
                MenuItem::new(Pick::Bsp(row.target), format!("switch-bsp-{:08x}", group.tag.0), theme::icon::MAP, group.label.clone(), explain)
                    .current(app.areas.selected.is_some_and(|target| target.tag == group.tag))
                    .row(),
            );
        }
        if app.loaded_halo1().is_none() {
            rows.push(MenuRow::Rule);
            rows.push(
                MenuItem::new(Pick::Volume, "draw-bsp-switch-volume", theme::icon::BOX, "Draw BSP switch volume\u{2026}", "Draw the trigger, then choose Link BSPs in its Inspector")
                    .row(),
            );
        }
        match controls::rich_rows(ui, &rows, true) {
            Some(Pick::Bsp(target)) => actions.push(Action::Area(AreaAction::Select(Some(target)))),
            Some(Pick::Volume) => viewport.arm_volume(),
            None => {}
        }
    }
    picker(ui, app, "viewport", actions);
}

pub(super) fn picker(ui: &Ui, app: &mut App, id: &str, actions: &mut Vec<Action>) {
    if !app.session.is_open() {
        return;
    }
    let groups = app.bsp_groups();
    if groups.is_empty() {
        return;
    }
    if !theme::fold(ui, format!("BSP areas##{id}-areas"), true) {
        return;
    }
    let selected = app.areas.selected;
    // The selected area's geometry kind leads its chip.
    if let Some(t) = selected {
        let kind = app.geometry_kind(t);
        super::controls::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
        ui.set_item_tooltip(kind.about());
        ui.same_line();
    }
    ui.text_disabled(match selected.and_then(|t| app.areas.chip(t)) {
        Some(chip) => format!("{} · {chip}", app.areas.mode.label()),
        None => format!("{} · pick an area below or click one in the viewport", app.areas.mode.label()),
    });
    let many = groups.len() > 1;
    for g in groups.iter() {
        let holds = selected.is_some_and(|t| t.tag == g.tag);
        let node = theme::tree_node(
            ui,
            &format!("{id}-bsp-{:08x}", g.tag.0),
            &format!("{} · {} clusters · {}", g.label, g.clusters.len(), faces_label(g.faces())),
            dear_imgui_rs::TreeNodeFlags::OPEN_ON_ARROW | if !many || holds { dear_imgui_rs::TreeNodeFlags::DEFAULT_OPEN } else { dear_imgui_rs::TreeNodeFlags::empty() },
        );
        if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left)
            && let Some(row) = g.clusters.iter().chain(&g.instances).find(|row| row.local)
        {
            actions.push(Action::Area(AreaAction::Edit(row.target)));
            close_viewport_picker(ui, id);
        }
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
                    .allow_double_click(true)
                    .build()
                {
                    let action = if ui.is_mouse_double_clicked(MouseButton::Left) && r.local {
                        AreaAction::Edit(r.target)
                    } else {
                        AreaAction::Select(Some(r.target))
                    };
                    if matches!(action, AreaAction::Edit(_)) {
                        close_viewport_picker(ui, id);
                    }
                    actions.push(Action::Area(action));
                }
                if !r.local && ui.is_item_hovered() {
                    ui.set_item_tooltip("In a shared cache: shown, not saved");
                }
            }
        };
        rows("Clusters", &g.clusters);
        rows("Instanced geometry", &g.instances);
    }
}

fn close_viewport_picker(ui: &Ui, id: &str) {
    if id == "viewport" {
        ui.close_current_popup();
    }
}
