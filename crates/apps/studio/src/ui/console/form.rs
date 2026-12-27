//! The dialog that runs a job: which one, and the parameters its contract
//! asks for (the one `job.start` reads).

use std::collections::BTreeMap;

use dear_imgui_rs::{Key, Ui};
use serde_json::json;

use crate::app::{App, jobs::CATALOG};
use crate::ui::controls;
use crate::ui::kit::button::check;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::menu;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, text};

const TITLE: &str = "Run a job###console-run-job";
const LABEL_W: f32 = 120.0;

#[derive(Default)]
pub(super) struct Form {
    opening: bool,
    active: bool,
    kind: usize,
    drafts: BTreeMap<&'static str, BTreeMap<&'static str, String>>,
    error: Option<String>,
}

/// A row of the dialog: its name, and what `field` draws in the room left
/// of `w`.
fn row(ui: &Ui, name: &str, w: f32, field: impl FnOnce(f32)) {
    let [x, y] = ui.cursor_screen_pos();
    text(ui, &crate::theme::paint(), x, y, size::FORM_ROW, LABEL_W - space::WORD, t::LABEL, name);
    ui.set_cursor_screen_pos([x + LABEL_W, y + size::FORM_FIELD]);
    field(w - LABEL_W);
    end_at(ui, [x, y + size::FORM_ROW + space::ICON]);
}

/// A parameter's name as it reads: `out_map` is `Out map`.
fn words(name: &str) -> String {
    let mut words = name.replace('_', " ");
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    words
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

    /// Draw it while it is open. The job it started.
    pub fn draw(&mut self, ui: &Ui, app: &mut App) -> Option<u64> {
        if std::mem::take(&mut self.opening) {
            ui.open_popup(TITLE);
        }
        let mut shown = true;
        let popup = crate::ui::kit::dialog::auto_dialog(ui, TITLE, Some(&mut shown));
        self.active = popup.is_some();
        let _popup = popup?;
        if ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
            return None;
        }

        let w = crate::ui::kit::dialog::dialog_width(ui, size::FORM_W);
        row(ui, "Job", w, |w| {
            let names: Vec<&str> = CATALOG.iter().map(|spec| spec.label).collect();
            if let Some(kind) = Combo::new("job-kind", Tip::new("Job", "Picks what to run"), names[self.kind], w).choose(ui, &names, self.kind) {
                (self.kind, self.error) = (kind, None);
            }
        });
        let spec = &CATALOG[self.kind];
        let values = self.drafts.entry(spec.key).or_default();
        for param in spec.params {
            let value = values.entry(param.name).or_default();
            let id = format!("job-{}-{}", spec.key, param.name);
            let name = words(param.name);
            if param.switch {
                let mut on = value == "true";
                let tip = Tip::new(param.hint.trim_start_matches("true: "), "Passes it to the job");
                row(ui, "", w, |_| {
                    if check(ui, &id, &tip, &mut on, false, None) {
                        *value = on.to_string();
                    }
                });
                continue;
            }
            let note = if param.required { "It must have this" } else { "It can be left empty" };
            row(ui, &name, w, |w| {
                TextField::new(&id, Tip::new(&name, param.hint).note(note), param.hint, w).show(ui, value);
            });
        }
        if let Some(why) = &self.error {
            feedback::explain(ui, Level::Error, why, w);
        }
        let empty = spec.params.iter().find(|p| p.required && values.get(p.name).is_none_or(|v| v.trim().is_empty()));
        let off = empty.map(|p| format!("Fill in {} first", words(p.name).to_lowercase()));
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::WORD]);
        match menu::dialog_foot(ui, "job", "Run", false, off.as_deref()) {
            Some(true) => {
                let params: BTreeMap<_, _> = values.iter().filter(|(_, v)| !v.trim().is_empty()).collect();
                match app.start_job(spec.key, &json!(params)) {
                    Ok(id) => {
                        ui.close_current_popup();
                        return Some(id);
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            Some(false) => ui.close_current_popup(),
            None => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_parameter_reads_as_words() {
        assert_eq!(super::words("out_map"), "Out map");
        assert_eq!(super::words(""), "");
    }
}
