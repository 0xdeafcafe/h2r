//! Every icon of the game's font, to put one in the words of a string.

use dear_imgui_rs::Ui;

use crate::app::glyph_set;
use crate::theme;
use crate::ui::kit::icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, scroll, touch};
use crate::ui::screens::glyphs::Sheet;
use crate::ui::screens::parts::words_in;

/// An icon to pick, and how many stand side by side.
const CELL: f32 = 28.0;
const ACROSS: usize = 12;
/// Rows of them seen at once.
const ROWS: f32 = 9.0;

/// Every icon there is, to pick one of.
pub(super) fn pick(ui: &Ui, sheet: Option<Sheet<'_>>, why: &str) -> Option<u16> {
    let wide = ACROSS as f32 * CELL + space::EDGE + size::ICON;
    let Some(sheet) = sheet else {
        scroll(ui, "##string-icons-none", [wide, size::ROW + 2.0 * space::ICON], || words_in(ui, why));
        return None;
    };
    let units = &sheet.glyphs.units;
    let rows = units.len().div_ceil(ACROSS);
    let mut picked = None;
    scroll(ui, "##string-icons", [wide, (rows as f32).min(ROWS) * CELL], || {
        let [left, top] = ui.cursor_screen_pos();
        for (n, unit) in units.iter().enumerate() {
            let at = [left + (n % ACROSS) as f32 * CELL, top + (n / ACROSS) as f32 * CELL];
            ui.set_cursor_screen_pos(at);
            let says = glyph_set::describe(*unit);
            let on = touch(ui, &format!("##string-icon-{unit:04x}"), [CELL, CELL], &Tip::new(&says, "Puts it in the words, at the cursor"));
            let dl = theme::paint();
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
            if let Some((from, to)) = sheet.glyphs.uv(*unit) {
                // One wider than its cell is drawn smaller, whole.
                let (room, shape) = (CELL - 4.0, sheet.glyphs.shape(*unit));
                let (w, h) = if shape > 1.0 { (room, (room / shape).round()) } else { ((room * shape).round(), room) };
                let a = [(on.min[0] + (CELL - w) * 0.5).floor(), (on.min[1] + (CELL - h) * 0.5).floor()];
                icon::part(ui, sheet.picture, a, [a[0] + w, a[1] + h], from, to);
            }
            on.ring(ui, &dl, false);
            if on.clicked {
                picked = Some(*unit);
            }
        }
    });
    if picked.is_some() {
        ui.close_current_popup();
    }
    picked
}
