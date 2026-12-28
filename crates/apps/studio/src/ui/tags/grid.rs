//! The tag document's grid (docs/apps/studio/design-standards.md, "The tag
//! document grid"): the pane-head alignment shared with the kit and the
//! spacing and columns of the field sheet.

#![allow(dead_code, unused_imports)]

use crate::theme;
use crate::ui::kit::form::sheet;
use crate::ui::kit::layout::Area;

pub use sheet::{LABEL, VALUE};

/// The one left edge, points in from the document's window edge (and the
/// same in from its right edge): the head's kind tile, the first tab's
/// text, the path bar's first crumb, the state bands and
/// the first section title row.
/// Every band and pane window of the document takes it as its horizontal
/// padding, so a pane's own x 0 is on the edge.
pub const EDGE: f32 = theme::WINDOW_PADDING[0];
/// The shared pane-head height.
pub const HEAD_H: f32 = theme::PANE_HEAD_H;
/// The gap between the parts of a row.
pub const GAP: f32 = sheet::GAP;
/// The gap between two rows: the form density's item spacing.
pub const ROW_GAP: f32 = crate::ui::kit::tokens::density::Density::Form.space().item_spacing[1];
/// Vertical gap between two sections.
pub const SECTION_GAP: f32 = crate::ui::kit::tokens::density::Density::Form.space().section_gap;
/// The change bar's gutter, left of the field labels: a field's label
/// stands on the edge, its bar in the gutter.
pub const GUTTER: f32 = sheet::LEAD;

/// The one row height: a control's, at the density drawn (26 comfortable,
/// 24 on Tag data, 22 compact).
pub fn row() -> f32 {
    crate::ui::kit::tokens::density::control_h()
}

/// Centre the row inside the common pane head.
pub fn head_inset(row: f32) -> f32 {
    ((HEAD_H - row) * 0.5).round()
}

/// A head first in a window includes its top padding. Nested heads
/// start at the cursor. Keep both in the window's scroll coordinates.
pub fn head_top(ui: &dear_imgui_rs::Ui) -> f32 {
    let ([_, top], _) = Area::here(ui, ui.content_region_avail()).corners();
    let window_top = ui.window_pos()[1] - ui.scroll_y();
    if top - window_top <= EDGE { window_top } else { top }
}

/// Centre a normal control row without changing its hit height.
pub fn head_row(ui: &dear_imgui_rs::Ui) {
    let area = Area::here(ui, ui.content_region_avail());
    let top = area.corners().0[1];
    let inset = head_top(ui) + head_inset(row()) - top;
    Area::here(ui, [area.width(), inset]).draw(ui, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_heads_share_the_document_height_in_every_density() {
        use crate::ui::kit::tokens::density::Density;
        assert_eq!((HEAD_H, EDGE, GAP), (56.0, 12.0, 8.0));
        assert_eq!(crate::ui::kit::page_head::band_h(), HEAD_H);
        for d in [Density::Comfortable, Density::Form, Density::Compact] {
            let row = d.space().control_h;
            assert_eq!(row + 2.0 * head_inset(row), HEAD_H);
            assert_eq!(d.space().window_padding, [EDGE, GAP]);
        }
    }

    #[test]
    fn rows_and_sections_keep_their_gaps() {
        assert_eq!(ROW_GAP, theme::FORM_ROW_H - theme::CONTROL_H_COMPACT);
        assert_eq!(SECTION_GAP, theme::GAP);
    }
}
