//! Map annotations and localized text, searched through `strings.list`
//! (docs/apps/studio/frame.md, "Content").

use dear_imgui_rs::{ListClipper, TableColumnFlags, TableColumnWidth, TableFlags, Ui};
use serde_json::{Value, json};
use studio_proto::method;
use tags::localization::Language;

use crate::{App, api::Api};

const PAGE: usize = 200;

#[derive(Default)]
pub(super) struct TextUi {
    annotations: bool,
    annotation_filter: String,
    input: String,
    query: String,
    language: Option<Language>,
    source: Option<String>,
    page: usize,
    result: Option<Result<Value, String>>,
}

/// The game's private-use button codes (U+E000..U+F8FF) as a named token,
/// `‹E123›`: the table's font has no glyph for them.
fn show_buttons(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if (0xE000..=0xF8FF).contains(&(c as u32)) {
            out.push_str(&format!("‹{:X}›", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

impl TextUi {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App) {
        app.sync_map_text();
        let reveal = std::mem::take(&mut app.map_text.reveal);
        if reveal {
            self.annotations = true;
        }
        let mut view = usize::from(self.annotations);
        if crate::theme::segmented(ui, "text-view", &["Localized strings", "Map annotations"], &mut view) {
            self.annotations = view == 1;
        }
        if self.annotations {
            self.draw_annotations(ui, app, reveal);
        } else {
            self.draw_strings(ui, app);
        }
    }

    fn draw_annotations(&mut self, ui: &Ui, app: &mut App, reveal: bool) {
        let Some(map) = app.session.map_name() else {
            ui.text_wrapped("Open a scenario to see its annotations.");
            return;
        };
        ui.text_disabled(format!("{map} · Editor annotations"));
        if let Some(draft) = app.map_text.draft.as_mut() {
            let [x, y, z] = draft.at;
            ui.text_disabled(format!("Position {x:.2}, {y:.2}, {z:.2}"));
            if reveal {
                ui.set_keyboard_focus_here();
            }
            ui.input_text_multiline("##map-annotation-text", &mut draft.text, [-1.0, 90.0]).build();
            let missing = draft.text.trim().is_empty().then_some("Enter annotation text");
            if super::controls::action_off(ui, "Save text", "map-annotation-save", missing)
                && let Err(why) = app.map_text.save()
            {
                app.map_text.error = Some(why);
            }
            ui.same_line();
            if super::controls::action(ui, "Cancel", "map-annotation-cancel") {
                app.map_text.draft = None;
            }
        }
        if let Some(why) = app.map_text.error.as_deref() {
            super::states::failed(ui, "Map text could not be read or saved", why);
        }
        if app.map_text.labels().is_empty() && app.map_text.draft.is_none() {
            ui.text_wrapped("Choose Add map text in the viewport’s More menu and click the map.");
        }
        if app.map_text.labels().is_empty() {
            return;
        }
        ui.set_next_item_width(-1.0);
        ui.input_text("##map-annotation-filter", &mut self.annotation_filter)
            .hint("Find map annotations")
            .build();
        let query = self.annotation_filter.trim().to_lowercase();
        let rows = app.map_text.labels();
        let selected = app.map_text.draft.as_ref().map(|label| label.id);
        let mut pick = None;
        for label in rows.iter().filter(|label| label.text.to_lowercase().contains(&query)) {
            let first = label.text.lines().next().unwrap_or_default();
            let name = super::controls::fit_text(ui, first, ui.content_region_avail()[0]);
            let _disabled = ui.begin_disabled_with_cond(selected.is_some() && selected != Some(label.id));
            if ui.selectable_config(format!("{name}###map-annotation-{}", label.id))
                .selected(selected == Some(label.id))
                .build()
                && selected != Some(label.id)
            {
                pick = Some(label.clone());
            }
            ui.set_item_tooltip(&label.text);
        }
        if let Some(label) = pick {
            app.map_text.draft = Some(label);
            app.map_text.reveal = true;
        }
    }

    fn draw_strings(&mut self, ui: &Ui, app: &mut App) {
        let map = app.shown_map_name().map(str::to_owned);
        if self.source != map {
            self.source = map;
            self.result = None;
            self.page = 0;
        }
        let Some(map) = self.source.as_deref() else {
            ui.text_wrapped("Open a scenario or browse a map from Content to search its text.");
            return;
        };
        // The search row: the query, then the language at the right. The row
        // is the width the pane has, so the combo never runs under a scrollbar.
        let current = self.language.unwrap_or(Language::English);
        let combo_w = 96.0;
        let spacing = ui.clone_style().item_spacing()[0];
        let changed = crate::theme::search(
            ui,
            "##text-query",
            "Find words or a string name",
            &mut self.input,
            (ui.content_region_avail()[0] - combo_w - spacing).max(64.0),
        );
        // A query runs on Enter or when the box loses focus after an edit, and
        // when it is cleared.
        let entered = ui.is_item_deactivated_after_edit() || (changed && self.input.is_empty());
        let mut refresh = entered;
        if refresh {
            self.query = self.input.trim().to_owned();
            self.page = 0;
        }
        ui.same_line();
        if let Some(_list) = crate::theme::combo(ui, "##text-language", current.code(), combo_w) {
            for language in Language::ALL {
                if ui
                    .selectable_config(language.code())
                    .selected(language == current)
                    .build()
                {
                    self.language = Some(language);
                    self.page = 0;
                    refresh = true;
                }
            }
        }
        // One caption row: the count and the scope, the pager at its right.
        let total = self
            .result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|r| r["total"].as_u64());
        let scope = if map.eq_ignore_ascii_case("mainmenu") { "shared strings (mainmenu)".to_owned() } else { map.to_owned() };
        let caption = match total {
            Some(n) => format!("{} matches · {scope}", super::library::grouped(n as usize)),
            None => scope,
        };
        ui.align_text_to_frame_padding();
        ui.text_disabled(&caption);
        if let Some(total) = total.map(|n| n as usize).filter(|n| *n > PAGE) {
            let first = self.page * PAGE + 1;
            let last = ((self.page + 1) * PAGE).min(total);
            let position = format!("{}-{} of {}", super::library::grouped(first), super::library::grouped(last), super::library::grouped(total));
            let word = crate::theme::caption_width(ui, &position);
            let width = word + 8.0 + 2.0 * crate::theme::control_h() + spacing;
            let right = ui.cursor_pos()[0] + ui.content_region_avail()[0];
            ui.same_line_with_pos((right - width).max(0.0));
            ui.align_text_to_frame_padding();
            crate::theme::caption_label(ui, &position);
            ui.same_line_with_spacing(0.0, 8.0);
            let _off = ui.begin_disabled_with_cond(self.page == 0);
            if crate::theme::chevron_button(ui, "text-prev", "Previous page", crate::theme::Chevron::Left) && self.page > 0 {
                self.page -= 1;
                refresh = true;
            }
            drop(_off);
            ui.same_line();
            let _off = ui.begin_disabled_with_cond(last >= total);
            if crate::theme::chevron_button(ui, "text-next", "Next page", crate::theme::Chevron::Right) && last < total {
                self.page += 1;
                refresh = true;
            }
        }
        if refresh || self.result.is_none() {
            let language = self.language.unwrap_or(Language::English).code();
            self.result = Some(
                Api::new()
                    .call(
                        app,
                        method::STRINGS_LIST,
                        json!({
                            "language": language,
                            "query": self.query,
                            "limit": PAGE,
                            "offset": self.page * PAGE,
                        }),
                    )
                    .map_err(|why| why.message),
            );
        }
        let Some(Ok(ref result)) = self.result else {
            if let Some(Err(ref why)) = self.result {
                super::states::failed(ui, "Text is unavailable", why);
            }
            return;
        };
        if let Some(why) = result["unavailable"].as_str() {
            super::states::failed(ui, "Text is unavailable", why);
            return;
        }
        let Some(rows) = result["strings"].as_array() else {
            return;
        };
        let lang = self.language.unwrap_or(Language::English).code();
        // A string table: Name, Text; a row is 24 pt and its text fits, whole
        // on hover.
        let flags = crate::theme::table_flags()
            .flags(TableFlags::ROW_BG | TableFlags::BORDERS_INNER_H | TableFlags::PAD_OUTER_X | TableFlags::SCROLL_Y);
        let Some(_table) = ui.begin_table_with_flags("##text-table", 2, flags) else {
            return;
        };
        let name_w = (ui.content_region_avail()[0] * 0.3).clamp(120.0, 260.0);
        ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(name_w)));
        ui.table_setup_column("Text", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        let head = ui.push_style_color(dear_imgui_rs::StyleColor::Text, crate::theme::DIM);
        ui.table_headers_row();
        drop(head);
        for i in ListClipper::new(rows.len()).begin(ui).iter() {
            let row = &rows[i];
            let text = row["texts"][lang].as_str().unwrap_or_default();
            let shown_text = show_buttons(text.lines().next().unwrap_or_default());
            let first = shown_text.as_str();
            let name = row["name"]
                .as_str()
                .or_else(|| row["id"].as_str())
                .unwrap_or_default();
            let tag = row["tag_name"].as_str().unwrap_or_default();
            ui.table_next_row_with_flags(dear_imgui_rs::TableRowFlags::NONE, 24.0);
            ui.table_next_column();
            ui.text_disabled(super::controls::fit_text(ui, name, name_w - 12.0));
            ui.table_next_column();
            let shown = super::controls::fit_text(ui, first, ui.content_region_avail()[0]);
            if ui.selectable_config(format!("{shown}###string-{i}")).size([0.0, 18.0]).build() {
                super::interact::set_system_text(ui, text);
            }
            ui.set_item_tooltip(format!("{name} · {tag}: click to copy"));
        }
    }
}
