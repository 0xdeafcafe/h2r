//! Every icon of the game's font, to put one in the words of a string.

use dear_imgui_rs::Ui;

use crate::app::glyph_set;
use crate::theme;
use crate::ui::kit::icon;
use crate::ui::kit::layout::{self, Area, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, touch};
use crate::ui::screens::glyphs::Sheet;
use crate::ui::screens::parts::words_in;

/// An icon to pick, and how many stand side by side.
const CELL: f32 = size::PANE_TOOLS;
const ACROSS: usize = 12;
/// Rows of them seen at once.
const ROWS: usize = 9;

/// Every icon there is, to pick one of.
pub(super) fn pick(ui: &Ui, sheet: Option<Sheet<'_>>, why: &str) -> Option<u16> {
    let wide = ACROSS as f32 * CELL + space::EDGE + size::ICON;
    let Some(sheet) = sheet else {
        Area::here(ui, [wide, size::PANE_TOOLS]).scroll(ui, "##string-icons-none", |column| {
            column.put(|_| words_in(ui, why));
        });
        return None;
    };
    let units = &sheet.glyphs.units;
    let rows = units.len().div_ceil(ACROSS);
    let mut picked = None;
    Area::here(ui, [wide, rows.min(ROWS) as f32 * CELL]).scroll(ui, "##string-icons", |column| {
        column.put(|_| layout::tiles(ui, ACROSS as f32 * CELL, [CELL; 2], 0.0, units.len(), |n, cell| {
            let unit = units[n];
            let says = glyph_set::describe(unit);
            let on = touch(ui, &format!("##string-icon-{unit:04x}"), cell.size(), &Tip::new(&says, "Puts it in the words, at the cursor"));
            let dl = theme::paint();
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
            if let Some((from, to)) = sheet.glyphs.uv(unit) {
                let room = cell.pad(Pad::all(size::FORM_FIELD)).width();
                let shape = sheet.glyphs.shape(unit);
                let dims = if shape > 1.0 { [room, (room / shape).round()] } else { [(room * shape).round(), room] };
                let (a, b) = cell.stick(Stick::Centre, dims).corners();
                icon::part(ui, sheet.picture, a, b, from, to);
            }
            on.ring(ui, &dl, false);
            if on.clicked {
                picked = Some(unit);
            }
        }));
    });
    if picked.is_some() {
        ui.close_current_popup();
    }
    picked
}
