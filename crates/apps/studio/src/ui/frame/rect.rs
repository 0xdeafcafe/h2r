//! A part of the window: its rectangle, and the window pinned to it.
use std::cell::Cell;

use dear_imgui_rs::{Condition, Window, WindowFlags};

use crate::theme::PANE_GAP;

/// A pinned part of the frame: no title, no move, no resize, no dock.
pub(crate) const PANE: WindowFlags = WindowFlags::NO_TITLE_BAR
    .union(WindowFlags::NO_MOVE)
    .union(WindowFlags::NO_RESIZE)
    .union(WindowFlags::NO_COLLAPSE)
    .union(WindowFlags::NO_DOCKING)
    .union(WindowFlags::NO_SAVED_SETTINGS)
    .union(WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS);

/// A rectangle of the window, in screen points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub pos: [f32; 2],
    pub size: [f32; 2],
}

impl Rect {
    pub(crate) fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { pos: [x, y], size: [w.max(1.0), h.max(1.0)] }
    }

    /// `w` points on the left, the rest after a gap on the right.
    pub(super) fn split_x(self, w: f32) -> (Rect, Rect) {
        let w = w.clamp(1.0, (self.size[0] - PANE_GAP - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], w, self.size[1]),
            Rect::new(self.pos[0] + w + PANE_GAP, self.pos[1], self.size[0] - w - PANE_GAP, self.size[1]),
        )
    }

    /// `h` points on top, the rest directly below with no gap.
    pub(crate) fn cut_top(self, h: f32) -> (Rect, Rect) {
        let h = h.clamp(1.0, (self.size[1] - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], self.size[0], h),
            Rect::new(self.pos[0], self.pos[1] + h, self.size[0], self.size[1] - h),
        )
    }

    /// `w` points at the left, the rest beside them with no gap.
    pub(crate) fn cut_left(self, w: f32) -> (Rect, Rect) {
        let w = w.clamp(1.0, (self.size[0] - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], w, self.size[1]),
            Rect::new(self.pos[0] + w, self.pos[1], self.size[0] - w, self.size[1]),
        )
    }

    /// `h` points on top, the rest after a gap below.
    pub(super) fn split_y(self, h: f32) -> (Rect, Rect) {
        let h = h.clamp(1.0, (self.size[1] - PANE_GAP - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], self.size[0], h),
            Rect::new(self.pos[0], self.pos[1] + h + PANE_GAP, self.size[0], self.size[1] - h - PANE_GAP),
        )
    }
}

thread_local! {
    static NEXT: Cell<Option<Rect>> = const { Cell::new(None) };
    static OVER: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Draw `body` with every [`pane`] of it over the rest of the page, for one
/// that slid out from the window's edge: `Some(true)` as it comes, when it
/// also takes the keyboard. `None` leaves them in the page.
pub(crate) fn raised<R>(over: Option<bool>, body: impl FnOnce() -> R) -> R {
    let was = OVER.replace(over);
    let answer = body();
    OVER.set(was);
    answer
}

/// The rectangle the next [`pane`] is pinned to: set by the frame before it
/// calls an editor module that builds its own window.
pub(crate) fn next(r: Rect) {
    NEXT.with(|n| n.set(Some(r)));
}

/// A window pinned to the rectangle [`next`] set, with `extra` flags.
pub(crate) fn pane<'ui>(w: Window<'ui>, extra: WindowFlags) -> Window<'ui> {
    // A pane scrolls sideways only when it asks to: a row wider than it
    // (a selectable that fills the line, then another beside it) would
    // otherwise pull it left under its neighbour.
    let w = if extra.contains(WindowFlags::HORIZONTAL_SCROLLBAR) { w } else { w.scroll([0.0, -1.0]) };
    let w = match OVER.get() {
        Some(fresh) => w.flags((PANE | extra) - WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS).focused(fresh),
        None => w.flags(PANE | extra),
    };
    match NEXT.with(|n| n.take()) {
        Some(r) => w.position(r.pos, Condition::Always).size(r.size, Condition::Always),
        None => w,
    }
}

/// [`pane`] at `r`.
pub(crate) fn pinned<'ui>(w: Window<'ui>, r: Rect, extra: WindowFlags) -> Window<'ui> {
    next(r);
    pane(w, extra)
}

