//! The open script's options, and the light its matches play under, changed
//! as values (docs/apps/studio/design/game-types.md, "Options"). A change
//! rewrites one value of the source (`rules::form`) and is a step of its own
//! history, which Undo takes back while the text is as the step left it.

use rules::form::{self, Declared, LIGHT};
use rules::settings;

use super::RulesEditor;
use crate::app::game_setup::steps::Steps;

/// What the Options pane has changed.
#[derive(Clone, Debug, Default)]
pub struct Form {
    steps: Steps<String>,
    /// The text the newest step left: its history is no other text's.
    stepped: Option<String>,
    /// What the blob of a text declares, kept until the text changes.
    read: Option<(String, Read)>,
    /// The same of the text as last opened or saved.
    was: Option<(String, Read)>,
}

/// What a script that compiles offers to change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub options: Vec<Declared>,
    pub light: Vec<Light>,
    /// Why there is nothing to change: the script does not compile.
    pub problem: Option<String>,
}

/// One of the settings that say what light a match plays under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Light {
    /// Its name in the script: `time_of_day`.
    pub name: &'static str,
    pub label: &'static str,
    /// The script's value, or `None` when it leaves it to the map.
    pub value: Option<i32>,
    pub lo: i32,
    pub hi: i32,
}

impl Light {
    /// A value in words: "Noon", "17:00", "24 minutes".
    pub fn words(&self, value: i32) -> String {
        settings::named(self.name).map_or_else(|| value.to_string(), |(index, _)| settings::value_label(index, value))
    }
}

impl Form {
    /// A press or a drag ended: the next change is a step of its own.
    pub fn seal(&mut self) {
        self.steps.seal();
    }

    /// Whether it can undo, and redo, on `text`.
    pub fn can(&self, text: &str) -> (bool, bool) {
        if self.stepped.as_deref() != Some(text) {
            return (false, false);
        }
        (self.steps.can_undo(), self.steps.can_redo())
    }

    /// The script before and after each step from `text`, the next one first.
    pub fn changes<'a>(&'a self, text: &'a String, undo: bool) -> impl Iterator<Item = (&'a String, &'a String)> {
        let held = self.stepped.as_ref() == Some(text);
        self.steps.changes(text, undo).filter(move |_| held)
    }
}

fn read(text: &str) -> Read {
    let ir = match rules::compile(text) {
        Ok(ir) => ir,
        Err(e) => return Read { problem: Some(e.to_string()), ..Read::default() },
    };
    let light = LIGHT
        .into_iter()
        .filter_map(|name| {
            let (_, row) = settings::named(name)?;
            let (lo, hi) = row.kind.range();
            Some(Light { name: row.name, label: row.label, value: form::setting(&ir, name), lo, hi })
        })
        .collect();
    Read { options: form::declared(&ir), light, problem: None }
}

impl RulesEditor {
    /// What the script offers to change, read again when its text changes.
    pub fn form_read(&mut self) -> &Read {
        if self.form.read.as_ref().is_none_or(|(of, _)| *of != self.text) {
            self.form.read = Some((self.text.clone(), read(&self.text)));
        }
        &self.form.read.as_ref().expect("just read").1
    }

    /// The same of the script as last opened or saved: what a changed value
    /// was.
    pub fn form_was(&mut self) -> &Read {
        if self.form.was.as_ref().is_none_or(|(of, _)| *of != self.saved) {
            self.form.was = Some((self.saved.clone(), read(&self.saved)));
        }
        &self.form.was.as_ref().expect("just read").1
    }

    /// The option `name` starts at `value` from here on. Changes of one
    /// option in a row, as a drag makes, are one step until
    /// [`Form::seal`].
    pub fn set_option(&mut self, name: &str, value: i32) -> Result<(), String> {
        let text = form::set_default(&self.text, name, value)?;
        self.form_write(text, format!("option {name}"));
        self.live.slide(name, value);
        Ok(())
    }

    /// The `settings` line `name` holds `value`, or is taken out.
    pub fn set_setting(&mut self, name: &str, value: Option<i32>) -> Result<(), String> {
        let text = form::set_setting(&self.text, name, value)?;
        self.form_write(text, format!("setting {name}"));
        Ok(())
    }

    pub(super) fn form_write(&mut self, text: String, run: String) {
        if text == self.text {
            return;
        }
        self.form_record(&text, Some(run));
        self.set_text(text);
    }

    /// `edit` of the steps the script is read as, one step of Undo, with the
    /// keyboard left where it is. The pane's own Undo has it: the text's
    /// answers only while the caret is in it.
    pub(crate) fn step_write(&mut self, edit: super::Edit) {
        if edit.text == self.text {
            return;
        }
        self.form_record(&edit.text, None);
        self.apply_quietly(edit);
    }

    fn form_record(&mut self, text: &String, run: Option<String>) {
        if self.form.stepped.as_deref() != Some(self.text.as_str()) {
            self.form.steps = Steps::default();
        }
        self.form.steps.record(self.text.clone(), text, run);
        self.form.stepped = Some(text.clone());
    }

    /// One step back or forward through what the pane changed. Whether
    /// there was one.
    pub fn form_step(&mut self, undo: bool) -> bool {
        if self.form.stepped.as_deref() != Some(self.text.as_str()) {
            return false;
        }
        let Some(text) = self.form.steps.step(self.text.clone(), undo) else { return false };
        self.form.stepped = Some(text.clone());
        self.live.stepped(&self.text, &text);
        self.set_text(text);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(name: &str) -> RulesEditor {
        let mut r = RulesEditor::default();
        r.open_starter(name).unwrap();
        r
    }

    #[test]
    fn an_option_dragged_is_one_step_and_undo_puts_it_back() {
        let mut r = opened("Slayer");
        let before = r.text.clone();
        r.set_option("kill_points", 2).unwrap();
        r.set_option("kill_points", 4).unwrap();
        assert!(r.text.contains("option kill_points: int 1..5 = 4 "));
        assert!(r.dirty());
        assert_eq!((r.form_was().options[0].default, r.form_read().options[0].default), (1, 4));
        assert_eq!(r.form.can(&r.text), (true, false));
        assert!(r.form_step(true));
        assert_eq!(r.text, before);
        assert!(!r.form_step(true));
        assert!(r.form_step(false));
        assert!(r.text.contains("= 4 "));
        r.form.seal();
        r.set_option("kill_points", 5).unwrap();
        assert!(r.form_step(true) && r.text.contains("= 4 "));
    }

    /// What is typed after a change is the text's own: the pane's history
    /// does not go over it.
    #[test]
    fn a_text_typed_since_has_nothing_to_undo_here() {
        let mut r = opened("Slayer");
        r.set_option("kill_points", 2).unwrap();
        r.text.push_str("\n// mine\n");
        assert_eq!(r.form.can(&r.text), (false, false));
        assert!(!r.form_step(true));
    }

    #[test]
    fn the_time_of_day_is_read_set_and_left_to_the_map_again() {
        let mut r = opened("Slayer");
        let hour = |r: &mut RulesEditor| r.form_read().light[0].clone();
        assert_eq!((hour(&mut r).name, hour(&mut r).value), ("time_of_day", None));
        r.set_setting("time_of_day", Some(17)).unwrap();
        let now = hour(&mut r);
        assert_eq!((now.value, now.words(17)), (Some(17), "17:00".to_owned()));
        r.set_setting("time_of_day", None).unwrap();
        assert_eq!(hour(&mut r).value, None);
        assert!(r.set_setting("time_of_day", Some(99)).is_err());
    }

    #[test]
    fn a_script_that_does_not_compile_says_why_it_has_no_options() {
        let mut r = RulesEditor::default();
        assert_eq!(r.form_read().options.len(), 1);
        r.set_text("rules \"T\" 1\non kill( {\n".to_owned());
        let read = r.form_read();
        assert!(read.options.is_empty() && read.problem.is_some());
    }
}
