//! The dialog that runs a job: which one, and the parameters its contract
//! asks for (the one `job.start` reads).

use std::collections::BTreeMap;

use dear_imgui_rs::Ui;
use serde_json::json;

use crate::app::{App, jobs::CATALOG};
use crate::ui::kit::button::check;
use crate::ui::kit::field::Combo;
use crate::ui::kit::tips::Tip;

const TITLE: &str = "Run a job###console-run-job";

#[derive(Default)]
pub(super) struct Form {
    opening: bool,
    active: bool,
    kind: usize,
    drafts: BTreeMap<&'static str, BTreeMap<&'static str, String>>,
    error: Option<String>,
}

/// A parameter's name as it reads: `out_map` is `Out map`.
fn words(name: &str) -> String {
    match name {
        "repo" => return "Tags".to_owned(),
        "scenario" => return "Level".to_owned(),
        _ => {}
    }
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
        let mut shown = std::mem::take(&mut self.opening) || self.active;
        let mut started = None;
        crate::ui::kit::dialog::Dialog::new(TITLE).lead("Choose a job and give it the details it needs.").show(ui, &mut shown, |d| {
            d.body(|| {
                d.form("Job", |w| {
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
                        d.form("", |_| {
                            if check(ui, &id, &tip, &mut on, false, None) {
                                *value = on.to_string();
                            }
                        });
                        continue;
                    }
                    let note = if param.required { "It must have this" } else { "It can be left empty" };
                    if d.input(&name, &id, Tip::new(&name, param.hint).note(note), param.hint, value, None) {
                        self.error = None;
                    }
                }
                if let Some(why) = &self.error {
                    d.error(why);
                }
            });
            let spec = &CATALOG[self.kind];
            let values = self.drafts.entry(spec.key).or_default();
            let empty = spec
                .params
                .iter()
                .find(|p| p.required && values.get(p.name).is_none_or(|v| v.trim().is_empty()));
            let off = empty.map(|p| format!("Fill in {} first", words(p.name).to_lowercase()));
            match d.action("job", "Run", false, off.as_deref()) {
                Some(true) => {
                    let params: BTreeMap<_, _> = values.iter().filter(|(_, v)| !v.trim().is_empty()).collect();
                    match app.start_job(spec.key, &json!(params)) {
                        Ok(id) => started = Some(id),
                        Err(e) => self.error = Some(e),
                    }
                    started.is_some()
                }
                picked => picked.is_some(),
            }
        });
        self.active = shown;
        started
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_parameter_reads_as_words() {
        assert_eq!(super::words("out_map"), "Out map");
        assert_eq!(super::words(""), "");
        assert_eq!(super::words("scenario"), "Level");
    }
}
