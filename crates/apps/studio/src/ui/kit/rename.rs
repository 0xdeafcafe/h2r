//! F2 and the draft of a name while a control lends its place to an editor.

use dear_imgui_rs::{Key, Ui, sys};

use super::field::{self, Boxed, TextField};
use super::tips::{Bound, Tip};
use super::tokens::{size, space};
use super::touch::{Touch, end_at, mid};
use crate::ui::interact;

/// A bare F2. A text editor can use this for its own rename command.
pub(crate) fn pressed(ui: &Ui) -> bool {
    let io = ui.io();
    !io.key_shift() && !io.key_alt() && !io.key_ctrl() && !io.key_super()
        && crate::ui::kit::touch::posed().is_none()
        && ui.is_key_pressed_with_repeat(Key::F2, false)
}

/// F2 belongs to the item with focus even after its keyboard ring is hidden.
pub(crate) fn requested(ui: &Ui, on: &Touch) -> bool {
    pressed(ui) && !interact::text_active(ui) && super::focus::owns(ui, on.id)
}

/// F2 for the last item drawn, including a Properties name field.
pub(crate) fn focused(ui: &Ui) -> bool {
    if !pressed(ui) {
        return false;
    }
    // SAFETY: reads the last item in the current UI context.
    let id = unsafe { (*sys::igGetCurrentContext()).LastItemData.ID };
    super::focus::owns(ui, id)
}

/// Repeat F2 in a name field that already owns the keyboard.
pub(crate) fn reselect(ui: &Ui) -> bool {
    if !focused(ui) || !ui.is_item_active() {
        return false;
    }
    // SAFETY: the active input state belongs to the field just drawn.
    unsafe {
        let g = &mut *sys::igGetCurrentContext();
        if g.InputTextState.ID != g.LastItemData.ID {
            return false;
        }
        sys::ImGuiInputTextState_SelectAll(&mut g.InputTextState);
    }
    true
}

/// The decision made in the name field just drawn.
pub(crate) fn finish(ui: &Ui, keeps_on_leave: bool) -> Option<bool> {
    if interact::cancelled_edit(ui) {
        Some(false)
    } else if field::returned(ui) || (keeps_on_leave && ui.is_item_deactivated_after_edit()) {
        Some(true)
    } else {
        None
    }
}

/// The name is kept in a draft until Return.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draft<T> {
    pub(crate) of: T,
    before: String,
    typed: String,
    focus: bool,
    /// The whole name is picked as the field opens, so typing replaces it.
    all: bool,
    /// The caret goes to the end as the field opens again after a refusal.
    end: bool,
    problem: Option<String>,
}

impl<T> Draft<T> {
    pub(crate) fn new(of: T, name: &str) -> Self {
        Self { of, before: name.to_owned(), typed: name.to_owned(), focus: true, all: true, end: false, problem: None }
    }

    pub(crate) fn unfocused(mut self) -> Self {
        (self.focus, self.all) = (false, false);
        self
    }

    pub(crate) fn focus(&mut self) {
        (self.focus, self.all, self.end) = (true, true, false);
    }

    pub(crate) fn text(&self) -> &str {
        &self.typed
    }

    pub(crate) fn refuse(&mut self, why: String) {
        self.problem = Some(why);
        // What was typed is there to be put right.
        (self.focus, self.all, self.end) = (true, false, true);
        crate::perf::keep_drawing("rename refusal");
    }

    /// The caller drops the draft after either kind of completion. The
    /// inside option is the changed name, if one is to be applied.
    pub(crate) fn show(&mut self, ui: &Ui, field: TextField<'_>) -> Option<Option<String>> {
        self.show_checked(ui, field, |_| Ok(()))
    }

    pub(crate) fn show_checked(
        &mut self,
        ui: &Ui,
        field: TextField<'_>,
        check: impl FnOnce(&str) -> Result<(), String>,
    ) -> Option<Option<String>> {
        self.field_checked(ui, field, false, check)
    }

    pub(crate) fn field_checked(
        &mut self,
        ui: &Ui,
        field: TextField<'_>,
        keeps_on_leave: bool,
        check: impl FnOnce(&str) -> Result<(), String>,
    ) -> Option<Option<String>> {
        let width = field.width();
        let field = (if self.all { field.select_all() } else { field }).on_return();
        self.edit(ui, width, keeps_on_leave, |w, text, end| {
            field.with_width(w).show_at_end(ui, text, end)
        }, check)
    }

    /// Keep a Properties row's boxed field, including its type-to-replace
    /// and focus-leave behaviour, while sharing the checked draft.
    pub(crate) fn boxed_checked(
        &mut self,
        ui: &Ui,
        id: &str,
        box_: Boxed<'_>,
        hint: &str,
        check: impl FnOnce(&str) -> Result<(), String>,
    ) -> Option<Option<String>> {
        self.edit(ui, box_.width, true, |w, text, end| {
            Boxed { width: w, ..box_ }.show(ui, |w| field::typed_at_end(ui, id, text, hint, w, end))
        }, check)
    }

    fn edit(
        &mut self,
        ui: &Ui,
        width: f32,
        keeps_on_leave: bool,
        field: impl FnOnce(f32, &mut String, &mut bool) -> bool,
        check: impl FnOnce(&str) -> Result<(), String>,
    ) -> Option<Option<String>> {
        if std::mem::take(&mut self.focus) {
            ui.set_keyboard_focus_here();
        }
        let [x, y] = ui.cursor_screen_pos();
        let gap = self.problem.as_ref().map_or(0.0, |why| {
            (ui.calc_text_size(why)[0] + space::WORD).min(width * 0.6)
        });
        let before = self.problem.as_ref().map(|_| self.typed.clone());
        let entered = field(width - gap, &mut self.typed, &mut self.end);
        reselect(ui);
        let done = finish(ui, keeps_on_leave).or(entered.then_some(true));
        let left = ui.is_item_deactivated();
        if before.is_some_and(|text| text != self.typed) && done != Some(false) {
            self.problem = None;
        }
        if let Some(why) = &self.problem && gap > 0.0 {
            let from = x + width - gap + space::WORD;
            reason(ui, [from, y], x + width - from, why);
        }
        match done {
            Some(false) => Some(None),
            Some(true) => {
                let answer = self.answer(check);
                if self.focus {
                    // This input is still the last item. Queue its focus
                    // now, so the first frame after Return reopens it.
                    ui.set_keyboard_focus_here_with_offset(-1);
                    self.focus = false;
                }
                answer
            }
            None if left && self.problem.is_none() => Some(None),
            None => None,
        }
    }

    /// Draw the draft in the same space as its row.
    pub(crate) fn row(&mut self, ui: &Ui, id: &str, height: f32) -> Option<Option<String>> {
        self.row_checked(ui, id, height, |_| Ok(()))
    }

    pub(crate) fn row_checked(
        &mut self,
        ui: &Ui,
        id: &str,
        height: f32,
        check: impl FnOnce(&str) -> Result<(), String>,
    ) -> Option<Option<String>> {
        let [x, y] = ui.cursor_screen_pos();
        let width = (ui.content_region_avail()[0] - 2.0 * space::EDGE).max(1.0);
        let tip = Tip::new("Name", "Return keeps it. Escape puts it back").key(Bound::Own("Return"));
        ui.set_cursor_screen_pos([x + space::EDGE, mid(y, height, size::FIELD)]);
        let finished = self.show_checked(ui, TextField::new(id, tip, "A name", width), check);
        end_at(ui, [x, y + height]);
        finished
    }

    fn answer(&mut self, check: impl FnOnce(&str) -> Result<(), String>) -> Option<Option<String>> {
        let name = self.typed.trim();
        let checked = if name.is_empty() {
            Err("Enter a name".to_owned())
        } else if name == self.before.trim() {
            return Some(None);
        } else {
            check(name)
        };
        match checked {
            Ok(()) => Some(Some(name.to_owned())),
            Err(why) => {
                self.refuse(why);
                None
            }
        }
    }
}

/// Show the refusal inside the field's row. Hover gives the full words
/// when the row is too narrow to show them.
pub(crate) fn reason(ui: &Ui, [x, y]: [f32; 2], width: f32, why: &str) {
    if width <= 0.0 {
        return;
    }
    super::touch::text(ui, &crate::theme::paint(), x, y, size::FIELD, width, crate::theme::WARN, why);
    if ui.is_mouse_hovering_rect([x, y], [x + width, y + size::FIELD]) {
        super::tips::offer(ui, &Tip::new("Name", why), [x, y], [x + width, y + size::FIELD]);
    }
}

/// The name is available amongst other names in the same scope.
pub(crate) fn unique<'a>(name: &str, taken: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    if taken.into_iter().any(|other| other.eq_ignore_ascii_case(name)) {
        Err("That name is already taken".to_owned())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_and_taken_names_keep_the_draft_for_another_attempt() {
        let mut draft = Draft::new(3, "Old").unfocused();
        assert_eq!(draft.answer(|_| Ok(())), Some(None));
        draft.typed = "Taken ".into();
        assert_eq!(draft.answer(|name| unique(name, ["taken"])), None);
        assert_eq!(draft.typed, "Taken ");
        assert_eq!(draft.problem.as_deref(), Some("That name is already taken"));
        assert!(draft.focus && draft.end && !draft.all);
        draft.typed = "  ".into();
        assert_eq!(draft.answer(|_| Ok(())), None);
        assert_eq!(draft.problem.as_deref(), Some("Enter a name"));
        draft.typed = "New ".into();
        assert_eq!(draft.answer(|name| unique(name, ["taken"])), Some(Some("New".into())));
        assert_eq!(draft.of, 3);
    }
}
