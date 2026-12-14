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
    drafts: BTreeMap<&'static str, BTreeMap<&'static str, String>>,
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

        let width = controls::dialog_width(ui, 430.0);
        crate::theme::section(ui, "Task");
        if let Some(_combo) = crate::theme::combo(ui, "##job", CATALOG[self.kind].label, width) {
            for (i, spec) in CATALOG.iter().enumerate() {
                if ui
                    .selectable_config(spec.label)
                    .selected(i == self.kind)
                    .build()
                    && self.kind != i
                {
                    self.kind = i;
                    self.error = None;
                }
            }
        }
        let spec = &CATALOG[self.kind];
        let values = self.drafts.entry(spec.key).or_default();
        let labels: Vec<_> = spec
            .params
            .iter()
            .map(|p| {
                let mut text = p.name.replace('_', " ");
                if let Some(first) = text.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                (text, if p.required { "" } else { "optional" })
            })
            .collect();
        let column = controls::field_column(
            ui,
            &labels
                .iter()
                .map(|(s, unit)| (s.as_str(), *unit))
                .collect::<Vec<_>>(),
        );
        let scope = ui.push_id(spec.key);
        for (param, (label, unit)) in spec.params.iter().zip(&labels) {
            let text = values.entry(param.name).or_default();
            if param.switch {
                let mut on = text == "true";
                if controls::toggle(
                    ui,
                    param.hint.trim_start_matches("true: "),
                    param.name,
                    &mut on,
                ) {
                    *text = on.to_string();
                }
                continue;
            }
            controls::field_row(ui, label, unit, column, |w| {
                ui.set_next_item_width(w);
                ui.input_text(format!("##{}", param.name), text)
                    .hint(param.hint)
                    .build();
            });
        }
        drop(scope);
        ui.separator();
        if let Some(why) = &self.error {
            crate::ui::states::failed(ui, "The command did not run", why);
        }
        let missing = spec
            .params
            .iter()
            .any(|p| p.required && values.get(p.name).is_none_or(|v| v.trim().is_empty()));
        let (cancel, run) = controls::action_group(ui, |row| {
            let cancel = row.ghost("Cancel", "job-cancel");
            let run = row.primary_action_off(
                "Run",
                "job-start",
                missing.then_some("Fill in the required parameters"),
            );
            (cancel, run)
        });
        if run {
            let params = values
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
