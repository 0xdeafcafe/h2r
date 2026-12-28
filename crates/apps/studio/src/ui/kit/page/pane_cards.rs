//! A section card that folds around editable property rows.

use dear_imgui_rs::Ui;

use crate::ui::kit::button::ButtonKind;
use crate::ui::kit::drawer::Act;
use crate::ui::kit::form::layout::field_column;
use crate::ui::kit::number::ValueBar;
use crate::ui::kit::pane::section_card::{CardHead, card};
use crate::ui::kit::pane::value_row::value_row;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;

pub(super) fn draw(ui: &Ui, open: &mut bool, exposure: &mut f32) {
    super::heading(ui, "Section card");
    scroll(ui, "##kit-section-card", [size::FORM_W, size::form_row() * 4.0], || {
        let acts = [Act::button("Reset", "kit-card-reset", ButtonKind::Ghost)
            .tip("Restores the example's exposure")
            .off((*exposure == 0.0).then_some("The exposure is at its default"))];
        let head = CardHead::new("Lighting").count(1).fold(open).acts(&acts);
        if card(ui, "##kit-lighting-card", head, || {
            let column = field_column(ui, &[("Exposure", "")]);
            let bar = ValueBar { label: "", lo: -4.0, hi: 4.0, decimals: 2, unit: "EV" };
            value_row(ui, "kit-card-exposure", "Exposure", exposure, bar, column);
        }).is_some() {
            *exposure = 0.0;
        }
    });
}
