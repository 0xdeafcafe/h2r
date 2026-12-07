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

/// "Bake lightmaps" beside the Shading choice: one button, and Draft, Standard
/// or Final (Standard unless picked). It runs as a console job; Edit's
/// Lightmap only and Normal views and a running game take the result when it
/// ends (`App::light_bake_settle`).
fn bake_row(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    const LABELS: [&str; 3] = ["Draft", "Standard", "Final"];
    let running = app.light_bake.queue.active() || app.light_bake.running_job().is_some();
    let off = if !app.session.is_open() {
        Some("Open a level to bake its lightmaps")
    } else if running {
        Some("A bake is running")
    } else {
        None
    };
    if super::controls::action_off(ui, "Bake lightmaps", "viewport-bake-lightmaps", off) {
        actions.push(Action::BakeLightmaps);
    }
    if off.is_none() {
        ui.set_item_tooltip("Bake the level's lightmaps and show them when done");
    }
    ui.same_line();
    if let Some(i) = super::controls::segmented(ui, &LABELS, "viewport-bake-quality", app.light_bake.quick_tier) {
        app.light_bake.quick_tier = i;
    }
    ui.set_item_tooltip("Draft is quick and rough, Final is slow and best");
    if let Some(job) = app.light_bake.running_job() {
        if let Ok(status) = app.light_bake_status(job) {
            super::controls::readout(ui, &status.progress(), Some(theme::DIM));
            ui.same_line();
            if super::controls::ghost(ui, "Cancel", "viewport-bake-cancel") {
                let _ = app.light_bake_cancel(job);
            }
        }
    } else if let Some(note) = &app.light_bake.note {
        super::controls::readout(ui, note, Some(theme::ERROR));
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

/// A setting row of View, above the layers.
#[derive(Clone, Copy)]
enum Setting {
    ConstructionGrid,
    BlockoutEdges,
    ScaleGuides,
    Plan,
    Grid,
    Xray,
    AllLabels,
}

/// The View list (docs/apps/studio/design-standards.md, "Menus"): Shading as one
/// segmented row, the presets, the block-out and label settings as switch
/// rows, then every layer as a switch row in its type's glyph and ink,
/// grouped, with its count. A soloable layer's row has Solo on its
/// right-click; a dragged placement drops on its layer's row.
pub(super) fn controls(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    use super::controls::{self, MenuItem, MenuRow};
    use theme::icon;
    let mut layers = app.layers.clone();
    let mut changed = false;

    let mut settings: Vec<MenuRow<Setting>> = Vec::new();
    let grid = app.blockout.doc().filter(|_| app.blockout.on).map(|d| d.grid);
    if app.blockout.on {
        settings.push(MenuRow::group("Block-out"));
        settings.push(
            MenuItem::new(Setting::ConstructionGrid, "construction-grid", icon::MAP, "Construction grid", "The plane new brushes are drawn on")
                .switch(layers.construction_grid)
                .row(),
        );
        settings.push(
            MenuItem::new(Setting::BlockoutEdges, "blockout-edges", icon::BOX, "Blockout edges", "Mark the borders and creases of the brushes")
                .switch(layers.blockout_edges)
                .row(),
        );
        settings.push(
            MenuItem::new(Setting::ScaleGuides, "blockout-scale-guides", icon::USERS, "Scale guides", "A player's and a vehicle's size beside the brushes")
                .switch(app.blockout.show_gauges)
                .row(),
        );
        if app.plan.plan.is_some() || app.blockout.map().and_then(|m| app.plan_draft_of(m)).is_some() {
            settings.push(
                MenuItem::new(Setting::Plan, "blockout-plan", icon::MAP_PLUS, "Plan", "The plan's regions, paths and points over the level")
                    .switch(app.plan.show)
                    .row(),
            );
        }
        if let Some(grid) = grid {
            settings.push(
                MenuItem::new(Setting::Grid, "blockout-grid", icon::MAP, "Grid step", "Block-out tools round positions and sizes to it")
                    .value(format!("{grid} u"))
                    .row(),
            );
        }
    }
    settings.push(MenuRow::group("Labels"));
    settings.push(
        MenuItem::new(Setting::Xray, "xray", icon::EYE, "X-ray", "Draw hidden overlays at quarter strength").switch(layers.xray).row(),
    );
    settings.push(
        MenuItem::new(Setting::AllLabels, "all-labels", icon::SCROLL, "All labels", "Caption every marker and volume, not only the hovered and selected")
            .switch(layers.all_labels)
            .row(),
    );

    let solo = layers.solo();
    let rows: Vec<(LayerId, MenuItem<LayerId>)> = LayerId::all()
        .into_iter()
        .map(|id| {
            let (glyph, colour) = layer_glyph(id);
            let count = app.layer_count(id);
            let explain = match (id.solo_kind().is_some(), solo == Some(id)) {
                (_, true) => format!("{count} in the level, solo: right-click to show the rest"),
                (true, false) => format!("{count} in the level; right-click to solo"),
                (false, _) => format!("{count} in the level"),
            };
            let item = MenuItem::new(id, id.id(), glyph, id.label(), explain).colour(colour).switch(layers.visible(id));
            (id, item)
        })
        .collect();
    let all: Vec<MenuRow<LayerId>> = rows.iter().map(|(_, item)| item.clone().row()).collect();
    let shading: Vec<&str> = scenario_edit::native_view::Lighting::ALL.iter().map(|l| l.name()).collect();
    let shading_labels: Vec<String> = shading.iter().map(|s| (*s).to_owned()).collect();
    let width = controls::rich_width(ui, &settings)
        .max(controls::rich_width(ui, &all))
        .max(controls::segmented_width(ui, &shading_labels));

    // Both views are the game's renderer; Edit adds the editor's overlays
    // (docs/apps/studio/frame.md, "One World").
    use crate::app::world_view::WorldView;
    theme::menu_group(ui, "View", width);
    let views: Vec<&str> = WorldView::ALL.iter().map(|v| v.name()).collect();
    let at = WorldView::ALL.iter().position(|v| *v == app.world_view).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &views, "viewport-world-view", at) {
        actions.push(Action::SetWorldView(WorldView::ALL[i]));
    }
    theme::menu_group(ui, "Shading", width);
    let at = scenario_edit::native_view::Lighting::ALL.iter().position(|l| *l == app.lighting).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &shading, "viewport-shading", at) {
        actions.push(Action::SetLighting(scenario_edit::native_view::Lighting::ALL[i]));
    }
    ui.set_item_tooltip("How both views draw the level: the game's look, or one of its debug views");

    bake_row(ui, app, actions);

    // The game's lighting, under Shading: its one home (frame.md, "One World").
    super::play::lighting_rows(ui, app, width);

    theme::menu_group(ui, "Presets", width);
    let left = ui.cursor_screen_pos()[0];
    for (i, preset) in Preset::ALL.into_iter().enumerate() {
        if i > 0 {
            let room = left + width - ui.item_rect_max()[0];
            if room >= controls::button_width(ui, preset.label()) {
                ui.same_line();
            }
        }
        if controls::action(ui, preset.label(), &format!("preset-{}", preset.id())) {
            layers.apply(preset);
            changed = true;
        }
    }

    let spacing = ui.clone_style().item_spacing()[0];
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([spacing, 1.0]));
    let mut grid_list = false;
    for row in &settings {
        match row {
            MenuRow::Group(label) => theme::menu_group(ui, label, width),
            MenuRow::Rule => theme::menu_rule(ui, width),
            MenuRow::Item(item) => {
                if !controls::rich_row(ui, item, width) {
                    continue;
                }
                match item.key {
                    Setting::ConstructionGrid => {
                        layers.construction_grid = !layers.construction_grid;
                        changed = true;
                    }
                    Setting::BlockoutEdges => {
                        layers.blockout_edges = !layers.blockout_edges;
                        changed = true;
                    }
                    Setting::ScaleGuides => app.blockout.show_gauges = !app.blockout.show_gauges,
                    Setting::Plan => app.plan.show = !app.plan.show,
                    Setting::Grid => grid_list = true,
                    Setting::Xray => {
                        layers.xray = !layers.xray;
                        changed = true;
                    }
                    Setting::AllLabels => {
                        layers.all_labels = !layers.all_labels;
                        changed = true;
                    }
                }
            }
        }
    }
    // The grid steps, a list over View.
    if grid_list {
        ui.open_popup("##view-grid");
    }
    if let Some(grid) = grid {
        let popup = {
            let _style = theme::popup_style(ui);
            ui.begin_popup("##view-grid")
        };
        if let Some(_popup) = popup {
            let steps: Vec<MenuRow<u16>> = forge_shapes::units::GRIDS
                .iter()
                .map(|&g| MenuItem::new(g, format!("grid-{g}"), icon::MAP, format!("{g} u"), "").current(g == grid).row())
                .collect();
            if let Some(g) = controls::rich_rows(ui, &steps, false) {
                actions.push(Action::BlockoutGrid(g));
            }
        }
    }

    let mut previous_group = None;
    for (id, item) in &rows {
        let id = *id;
        if previous_group != Some(id.group()) {
            theme::menu_group(ui, id.group(), width);
            previous_group = Some(id.group());
        }
        if controls::rich_row(ui, item, width) {
            layers.set_solo(None);
            layers.set(id, !layers.visible(id));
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
            let menu = {
                let _style = theme::popup_style(ui);
                ui.begin_popup_context_item()
            };
            if let Some(_menu) = menu {
                let active = layers.solo() == Some(id);
                let (title, explain) = if active {
                    ("Exit Solo", "Show the layers that were on before")
                } else {
                    ("Solo", "Show only this kind; the rest hide until you exit")
                };
                let solo: Vec<MenuRow<bool>> =
                    vec![MenuItem::new(active, format!("solo-{}", id.id()), icon::FOCUS, title, explain).row()];
                if let Some(active) = controls::rich_rows(ui, &solo, false) {
                    layers.set_solo((!active).then_some(id));
                    changed = true;
                }
            }
        }
    }
    if changed {
        actions.push(Action::SetLayers(layers));
    }
}
