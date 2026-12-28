//! One measured form at its ordinary width and at a width that stacks it.

use dear_imgui_rs::Ui;

use crate::ui::kit::field::Boxed;
use crate::ui::kit::form::{layout, sheet};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::scroll;

pub(super) fn draw(ui: &Ui, entry: &mut String, whole: &mut i64) {
    super::heading(ui, "Aligned fields and wrapping values");
    for (id, w, h) in [
        ("##kit-aligned-wide", size::FORM_W, size::form_row() * 5.0),
        ("##kit-aligned-narrow", size::FORM_INLINE_MIN + space::edge() * 2.0, size::form_row() * 9.0),
    ] {
        scroll(ui, id, [w, h], || {
            let column = layout::section_column(ui, &[("Name", ""), ("Seats", "count"), ("Model", "")]);
            layout::field_row(ui, "Name", "", column, |width| {
                sheet::entry(ui, "##kit-aligned-name", entry, "Name", width);
            });
            let note = layout::field_row(ui, "Seats", "count", column, |width| {
                let tip = Tip::new("Seats", "Drag or type a whole number from 0 to 8");
                let got = Boxed { tip, width, ..Default::default() }.show(ui, |w| {
                    sheet::integer(ui, "##kit-aligned-seats", *whole, w, 0.2, 0, 8, None)
                });
                if let Some(value) = got.taken {
                    *whole = value;
                }
                if got.refused.is_some() {
                    sheet::refused_edge(ui);
                }
                got.refused
            });
            if let Some(note) = note {
                layout::field_note(ui, &note, column, Some(t::ERROR));
            }
            layout::fact_row(ui, "Model", "", r"objects\vehicles\pelican\pelican", column, None);
        });
    }
}
