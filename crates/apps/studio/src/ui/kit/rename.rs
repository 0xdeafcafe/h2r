//! F2 and the draft of a name while a control lends its place to an editor.

use dear_imgui_rs::{Key, Ui};

use super::field::{self, TextField};
use super::tips::{Bound, Tip};
use super::tokens::{size, space};
use super::touch::{Touch, end_at, mid};
use crate::ui::interact;

/// A bare F2. A text editor can use this for its own rename command.
pub(crate) fn pressed(ui: &Ui) -> bool {
    let io = ui.io();
    !io.key_shift() && !io.key_alt() && !io.key_ctrl() && !io.key_super()
        && crate::theme::posed().is_none()
        && ui.is_key_pressed_with_repeat(Key::F2, false)
}

/// F2 belongs to the item with focus even after its keyboard ring is hidden.
pub(crate) fn requested(ui: &Ui, on: &Touch) -> bool {
    pressed(ui) && !interact::text_active(ui) && super::focus::owns(ui, on.id)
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
    empty: bool,
}

impl<T> Draft<T> {
    pub(crate) fn new(of: T, name: &str) -> Self {
        Self { of, before: name.to_owned(), typed: name.to_owned(), focus: true, empty: false }
    }

    pub(crate) fn allows_empty(mut self) -> Self {
        self.empty = true;
        self
    }

    /// The caller drops the draft after either kind of completion. The
    /// inside option is the changed name, if one is to be applied.
    pub(crate) fn show(&mut self, ui: &Ui, field: TextField<'_>) -> Option<Option<String>> {
        if std::mem::take(&mut self.focus) {
            ui.set_keyboard_focus_here();
        }
        field.show(ui, &mut self.typed);
        finish(ui, false).map(|keep| self.answer(keep)).or_else(|| {
            ui.is_item_deactivated().then_some(None)
        })
    }

    /// Draw the draft in the same space as its row.
    pub(crate) fn row(&mut self, ui: &Ui, id: &str, height: f32) -> Option<Option<String>> {
        let [x, y] = ui.cursor_screen_pos();
        let width = (ui.content_region_avail()[0] - 2.0 * space::EDGE).max(1.0);
        let tip = Tip::new("Name", "Return keeps it. Escape puts it back").key(Bound::Own("Return"));
        ui.set_cursor_screen_pos([x + space::EDGE, mid(y, height, size::FIELD)]);
        let finished = self.show(ui, TextField::new(id, tip, "A name", width));
        end_at(ui, [x, y + height]);
        finished
    }

    fn answer(&self, keep: bool) -> Option<String> {
        (keep && self.typed.trim() != self.before && (self.empty || !self.typed.trim().is_empty()))
            .then(|| self.typed.trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_kept_nonempty_change_becomes_the_new_name() {
        let mut draft = Draft::new(3, "Old");
        assert_eq!(draft.answer(true), None);
        draft.typed = "New ".into();
        assert_eq!(draft.answer(false), None, "Escape puts back the original");
        assert_eq!(draft.answer(true).as_deref(), Some("New"));
        draft.typed = "  ".into();
        assert_eq!(draft.answer(true), None);
        assert_eq!(draft.of, 3);
    }
}
