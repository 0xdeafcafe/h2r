//! A piece in hand or the one piece repeated along a path.

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::card::Card;
use crate::ui::kit::layout::{self, Len, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, label, touch};
use crate::ui::kit::words;
use crate::ui::screens::parts::inset;

pub(in crate::ui::screens::world) fn source(kind: &str, from: &str) -> String {
    match (kind, from) {
        ("", _) => from.to_owned(),
        (_, "") => kind.to_owned(),
        _ => format!("{kind} from {from}"),
    }
}

/// The path has a compact description under a band. The piece in hand
/// heads the whole pane and includes its size and triangle count.
pub(in crate::ui::screens::world) enum Preview<'a> {
    Path,
    Place(&'a [(&'a str, Tip<'a>, String)]),
}

pub(in crate::ui::screens::world) fn show(ui: &Ui, card: Card<'_>, preview: Preview<'_>) -> Option<Touch> {
    // The band contributes the first group inset on Path and the foot on Place.
    let (picture, pad, gap, facts) = match preview {
        Preview::Path => (
            size::PATH_PICTURE,
            Pad { top: space::GROUP, bottom: space::EDGE + space::GROUP, ..Pad::sides(space::EDGE, 0.0) },
            0.0,
            &[][..],
        ),
        Preview::Place(facts) => (size::PLACE_PREVIEW, Pad { bottom: 0.0, ..Pad::all(space::EDGE) }, bar::NEXT, facts),
    };
    let lines = 1 + usize::from(!card.note.is_empty()) + facts.len();
    let tall = lines as f32 * size::BODY_LINE + (lines - 1) as f32 * gap;
    let mut hit = None;
    inset(ui, pad, |w| {
        layout::across(ui, [w, picture[1].max(tall)], &[Len::Is(picture[0]), Len::REST], space::WORD, |n, cell| {
            if n == 0 {
                hit = cell.stick(Stick::TopLeft, picture).draw(ui, |area| card.plain(ui, area.size()));
                return;
            }
            let copy = cell.stick(Stick::Left, [cell.width(), tall]);
            copy.draw(ui, |column| layout::column_wide(ui, column.width(), |col| {
                col.gap(gap);
                col.band(size::BODY_LINE, |row| {
                    let _bold = words::push_bold(ui);
                    words::body(ui, words::fit(ui, card.tip.name, row.width()));
                });
                if !card.note.is_empty() {
                    col.band(size::BODY_LINE, |row| words::coloured(ui, t::DIM, words::fit(ui, card.note, row.width())));
                }
                for (id, tip, value) in facts {
                    col.band(size::BODY_LINE, |row| {
                        let on = touch(ui, &label(value, id), row.size(), &tip.note(value));
                        row.overlay(ui, |line| words::coloured(ui, t::DIM, words::fit(ui, value, line.width())));
                        on.ring(ui, &theme::paint(), false);
                    });
                }
            }));
        });
    });
    hit
}
