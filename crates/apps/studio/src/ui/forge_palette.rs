//! Click a palette row, then a surface in the editor or the paired Forge game.
use crate::ui::controls;
use dear_imgui_rs::{Key, ListClipper, Ui};
use forge_doc::TagKey;
use std::path::PathBuf;

use super::{forge_thumbnails::Thumbnails, map_list::MapListUi};
use crate::app::{
    Action, App, Doc,
    forge_palette::{Library, categories, tag_block},
    forge_variants::ForgeAction,
};
use crate::theme;
use crate::viewport::Gpu;

pub(super) struct Palette {
    category: String,
    query: String,
    library: Option<Library>,
    context: Option<(PathBuf, String, u64)>,
    matches: Vec<usize>,
    prefab_name: String,
    error: Option<String>,
    thumbnails: Thumbnails,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            category: crate::app::forge_palette::DEFAULT_CATEGORY.into(),
            query: String::new(),
            library: None,
            context: None,
            matches: Vec::new(),
            prefab_name: String::new(),
            error: None,
            thumbnails: Thumbnails::default(),
        }
    }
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
pub(crate) fn place_at_hit(app: &mut App, hit: Option<[f32; 3]>, repeat: bool) {
    if !armed(app) {
        return;
    }
    let Some(at) = hit else {
        return app.error("Choose a visible level surface to place the Forge item");
    };
    let picked = if repeat {
        app.forge_variants.armed.clone()
    } else {
        app.forge_variants.armed.take()
    };
    let Some((_, row)) = picked else {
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
            let Some(block) = tag_block(group) else {
                return app.error(format!(
                    "Forge documents have no placement block for {group}"
                ));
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
    /// The palette inline in the variant's column: a search, the categories
    /// as chips that wrap, and the rows of the category as a short list
    /// with a scroll of its own. A pick arms the row for a click on a
    /// surface (`forge.variant.place` does the same with the point given).
    pub(super) fn inline(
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
        let width = ui.content_region_avail()[0];
        if let Some((owner, row)) = &app.forge_variants.armed
            && *owner == asset
        {
            let line = format!(
                "Place {} on a surface",
                row["label"].as_str().unwrap_or("item")
            );
            ui.text(controls::fit_text(ui, &line, width));
            ui.text_disabled("Ctrl/Cmd-click to repeat · Esc to cancel");
            if ui.is_key_pressed(Key::Escape) {
                app.forge_variants.armed = None
            }
        }
        if app.loaded_map() != Some(open.map.as_str()) {
            ui.text_wrapped(format!("Load {} to place items on its surfaces.", open.map));
        }
        let mut changed = theme::search(
            ui,
            "forge-palette-search",
            "Search the palette",
            &mut self.query,
            width,
        );
        let mut used = 0.0f32;
        for (key, label) in std::iter::once(("", "All")).chain(categories()) {
            let w = controls::filter_chip_width(ui, None, label);
            if used > 0.0 {
                if used + 4.0 + w <= width {
                    ui.same_line();
                    used += 4.0;
                } else {
                    used = 0.0;
                }
            }
            if controls::filter_chip(
                ui,
                None,
                label,
                &format!("forge-palette-{label}"),
                self.category == key,
            ) {
                self.category = key.into();
                changed = true;
            }
            used += w;
        }
        let context = (
            app.tags_root(),
            asset.clone(),
            app.package_document.revision,
        );
        if self.library.is_none() || self.context.as_ref() != Some(&context) {
            match app.forge_library() {
                Ok(library) => {
                    self.library = Some(library);
                    self.context = Some(context);
                    changed = true;
                }
                Err(e) => {
                    crate::ui::states::failed(ui, "The Forge palette could not be read", e);
                    return;
                }
            }
        }
        let Some(library) = &self.library else { return };
        if changed {
            let category = (!self.category.is_empty()).then_some(self.category.as_str());
            self.matches = library.matching(category, &self.query);
        }
        if let Some(problems) = library.problems.as_array() {
            for problem in problems.iter().filter_map(serde_json::Value::as_str) {
                ui.text_wrapped(problem);
            }
        }
        let rows = &self.matches;
        ui.text_disabled(format!("{} items", rows.len()));
        if rows.is_empty() {
            crate::ui::states::empty(ui, "Nothing in the palette matches");
        }
        // Dense rows: the 24 px picture and one line of the name.
        let row_height = 28.0;
        crate::theme::bounded_list(
            ui,
            "##forge-choices",
            width,
            row_height,
            rows.len(),
            9,
            || {
                let clip = ListClipper::new(rows.len())
                    .items_height(row_height)
                    .begin(ui);
                for i in clip.iter() {
                    let row = &library.rows[rows[i]];
                    self.thumbnails.draw(ui, app, row, gpu, pictures);
                    let label = format!(
                        "{}##{}",
                        row["label"].as_str().unwrap_or(""),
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
                    }
                    if ui.is_item_hovered()
                        && let Some(path) = row["path"].as_str()
                    {
                        ui.set_item_tooltip(path);
                    }
                }
            },
        );
        if controls::ghost(ui, "Refresh palette", "forge-palette-refresh") {
            self.library = None;
        }
        if controls::ghost(ui, "Save selection as prefab", "forge-prefab-save") {
            self.prefab_name.clear();
            self.error = None;
            ui.open_popup(save);
        }
        ui.set_item_tooltip("Keep the selected things as a prefab of the palette");
        if let Some(_modal) = ui.begin_modal_popup_config(save).begin() {
            ui.input_text("Name", &mut self.prefab_name).build();
            if let Some(e) = &self.error {
                crate::ui::states::failed(ui, "The prefab was not saved", e)
            }
            if controls::ghost(ui, "Cancel", "forge-prefab-cancel") {
                ui.close_current_popup();
            }
            ui.same_line();
            if controls::action(ui, "Save", "forge-prefab-ok") {
                match app.forge_prefab_save(self.prefab_name.trim()) {
                    Ok(_) => {
                        self.library = None;
                        ui.close_current_popup();
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_category_has_a_visible_chip() {
        let labels: Vec<_> = std::iter::once(("", "All")).chain(categories()).collect();
        assert!(labels.iter().all(|(_, label)| !label.is_empty()));
        assert!(labels.contains(&("prefabs", "Prefabs")));
        assert!(labels.contains(&("spawns", "Spawns")));
        assert!(labels.contains(&("goals", "Goals")));
    }
}
