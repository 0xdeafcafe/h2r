//! The tag document's grid (docs/apps/studio/design-standards.md, "The tag
//! document grid"): one left edge, one row height, one gap scale, one
//! label-column rule and one value-column rule, which the head
//! (`frame/tag_header.rs`), the view row, the field grid
//! (`controls::sheet`) and the aside all place themselves on.
//! A tab's own content (Bytes, a group's view) fits itself to the same
//! numbers.
//!
//! ```text
//!  EDGE                                                          EDGE
//! A│▣ Title  snd!  (● package · reach ▾)  3 unsaved    Save  Tag actions ▾  Ask │ ‹ ›│ HEAD_H 56
//!  │  sound › weapons › name ⎘                                                 │
//! B│Wave  Tag data  Bytes  Live ●  Changes ●3                               ⟩│ TABS_H 32
//! D├──────────────────────────────────────────────────────┬────────────────┤
//!  │ The kind's own editor                                │Preview ──── ⟩  │
//! E│Description · storage · range  ! 1 problem      ● Live · lockout  Halo 2 Xbox│ STATUS_H 24
//! ```
//!   every pane's first row on one top edge; panes have no inset; a grip
//!   is a 1 pt line with a 7 pt target; folded, the aside is a RAIL (28)
//!   at the right edge

// The grid names every measure, used or not yet: a tab's content (Bytes,
// a group's view) fits itself to these names, not to copies of them.
#![allow(dead_code, unused_imports)]

use crate::theme;
use crate::ui::controls::sheet;

pub use super::layout::{ASIDE, GRIP, GRIP_HIT, RAIL as RAIL_W};
pub use sheet::{LABEL, VALUE, WIDE};

/// The one left edge, points in from the document's window edge (and the
/// same in from its right edge): the head's kind tile, the first tab's
/// text, the path bar's first crumb, the state bands, the status bar's
/// first fact and the first section title row.
/// Every band and pane window of the document takes it as its horizontal
/// padding, so a pane's own x 0 is on the edge.
pub const EDGE: f32 = theme::WINDOW_PADDING[0];
/// The bands' heights, top to bottom (docs/apps/studio/design-standards.md,
/// "The tag document grid"): A the head, B the tabs, D the body (the rest),
/// E the status bar.
pub const HEAD_H: f32 = theme::PANE_HEAD_H;
pub const TABS_H: f32 = 32.0;
pub const STATUS_H: f32 = 24.0;
/// The head's second row, where the commands go on a document under
/// [`HEAD_TWO_ROWS_UNDER`] wide. The folded aside's rail took 12 pt more
/// from the document when every rail became one, so this moved with it.
pub const HEAD_ROW2_H: f32 = 34.0;
pub const HEAD_TWO_ROWS_UNDER: f32 = 560.0 + (theme::RAIL_W - 28.0);
/// The gap between the parts of a row.
pub const GAP: f32 = sheet::GAP;
/// The gap between two rows: the form density's item spacing.
pub const ROW_GAP: f32 = theme::Density::Form.space().item_spacing[1];
/// Vertical gap between two sections.
pub const SECTION_GAP: f32 = theme::Density::Form.space().section_gap;
/// The aside and its folded rail keep their panel spacing.
pub const ASIDE_ROW_GAP: f32 = theme::Density::Comfortable.space().item_spacing[1];
pub const ASIDE_SECTION_GAP: f32 = theme::CARD_GAP;
/// The change bar's gutter, left of the field labels: a field's label
/// stands on the edge, its bar in the gutter.
pub const GUTTER: f32 = sheet::LEAD;

/// The one row height: a control's, at the density drawn (26 comfortable,
/// 24 on Tag data, 22 compact).
pub fn row() -> f32 {
    theme::control_h()
}

/// Centre the row inside the common pane head.
pub fn head_inset(row: f32) -> f32 {
    ((HEAD_H - row) * 0.5).round()
}

/// A head first in a window includes its top padding. Nested heads
/// start at the cursor. Keep both in the window's scroll coordinates.
pub fn head_top(ui: &dear_imgui_rs::Ui) -> f32 {
    let y = ui.cursor_pos()[1];
    let top = ui.cursor_screen_pos()[1];
    if y <= EDGE { top - y } else { top }
}

/// Centre a normal control row without changing its hit height.
pub fn head_row(ui: &dear_imgui_rs::Ui) {
    ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], head_top(ui) + head_inset(row())]);
}

/// The preview starts flush. Inset its head's contents once,
/// leaving enough width for the menu or fold control at the far end.
pub fn side_head([x, y]: [f32; 2], width: f32, row: f32) -> ([f32; 2], f32) {
    ([x + EDGE, y + head_inset(row)], (width - 2.0 * EDGE).max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_heads_share_the_document_height_in_every_density() {
        use theme::Density;
        assert_eq!((HEAD_H, EDGE, GAP), (56.0, 12.0, 8.0));
        assert_eq!(crate::ui::controls::page_head::band_h(), HEAD_H);
        for d in [Density::Comfortable, Density::Form, Density::Compact] {
            let row = d.space().control_h;
            assert_eq!(row + 2.0 * head_inset(row), HEAD_H);
            assert_eq!(d.space().window_padding, [EDGE, GAP]);
        }
    }

    #[test]
    fn rows_and_sections_keep_their_gaps() {
        assert_eq!((ROW_GAP, SECTION_GAP), (2.0, 8.0));
        assert_eq!((ASIDE_ROW_GAP, ASIDE_SECTION_GAP), (4.0, 8.0));
    }
}
