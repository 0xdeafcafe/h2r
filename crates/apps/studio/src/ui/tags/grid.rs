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
pub use sheet::{LABEL as LABEL_MAX, LABEL_SMALL as LABEL_MIN, VALUE, WIDE};

/// The one left edge, points in from the document's window edge (and the
/// same in from its right edge): the head's kind tile, the first tab's
/// text, the toolbar's first control, the path bar's first crumb, the
/// state bands, the status bar's first fact and the first section title row.
/// Every band and pane window of the document takes it as its horizontal
/// padding, so a pane's own x 0 is on the edge.
pub const EDGE: f32 = 12.0;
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

/// Bound the sheet after reclaiming any unused outline column. The
/// open aside takes the surplus. A folded rail stays at the right edge.
pub fn fit_form(panes: &mut super::layout::Panes) {
    let extra = (panes.form.w - super::layout::FORM.1).max(0.0);
    panes.form.w -= extra;
    if let Some(second) = &mut panes.second {
        second.x -= extra;
    }
    if let Some(aside) = &mut panes.aside {
        aside.x -= extra;
        aside.w += extra;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One left edge and at most 800 pt, with all spare room given to
    /// the open aside, even if a single section needs no outline.
    #[test]
    fn tag_data_form_keeps_its_edge_and_gives_spare_room_to_the_aside() {
        use super::super::layout::{Ask, panes};
        for width in [380.0, 860.0, 1240.0, 1880.0, 2560.0] {
            for aside in [true, false] {
                for second in [true, false] {
                    let mut p = panes(width, Ask { aside, second, ..Ask::default() });
                    for remove_outline in [false, true] {
                        if remove_outline && p.outline.take().is_some() {
                            p.form = Span { x: 0.0, w: p.form.end() };
                        }
                        let before = p.form;
                        fit_form(&mut p);
                        assert_eq!(p.form, Span { x: before.x, w: before.w.min(800.0) });
                        if let Some(a) = p.aside {
                            assert_eq!(a.x, p.second.unwrap_or(p.form).end() + GRIP);
                            assert_eq!(a.end(), width);
                        }
                    }
                }
            }
        }
        assert_eq!((ROW_GAP, SECTION_GAP), (2.0, 8.0));
    }
}
