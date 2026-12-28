use std::ops::Range;

use code_edit::{Buffer, FindOptions};
use dear_imgui_rs::{Key, Ui};

use crate::ui::kit::{button::Button, field, tips::Tip, words};

#[derive(Clone, Debug, Default)]
pub(super) struct Search {
    pub open: bool,
    replace: bool,
    focus: bool,
    find: String,
    into: String,
    options: FindOptions,
    matches: Vec<Range<usize>>,
    revision: Option<u64>,
    error: Option<String>,
}

impl Search {
    pub fn next(&self, buffer: &mut Buffer, backwards: bool) -> bool {
        buffer.find_next(&self.find, self.options, backwards).unwrap_or(false)
    }

    pub fn begin(&mut self, buffer: &Buffer, replace: bool) {
        self.open = true;
        self.replace |= replace;
        self.focus = true;
        let selection = buffer.primary().range();
        let selected = &buffer.text()[selection];
        if !selected.is_empty() && !selected.contains('\n') && !self.options.in_selection {
            self.find = selected.to_owned();
            self.revision = None;
        }
    }

    pub fn matches(&mut self, buffer: &Buffer) -> &[Range<usize>] {
        if !self.open {
            return &[];
        }
        let revision = buffer.revision();
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.matches.clear();
            self.error = None;
            if !self.find.is_empty() {
                match buffer.find_all(&self.find, self.options) {
                    Ok(found) => self.matches = found,
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
        }
        &self.matches
    }

    pub fn draw(&mut self, ui: &Ui, buffer: &mut Buffer, focus: &mut bool) -> bool {
        if std::mem::take(&mut self.focus) {
            ui.set_keyboard_focus_here();
        }
        let field_w = (ui.content_region_avail()[0] * 0.4).clamp(80.0, 248.0);
        let tip = Tip::new("Find", "Find text in this source");
        if field::TextField::new("code-find", tip, "Find", field_w).show(ui, &mut self.find) {
            self.revision = None;
        }
        let in_find = ui.is_item_active() || ui.is_item_deactivated();
        let return_here = in_find && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        let shift = ui.io().key_shift();
        let off = self.find.is_empty().then_some("Enter text to find");
        ui.same_line();
        let prev = Button::new("code-previous", "Previous", "Select the previous match").beside_field().off(off).show(ui);
        ui.same_line();
        let next = Button::new("code-next", "Next", "Select the next match").beside_field().off(off).show(ui);
        ui.same_line();
        let close = Button::new("code-close-find", "Close", "Close Find and return to the source").beside_field().show(ui);
        if close || (in_find && ui.is_key_pressed(Key::Escape)) {
            self.open = false;
            *focus = true;
            return false;
        }
        let mut changed = false;
        for (id, label, tip, toggle) in [
            ("code-match-case", "Match case", "Match capital and lower case exactly", &mut self.options.case_sensitive),
            ("code-whole-word", "Whole word", "Match complete words", &mut self.options.whole_word),
            ("code-regex", "Regex", "Use a regular expression", &mut self.options.regex),
            ("code-in-selection", "In selection", "Limit the search to the source selection", &mut self.options.in_selection),
        ] {
            if id != "code-match-case" { ui.same_line(); }
            let need_selection = id == "code-in-selection" && !*toggle
                && buffer.cursors().iter().all(|cursor| cursor.range().is_empty());
            if crate::ui::kit::button::tick(ui, id, &Tip::new(label, tip), toggle, need_selection.then_some("Select source text first")) {
                changed = true;
                if id == "code-in-selection" {
                    if *toggle {
                        buffer.set_find_scope();
                    } else {
                        buffer.clear_find_scope();
                    }
                }
            }
        }
        if changed {
            self.revision = None;
        }

        let count = self.matches(buffer).len();
        let (mut replace, mut all) = (false, false);
        if self.replace {
            let tip = Tip::new("Replace with", "Text to put in place of each match");
            field::TextField::new("code-replacement", tip, "Replace with", field_w).show(ui, &mut self.into);
            let off = (count == 0).then_some("There are no matches to replace");
            ui.same_line();
            replace = Button::new("code-replace-one", "Replace", "Replace the selected or next match").beside_field().off(off).show(ui);
            ui.same_line();
            all = Button::new("code-replace-all", "Replace all", "Replace every match in one undo step").beside_field().off(off).show(ui);
        } else {
            ui.same_line();
            if Button::new("code-show-replace", "Replace…", "Show the replacement field").show(ui) {
                self.replace = true;
            }
        }
        if let Some(error) = &self.error {
            words::muted(ui, "Invalid regular expression");
            crate::ui::kit::tips::last(ui, &Tip::new("Invalid regular expression", error));
        } else {
            words::muted(ui, &match count {
                1 => "1 match".to_owned(),
                n => format!("{n} matches"),
            });
        }
        if count == 0 {
            false
        } else if all {
            buffer.replace_all(&self.find, &self.into, self.options).is_ok_and(|n| n > 0)
        } else if replace {
            buffer.replace_one(&self.find, &self.into, self.options).unwrap_or(false)
        } else if prev || next || return_here {
            self.next(buffer, prev || (return_here && shift))
        } else {
            false
        }
    }
}
