//! A piece in hand or the one piece repeated along a path.

use dear_imgui_rs::Ui;

use crate::ui::kit::card::Card;
use crate::ui::kit::field::Shown;
use crate::ui::kit::layout::{self, Len, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::Touch;
use crate::ui::kit::words;
use crate::ui::screens::parts::inset;

pub(in crate::ui::screens::world) const PATH: [f32; 2] = [size::DIALOG_MIN_BUTTON, 2.0 * size::PANE_TOOLS];
pub(in crate::ui::screens::world) const PLACE: [f32; 2] = [size::SCREEN_THUMB[0], size::DIAL + size::PANE_TOOLS];

pub(in crate::ui::screens::world) fn source(kind: &str, from: &str) -> String {
    match (kind, from) {
        ("", _) => from.to_owned(),
        (_, "") => kind.to_owned(),
        _ => format!("{kind} from {from}"),
    }
}

/// Keep the full tooltip and agent address on each fact even when the pane
/// narrows enough to elide its words.
pub(in crate::ui::screens::world) fn show(
    ui: &Ui, card: Card<'_>, picture: [f32; 2], facts: &[(&str, Tip<'_>, String)],
) -> Option<Touch> {
    let line = ui.text_line_height();
    let text = line * if card.note.is_empty() { 1.0 } else { 2.0 } + facts.len() as f32 * size::field();
    let mut hit = None;
    inset(ui, Pad::all(space::EDGE), |w| {
        let cells = [Len::Is(picture[0]), Len::REST];
        layout::across(ui, [w, picture[1].max(text)], &cells, space::WORD, |n, cell| {
            if n == 0 {
                hit = cell.stick(Stick::Left, picture).draw(ui, |area| card.plain(ui, area.size()));
                return;
            }
            cell.stick(Stick::Left, [cell.width(), text]).draw(ui, |area| {
                layout::column_wide(ui, area.width(), |col| {
                    col.put(|w| {
                        let _bold = words::push_bold(ui);
                        words::body(ui, words::fit(ui, card.tip.name, w));
                    });
                    if !card.note.is_empty() {
                        col.put(|w| words::muted(ui, words::fit(ui, card.note, w)));
                    }
                    for (id, tip, value) in facts {
                        col.put(|w| Shown::new(id, tip.note(value), value, w).show(ui));
                    }
                });
            });
        });
    });
    hit
}
