//! Search the current scenario's localized text through the same query as
//! `strings.list` (docs/apps/studio/frame.md, "Content").

use dear_imgui_rs::{ListClipper, Ui};
use serde_json::{Value, json};
use studio_proto::method;
use tags::localization::Language;

use crate::{App, api::Api};

const PAGE: usize = 200;

#[derive(Default)]
pub(super) struct TextUi {
    input: String,
    query: String,
    language: Option<Language>,
    source: Option<String>,
    page: usize,
    result: Option<Result<Value, String>>,
}

impl TextUi {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App) {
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
        ui.text_disabled(map);
        ui.set_next_item_width((ui.content_region_avail()[0] - 76.0).max(64.0));
        let entered = ui
            .input_text("##text-query", &mut self.input)
            .hint("Find words or a string name")
            .enter_returns_true(true)
            .build();
        ui.same_line();
        let mut refresh = entered | ui.button("Search");
        if refresh {
            self.query = self.input.trim().to_owned();
            self.page = 0;
        }
        let current = self.language.unwrap_or(Language::English);
        if let Some(_list) = ui.begin_combo("Language", current.code()) {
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
        if self.page > 0 && ui.button("Previous page") {
            self.page -= 1;
            refresh = true;
        }
        if self
            .result
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .is_some_and(|result| result["truncated"] == true)
        {
            if self.page > 0 {
                ui.same_line();
            }
            if ui.button("Next page") {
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
        let total = result["total"].as_u64().unwrap_or(0);
        ui.text_disabled(format!("{total} matches"));
        for i in ListClipper::new(rows.len()).begin(ui).iter() {
            let row = &rows[i];
            let lang = self.language.unwrap_or(Language::English).code();
            let text = row["texts"][lang].as_str().unwrap_or_default();
            let first = text.lines().next().unwrap_or_default();
            if ui
                .selectable_config(format!("{first}###string-{i}"))
                .build()
            {
                super::interact::set_system_text(ui, text);
            }
            let name = row["name"]
                .as_str()
                .or_else(|| row["id"].as_str())
                .unwrap_or_default();
            let tag = row["tag_name"].as_str().unwrap_or_default();
            ui.set_item_tooltip(format!("{name}\n{tag}\n{text}\nClick to copy text"));
        }
    }
}
