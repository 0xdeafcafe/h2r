//! A page's docked regions (docs/apps/studio/design-standards.md, "Docked
//! columns and stage corners"): a column on the sidebar surface with a
//! 1 pt `LINE` down the edge that faces the page's middle, the rail of
//! icons the column folds to, and a bar pinned in a corner of a host
//! rectangle (a stage's toolbars and chips), on the overlay surface with
//! its edge, so it reads over any picture.
//!
//! ```text
//! ┌ column ───────┐│                                   │┌ rail ┐
//! │ EDGE in       ││ [corner TL]           [corner TR] ││  ◇   │
//! │ cards…        ││                                   ││  ☼   │
//! │               ││ [corner BL]           [corner BR] ││      │
//! └───────────────┘│                                   │└──────┘
//! ```

use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::{ChildFlags, StyleColor, StyleVar, Ui, WindowFlags};

use super::anchored::{Anchor, Host, place};
use super::visual::{ToolItem, icon_tool};
use crate::theme;

/// A folded column's width.
pub const RAIL: f32 = 28.0;
/// A column's inset: its cards stand this far in from its edges.
pub const EDGE: f32 = 12.0;
/// How far a corner bar stands in from its host's corner.
pub const CORNER_INSET: f32 = 8.0;
/// A corner bar's padding round its controls.
const BAR_PAD: f32 = 3.0;

/// Which side of the page a column is docked to: its hairline is on the
/// other side, facing the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The hairline down the inner edge of a region at `[x, y]`, `size`.
fn inner_edge([x, y]: [f32; 2], size: [f32; 2], side: Side) {
    let lx = match side {
        Side::Left => x + size[0] - 0.5,
        Side::Right => x + 0.5,
    };
    theme::paint().add_line([lx, y], [lx, y + size[1]], theme::depth().line()).build();
}

/// A column `size` at the cursor: the sidebar surface, its body [`EDGE`]
/// in and scrolling on its own, the hairline on its inner edge (outside
/// the column's own window, which would paint over it). While its body
/// is taller than the column, the foot keeps a [`CUE_H`] gutter of its
/// own under the body ([`more_below`]), so the cue covers no control.
pub fn column(ui: &Ui, id: &str, size: [f32; 2], side: Side, body: impl FnOnce()) {
    let at = ui.cursor_screen_pos();
    let inner = [size[0] - 1.0, size[1]];
    if side == Side::Right {
        ui.set_cursor_screen_pos([at[0] + 1.0, at[1]]);
    }
    // Whether the body overflowed last frame: the gutter is kept while it
    // does, so the body's height does not change from one frame to the next.
    let gutter = OVERFLOWS.with(|o| o.borrow().contains(id)) && inner[1] > CUE_H * 3.0;
    let body_h = if gutter { inner[1] - CUE_H } else { inner[1] };
    let left = ui.cursor_screen_pos()[0];
    let mut more = false;
    {
        let _bg = ui.push_style_color(StyleColor::ChildBg, theme::SIDEBAR);
        let _pad = ui.push_style_var(StyleVar::WindowPadding([EDGE, EDGE]));
        crate::theme::scroll_region(ui, id, [inner[0], body_h], dear_imgui_rs::WindowFlags::empty(), ChildFlags::ALWAYS_USE_WINDOW_PADDING, "the dock's body, which scrolls", || {
            let _face = theme::panel_face(ui, false);
            body();
            let overflows = ui.scroll_max_y() > 1.0;
            more = ui.scroll_max_y() - ui.scroll_y() > 1.0;
            OVERFLOWS.with(|o| {
                let mut o = o.borrow_mut();
                if overflows {
                    o.insert(id.to_owned());
                } else {
                    o.remove(id);
                }
            });
        });
    }
    if gutter {
        let top = [left, at[1] + body_h];
        ui.set_cursor_screen_pos(top);
        ui.dummy([inner[0], CUE_H]);
        more_below(top, [inner[0], CUE_H], more);
    }
    inner_edge(at, size, side);
}

thread_local! {
    /// The columns whose body was taller than the column last frame, by id.
    static OVERFLOWS: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
}

/// How tall the gutter at a scrolling column's foot is.
const CUE_H: f32 = 28.0;

/// A scrolling column's foot: a gutter `size` at `at` in the sidebar's
/// surface, a hairline across its top, and while `more` of the column is
/// below a chevron pointing down. Its own strip, under the body, so the
/// cue covers no control.
fn more_below([x, y]: [f32; 2], [w, h]: [f32; 2], more: bool) {
    let dl = theme::paint();
    dl.add_rect([x, y], [x + w, y + h], theme::depth().pane(theme::SIDEBAR, false)).filled(true).build();
    dl.add_line([x, y + 0.5], [x + w, y + 0.5], theme::LINE).build();
    if more {
        let [cx, cy] = [(x + w * 0.5).round(), (y + h * 0.5).round()];
        dl.add_polyline(vec![[cx - 4.0, cy - 2.0], [cx, cy + 2.0], [cx + 4.0, cy - 2.0]], theme::DIM).thickness(1.5).build();
    }
}

/// A folded column: a [`RAIL`] wide strip `h` tall at the cursor, the
/// sidebar surface, its icons one under another and the hairline on its
/// inner edge. The index of the icon clicked.
pub fn rail(ui: &Ui, id: &str, h: f32, side: Side, items: &[ToolItem]) -> Option<usize> {
    let at = ui.cursor_screen_pos();
    if side == Side::Right {
        ui.set_cursor_screen_pos([at[0] + 1.0, at[1]]);
    }
    let mut picked = None;
    {
        let _bg = ui.push_style_color(StyleColor::ChildBg, theme::SIDEBAR);
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 6.0]));
        crate::theme::scroll_region(ui, id, [RAIL - 1.0, h], WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE, ChildFlags::ALWAYS_USE_WINDOW_PADDING, "the rail", || {
                let _face = theme::panel_face(ui, false);
                let left = ((RAIL - 1.0 - theme::control_h()) * 0.5).round();
                for (i, item) in items.iter().enumerate() {
                    ui.set_cursor_pos([left, ui.cursor_pos()[1]]);
                    if icon_tool(ui, item) {
                        picked = Some(i);
                    }
                }
            });
    }
    inner_edge(at, [RAIL, h], side);
    picked
}

thread_local! {
    /// Each corner bar's size as last drawn: where it is pinned from.
    static BARS: RefCell<HashMap<String, [f32; 2]>> = RefCell::new(HashMap::new());
}

/// A bar pinned [`CORNER_INSET`] in from `anchor` of `host` (`[x, y, w,
/// h]`, in the window drawn), growing away from it: the body's controls
/// side by side on the overlay surface with its edge. The bar's place
/// comes from its size as last drawn, so it stays in its corner as its
/// controls change. Its rectangle, so the host can keep clicks on it off
/// the picture under it.
pub fn corner(ui: &Ui, id: &str, host: [f32; 4], anchor: Anchor, body: impl FnOnce()) -> [f32; 4] {
    corner_at(ui, id, host, anchor, [CORNER_INSET; 2], body)
}

/// [`corner`] `offset` in from the anchor: a chip that stands beside a
/// point (`host` of no size) or a second bar under the first.
pub fn corner_at(ui: &Ui, id: &str, host: [f32; 4], anchor: Anchor, offset: [f32; 2], body: impl FnOnce()) -> [f32; 4] {
    let size = BARS.with(|b| b.borrow().get(id).copied()).unwrap_or([0.0; 2]);
    let (at, pivot) = place(Host::rect(host), anchor, offset);
    let x = (at[0] - pivot[0] * size[0]).round();
    let y = (at[1] - pivot[1] * size[1]).round();
    ui.set_cursor_screen_pos([x + BAR_PAD, y + BAR_PAD]);
    let _id = ui.push_id(id);
    let drawn = theme::beneath(
        ui,
        || {
            let _gap = ui.push_style_var(StyleVar::ItemSpacing([4.0, 4.0]));
            ui.group(body);
            let [w, h] = ui.item_rect_size();
            [w + 2.0 * BAR_PAD, h + 2.0 * BAR_PAD]
        },
        |_, _| {
            let p = theme::paint();
            let [w, h] = size;
            if w > 0.0 && h > 0.0 {
                if theme::depth().enabled() {
                    theme::panel_rect([x, y], [w, h], true);
                    return;
                }
                let r = theme::CONTROL_R + 2.0;
                p.add_rect([x, y], [x + w, y + h], theme::faded(theme::OVERLAY, 0.94)).filled(true).rounding(r).build();
                p.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], theme::LINE_STRONG).rounding(r).build();
            }
        },
    );
    BARS.with(|b| b.borrow_mut().insert(id.to_owned(), drawn));
    if drawn != size {
        crate::perf::keep_drawing("corner-bar");
    }
    [x, y, drawn[0], drawn[1]]
}

/// Whether `p` is inside any of `rects` (`[x, y, w, h]`).
pub fn inside_any(p: [f32; 2], rects: &[[f32; 4]]) -> bool {
    rects.iter().any(|r| p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3])
}
