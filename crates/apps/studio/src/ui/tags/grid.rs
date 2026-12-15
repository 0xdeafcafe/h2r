//! The tag document's grid (docs/apps/studio/design-standards.md, "The tag
//! document grid"): one left edge, one row height, one gap scale, one
//! label-column rule and one value-column rule, which the head
//! (`frame/tag_header.rs`), the view row, the path bar, the outline, the
//! field grid (`controls::sheet`) and the aside all place themselves on.
//! A tab's own content (Bytes, a group's view) fits itself to the same
//! numbers.
//!
//! ```text
//! EDGE
//! │◆ Title  snd! › sound\…\name ⎘          [chip · Save · Live] ‹ › Tag actions  Ask
//! │Fields  Wave  Bytes                                   [search]
//! │Sound › Flags                                                         ⎘
//! ├──────────────┬┬───────────────────────────────────────┬┬────────────────┐
//! │Outline     ⋯ ││▌Label ......... ? │ value ≤ 280  unit ⋯││Preview ──── ⟩  │
//! │▾ Sound    13 ││▌Label ......... ? │ value ≤ 280       ⋯││                │
//! └──────────────┴┴───────────────────────────────────────┴┴────────────────┘
//!   every pane's first row on one top edge; panes have no inset;
//!   folded, the aside is a RAIL (28) at the right edge
//! ```

// The grid names every measure, used or not yet: a tab's content (Bytes,
// a group's view) fits itself to these names, not to copies of them.
#![allow(dead_code, unused_imports)]

use super::layout::Span;
use crate::theme;
use crate::ui::controls::sheet;

pub use super::layout::{ASIDE, GRIP, OUTLINE, PATH_BAR_H, RAIL};
pub use sheet::{LABEL as LABEL_MAX, LABEL_MIN, VALUE, WIDE};

/// The document's inset from its window's left and right edges: the
/// field sheet's compact density (`theme::Density::Compact`), which the
/// head, drawn in the comfortable one, takes too, so both share one edge.
pub const INSET: f32 = theme::Density::Compact.space().window_padding[0];

/// The one left edge, points from the document's content x: the head's
/// type mark, the view row's first tab, the path bar's first crumb's text,
/// the outline's text, and the field labels of a page with no outline.
pub const EDGE: f32 = 0.0;
/// The gap between the parts of a row.
pub const GAP: f32 = sheet::GAP;
/// The gap between two rows: the compact density's item spacing.
pub const ROW_GAP: f32 = theme::Density::Compact.space().item_spacing[1];
/// The gap above a section (`theme::section_gap`, compact).
pub const SECTION_GAP: f32 = theme::Density::Compact.space().section_gap;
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
        assert_eq!(left.x + GUTTER, EDGE);
        assert_eq!(left.end(), form.end());
        let beside = Span { x: 208.0, w: 600.0 };
        assert_eq!(form_span(beside, false), beside);
    }
}
