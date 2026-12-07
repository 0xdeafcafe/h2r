//! The viewport's View menu: the one place that toggles what the viewport draws.

use dear_imgui_rs::{Key, Ui};
use scenario_edit::layers::{LayerId, Preset};

use crate::app::{Action, App};
use crate::theme;

pub(super) fn placement_drag_over(ui: &Ui) -> bool {
    super::interact::dragging_over(ui, |p| matches!(p, crate::app::interact::Payload::Placements(_)))
}

/// A placement dragged over View opens the list so it can be dropped on its layer.
pub(super) fn view_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if let Some(_popup) = super::controls::drop_menu(
        ui, "View", "viewport-overlays", "Choose what the viewport draws",
        || placement_drag_over(ui),
    ) {
        if ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        } else {
            controls(ui, app, actions);
        }
    }
}

/// Keep the legend in the same ink as the layer drawn in the picture.
fn layer_glyph(id: LayerId) -> theme::type_glyph::Glyph {
    use theme::icon;
    let shape = match id {
        LayerId::Placement(kind) => theme::type_glyph::placement(kind).0,
        LayerId::Structure | LayerId::Halo1 => icon::MAP,
        LayerId::Sky => icon::SPARKLES,
        LayerId::Fog => icon::LAYERS,
        LayerId::Objects | LayerId::Blockout | LayerId::Volume(_) => icon::BOX,
        LayerId::Markers | LayerId::SpawnPoints | LayerId::BotSpots => icon::CROSSHAIR,
        LayerId::Flags => icon::FLAG,
        LayerId::NetgameItems => icon::INBOX,
        LayerId::LevelCollision | LayerId::CollisionOnly
        | LayerId::InstanceCollision | LayerId::ObjectCollision => icon::FOCUS,
        LayerId::Pathfinding | LayerId::BotNav => icon::MOVE,
        LayerId::Playtest(_) => icon::PLAY,
        LayerId::Live => icon::USERS,
    };
    let [r, g, b] = theme::layer_color(id);
    (shape, [r, g, b, 1.0])
}

fn controls(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let mut layers = app.layers.clone();
    let mut changed = false;
    ui.align_text_to_frame_padding();
    ui.text("Shading");
    ui.same_line();
    if let Some(_combo) = theme::combo(ui, "##viewport-shading", app.lighting.name(), 108.0) {
        for choice in scenario_edit::native_view::Lighting::ALL {
            if ui.selectable_config(choice.name()).selected(choice == app.lighting).build() {
                actions.push(Action::SetLighting(choice));
            }
        }
    }
    ui.separator();
    if app.blockout.on {
        changed |= theme::checkbox(ui, "Construction grid###construction-grid", &mut layers.construction_grid);
        changed |= theme::checkbox(ui, "Blockout edges###blockout-edges", &mut layers.blockout_edges);
        theme::checkbox(ui, "Scale guides###blockout-scale-guides", &mut app.blockout.show_gauges);
        if app.plan.plan.is_some() || app.blockout.map().and_then(|m| app.plan_draft_of(m)).is_some() {
            theme::checkbox(ui, "Plan###blockout-plan", &mut app.plan.show);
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
        theme::type_glyph::lead(ui, layer_glyph(id));
        let mut on = layers.visible(id);
        let label = format!("{} ({})###{}", id.label(), app.layer_count(id), id.id());
        if theme::checkbox(ui, &label, &mut on) {
            layers.set_solo(None);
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
        if id.solo_kind().is_some() {
            ui.same_line();
            let active = layers.solo() == Some(id);
            let name = if active { "Exit Solo" } else { "Solo" };
            if ui.button(format!("{name}###solo-{}", id.id())) {
                layers.set_solo((!active).then_some(id));
                changed = true;
            }
        }
    }
    if changed {
        actions.push(Action::SetLayers(layers));
    }
}
