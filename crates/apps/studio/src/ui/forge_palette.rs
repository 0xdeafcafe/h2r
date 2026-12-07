//! Click a palette row, then a surface in the editor or the paired Forge game.
use crate::ui::controls;
use dear_imgui_rs::{Key, ListClipper, Ui};
use forge_doc::{BlockKind, TagKey};
use serde_json::Value;

use super::{forge_thumbnails::Thumbnails, map_list::MapListUi};
use crate::app::{Action, App, Doc, forge_palette::CATEGORIES, forge_variants::ForgeAction};
use crate::viewport::Gpu;

#[derive(Default)]
pub(super) struct Palette {
    category: String,
    query: String,
    library: Option<Value>,
    prefab_name: String,
    error: Option<String>,
    thumbnails: Thumbnails,
}

pub(crate) fn armed(app: &App) -> bool {
    app.forge_variants.armed.as_ref().is_some_and(|(asset, _)| {
        app.forge_variants
            .open
            .as_ref()
            .is_some_and(|o| o.asset() == *asset && Some(o.map.as_str()) == app.loaded_map())
    })
}

/// Shared entry point for tools that have picked a point on the level.
pub(crate) fn place_at_hit(app: &mut App, hit: Option<[f32; 3]>) {
    if !armed(app) {
        return;
    }
    let Some(at) = hit else {
        return app.error("Choose a visible level surface to place the Forge item");
    };
    let Some((_, row)) = app.forge_variants.armed.take() else {
        return;
    };
    let name = row["name"].as_str().unwrap_or("");
    let result = match row["source"].as_str() {
        Some("prefab") => app.forge_prefab_place(name, at),
        Some("blockout") => app.forge_piece_place(name, at),
        Some("marker") => {
            let marker = row["marker"].as_str().unwrap_or("").to_owned();
            return app.dispatch(Action::Forge(ForgeAction::PlaceMarker { marker, at }));
        }
        _ => {
            let group = row["group"].as_str().unwrap_or("");
            let block = match group {
                "weap" => BlockKind::Weapons,
                "vehi" => BlockKind::Vehicles,
                "eqip" => BlockKind::Equipment,
                "scen" => BlockKind::Scenery,
                "bloc" => BlockKind::Crates,
                "mach" => BlockKind::Machines,
                "itmc" | "vehc" => BlockKind::NetgameEquipment,
                _ => {
                    return app.error(format!(
                        "Forge documents have no placement block for {group}"
                    ));
                }
            };
            let item = TagKey {
                group: group.into(),
                path: row["path"].as_str().unwrap_or("").into(),
            };
            return app.dispatch(Action::Forge(ForgeAction::Place { block, item, at }));
        }
    };
    if let Err(e) = result {
        app.error(e);
    }
}

impl Palette {
    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        pictures: &mut MapListUi,
    ) {
        if app.front_doc() != Some(Doc::Forge) {
            return;
        }
        let Some(open) = &app.forge_variants.open else {
            return;
        };
        let asset = open.asset();
        let save = "Save selection as prefab###forge-save-selection";
        let browse = "Forge palette###forge-palette";
        super::frame::pane(ui.window("Forge tools###forge-tools"), dear_imgui_rs::WindowFlags::empty()).build(|| {
            if ui.button("Browse Forge palette") {
                self.library = None;
                ui.open_popup(browse);
            }
            ui.same_line();
            if ui.button("Save selection as prefab") {
                self.prefab_name.clear();
                self.error = None;
                ui.open_popup(save);
            }
            if let Some((owner, row)) = &app.forge_variants.armed
                && *owner == asset
            {
                ui.text(format!(
                    "Place {} on a surface (Esc cancels)",
                    row["name"].as_str().unwrap_or("item")
                ));
                if ui.is_key_pressed(Key::Escape) {
                    app.forge_variants.armed = None
                }
            }
            if let Some(_modal) = ui.begin_modal_popup_config(save).begin() {
                ui.input_text("Name", &mut self.prefab_name).build();
                if let Some(e) = &self.error {
                    crate::ui::states::failed(ui, "The prefab was not saved", e)
                }
                if ui.button("Cancel") {
                    ui.close_current_popup();
                }
                ui.same_line();
                if ui.button("Save") {
                    match app.forge_prefab_save(self.prefab_name.trim()) {
                        Ok(_) => {
                            self.library = None;
                            ui.close_current_popup();
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            }
            if let Some(_modal) = ui.begin_modal_popup_config(browse).begin() {
                if ui.is_key_pressed(Key::Escape) || controls::ghost(ui, "Close", "Close") {
                    ui.close_current_popup();
                }
                for (key, label) in std::iter::once("").chain(CATEGORIES).zip([
                    "All",
                    "Weapons",
                    "Vehicles",
                    "Scenery",
                    "Blockout pieces",
                    "Prefabs",
                ]) {
                    ui.same_line();
                    if ui.button(label) {
                        self.category = key.into();
                        self.library = None;
                    }
                }
                if ui.input_text("Search", &mut self.query).build() {
                    self.library = None;
                }
                if self.library.is_none() {
                    let category = (!self.category.is_empty()).then_some(self.category.as_str());
                    match app.forge_palette(category, Some(&self.query)) {
                        Ok(result) => self.library = Some(result),
                        Err(e) => {
                            crate::ui::states::failed(ui, "The Forge palette could not be read", e);
                            return;
                        }
                    }
                }
                if let Some(problems) = self
                    .library
                    .as_ref()
                    .and_then(|result| result["problems"].as_array())
                {
                    for problem in problems.iter().filter_map(Value::as_str) {
                        ui.text_wrapped(problem);
                    }
                }
                let Some(rows) = self
                    .library
                    .as_ref()
                    .and_then(|result| result["rows"].as_array())
                else {
                    return;
                };
                let row_height = 48.0;
                crate::theme::bounded_list(
                    ui,
                    "##forge-choices",
                    520.0,
                    row_height,
                    rows.len(),
                    7,
                    || {
                        let clip = ListClipper::new(rows.len())
                            .items_height(row_height)
                            .begin(ui);
                        for i in clip.iter() {
                            let row = &rows[i];
                            self.thumbnails.draw(ui, app, row, gpu, pictures);
                            let label = format!(
                                "{}##{}",
                                row["name"].as_str().unwrap_or(""),
                                row["asset"].as_str().unwrap_or("")
                            );
                            if row["group"] == "ctrl" {
                                ui.text_disabled(format!(
                                    "{} (controls have no placement block)",
                                    row["name"].as_str().unwrap_or("Control")
                                ));
                                ui.dummy([
                                    0.,
                                    (row_height
                                        - ui.text_line_height_with_spacing()
                                        - ui.clone_style().item_spacing()[1])
                                        .max(0.),
                                ]);
                                continue;
                            }
                            if ui
                                .selectable_config(label)
                                .size([0.0, row_height - ui.clone_style().item_spacing()[1]])
                                .build()
                            {
                                app.forge_variants.armed = Some((asset.clone(), row.clone()));
                                ui.close_current_popup();
                            }
                            if ui.is_item_hovered()
                                && let Some(path) = row["path"].as_str()
                            {
                                ui.set_item_tooltip(path);
                            }
                        }
                    },
                );
            }
        });
    }
}
