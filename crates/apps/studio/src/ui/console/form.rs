//! Job forms read the parameter contract used by `job.start`.

use std::collections::BTreeMap;

use dear_imgui_rs::{Key, Ui, WindowFlags};
use serde_json::json;

use crate::app::{App, jobs::CATALOG};

const TITLE: &str = "Run job###console-run-job";

#[derive(Default)]
pub(super) struct Form {
    opening: bool,
    active: bool,
    kind: usize,
    values: BTreeMap<&'static str, String>,
    error: Option<String>,
}

impl Form {
    pub fn open(&mut self) {
        self.opening = true;
        self.error = None;
    }

    pub fn active(&self) -> bool {
        self.opening || self.active
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App) -> Option<u64> {
        if std::mem::take(&mut self.opening) {
            ui.open_popup(TITLE);
        }
        let popup = ui
            .begin_modal_popup_config(TITLE)
            .flags(WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS)
            .begin();
        self.active = popup.is_some();
        let _popup = popup?;
        if ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
            return None;
        }

        let width = 360.0_f32.min(ui.main_viewport().work_size()[0] * 0.65);
        ui.set_next_item_width(width);
        if let Some(_combo) = ui.begin_combo("Job", CATALOG[self.kind].label) {
            for (i, spec) in CATALOG.iter().enumerate() {
                if ui
                    .selectable_config(spec.label)
                    .selected(i == self.kind)
                    .build()
                    && self.kind != i
                {
                    self.kind = i;
                    self.values.clear();
                    self.error = None;
                }
            }
        }
        let spec = &CATALOG[self.kind];
        for param in spec.params {
            let text = self.values.entry(param.name).or_default();
            let label = if param.required {
                param.name.to_owned()
            } else {
                format!("{} (optional)", param.name)
            };
            ui.set_next_item_width(width);
            ui.input_text(label, text).hint(param.hint).build();
        }
        if let Some(why) = &self.error {
            crate::ui::states::failed(ui, "The command did not run", why);
        }
        let missing = spec
            .params
            .iter()
            .any(|p| p.required && self.values.get(p.name).is_none_or(|v| v.trim().is_empty()));
        let cancel = ui.button("Cancel");
        ui.same_line();
        let run = {
            let _disabled = ui.begin_disabled_with_cond(missing);
            ui.button("Run")
        };
        if run {
            let params = self
                .values
                .iter()
                .filter(|(_, v)| !v.trim().is_empty())
                .collect::<BTreeMap<_, _>>();
            match app.start_job(spec.key, &json!(params)) {
                Ok(id) => {
                    ui.close_current_popup();
                    return Some(id);
                }
                Err(e) => self.error = Some(e),
            }
        }
        if cancel {
            ui.close_current_popup();
        }
        None
    }
}
