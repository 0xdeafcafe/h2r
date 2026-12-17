//! Voice Lines replacement targets. Only an explicit choice changes a row.
//! The map owns the list, each row owns its selected path.
use dear_imgui_rs::{ListClipper, Ui};

use crate::app::App;
use crate::theme::{self, icon};
use crate::ui::controls::{self, MenuItem};
use crate::voice::dataset;

#[derive(Default)]
pub(super) struct Picker {
    map: Option<String>,
    world_rev: u64,
    query: String,
    catalogue: Option<Result<Catalogue, String>>,
}

struct Catalogue {
    names: Vec<String>,
    hits: Vec<usize>,
}

impl Catalogue {
    fn read(app: &App) -> Result<Self, String> {
        let sounds = app.sound_tags().map_err(|e| e.to_string())?;
        Ok(Self::new(sounds.into_iter().map(|sound| sound.name)))
    }

    fn new(paths: impl Iterator<Item = String>) -> Self {
        let mut names: Vec<_> = paths.filter(|path| dataset::is_dialogue(path)).collect();
        names.sort();
        let hits = (0..names.len()).collect();
        Self { names, hits }
    }

    /// Rebuild only on a search change. The stored paths remain byte-for-byte
    /// the map's, even when a search uses different case or separators.
    fn filter(&mut self, query: &str) {
        let fold = |s: &str| s.to_lowercase().replace('/', "\\");
        let needle = fold(query.trim());
        self.hits.clear();
        self.hits
            .extend(self.names.iter().enumerate().filter_map(|(i, name)| {
                (needle.is_empty() || fold(name).contains(&needle)).then_some(i)
            }));
    }

    fn selected(&self, target: &str) -> Option<usize> {
        self.hits
            .binary_search_by(|&i| self.names[i].as_str().cmp(target))
            .ok()
    }

    fn choices(&self, ui: &Ui, width: f32, target: Option<&str>, reveal: bool) -> Option<String> {
        let mut picked = None;
        let pitch = theme::MENU_ROW_H + ui.clone_style().item_spacing()[1];
        theme::bounded_list(
            ui,
            "##voice-targets",
            width,
            pitch,
            self.hits.len(),
            8,
            || {
                if reveal || ui.is_window_appearing() {
                    let at = target.and_then(|name| self.selected(name)).unwrap_or(0);
                    ui.set_scroll_y(
                        ((at as f32 + 0.5) * pitch - ui.window_size()[1] * 0.5).max(0.0),
                    );
                }
                let visible = ListClipper::new(self.hits.len())
                    .items_height(pitch)
                    .begin(ui);
                for i in visible.iter() {
                    let index = self.hits[i];
                    let path = &self.names[index];
                    let selected = target == Some(path.as_str());
                    let (leaf, explainer) = row_parts(path);
                    let row = MenuItem::new(
                        (),
                        format!("voice-target-{index}"),
                        if selected { icon::CHECK } else { icon::SOUND },
                        leaf,
                        explainer,
                    )
                    .current(selected);
                    if controls::rich_row(ui, &row, ui.content_region_avail()[0]) {
                        picked = Some(path.clone());
                    }
                }
            },
        );
        picked
    }
}

fn row_parts(path: &str) -> (&str, &str) {
    let (folder, leaf) = split(path);
    (leaf, if folder.is_empty() { "Dialogue sound" } else { folder })
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once(['\\', '/']).unwrap_or(("", path))
}

impl Picker {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, row: usize) {
        let target = app.voices.batch.rows[row].tag.as_deref();
        let preview = target.map_or_else(
            || "Standalone clip".to_owned(),
            |path| format!("Replaces {}", split(path).1),
        );
        let tip = target.unwrap_or("Save as a new clip, or choose a game sound to replace");
        let Some(_popup) = controls::field_menu(ui, &preview, "row-tag", tip) else {
            return;
        };
        let opened = ui.is_window_appearing();
        if opened {
            self.query.clear();
            ui.set_keyboard_focus_here();
        }
        let width = controls::dialog_width(ui, 510.0);
        let search_w = width - theme::control_h() - ui.clone_style().item_spacing()[0];
        let changed = theme::search(
            ui,
            "tag-search",
            "Search dialogue sounds by name or path",
            &mut self.query,
            search_w,
        );
        ui.same_line();
        let refresh = controls::tool(ui, icon::ROTATE, "tags-refresh", false, false);
        ui.set_item_tooltip("Read sounds from the map again");
        let standalone = MenuItem::new(
            (),
            "voice-standalone",
            icon::PLUS,
            "Standalone clip",
            "Save a new sound without replacing a game line",
        )
        .current(target.is_none());
        if controls::rich_row(ui, &standalone, width) {
            app.voices.batch.rows[row].tag = None;
            ui.close_current_popup();
            return;
        }

        let map = app.shown_map_name();
        let world_rev = app.session.world_rev();
        let reload = refresh || self.map.as_deref() != map || self.world_rev != world_rev;
        if reload {
            self.map = map.map(str::to_owned);
            self.world_rev = world_rev;
            self.catalogue = None;
        }
        let catalogue = self.catalogue.get_or_insert_with(|| Catalogue::read(app));
        let catalogue = match catalogue {
            Ok(c) => c,
            Err(why) => {
                let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
                if map.is_none() {
                    ui.text_colored(theme::WARN, "Open a scenario to choose a dialogue sound.");
                    ui.set_item_tooltip(why.as_str());
                } else {
                    ui.text_colored(theme::WARN, format!("Cannot read dialogue sounds. {why}"));
                }
                return;
            }
        };
        let reveal = opened || changed || reload;
        if reveal {
            catalogue.filter(&self.query);
        }
        let total = catalogue.names.len();
        let count = catalogue.hits.len();
        let missing = self.query.trim().is_empty()
            && target.is_some_and(|name| catalogue.selected(name).is_none());
        let summary = match (total, count) {
            _ if missing => {
                format!("The current replacement is outside this map · {total} dialogue sounds")
            }
            (0, _) => "This map has no dialogue sounds".to_owned(),
            (_, 0) => "No matching sounds. Clear the search or try a different path.".to_owned(),
            _ => format!("{count} of {total} dialogue sounds"),
        };
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        ui.text_colored(if missing { theme::WARN } else { theme::DIM }, summary);
        drop(_wrap);
        if count > 0
            && let Some(path) = catalogue.choices(ui, width, target, reveal)
        {
            app.voices.batch.rows[row].tag = Some(path);
            ui.close_current_popup();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialogue() -> Catalogue {
        Catalogue::new(
            (0..513)
                .rev()
                .map(|i| format!(r"sound\dialog\Test\line_{i:04}")),
        )
    }

    #[test]
    fn the_last_sound_is_selectable_without_narrowing_the_catalogue() {
        let mut catalogue = dialogue();
        let last = r"sound\dialog\Test\line_0512";
        assert_eq!(catalogue.hits.len(), 513);
        assert_eq!(catalogue.selected(last), Some(512));
        catalogue.filter("  TEST/line_0  ");
        assert_eq!(catalogue.selected(last), Some(512));
        catalogue.filter("0512");
        assert_eq!(catalogue.selected(last), Some(0));
        assert_eq!(catalogue.names[catalogue.hits[0]], last);
        catalogue.filter("missing");
        assert!(catalogue.hits.is_empty());
        catalogue.filter("");
        assert_eq!(catalogue.selected(last), Some(512));
    }

    #[test]
    fn equal_leaf_names_keep_their_own_paths_and_only_dialogue_is_eligible() {
        let first = "sound/dialog/first/call";
        let second = r"sound\dialog\second\call";
        let mut catalogue = Catalogue::new(
            [second, r"sound\effects\call", first]
                .into_iter()
                .map(str::to_owned),
        );
        assert_eq!(catalogue.names.len(), 2);
        assert_ne!(catalogue.selected(first), catalogue.selected(second));
        assert_eq!(split(first).1, split(second).1);
        catalogue.filter(r"dialog\first");
        assert_eq!(catalogue.selected(first), Some(0));
        assert_eq!(catalogue.selected(second), None);
        assert_eq!(catalogue.names[catalogue.hits[0]], first);
    }

    #[test]
    fn folderless_targets_keep_an_explainer() {
        assert_eq!(row_parts("call"), ("call", "Dialogue sound"));
        assert_eq!(row_parts("sound/dialog/call"), ("call", "sound/dialog"));
    }

    #[test]
    fn opening_on_a_late_selection_scrolls_and_draws_only_the_visible_rows() {
        use crate::headless::{Headless, ONE_CONTEXT};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([800.0, 720.0], 1.0) else {
            return;
        };
        let catalogue = dialogue();
        let target = catalogue.names.last().unwrap();
        for frame in 0..3 {
            h.draw(|ui| {
                ui.window("Voice targets")
                    .size([580.0, 600.0], dear_imgui_rs::Condition::Always)
                    .build(|| {
                        assert_eq!(catalogue.choices(ui, 500.0, Some(target), frame == 0), None);
                    });
            })
            .unwrap();
        }
        h.scene
            .find("line_0512###voice-target-512")
            .expect("the selected last sound is visible");
        let drawn = h
            .scene
            .items
            .iter()
            .filter(|i| i.label.contains("###voice-target-"))
            .count();
        assert!(drawn < 20, "submitted {drawn} rows for an eight-row pane");
    }
}
