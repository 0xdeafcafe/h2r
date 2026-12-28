//! A part of the window: its rectangle, and the window pinned to it.
use std::cell::Cell;
use crate::ui::kit::layout::Area;

use dear_imgui_rs::{Condition, Window, WindowFlags};

/// A pinned part of the frame: no title, no move, no resize, no dock.
pub(crate) const PANE: WindowFlags = WindowFlags::NO_TITLE_BAR
    .union(WindowFlags::NO_MOVE)
    .union(WindowFlags::NO_RESIZE)
    .union(WindowFlags::NO_COLLAPSE)
    .union(WindowFlags::NO_DOCKING)
    .union(WindowFlags::NO_SAVED_SETTINGS)
    .union(WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS);

thread_local! {
    static NEXT: Cell<Option<Area>> = const { Cell::new(None) };
}

/// The rectangle the next [`pane`] is pinned to: set by the frame before it
/// calls an editor module that builds its own window.
pub(crate) fn next(r: Area) {
    NEXT.with(|n| n.set(Some(r)));
}

/// A window pinned to the rectangle [`next`] set, with `extra` flags.
pub(crate) fn pane<'ui>(w: Window<'ui>, extra: WindowFlags) -> Window<'ui> {
    // A pane scrolls sideways only when it asks to: a row wider than it
    // (a selectable that fills the line, then another beside it) would
    // otherwise pull it left under its neighbour.
    let w = if extra.contains(WindowFlags::HORIZONTAL_SCROLLBAR) { w } else { w.scroll([0.0, -1.0]) };
    let w = w.flags(PANE | extra);
    match NEXT.with(|n| n.take()) {
        Some(r) => w.position(r.corners().0, Condition::Always).size(r.size(), Condition::Always),
        None => w,
    }
}

/// [`pane`] at `r`.
pub(crate) fn pinned<'ui>(w: Window<'ui>, r: Area, extra: WindowFlags) -> Window<'ui> {
    next(r);
    pane(w, extra)
}
