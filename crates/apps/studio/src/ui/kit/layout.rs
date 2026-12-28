//! Where a page puts things (docs/apps/studio/component-kit.md,
//! "Containers"). A page says what sticks to an edge, what fills the rest,
//! what goes down a column or across a row, and how much is kept clear. It
//! never works out a position: a number in a page is a size from
//! `tokens::size`, a space from `tokens::space`, or neither.
//!
//! | Container | What it does |
//! |---|---|
//! | [`Area`] | a rectangle to draw in: padded, cut in columns or rows, or a corner of it |
//! | [`Dock`] | bars and panes against the edges, and what is left in the middle |
//! | [`Column`] | one thing under another, each as tall as it is |
//! | [`across`] | cells side by side in one row, centred on its line |
//! | [`flow`] | things side by side that go on to the next line |
//! | [`tiles`] | equal tiles, as many beside each other as fit |

use dear_imgui_rs::Ui;

use super::touch::{end_at, fill, tight};
use super::tokens::size;
use crate::theme;

/// How long a part is along its container.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Len {
    /// As long as this: a size of the kit's, or what its words take.
    Is(f32),
    /// What the others leave, shared by weight, and never under `least`.
    Rest { weight: f32, least: f32 },
    /// A share of the whole container, kept between two lengths.
    Part { share: f32, least: f32, most: f32 },
}

impl Len {
    /// All that is left, or an equal part of it with others like it.
    pub(crate) const REST: Self = Self::Rest { weight: 1.0, least: 0.0 };

    pub(crate) const fn at_least(least: f32) -> Self {
        Self::Rest { weight: 1.0, least }
    }
}

/// Where each of `parts` starts and how long it is, `gap` apart in `room`.
/// Edges are whole points. One that no longer fits is cut at the edge, so
/// nothing is placed outside the container.
pub(crate) fn solve(parts: &[Len], room: f32, gap: f32) -> Vec<(f32, f32)> {
    let room = room.max(0.0);
    let gaps = gap * parts.len().saturating_sub(1) as f32;
    let mut long: Vec<f32> = parts
        .iter()
        .map(|part| match *part {
            Len::Is(long) => long.max(0.0),
            Len::Part { share, least, most } => (room * share).clamp(least, most.max(least)),
            Len::Rest { least, .. } => least,
        })
        .collect();
    // A part whose share is under its least keeps the least, and the others
    // share what that leaves.
    let mut open: Vec<usize> = (0..parts.len()).filter(|&n| matches!(parts[n], Len::Rest { .. })).collect();
    loop {
        let kept: f32 = (0..parts.len()).filter(|n| !open.contains(n)).map(|n| long[n]).sum();
        let weight = |n: usize| if let Len::Rest { weight, .. } = parts[n] { weight.max(0.0) } else { 0.0 };
        let all: f32 = open.iter().map(|&n| weight(n)).sum();
        let left = (room - gaps - kept).max(0.0);
        let share = |n: usize| if all > 0.0 { left * weight(n) / all } else { 0.0 };
        let short = open.iter().position(|&n| share(n) < long[n]);
        match short {
            Some(at) => {
                open.remove(at);
            }
            None => {
                for &n in &open {
                    long[n] = share(n);
                }
                break;
            }
        }
    }
    let mut at = 0.0_f32;
    long.iter()
        .map(|long| {
            let (from, to) = (at.round().min(room), (at + long).round().min(room));
            at += long + gap;
            (from, to - from)
        })
        .collect()
}

/// Room kept clear inside a container.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pad {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Pad {
    pub(crate) const fn all(room: f32) -> Self {
        Self { left: room, top: room, right: room, bottom: room }
    }

    /// At the sides, and above and below.
    pub(crate) const fn sides(beside: f32, over: f32) -> Self {
        Self { left: beside, top: over, right: beside, bottom: over }
    }
}

/// Windows and parts use the same nine anchors.
pub(crate) use super::anchored::Anchor as Stick;

/// A rectangle of the window to draw in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Area {
    at: [f32; 2],
    size: [f32; 2],
}

impl Area {
    /// At the cursor, as large as `size`.
    pub(crate) fn here(ui: &Ui, size: [f32; 2]) -> Self {
        Self::new(ui.cursor_screen_pos(), size)
    }

    /// At a place known already: over a picture, a view or a dragged thing.
    pub(crate) fn new(at: [f32; 2], size: [f32; 2]) -> Self {
        Self { at, size: size.map(|s| s.max(0.0)) }
    }

    pub(crate) fn size(self) -> [f32; 2] {
        self.size
    }

    pub(crate) fn width(self) -> f32 {
        self.size[0]
    }

    pub(crate) fn height(self) -> f32 {
        self.size[1]
    }

    /// Its two corners, for what is painted over the whole of it.
    pub(crate) fn corners(self) -> ([f32; 2], [f32; 2]) {
        (self.at, [self.at[0] + self.size[0], self.at[1] + self.size[1]])
    }

    pub(crate) fn is_empty(self) -> bool {
        self.size.iter().any(|s| *s < 1.0)
    }

    pub(crate) fn pad(self, pad: Pad) -> Self {
        let left = pad.left.min(self.size[0]);
        let top = pad.top.min(self.size[1]);
        Self::new([self.at[0] + left, self.at[1] + top], [self.size[0] - left - pad.right, self.size[1] - top - pad.bottom])
    }

    /// A part of `size` that stays at `stick`, never larger than this.
    pub(crate) fn stick(self, stick: Stick, size: [f32; 2]) -> Self {
        let size = [0, 1].map(|n| size[n].clamp(0.0, self.size[n]));
        let shares = stick.frac();
        let at = [0, 1].map(|n| {
            let free = self.size[n] - size[n];
            self.at[n] + (free * shares[n]).round().min(free)
        });
        Self::new(at, size)
    }

    /// An overlay kept inside the padded edges, including at narrow widths.
    pub(crate) fn inset(self, anchor: Stick, size: [f32; 2], pad: Pad) -> Self {
        self.pad(pad).stick(anchor, size)
    }

    /// One body line and one caption, centred as a pair within the row.
    pub(crate) fn two_lines(self) -> [Self; 2] {
        let pair = self.stick(Stick::Centre, [self.width(), size::BODY_LINE + size::CAPTION_LINE]);
        let first = pair.height().min(size::BODY_LINE);
        [
            pair.stick(Stick::Top, [pair.width(), first]),
            pair.stick(Stick::Bottom, [pair.width(), pair.height() - first]),
        ]
    }

    /// One body line over two captions, centred together within the row.
    pub(crate) fn three_lines(self) -> [Self; 3] {
        const LINES: [f32; 3] = [size::BODY_LINE, size::CAPTION_LINE, size::CAPTION_LINE];
        let block = self.stick(Stick::Centre, [self.width(), LINES.iter().sum()]);
        let mut top = block.at[1];
        LINES.map(|tall| {
            let line = Self::new([block.at[0], top], [block.width(), tall.min((block.at[1] + block.height() - top).max(0.0))]);
            top += tall;
            line
        })
    }

    /// Side by side, each as tall as this.
    pub(crate) fn columns(self, parts: &[Len], gap: f32) -> Vec<Self> {
        let spans = solve(parts, self.size[0], gap);
        spans.into_iter().map(|(x, w)| Self::new([self.at[0] + x, self.at[1]], [w, self.size[1]])).collect()
    }

    /// One under another, each as wide as this.
    pub(crate) fn rows(self, parts: &[Len], gap: f32) -> Vec<Self> {
        let spans = solve(parts, self.size[1], gap);
        spans.into_iter().map(|(y, h)| Self::new([self.at[0], self.at[1] + y], [self.size[0], h])).collect()
    }

    /// A ground under what is drawn in it.
    pub(crate) fn paint(self, colour: [f32; 4]) -> Self {
        let (a, b) = self.corners();
        fill(&theme::paint(), a, b, colour);
        self
    }

    /// Draw in it, from its top left. The cursor ends under it, whatever
    /// was drawn. Nothing is drawn where there is no room.
    pub(crate) fn draw<T>(self, ui: &Ui, body: impl FnOnce(Self) -> T) -> Option<T> {
        if self.is_empty() {
            return None;
        }
        ui.set_cursor_screen_pos(self.at);
        #[cfg(all(test, feature = "native"))]
        let first = crate::probe::count();
        let out = tight(ui, || body(self));
        #[cfg(all(test, feature = "native"))]
        checks::inside(self, first);
        end_at(ui, [self.at[0], self.at[1] + self.size[1]]);
        Some(out)
    }

    /// Draw over existing content, leaving the cursor and popup anchor
    /// on the host. A child gives interactive overlays their own hit area.
    pub(crate) fn overlay(self, ui: &Ui, body: impl FnOnce(Self)) {
        let resume = ui.cursor_screen_pos();
        super::popup_anchor::keep_last_item(|| {
            self.draw(ui, body);
            ui.set_cursor_screen_pos(resume);
        });
    }

    /// Keep a toolbar or other interactive inset above a picture.
    pub(crate) fn overlay_controls(self, ui: &Ui, id: &str, body: impl FnOnce(Self)) {
        self.overlay(ui, |area| super::touch::still(ui, id, area.size(), || body(area)));
    }

    /// [`Area::draw`] for what may be taller than this: it scrolls.
    pub(crate) fn scroll(self, ui: &Ui, id: &str, body: impl FnOnce(&mut Column<'_>)) {
        self.draw(ui, |area| {
            super::touch::scroll(ui, id, area.size, || column(ui, body));
        });
    }

    /// A shelf that scrolls along the row, with the same focus order as a column.
    pub(crate) fn scroll_across(self, ui: &Ui, id: &str, body: impl FnOnce()) {
        self.draw(ui, |area| super::touch::across(ui, id, area.size, body));
    }
}

/// An edge of a [`Dock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// Parts against the edges of an area, in the order they are given: a bar
/// put at the top before a pane at the left goes over it. What is left is
/// [`Dock::rest`].
pub(crate) struct Dock<'ui> {
    ui: &'ui Ui,
    whole: Area,
    left: Area,
    gap: f32,
}

impl<'ui> Dock<'ui> {
    pub(crate) fn new(ui: &'ui Ui, whole: Area) -> Self {
        Self { ui, whole, left: whole, gap: 0.0 }
    }

    /// Room between two parts, from here on.
    pub(crate) fn gap(&mut self, gap: f32) -> &mut Self {
        self.gap = gap;
        self
    }

    /// The part against `edge`, `long` deep. A [`Len::Rest`] takes no more
    /// than its least.
    pub(crate) fn cut(&mut self, edge: Edge, long: Len) -> Area {
        let axis = usize::from(matches!(edge, Edge::Top | Edge::Bottom));
        let ends = matches!(edge, Edge::Bottom | Edge::Right);
        let long = match long {
            Len::Part { share, least, most } => Len::Is((self.whole.size[axis] * share).clamp(least, most.max(least)).round()),
            Len::Rest { least, .. } => Len::Is(least),
            is => is,
        };
        let room = self.left.size[axis];
        let Len::Is(long) = long else { return Area::default() };
        let long = long.clamp(0.0, room);
        let rest = (room - long - self.gap).max(0.0);
        let (mut part, mut left) = (self.left, self.left);
        part.size[axis] = long;
        left.size[axis] = rest;
        if ends {
            part.at[axis] += room - long;
        } else {
            left.at[axis] += room - rest;
        }
        self.left = left;
        part
    }

    pub(crate) fn top<T>(&mut self, tall: f32, body: impl FnOnce(Area) -> T) -> Option<T> {
        self.cut(Edge::Top, Len::Is(tall)).draw(self.ui, body)
    }

    /// A pane search row with a normal field inset four points on every side.
    pub(crate) fn search<T>(&mut self, body: impl FnOnce(Area) -> T) -> Option<T> {
        let ui = self.ui;
        self.top(super::tokens::size::PANE_SEARCH, |area| {
            area.paint(super::tokens::WINDOW);
            area.stick(Stick::Bottom, [area.width(), 1.0]).paint(super::tokens::LINE);
            area.pad(Pad::all(4.0)).draw(ui, |field| super::field::in_pane_search(|| body(field)))
        }).flatten()
    }

    /// Place a wrapping heading or notice before a fixed bar and a scrolling body.
    pub(crate) fn top_column(&mut self, body: impl FnOnce(&mut Column<'_>)) {
        if self.left.is_empty() {
            return;
        }
        self.ui.set_cursor_screen_pos(self.left.at);
        column_wide(self.ui, self.left.width(), body);
        self.cut(Edge::Top, Len::Is(self.ui.cursor_screen_pos()[1] - self.left.at[1]));
    }

    pub(crate) fn bottom<T>(&mut self, tall: f32, body: impl FnOnce(Area) -> T) -> Option<T> {
        self.cut(Edge::Bottom, Len::Is(tall)).draw(self.ui, body)
    }

    pub(crate) fn left<T>(&mut self, wide: Len, body: impl FnOnce(Area) -> T) -> Option<T> {
        self.cut(Edge::Left, wide).draw(self.ui, body)
    }

    pub(crate) fn right<T>(&mut self, wide: Len, body: impl FnOnce(Area) -> T) -> Option<T> {
        self.cut(Edge::Right, wide).draw(self.ui, body)
    }

    /// What the edges leave.
    pub(crate) fn rest(&self) -> Area {
        self.left
    }

    /// Draw in what the edges leave. The cursor ends under the whole.
    pub(crate) fn fill<T>(self, body: impl FnOnce(Area) -> T) -> Option<T> {
        let out = self.left.draw(self.ui, body);
        end_at(self.ui, [self.whole.at[0], self.whole.at[1] + self.whole.size[1]]);
        out
    }
}

pub(crate) fn pane_search<T>(ui: &Ui, width: f32, body: impl FnOnce(Area) -> T) -> Option<T> {
    Dock::new(ui, Area::here(ui, [width, super::tokens::size::PANE_SEARCH])).search(body)
}

/// One thing under another, each as wide as the column and as tall as it
/// turns out to be.
pub(crate) struct Column<'ui> {
    ui: &'ui Ui,
    at: [f32; 2],
    width: f32,
    gap: f32,
    any: bool,
}

/// The area occupied by a group of natural height, for a border or an
/// icon alongside the group. Leave the cursor below its contents.
pub(crate) fn measured(ui: &Ui, width: f32, draw: impl FnOnce()) -> Area {
    let at = ui.cursor_screen_pos();
    draw();
    Area::new(at, [width, ui.cursor_screen_pos()[1] - at[1]])
}

/// A column at the cursor, as wide as what is left of the window.
pub(crate) fn column<T>(ui: &Ui, body: impl FnOnce(&mut Column<'_>) -> T) -> T {
    column_wide(ui, ui.content_region_avail()[0], body)
}

/// [`column`] of `width`.
pub(crate) fn column_wide<T>(ui: &Ui, width: f32, body: impl FnOnce(&mut Column<'_>) -> T) -> T {
    let at = ui.cursor_screen_pos();
    let mut column = Column { ui, at, width: width.max(1.0), gap: 0.0, any: false };
    let out = body(&mut column);
    let foot = column.at[1];
    end_at(ui, [at[0], foot]);
    out
}

impl Column<'_> {
    pub(crate) fn width(&self) -> f32 {
        self.width
    }

    /// Put the coming section at the top of the scrolling window.
    pub(crate) fn scroll_to_next(&self) {
        let y = self.at[1] + if self.any { self.gap } else { 0.0 };
        self.ui.set_scroll_y(self.ui.scroll_y() + y - self.ui.window_pos()[1]);
    }

    /// Room between two things, from here on.
    pub(crate) fn gap(&mut self, gap: f32) {
        self.gap = gap;
    }

    /// Room at this place alone, beside the gap.
    pub(crate) fn space(&mut self, tall: f32) {
        self.at[1] += tall;
    }

    /// The next thing, given the width it has. The one after goes under
    /// what it drew.
    pub(crate) fn put<T>(&mut self, body: impl FnOnce(f32) -> T) -> T {
        self.next();
        self.ui.set_cursor_screen_pos(self.at);
        let out = tight(self.ui, || body(self.width));
        self.at[1] = self.ui.cursor_screen_pos()[1];
        out
    }

    /// The next thing where its height is known: a strip, a row, a picture.
    pub(crate) fn band<T>(&mut self, tall: f32, body: impl FnOnce(Area) -> T) -> Option<T> {
        self.next();
        let area = Area::new(self.at, [self.width, tall]);
        self.at[1] += tall;
        area.draw(self.ui, body)
    }

    /// Things kept clear of the column's sides, above and below.
    pub(crate) fn inset<T>(&mut self, pad: Pad, body: impl FnOnce(&mut Column<'_>) -> T) -> T {
        self.next();
        let at = [self.at[0] + pad.left, self.at[1] + pad.top];
        let width = (self.width - pad.left - pad.right).max(1.0);
        let mut inner = Column { ui: self.ui, at, width, gap: self.gap, any: false };
        let out = body(&mut inner);
        self.at[1] = inner.at[1] + pad.bottom;
        out
    }

    /// Adjacent columns of natural height. The next item follows the tallest.
    pub(crate) fn beside(&mut self, parts: &[Len], gap: f32, mut body: impl FnMut(usize, &mut Column<'_>)) {
        if parts.is_empty() {
            return;
        }
        self.next();
        let [left, top] = self.at;
        for (i, (x, width)) in solve(parts, self.width, gap).into_iter().enumerate() {
            if width < 1.0 {
                continue;
            }
            let mut child = Column { ui: self.ui, at: [left + x, top], width, gap: self.gap, any: false };
            body(i, &mut child);
            self.at[1] = self.at[1].max(child.at[1]);
        }
    }

    /// Equal-width tiles of natural height. The last row keeps the same
    /// columns. Each row advances by the tallest card and the column gap.
    pub(crate) fn cards(&mut self, least: f32, gap: f32, count: usize, mut body: impl FnMut(usize, &mut Column<'_>)) {
        let across = tile_columns(self.width, least, gap, count);
        let parts = vec![Len::REST; across];
        for first in (0..count).step_by(across) {
            self.beside(&parts, gap, |n, cell| {
                if first + n < count {
                    body(first + n, cell);
                }
            });
        }
    }

    /// The gap goes before each thing but the first.
    fn next(&mut self) {
        if std::mem::replace(&mut self.any, true) {
            self.at[1] += self.gap;
        }
    }
}

/// Cells side by side in a row `size` large at the cursor, each given its
/// area. A cell centres what is lower than the row with [`Area::stick`].
pub(crate) fn across(ui: &Ui, size: [f32; 2], cells: &[Len], gap: f32, mut body: impl FnMut(usize, Area)) {
    let row = Area::here(ui, size);
    row.draw(ui, |row| {
        for (n, cell) in row.columns(cells, gap).into_iter().enumerate() {
            cell.draw(ui, |cell| body(n, cell));
        }
    });
}

/// Where things of `sizes` go in lines of `width`, and how tall that is.
/// Each is centred on its line.
fn wrapped(width: f32, [beside, over]: [f32; 2], sizes: &[[f32; 2]]) -> (Vec<[f32; 2]>, f32) {
    let mut out = Vec::with_capacity(sizes.len());
    let (mut top, mut first) = (0.0, 0);
    while first < sizes.len() {
        let mut x = 0.0;
        let mut end = first;
        while end < sizes.len() && (end == first || x + sizes[end][0] <= width) {
            x += sizes[end][0] + beside;
            end += 1;
        }
        let tall = sizes[first..end].iter().fold(0.0_f32, |tall, s| tall.max(s[1]));
        let mut x = 0.0;
        for size in &sizes[first..end] {
            out.push([x, top + ((tall - size[1]) * 0.5).round()]);
            x += size[0] + beside;
        }
        top += tall;
        first = end;
        if first < sizes.len() {
            top += over;
        }
    }
    (out, top)
}

/// Height to reserve before drawing a [`flow`], including gaps only between lines.
pub(crate) fn flow_height(width: f32, gap: [f32; 2], sizes: &[[f32; 2]]) -> f32 {
    wrapped(width, gap, sizes).1
}

/// Things of `sizes` side by side at the cursor, on to the next line where
/// `width` ends. `gap` is beside and between lines.
pub(crate) fn flow(ui: &Ui, width: f32, gap: [f32; 2], sizes: &[[f32; 2]], mut body: impl FnMut(usize, Area)) {
    let (places, tall) = wrapped(width, gap, sizes);
    let whole = Area::here(ui, [width, tall]);
    whole.draw(ui, |whole| {
        for (n, (at, size)) in places.iter().zip(sizes).enumerate() {
            let size = [size[0].min(width), size[1]];
            Area::new([whole.at[0] + at[0], whole.at[1] + at[1]], size).draw(ui, |area| body(n, area));
        }
    });
}

/// How many tiles fit beside each other in `width`, none under `least`.
pub(crate) fn tile_columns(width: f32, least: f32, gap: f32, count: usize) -> usize {
    (((width + gap) / (least + gap).max(1.0)).floor() as usize).clamp(1, count.max(1))
}

/// `count` equal tiles at the cursor, `tall` each and no narrower than
/// `least`, as many beside each other as fit.
pub(crate) fn tiles(ui: &Ui, width: f32, [least, tall]: [f32; 2], gap: f32, count: usize, mut body: impl FnMut(usize, Area)) {
    if count == 0 {
        return;
    }
    let across = tile_columns(width, least, gap, count);
    let lines = count.div_ceil(across);
    let whole = Area::here(ui, [width, lines as f32 * (tall + gap) - gap]);
    whole.draw(ui, |whole| {
        for (line, row) in whole.rows(&vec![Len::Is(tall); lines], gap).into_iter().enumerate() {
            for (n, tile) in row.columns(&vec![Len::REST; across], gap).into_iter().enumerate() {
                let n = line * across + n;
                if n < count {
                    tile.draw(ui, |tile| body(n, tile));
                }
            }
        }
    });
}

/// What was drawn outside the container it is in, found by the headless
/// frames: every page is checked at every size it is drawn at.
#[cfg(all(test, feature = "native"))]
pub(crate) mod checks {
    use std::cell::RefCell;

    use super::Area;

    thread_local! {
        static OUTSIDE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn inside(area: Area, first: usize) {
        let window = crate::probe::current_window();
        let ([left, top], [right, foot]) = area.corners();
        let items = crate::probe::items_from(first);
        let drawn = items.iter().filter(|i| i.window == window);
        let found = super::super::audit::check_contained(drawn, [left, top, right, foot], None);
        OUTSIDE.with_borrow_mut(|all| all.extend(found.into_iter().map(|f| format!("{window}: {f}"))));
    }

    /// Those found since the last call.
    pub(crate) fn outside() -> Vec<String> {
        OUTSIDE.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Area = Area { at: [10.0, 20.0], size: [400.0, 300.0] };

    #[test]
    fn the_rest_is_what_the_fixed_parts_leave() {
        assert_eq!(solve(&[Len::Is(100.0), Len::REST, Len::Is(50.0)], 400.0, 10.0), [(0.0, 100.0), (110.0, 230.0), (350.0, 50.0)]);
        let thirds = solve(&[Len::REST; 3], 100.0, 0.0);
        assert_eq!(thirds, [(0.0, 33.0), (33.0, 34.0), (67.0, 33.0)], "whole points, with none lost");
    }

    #[test]
    fn a_part_keeps_its_least_and_the_others_share_what_is_left() {
        let parts = [Len::at_least(200.0), Len::REST, Len::REST];
        assert_eq!(solve(&parts, 300.0, 0.0), [(0.0, 200.0), (200.0, 50.0), (250.0, 50.0)]);
        let share = Len::Part { share: 0.5, least: 40.0, most: 120.0 };
        assert_eq!(solve(&[share, Len::REST], 400.0, 0.0), [(0.0, 120.0), (120.0, 280.0)]);
    }

    #[test]
    fn nothing_goes_past_the_end_when_there_is_too_little_room() {
        for room in [0.0, 5.0, 60.0, 149.0] {
            for (at, long) in solve(&[Len::Is(100.0), Len::REST, Len::Is(50.0)], room, 8.0) {
                assert!(at >= 0.0 && long >= 0.0 && at + long <= room, "{at} {long} in {room}");
            }
        }
    }

    #[test]
    fn padding_and_corners_stay_inside() {
        let inner = ROOM.pad(Pad::sides(8.0, 4.0));
        assert_eq!((inner.at, inner.size), ([18.0, 24.0], [384.0, 292.0]));
        assert_eq!(ROOM.stick(Stick::BottomRight, [40.0, 20.0]).at, [370.0, 300.0]);
        assert_eq!(ROOM.stick(Stick::Centre, [40.0, 20.0]).at, [190.0, 160.0]);
        assert_eq!(ROOM.stick(Stick::TopLeft, [900.0, 20.0]).size, [400.0, 20.0]);
        assert!(ROOM.pad(Pad::all(500.0)).is_empty());
    }

    #[test]
    fn inset_stays_anchored_when_shrunk() {
        let pad = Pad::sides(12.0, 8.0);
        let badge = ROOM.inset(Stick::BottomRight, [80.0, 24.0], pad);
        assert_eq!(badge.corners(), ([318.0, 288.0], [398.0, 312.0]));
        assert_eq!(ROOM.inset(Stick::Right, [500.0; 2], pad), ROOM.pad(pad));
        let small = Area::new([2.5, 0.5], [12.5, 3.5]);
        assert_eq!(small.stick(Stick::BottomRight, [4.0, 1.0]).corners().1, small.corners().1);
    }

    #[test]
    fn two_lines_share_a_centre_and_clip_at_the_bottom() {
        let row = Area::new([10.0, 20.0], [180.0, 44.0]);
        let [title, caption] = row.two_lines();
        assert_eq!(title.corners(), ([10.0, 27.0], [190.0, 43.0]));
        assert_eq!(caption.corners(), ([10.0, 43.0], [190.0, 57.0]));
        let [short, rest] = Area::new([0.0; 2], [20.0, 10.0]).two_lines();
        assert_eq!(short.height(), 10.0);
        assert!(rest.is_empty());
    }

    #[test]
    fn three_lines_share_a_centre() {
        let [title, words, foot] = Area::new([10.0, 0.0], [180.0, 52.0]).three_lines();
        assert_eq!(title.corners(), ([10.0, 4.0], [190.0, 20.0]));
        assert_eq!(words.corners(), ([10.0, 20.0], [190.0, 34.0]));
        assert_eq!(foot.corners(), ([10.0, 34.0], [190.0, 48.0]));
        assert!(Area::new([0.0; 2], [20.0, 10.0]).three_lines()[2].is_empty());
    }

    #[test]
    fn cards_use_whole_columns_and_keep_a_short_last_row_aligned() {
        assert_eq!(tile_columns(300.0, 96.0, 6.0, 7), 3);
        assert_eq!(tile_columns(299.0, 96.0, 6.0, 7), 2);
        assert_eq!(tile_columns(300.0, 96.0, 6.0, 2), 2);
        assert_eq!(tile_columns(0.0, 96.0, 6.0, 0), 1);
    }

    #[test]
    fn flow_reserves_only_the_lines_it_needs() {
        let items = [[40.0, 20.0], [52.0, 24.0]];
        let gap = [8.0, 4.0];
        assert_eq!(flow_height(100.0, gap, &[]), 0.0);
        assert_eq!(flow_height(100.0, gap, &items), 24.0);
        assert_eq!(flow_height(99.0, gap, &items), 48.0);
        assert_eq!(flow_height(0.0, gap, &items), 48.0);
    }

    #[test]
    fn wrapped_things_go_on_to_the_next_line_centred_on_it() {
        let (at, tall) = wrapped(100.0, [10.0, 5.0], &[[40.0, 20.0], [40.0, 10.0], [40.0, 20.0]]);
        assert_eq!(at, [[0.0, 0.0], [50.0, 5.0], [0.0, 25.0]]);
        assert_eq!(tall, 45.0);
        let (at, _) = wrapped(30.0, [10.0, 5.0], &[[40.0, 20.0], [40.0, 20.0]]);
        assert_eq!(at, [[0.0, 0.0], [0.0, 25.0]], "one too wide has a line of its own");
    }

    #[test]
    fn as_many_tiles_as_fit_go_beside_each_other() {
        assert_eq!(tile_columns(400.0, 100.0, 10.0, 9), 3);
        assert_eq!(tile_columns(430.0, 100.0, 10.0, 9), 4);
        assert_eq!(tile_columns(430.0, 100.0, 10.0, 2), 2);
        assert_eq!(tile_columns(20.0, 100.0, 10.0, 9), 1);
    }

    /// What a page draws past the edge of its container is named, with the
    /// container; what stays in it is not.
    #[cfg(feature = "native")]
    #[test]
    fn a_control_past_its_container_is_found() {
        use crate::ui::kit::{tips::Tip, touch::touch};
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = crate::headless::Headless::new([600.0, 400.0], 1.0).unwrap();
        checks::outside();
        h.draw(|ui| {
            ui.window("##layout-checks").build(|| {
                across(ui, [200.0, 24.0], &[Len::Is(100.0), Len::REST], 0.0, |n, area| {
                    let id = ["##layout-in", "##layout-out"][n];
                    let wide = area.width() + 20.0 * n as f32;
                    touch(ui, id, [wide, 24.0], &Tip::new(id, "Is a control"));
                });
            });
        })
        .unwrap();
        let found = checks::outside();
        assert!(!found.is_empty() && found.iter().all(|f| f.contains("layout-out")), "{found:?}");
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_dock_gives_each_edge_its_part_and_the_middle_the_rest() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = crate::headless::Headless::new([600.0, 400.0], 1.0).unwrap();
        h.draw(|ui| {
            let mut dock = Dock::new(ui, ROOM);
            let bar = dock.cut(Edge::Top, Len::Is(28.0));
            let list = dock.gap(1.0).cut(Edge::Left, Len::Part { share: 0.25, least: 80.0, most: 240.0 });
            let foot = dock.cut(Edge::Bottom, Len::Is(24.0));
            let rest = dock.rest();
            assert_eq!((bar.at, bar.size), ([10.0, 20.0], [400.0, 28.0]));
            assert_eq!((list.at, list.size), ([10.0, 48.0], [100.0, 272.0]));
            assert_eq!((foot.at, foot.size), ([111.0, 296.0], [299.0, 24.0]));
            assert_eq!((rest.at, rest.size), ([111.0, 48.0], [299.0, 247.0]));
        })
        .unwrap();
    }
}
