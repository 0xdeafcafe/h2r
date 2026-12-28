//! A box selection keeps its initial picks and modifiers for the whole drag.
//! Each view maps the box into its content, including rows outside the clip.

use std::cell::Cell;
use std::collections::BTreeSet;

use dear_imgui_rs::{Key, MouseButton, Ui, WindowHoveredFlags, sys};

use super::tokens as t;
use crate::theme;

const SLOP: f32 = 3.0;
const EDGE: f32 = 24.0;
const SPEED: f32 = 14.0;

pub(crate) type Point = [f32; 2];
pub(crate) type Bounds = [Point; 2];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Replace,
    Add,
    Toggle,
}

impl Mode {
    pub(crate) fn at_press(ui: &Ui) -> Self {
        let io = ui.io();
        if io.key_ctrl() || io.key_super() {
            Self::Toggle
        } else if io.key_shift() {
            Self::Add
        } else {
            Self::Replace
        }
    }

    /// Use the original selection on every frame, even when crossing it twice.
    pub(crate) fn apply<T: Clone + Ord>(self, before: &BTreeSet<T>, hits: impl IntoIterator<Item = T>) -> BTreeSet<T> {
        let mut picks = if self == Self::Replace { BTreeSet::new() } else { before.clone() };
        for hit in hits {
            if self != Self::Toggle || !picks.remove(&hit) {
                picks.insert(hit);
            }
        }
        picks
    }
}

/// Keep the current primary item first if it survives the gesture.
pub(crate) fn primary_first<T: Copy + Ord>(mut picked: BTreeSet<T>, primary: Option<T>) -> Vec<T> {
    let lead = primary.filter(|p| picked.contains(p)).or_else(|| picked.first().copied());
    if let Some(lead) = lead {
        picked.remove(&lead);
    }
    lead.into_iter().chain(picked).collect()
}

thread_local! {
    static ACTIVE: Cell<Option<usize>> = const { Cell::new(None) };
    static CANCELLED: Cell<Option<usize>> = const { Cell::new(None) };
}

/// The box, if held, takes Escape before a page or popup sees it.
pub(super) fn begin(ui: &Ui) {
    let last = ACTIVE.take();
    let frame = ui.frame_count();
    let cancel = last == frame.checked_sub(1) && last.is_some()
        && ui.is_key_pressed_with_repeat(Key::Escape, false);
    CANCELLED.set(cancel.then_some(frame));
    if cancel {
        // SAFETY: the UI thread's active frame. Release must never click the starting row.
        unsafe { sys::igClearActiveID() };
        crate::ui::interact::consume_escape();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drag<T> {
    pub before: T,
    pub mode: Mode,
    pub from: Point,
    down: Point,
    active: bool,
    seen: usize,
}

pub(crate) enum Follow {
    Waiting,
    Click,
    Cancelled,
    Box { point: Point, done: bool },
}

impl<T> Drag<T> {
    /// `from` is the point of the press in the view's own coordinates.
    pub(crate) fn new(ui: &Ui, from: Point, before: T) -> Self {
        Self { before, mode: Mode::at_press(ui), from, down: ui.io().mouse_pos(), active: false, seen: ui.frame_count() }
    }

    pub(crate) fn active(&self) -> bool {
        self.active
    }

    pub(crate) fn follow(&mut self, ui: &Ui) -> Follow {
        let frame = ui.frame_count();
        if frame.saturating_sub(self.seen) > 1 || !ui.is_mouse_pos_valid() || self.active && CANCELLED.get() == Some(frame) {
            return Follow::Cancelled;
        }
        self.seen = frame;
        let point = ui.io().mouse_pos();
        self.active |= (point[0] - self.down[0]).hypot(point[1] - self.down[1]) > SLOP;
        let done = !ui.is_mouse_down(MouseButton::Left);
        if !self.active {
            return if done { Follow::Click } else { Follow::Waiting };
        }
        if !done {
            ACTIVE.set(Some(frame));
            crate::perf::keep_drawing("selection box");
        }
        Follow::Box { point, done }
    }
}

/// A selection box in a scroll view. The picks stay in preview until release.
pub(crate) struct Marquee<T> {
    pub rect: Bounds,
    pub done: bool,
    mode: Mode,
    before: BTreeSet<T>,
}

impl<T: Clone + Ord> Marquee<T> {
    pub(crate) fn holds(&self, item: &T, hit: bool) -> bool {
        match self.mode {
            Mode::Replace => hit,
            Mode::Add => self.before.contains(item) || hit,
            Mode::Toggle => self.before.contains(item) ^ hit,
        }
    }

    pub(crate) fn picks(&self, hits: impl IntoIterator<Item = T>) -> BTreeSet<T> {
        self.mode.apply(&self.before, hits)
    }
}

/// A drag consumes the row's click while it draws a box or is being cancelled.
pub(crate) enum Sweep<T> {
    Box(Marquee<T>),
    Cancelled,
}

pub(crate) fn sweep<T: Clone>(
    ui: &Ui,
    drag: &mut Option<Drag<BTreeSet<T>>>,
    origin: Point,
    view: Bounds,
) -> Option<Sweep<T>> {
    let active = drag.as_mut()?;
    match active.follow(ui) {
        Follow::Waiting => None,
        Follow::Click => {
            *drag = None;
            None
        }
        Follow::Cancelled => {
            *drag = None;
            Some(Sweep::Cancelled)
        }
        Follow::Box { point, done } => {
            if !done {
                scroll(ui, point, view);
            }
            let start = [origin[0] + active.from[0], origin[1] + active.from[1]];
            let rect = bounds(start, clamp(point, view));
            let box_ = Marquee { rect, done, mode: active.mode, before: active.before.clone() };
            if done {
                *drag = None;
            }
            Some(Sweep::Box(box_))
        }
    }
}

/// Start on space belonging to this view, including the space between items.
pub(crate) fn pressed(ui: &Ui, [a, b]: Bounds) -> bool {
    ui.is_mouse_clicked(MouseButton::Left)
        && ui.is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
        && ui.is_mouse_hovering_rect(a, b)
}

/// The fixed viewport of a child whose cursor moves with the scroll.
pub(crate) fn window(ui: &Ui) -> Bounds {
    let a = ui.window_pos();
    let [w, h] = ui.window_size();
    [[a[0], a[1]], [a[0] + w, a[1] + h]]
}

pub(crate) fn clamp(point: Point, [min, max]: Bounds) -> Point {
    [point[0].clamp(min[0], max[0].max(min[0])), point[1].clamp(min[1], max[1].max(min[1]))]
}

pub(crate) fn bounds(a: Point, b: Point) -> Bounds {
    [[a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]]
}

pub(crate) fn overlaps([a, b]: Bounds, [c, d]: Bounds) -> bool {
    a[0] <= d[0] && c[0] <= b[0] && a[1] <= d[1] && c[1] <= b[1]
}

/// The rows touched by the box in a list with fixed row heights.
pub(crate) fn rows(from: f32, to: f32, height: f32, count: usize) -> std::ops::Range<usize> {
    let at = |y: f32| (y / height).floor().max(0.0) as usize;
    at(from.min(to)).min(count)..at(from.max(to)).saturating_add(1).min(count)
}

/// Positions of the cards touched, including those outside the visible clip.
/// `origin` is the top left of the first card.
pub(crate) fn tiles(rect: Bounds, origin: Point, size: Point, gap: f32, across: usize, count: usize) -> impl Iterator<Item = usize> {
    let across = across.max(1);
    let pitch = size.map(|n| n + gap);
    let rows = rows(rect[0][1] - origin[1], rect[1][1] - origin[1], pitch[1], count.div_ceil(across));
    (rows.start * across..(rows.end * across).min(count)).filter(move |&i| {
        let a = [origin[0] + (i % across) as f32 * pitch[0], origin[1] + (i / across) as f32 * pitch[1]];
        let b = [a[0] + size[0], a[1] + size[1]];
        overlaps(rect, [a, b])
    })
}

pub(crate) fn edge_speed(point: f32, min: f32, max: f32) -> f32 {
    let into = |d: f32| ((EDGE - d) / EDGE).clamp(0.0, 1.0) * SPEED;
    into(max - point) - into(point - min)
}

pub(crate) fn scroll(ui: &Ui, point: Point, [a, b]: Bounds) {
    let now = ui.scroll_y();
    let next = (now + edge_speed(point[1], a[1], b[1])).clamp(0.0, ui.scroll_max_y().max(0.0));
    if next != now {
        ui.set_scroll_y(next);
    }
}

pub(crate) fn paint(view: Bounds, [a, b]: Bounds) {
    let dl = theme::paint();
    let _clip = dl.clip(view[0], view[1]);
    let fill = theme::faded(theme::look_colour(t::ACCENT), 0.18);
    dl.add_rect(a, b, theme::value_ink(fill)).filled(true).build();
    dl.add_rect(a, b, theme::ink(t::LINK)).build();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_are_applied_to_the_original_picks() {
        let before = BTreeSet::from([1, 4, 6]);
        assert_eq!(Mode::Replace.apply(&before, 2..=4), BTreeSet::from([2, 3, 4]));
        assert_eq!(Mode::Add.apply(&before, 2..=4), BTreeSet::from([1, 2, 3, 4, 6]));
        assert_eq!(Mode::Toggle.apply(&before, 2..=4), BTreeSet::from([1, 2, 3, 6]));
        assert_eq!(Mode::Toggle.apply(&before, [4]), BTreeSet::from([1, 6]));
    }

    #[test]
    fn a_box_includes_rows_outside_the_viewport_and_stops_at_the_end() {
        assert_eq!(rows(121.0, 22.0, 20.0, 15), 1..7);
        assert_eq!(rows(221.0, 22.0, 20.0, 9), 1..9);
        assert_eq!(rows(221.0, 181.0, 20.0, 9), 9..9);
        assert_eq!(edge_speed(150.0, 100.0, 300.0), 0.0);
        assert!(edge_speed(105.0, 100.0, 300.0) < 0.0);
        assert!(edge_speed(299.0, 100.0, 300.0) > 0.0);
    }

    #[test]
    fn card_rectangles_keep_the_gaps_and_the_short_last_row() {
        let picked = |rect| tiles(rect, [10.0, 20.0], [100.0, 70.0], 10.0, 3, 5).collect::<Vec<_>>();
        assert_eq!(picked([[90.0, 40.0], [140.0, 110.0]]), [0, 1, 3, 4]);
        assert!(picked([[113.0, 35.0], [116.0, 90.0]]).is_empty());
        assert_eq!(picked([[120.0, 120.0], [400.0, 200.0]]), [4]);
    }
}
