//! The native debug editor for the kit's live values.

use dear_imgui_rs::Ui;

use crate::ui::{
    interact,
    kit::{
        button::Button,
        colour::{ColourField, Kept},
        feedback::{self, Level},
        field::{Change, Number},
        form::Property,
        look_values::{self, Edit, TOKENS, Token, Value},
        tips::Tip,
        tokens::{self as t, space},
        words::paragraph,
    },
};

#[derive(Default)]
pub(super) struct Editor {
    error: Option<String>,
    copied: bool,
}

impl Editor {
    pub(super) fn draw(&mut self, ui: &Ui) {
        let width = ui.content_region_avail()[0].max(1.0);
        let Some((file, snapshot)) = look_values::snapshot() else {
            feedback::explain(ui, Level::Error, "The live values worker is unavailable", width);
            return;
        };
        paragraph(ui, &file.display().to_string(), t::DIM, width);
        let code = look_values::as_code(&snapshot);
        if Button::new("copy-live-values", "Copy as code", "Copies the changed Rust consts")
            .off(code.is_empty().then_some("All values are as built"))
            .show(ui)
        {
            interact::set_system_text(ui, &code);
            self.copied = true;
        }
        ui.same_line_with_spacing(0.0, space::edge());
        if Button::new("reset-live-values", "Reset all", "Removes the override file and restores the built values")
            .off((!snapshot.ready).then_some("The override file is still being read"))
            .show(ui)
        {
            self.send(Edit::Reset(None));
        }
        if self.copied {
            ui.same_line_with_spacing(0.0, space::edge());
            feedback::message(ui, Level::Done, "Copied", 100.0);
        }

        if let Some(why) = &self.error {
            feedback::explain(ui, Level::Error, why, width);
        }
        if let Some((_, Err(why))) = &snapshot.last_write {
            feedback::explain(ui, Level::Error, why, width);
        }
        for why in &snapshot.problems {
            feedback::explain(ui, Level::Warning, why, width);
        }
        if !snapshot.ready {
            feedback::explain(ui, Level::Info, "Reading live values", width);
            return;
        }

        super::heading(ui, "Sizes and spacing");
        for token in TOKENS.iter().filter(|t| t.ends.is_some()) {
            self.row(ui, token, snapshot.value(token), snapshot.values.contains_key(token.name));
        }
        super::heading(ui, "Colours");
        for token in TOKENS.iter().filter(|t| t.ends.is_none()) {
            self.row(ui, token, snapshot.value(token), snapshot.values.contains_key(token.name));
        }
    }

    fn send(&mut self, edit: Edit) {
        self.copied = false;
        self.error = look_values::send(edit).err();
    }

    fn row(&mut self, ui: &Ui, token: &Token, current: Value, overridden: bool) {
        let tip = Tip::new(token.name, "Writes this live value to the override file");
        let change = if overridden { Change::Everywhere } else { Change::None };
        let built = match token.built {
            Value::Colour(c) => format!("{c:.3?}"),
            Value::Number(n) => format!("{n} pt"),
        };
        let mut next = current;
        let mut changed = false;
        let hit = Property { id: token.name, tip, change, was: &built, ..Property::default() }.form(ui, |w, _| {
            changed = match &mut next {
                Value::Colour(colour) => ColourField::new(token.name, tip, w, Kept::Screen).change(change).show(ui, colour).changed,
                Value::Number(number) => Number::new(token.name, tip, w)
                    .ends(token.ends.expect("numeric token range"))
                    .unit("pt")
                    .change(change)
                    .show(ui, number),
            };
        });
        if hit.reset {
            self.send(Edit::Reset(Some(token.name)));
        } else if changed {
            match token.check(next) {
                Ok(value) => self.send(Edit::Set(token.name, value)),
                Err(why) => self.error = Some(why),
            }
        }
    }
}
