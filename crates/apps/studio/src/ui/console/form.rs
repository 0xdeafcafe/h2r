//! Job forms read the parameter contract used by `job.start`.

use std::collections::BTreeMap;

use dear_imgui_rs::{Key, Ui};
use serde_json::json;

use crate::app::{App, jobs::CATALOG};
use crate::ui::controls;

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

    pub fn hidden(&mut self) {
        self.opening = false;
        self.active = false;
    }

    pub fn active(&self) -> bool {
        self.opening || self.active
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App) -> Option<u64> {
        if std::mem::take(&mut self.opening) {
            ui.open_popup(TITLE);
        }
        let mut shown = true;
        let popup = controls::auto_dialog(ui, TITLE, Some(&mut shown));
        self.active = popup.is_some();
        let _popup = popup?;
        if ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
            return None;
        }

        let width = 360.0_f32.min(ui.main_viewport().work_size()[0] * 0.65);
        if let Some(_combo) = crate::theme::combo(ui, "##job", CATALOG[self.kind].label, width) {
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
        let (cancel, run) = controls::action_group(ui, |row| {
            let cancel = row.ghost("Cancel", "job-cancel");
            let run = row.primary_action_off("Run", "job-start", missing.then_some("Fill in the required parameters"));
            (cancel, run)
        });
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
