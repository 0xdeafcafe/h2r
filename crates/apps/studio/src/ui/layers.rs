//! The viewport's Show popover: the one place that toggles what the viewport draws.

use dear_imgui_rs::{Key, StyleColor, Ui};
use scenario_edit::layers::{LayerId, Preset};

use crate::app::{Action, App};
use crate::theme;

/// The toolbar's Show button and its popover. Returns whether the
/// button is hovered, for the status bar's hint.
pub(super) fn show_button(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) -> bool {
    if super::controls::picker(ui, "Overlays", "viewport-overlays") {
        ui.open_popup("viewport-layers");
    }
    let hovered = ui.is_item_hovered();
    ui.set_item_tooltip("Choose what the viewport draws");
    // Placements dragged over the button open the list, to be let go on
    // their layer.
    if super::interact::dragging_over(ui, |p| {
        matches!(p, crate::app::interact::Payload::Placements(_))
    }) {
        ui.open_popup("viewport-layers");
    }
    if let Some(_popup) = ui.begin_popup("viewport-layers") {
        if ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        } else {
            controls(ui, app, actions);
        }
    }
    hovered
}

fn controls(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let mut layers = app.layers.clone();
    let mut changed = false;
    if app.blockout.on {
        changed |= super::controls::toggle(ui, "Construction grid", "construction-grid", &mut layers.construction_grid);
        changed |= super::controls::toggle(ui, "Blockout edges", "blockout-edges", &mut layers.blockout_edges);
        super::controls::toggle(ui, "Scale guides", "blockout-scale-guides", &mut app.blockout.show_gauges);
        if app.plan.plan.is_some() || app.blockout.map().and_then(|m| app.plan_draft_of(m)).is_some() {
            super::controls::toggle(ui, "Plan", "blockout-plan", &mut app.plan.show);
        }
        ui.separator();
    }
    for (i, preset) in Preset::ALL.into_iter().enumerate() {
        if i % 2 == 1 {
            ui.same_line();
        }
        if ui.button(preset.label()) {
            layers.apply(preset);
            changed = true;
        }
    }
    // The block-out grid is a view setting of the World: where it is read and set.
    if let Some(grid) = app.blockout.doc().filter(|_| app.blockout.on).map(|d| d.grid)
        && let Some(_list) = super::controls::menu(
            ui,
            &format!("Grid {grid} u"),
            "blockout-grid",
            "Block-out tools round positions and sizes to the grid",
        )
    {
        for g in forge_shapes::units::GRIDS {
            if ui.selectable_config(format!("{g} u")).selected(g == grid).build() {
                actions.push(Action::BlockoutGrid(g));
            }
        }
    }
    changed |= theme::checkbox(ui, &"X-ray", &mut layers.xray);
    ui.set_item_tooltip("Draw occluded overlays at quarter strength");
    changed |= theme::checkbox(ui, &"All labels", &mut layers.all_labels);
    ui.set_item_tooltip("Caption every marker and volume, not only the hovered, selected and game type's");
    let mut previous_group = None;
    for id in LayerId::all() {
        if previous_group != Some(id.group()) {
            ui.separator();
            ui.text_disabled(id.group());
            previous_group = Some(id.group());
        }
        let [r, g, b] = theme::layer_color(id);
        let swatch = ui.push_style_color(StyleColor::Text, [r, g, b, 1.0]);
        ui.align_text_to_frame_padding();
        ui.bullet();
        swatch.pop();
        ui.same_line();
        let mut on = layers.visible(id);
        let label = format!("{} ({})###{}", id.label(), app.layer_count(id), id.id());
        if theme::checkbox(ui, &label, &mut on) {
            layers.set(id, on);
            changed = true;
        }
        actions.extend(super::interact::drop_target(
            ui,
            |p| {
                matches!(p, crate::app::interact::Payload::Placements(_))
                    .then_some(crate::app::interact::Target::Layer(id))
            },
            |p, t| app.drop_check(p, t),
        ));
    }
    if changed {
        actions.push(Action::SetLayers(layers));
    }
}
