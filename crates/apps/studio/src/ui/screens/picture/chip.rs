//! What is said at the foot of the picture and of what wears it: a stripe's
//! pieces, and where the same dots are worn. It shows what it says while the
//! pointer is on it (docs/apps/studio/design/picture.md, "Both sides").

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::layout::{Area, Len, Pad, Stick};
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
    /// Draws it over the bottom left of the picture.
    /// Whether the pointer or the keyboard is on it.
    pub(super) fn show(&self, ui: &Ui, stage: Area) -> bool {
        let stage = stage.pad(Pad::all(space::EDGE));
        let room = stage.width();
        let inset = 2.0 * space::WORD;
        let words = ui.calc_text_size(self.words)[0].ceil();
        let more = if self.more.is_empty() { 0.0 } else { ui.calc_text_size(self.more)[0].ceil() + inset };
        let more = if words + more + inset > room { 0.0 } else { more };
        let wide = (words + more + inset).min(room);
        if wide <= inset {
            return false;
        }
        let mut on = false;
        stage.stick(Stick::BottomLeft, [wide, size::TOOL]).draw(ui, |chip| {
            still(ui, &format!("##{}-glass", self.id), chip.size(), || {
                bar::glass(ui, chip.size());
                let content = Area::here(ui, chip.size()).pad(Pad::sides(space::WORD, 0.0));
                let hit = touch(ui, &label(self.words, self.id), chip.size(), &Tip::new(self.words, self.does));
                on = hit.hovered || hit.focused;
                let dl = theme::paint();
                let parts = if more > 0.0 { vec![Len::Is(words), Len::REST] } else { vec![Len::REST] };
                let labels = [(self.words, t::TEXT), (self.more, t::LABEL)];
                for ((words, ink), cell) in labels.into_iter().zip(content.columns(&parts, inset)) {
                    let ([x, y], _) = cell.corners();
                    text(ui, &dl, x, y, cell.height(), cell.width(), ink, words);
                }
                hit.ring(ui, &dl, false);
            });
        });
        on
    }
}
