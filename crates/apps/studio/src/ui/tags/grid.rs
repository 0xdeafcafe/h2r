//! The tag document's grid (docs/apps/studio/design-standards.md, "The tag
//! document grid"): one left edge, one row height, one gap scale, one
//! label-column rule and one value-column rule, which the head
//! (`frame/tag_header.rs`), the view row, the path bar, the outline, the
//! field grid (`controls::sheet`) and the aside all place themselves on.
//! A tab's own content (Bytes, a group's view) fits itself to the same
//! numbers.
//!
//! ```text
//!  EDGE                                                          EDGE
//! A│▣ Title  snd!  (● package · reach ▾)  3 unsaved    Save  Tag actions ▾  Ask │ ‹ ›│ HEAD_H 56
//!  │  sound › weapons › name ⎘                                                 │
//! B│Wave  Tag data  Bytes  Live ●  Changes ●3                               ⟩│ TABS_H 32
//! C│(the tab's tools: search, views, filters)                                │ TOOLBAR_H 34
//! D│Sound › Flags                                                           ⎘│ PATH_BAR_H 28
//! E├──────────────┬───────────────────────────────────────┬────────────────┤
//!  │Outline     ⋯ │▌Label ......... ? │ value ≤ 280  unit ⋯│Preview ──── ⟩  │
//!  │▾ Sound    13 │▌Label ......... ? │ value ≤ 280       ⋯│                │
//! F│path · +0x4C · 8 bytes        ! 1 problem      ● Live · lockout  Halo 2 Xbox│ STATUS_H 24
//! ```
//!   every pane's first row on one top edge; panes have no inset; a grip
//!   is a 1 pt line with a 7 pt target; folded, the aside is a RAIL (28)
//!   at the right edge

// The grid names every measure, used or not yet: a tab's content (Bytes,
// a group's view) fits itself to these names, not to copies of them.
#![allow(dead_code, unused_imports)]

use super::layout::Span;
use crate::theme;
use crate::ui::controls::sheet;

pub use super::layout::{ASIDE, GRIP, GRIP_HIT, OUTLINE, PATH_BAR_H, RAIL as RAIL_W};
pub use sheet::{LABEL as LABEL_MAX, LABEL_MIN, VALUE, WIDE};

/// The one left edge, points in from the document's window edge (and the
/// same in from its right edge): the head's kind tile, the first tab's
/// text, the toolbar's first control, the path bar's first crumb, the
/// state bands, the status bar's first fact and the cards' outer left.
/// Every band and pane window of the document takes it as its horizontal
/// padding, so a pane's own x 0 is on the edge.
pub const EDGE: f32 = 12.0;
/// The head's inset: the edge (folded into [`EDGE`] as the head is rebuilt).
pub const INSET: f32 = EDGE;
/// The bands' heights, top to bottom (docs/apps/studio/design-standards.md,
/// "The tag document grid"): A the head, B the tabs, C the toolbar, D the
/// path bar ([`PATH_BAR_H`]), E the body (the rest), F the status bar.
pub const HEAD_H: f32 = 56.0;
pub const TABS_H: f32 = 32.0;
pub const TOOLBAR_H: f32 = 34.0;
pub const STATUS_H: f32 = 24.0;
/// The head's second row, where the commands go on a document under
/// [`HEAD_TWO_ROWS_UNDER`] wide.
pub const HEAD_ROW2_H: f32 = 34.0;
pub const HEAD_TWO_ROWS_UNDER: f32 = 560.0;
/// The gap between the parts of a row.
pub const GAP: f32 = sheet::GAP;
/// The gap between two rows: the compact density's item spacing.
pub const ROW_GAP: f32 = theme::Density::Compact.space().item_spacing[1];
/// The gap between two section cards (`CARD_GAP`), and above a section.
pub const SECTION_GAP: f32 = 12.0;
/// The change bar's gutter, left of the field labels: a field's label
/// stands on the edge, its bar in the gutter.
pub const GUTTER: f32 = sheet::LEAD;

/// The one row height: a control's, at the density drawn (26 comfortable,
/// 22 in the field sheet's compact density).
pub fn row() -> f32 {
    theme::control_h()
}

/// The form pane's span on the page: where it is the leftmost pane, it
/// starts a gutter left of the edge so its labels, not its change bars,
/// stand on the edge.
pub fn form_span(form: Span, leftmost: bool) -> Span {
    if leftmost { Span { x: form.x - GUTTER, w: form.w + GUTTER } } else { form }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A leftmost form's labels stand on the edge; one beside the outline
    /// keeps its span.
    #[test]
    fn a_leftmost_forms_labels_stand_on_the_edge() {
        let form = Span { x: 0.0, w: 700.0 };
        let left = form_span(form, true);
        assert_eq!(left.x + GUTTER, 0.0, "the pane's x 0 is the edge");
        assert_eq!(left.end(), form.end());
        let beside = Span { x: 208.0, w: 600.0 };
        assert_eq!(form_span(beside, false), beside);
    }
}
