//! The viewport's View menu, the one place that toggles what the viewport
//! draws, and Show, the marks alone.

use dear_imgui_rs::{Key, Ui};
use scenario_edit::layers::{LayerId, Preset};
use scenario_edit::marker_view::game_markers::Style;

use crate::app::{Action, App};
use crate::theme;
use crate::app::shortcuts::Command;
use crate::ui::kit::tips::{self, Bound};

pub(super) fn placement_drag_over(ui: &Ui) -> bool {
    super::interact::dragging_over(ui, |p| matches!(p, crate::app::interact::Payload::Placements(_)))
}

/// A placement dragged over View opens the list so it can be dropped on its layer.
pub(super) fn view_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if let Some(_popup) = crate::ui::kit::menu::rich::drop_menu(
        ui, "View", "viewport-overlays", "Choose what the viewport draws",
        Bound::Shell(Command::Tool("view")), || placement_drag_over(ui),
    ) {
        if ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        } else {
            controls(ui, app, actions);
        }
    }
}

/// What each of `Lighting::ALL` shows of the level.
const SHADING_DOES: [&str; 5] = [
    "Draws the level as the game does",
    "Draws every surface in its own colour with no light on it, to see in dark places",
    "Draws the baked light alone",
    "Colours the level by how fine its baked light is, in texels to a world unit",
    "Draws the shape that players and shots hit, in place of the level",
];

/// What a preset of the Layers menu keeps in the view.
fn preset_does(preset: Preset) -> &'static str {
    match preset {
        Preset::Art => "Shows the level, sky, fog and objects, with no markers",
        Preset::Gameplay => "Shows the level with every marker, spawn, flag and volume over it",
        Preset::Function => "Shows the gameplay markers, and what each near object is set to do",
        Preset::Collision => "Shows what players and shots hit, and where a player dies",
        Preset::Navigation => "Shows where the AI and the bots can walk",
        Preset::Playtest => "Shows what the playtests found, over the ground the bots walk on",
        Preset::Everything => "Shows every layer at once",
    }
}

/// Show (docs/apps/studio/game-view.md, "Studio's marks over the picture"):
/// whose marks stay drawn over the clean picture. One call places it in a
/// toolbar; the choice is remembered (`app::world_show`).
pub(super) fn show_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if let Some(_popup) = crate::ui::kit::menu::rich::drop_menu(
        ui, "Show", "viewport-show", "Choose whose markers stay drawn",
        Bound::None, || false,
    ) {
        if ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        } else {
            show_rows(ui, app, actions);
        }
    }
}

/// Show's rows: a switch for each kind of marker, then for each kind of
/// volume, in the type's glyph and ink with its count.
fn show_rows(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    use crate::ui::kit::menu::rich::MenuItem;
    use crate::ui::kit::menu::rich::MenuRow;
    let item = |id: LayerId| {
        let (glyph, colour) = layer_glyph(id);
        let count = app.layer_count(id);
        MenuItem::new(id, format!("show-{}", id.id()), glyph, id.label(), format!("{count} in the level"))
            .colour(colour)
            .switch(app.layers.marked(id))
            .row()
    };
    let mut rows = vec![MenuRow::group("Markers")];
    rows.extend(LayerId::markers().map(item));
    rows.push(MenuRow::group("Volumes"));
    rows.extend(LayerId::VOLUMES.map(item));
    let width = crate::ui::kit::menu::rich::rich_width(ui, &rows);
    let spacing = ui.clone_style().item_spacing()[0];
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([spacing, 0.0]));
    for row in &rows {
        match row {
            MenuRow::Group(label) => crate::ui::kit::menu::rich::menu_group(ui, label, width),
            MenuRow::Rule => crate::ui::kit::menu::rich::menu_rule(ui, width),
            MenuRow::Item(item) => {
                if crate::ui::kit::menu::rich::rich_row(ui, item, width) {
                    let mut layers = app.layers.clone();
                    // A solo would keep the other kinds quiet.
                    layers.set_solo(None);
                    layers.set_mark(item.key, !app.layers.marked(item.key));
                    actions.push(Action::SetLayers(layers));
                }
            }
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
    AreaMaterials,
}

/// The View list (docs/apps/studio/design-standards.md, "Menus"): Shading as one
/// segmented row, the presets, the block-out and label settings as switch
/// rows, then every layer as a switch row in its type's glyph and ink,
/// grouped, with its count. A soloable layer's row has Solo on its
/// right-click; a dragged placement drops on its layer's row.
pub(super) fn controls(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    use crate::ui::kit::menu::rich::MenuItem;
    use crate::ui::kit::menu::rich::MenuRow;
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
        if app.plan.plan.is_some() || app.blockout.map().and_then(|m| app.plan.draft_of(m)).is_some() {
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
    settings.push(
        MenuItem::new(Setting::AreaMaterials, "area-materials", icon::PALETTE, "Areas as in the game", "Off draws hills, goals, territories and zones as simple outlines")
            .switch(layers.area_style == Style::InGame)
            .row(),
    );

    let solo = layers.solo();
    let rows: Vec<(LayerId, MenuItem<LayerId>)> = LayerId::all()
        .map(|id| {
            let (glyph, colour) = layer_glyph(id);
            let count = app.layer_count(id);
            let explain = match (id.solo_kind().is_some(), solo == Some(id)) {
                (_, true) => format!("{count} in the level, solo: right-click to show the rest"),
                (true, false) => format!("{count} in the level; right-click to solo"),
                (false, _) => format!("{count} in the level"),
            };
            // A layer that is only markers is on while they are drawn.
            let on = if id.only_marks() { layers.marked(id) } else { layers.visible(id) };
            let item = MenuItem::new(id, id.id(), glyph, id.label(), explain).colour(colour).switch(on);
            (id, item)
        })
        .collect();
    let all: Vec<MenuRow<LayerId>> = rows.iter().map(|(_, item)| item.clone().row()).collect();
    let shading: Vec<&str> = scenario_edit::native_view::Lighting::ALL.iter().map(|l| l.name()).collect();
    let shading_labels: Vec<String> = shading.iter().map(|s| (*s).to_owned()).collect();
    let width = crate::ui::kit::menu::rich::rich_width(ui, &settings)
        .max(crate::ui::kit::menu::rich::rich_width(ui, &all))
        .max(crate::ui::kit::tabs::segmented_width(ui, &shading_labels));

    // One World: the look applies to whichever picture it shows, Studio's
    // own frame or the game's (docs/apps/studio/frame.md, "One World").
    crate::ui::kit::menu::rich::menu_group(ui, "Shading", width);
    let at = scenario_edit::native_view::Lighting::ALL.iter().position(|l| *l == app.lighting).unwrap_or(0);
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &shading, &SHADING_DOES, "viewport-shading", at) {
        actions.push(Action::SetLighting(scenario_edit::native_view::Lighting::ALL[i]));
    }

    // Lighting and the bake are the Light tool's alone.
    crate::ui::kit::menu::rich::menu_group(ui, "Presets", width);
    let left = ui.cursor_screen_pos()[0];
    for (i, preset) in Preset::ALL.into_iter().enumerate() {
        if i > 0 {
            let room = left + width - ui.item_rect_max()[0];
            if room >= crate::ui::kit::button::button_width(ui, preset.label()) {
                ui.same_line();
            }
        }
        if tips::told(ui, crate::ui::kit::button::action(ui, preset.label(), &format!("preset-{}", preset.id())), preset_does(preset)) {
            layers.apply(preset);
            changed = true;
        }
    }

    let spacing = ui.clone_style().item_spacing()[0];
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([spacing, 0.0]));
    let mut grid_list = false;
    for row in &settings {
        match row {
            MenuRow::Group(label) => crate::ui::kit::menu::rich::menu_group(ui, label, width),
            MenuRow::Rule => crate::ui::kit::menu::rich::menu_rule(ui, width),
            MenuRow::Item(item) => {
                if !crate::ui::kit::menu::rich::rich_row(ui, item, width) {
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
                    Setting::AreaMaterials => {
                        layers.area_style = match layers.area_style {
                            Style::InGame => Style::Simple,
                            Style::Simple => Style::InGame,
                        };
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
            crate::ui::kit::popup_anchor::begin_popup_below(ui, "##view-grid")
        };
        if let Some(_popup) = popup {
            let steps: Vec<MenuRow<u16>> = forge_shapes::units::GRIDS
                .iter()
                .map(|&g| MenuItem::new(g, format!("grid-{g}"), icon::MAP, format!("{g} u"), "").current(g == grid).row())
                .collect();
            if let Some(g) = crate::ui::kit::menu::rich::rich_rows(ui, &steps, false) {
                actions.push(Action::BlockoutGrid(g));
            }
        }
    }

    let mut previous_group = None;
    for (id, item) in &rows {
        let id = *id;
        if previous_group != Some(id.group()) {
            crate::ui::kit::menu::rich::menu_group(ui, id.group(), width);
            previous_group = Some(id.group());
        }
        if crate::ui::kit::menu::rich::rich_row(ui, item, width) {
            layers.set_solo(None);
            if id.only_marks() {
                layers.set_mark(id, !layers.marked(id));
            } else {
                layers.set(id, !layers.visible(id));
            }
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
            if let Some(_menu) = crate::ui::kit::popup_anchor::context_menu(ui, &format!("solo-{}", id.id())) {
                let active = layers.solo() == Some(id);
                let (title, explain) = if active {
                    ("Exit Solo", "Show the layers that were on before")
                } else {
                    ("Solo", "Show only this kind; the rest hide until you exit")
                };
                let solo: Vec<MenuRow<bool>> =
                    vec![MenuItem::new(active, format!("solo-{}", id.id()), icon::FOCUS, title, explain).row()];
                if let Some(active) = crate::ui::kit::menu::rich::rich_rows(ui, &solo, false) {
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
