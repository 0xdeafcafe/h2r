//! Click a palette row, then a surface in the editor or the paired Forge game.
use crate::ui::kit::words;
use crate::ui::kit::tips;
use dear_imgui_rs::{Key, ListClipper, Ui};
use forge_doc::TagKey;
use std::path::PathBuf;

use super::{forge_thumbnails::{THUMB, Thumbnails}, map_list::MapListUi};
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

/// The placement block a click with the armed row adds to. `None` with
/// nothing armed, and for a prefab or a block-out piece.
pub(crate) fn armed_block(app: &App) -> Option<scenario_edit::BlockKind> {
    let (_, row) = app.forge_variants.armed.as_ref().filter(|_| armed(app))?;
    match row["source"].as_str() {
        Some("prefab" | "blockout") => None,
        Some("marker") => crate::app::forge_variants::marker(row["marker"].as_str()?).map(|m| m.block),
        _ => tag_block(row["group"].as_str()?),
    }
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
            words::body(ui, crate::ui::kit::overlay::fit_text(ui, &line, width));
            words::muted(ui, host_shell::words::say("Cmd-click to repeat · Esc to cancel"));
            if !ui.is_popup_open(save) && ui.is_key_pressed(Key::Escape) {
                app.forge_variants.armed = None
            }
        }
        if app.loaded_map() != Some(open.map.as_str()) {
            words::wrapped(ui, format!("Load {} to place items on its surfaces.", open.map));
        }
        let mut changed = crate::ui::kit::field::Search::new("forge-palette-search", "Search the palette", width).show(ui, &mut self.query, &mut false).0;
        crate::ui::kit::bar::action_group(ui, |group| {
            for (key, label) in std::iter::once(("", "All")).chain(categories()) {
                let w = crate::ui::kit::button::filter_chip_width(ui, None, label);
                if group.item(w, |ui| {
                    tips::told(ui, crate::ui::kit::button::filter_chip(ui, None, label, &format!("forge-palette-{label}"), self.category == key), "Shows the palette's pieces of this kind only")
                }) {
                    self.category = key.into();
                    changed = true;
                }
            }
        });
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
        // One plain line over the items; the paths and the system's words
        // wait behind Details.
        let problems: Vec<&str> =
            library.problems.as_array().into_iter().flatten().filter_map(serde_json::Value::as_str).collect();
        if !problems.is_empty() {
            crate::ui::kit::words::note(ui, problem_summary(&problems), Some(theme::WARN));
            if crate::ui::kit::disclosure::fold(ui, "Details###forge-palette-problems", false) {
                for problem in &problems {
                    words::wrapped(ui, problem);
                }
            }
        }
        let rows = &self.matches;
        words::muted(ui, format!("{} items", rows.len()));
        if rows.is_empty() {
            crate::ui::states::empty(ui, "Nothing in the palette matches");
        }
        // Dense rows: the 24 px picture and one line of the name.
        let row_height = theme::row_h().max(THUMB + theme::space().item_spacing[1]);
        crate::theme::bounded_list(ui, "##forge-choices", width, row_height, rows.len(), 9, || {
            let clip = ListClipper::new(rows.len()).items_height(row_height).begin(ui);
            for i in clip.iter() {
                let row = &library.rows[rows[i]];
                let picture = self.thumbnails.texture(ui, app, row, gpu, pictures);
                let name = row["label"].as_str().unwrap_or("");
                let blocked = row["group"] == "ctrl";
                let selected = app.forge_variants.armed.as_ref().is_some_and(|(a, r)| a == &asset && r == row);
                let id = format!("{name}##{}", row["asset"].as_str().unwrap_or(""));
                let _disabled = theme::off_if(ui, blocked, "Controls cannot be placed from here");
                let ink = if blocked { theme::FAINT } else { theme::TEXT };
                let picked = crate::ui::kit::row::ListRow::new(&id, selected)
                    .height(row_height).draw_picture(ui, picture, THUMB, ink);
                if picked {
                    app.forge_variants.armed = Some((asset.clone(), row.clone()));
                }
                if !ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
                    continue;
                }
                if blocked {
                    tips::says(ui, format!("{name} (controls have no placement block)"));
                } else {
                    tips::says(ui, row["path"].as_str().unwrap_or(name));
                }
            }
        });
        if tips::told(ui, crate::ui::kit::button::ghost(ui, "Refresh palette", "forge-palette-refresh"), "Reads the pieces and the saved prefabs again") {
            self.library = None;
        }
        if crate::ui::kit::button::ghost(ui, "Save selection as prefab", "forge-prefab-save") {
            self.prefab_name.clear();
            self.error = None;
            ui.open_popup(save);
        }
        tips::says(ui, "Keep the selected things as a prefab of the palette");
        let mut shown = true;
        if let Some(_modal) = crate::ui::kit::dialog::auto_dialog(ui, save, Some(&mut shown)) {
            theme::section(ui, "Name");
            crate::ui::kit::field::TextField::new("prefab-name", crate::ui::kit::tips::Tip::new("Prefab name", "What the group is called in the palette"), "", crate::ui::kit::dialog::dialog_width(ui, 320.0)).show(ui, &mut self.prefab_name);
            if let Some(e) = &self.error {
                crate::ui::states::failed(ui, "The prefab was not saved", e)
            }
            use crate::ui::kit::button::{Button, Tone};
            use crate::ui::kit::menu::{Foot, dialog_foot_buttons};

            let cancel = Button::new("forge-prefab-cancel", "Cancel", "Closes this without saving a prefab").tone(Tone::Ghost);
            let save = Button::new("forge-prefab-ok", "Save", "Saves the picked pieces as one prefab to place again").tone(Tone::Primary);
            let picked = dialog_foot_buttons(ui, &[(Foot::Leaves, cancel), (Foot::Does, save)], None, Some(Foot::Leaves));
            if picked == Some(Foot::Leaves) {
                ui.close_current_popup();
            } else if picked == Some(Foot::Does) {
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

/// What the palette's read problems come to, in one plain line.
fn problem_summary(problems: &[&str]) -> &'static str {
    if problems.iter().any(|p| p.contains("no tags tree")) {
        "Only the package's items are listed: the disc's tags are not extracted yet"
    } else {
        "Part of the palette could not be read"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_problems_come_to_one_plain_line() {
        let missing = "no tags tree at /tmp/x/tags: not a tag repository (workspace.extract builds it)";
        assert!(problem_summary(&[missing]).contains("not extracted"));
        assert!(!problem_summary(&["bad item"]).contains('/'));
    }

    #[test]
    fn every_palette_category_has_a_visible_chip() {
        let labels: Vec<_> = std::iter::once(("", "All")).chain(categories()).collect();
        assert!(labels.iter().all(|(_, label)| !label.is_empty()));
        assert!(labels.contains(&("prefabs", "Prefabs")));
        assert!(labels.contains(&("spawns", "Spawns")));
        assert!(labels.contains(&("goals", "Goals")));
    }
}
