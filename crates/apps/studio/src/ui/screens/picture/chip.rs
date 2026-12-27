//! What is said at the foot of the picture and of what wears it: a stripe's
//! pieces, and where the same dots are worn. It shows what it says while the
//! pointer is on it (docs/apps/studio/design/picture.md, "Both sides").

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{label, still, text, touch};

pub(super) struct Chip<'a> {
    pub id: &'a str,
    pub words: &'a str,
    /// Said after them, dim, where there is room.
    pub more: &'a str,
    pub does: &'a str,
}

impl Chip<'_> {
    /// Draws it over what is `wide` and has its bottom left at `corner`.
    /// Whether the pointer or the keyboard is on it.
    pub(super) fn show(&self, ui: &Ui, [x, bottom]: [f32; 2], wide: f32) -> bool {
        let room = wide - 2.0 * space::EDGE;
        let inset = 2.0 * space::WORD;
        let words = ui.calc_text_size(self.words)[0].ceil();
        let more = if self.more.is_empty() { 0.0 } else { ui.calc_text_size(self.more)[0].ceil() + inset };
        let more = if words + more + inset > room { 0.0 } else { more };
        let wide = (words + more + inset).min(room);
        if wide <= inset {
            return false;
        }
        let mut on = false;
        ui.set_cursor_screen_pos([x + space::EDGE, bottom - size::TOOL - space::EDGE]);
        still(ui, &format!("##{}-glass", self.id), [wide, size::TOOL], || {
            bar::glass(ui, [wide, size::TOOL]);
            let [x, y] = ui.cursor_screen_pos();
            let hit = touch(ui, &label(self.words, self.id), [wide, size::TOOL], &Tip::new(self.words, self.does));
            on = hit.hovered || hit.focused;
            let dl = theme::paint();
            text(ui, &dl, x + space::WORD, y, size::TOOL, wide - inset, t::TEXT, self.words);
            if more > 0.0 {
                text(ui, &dl, x + space::WORD + words + inset, y, size::TOOL, more, t::LABEL, self.more);
            }
            hit.ring(ui, &dl, false);
        });
        on
    }
}
