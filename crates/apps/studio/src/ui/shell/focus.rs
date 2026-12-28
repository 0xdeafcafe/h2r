//! Which part of the page has the keyboard, and giving it to another. A
//! part may be several windows (an old page draws its own), so it is known
//! by where it is. The drawer lies over other parts and is identified by
//! its window.

use std::ffi::CStr;

use dear_imgui_rs::{Ui, sys};

use super::Place;
use crate::ui::kit::layout::Area;

/// A part of the page the keyboard goes to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Part {
    #[default]
    Document,
    Pane(Place),
    /// The pane slid out over the page.
    Out,
}

/// The window with the keyboard, or the one a menu of it stands on.
pub(super) enum Holder {
    Nothing,
    /// The window of the frame and its middle.
    At(u32, [f32; 2]),
    /// A dialog, or something else that floats.
    Other,
}

/// Every window of the frame is held in place; what floats is not.
fn pinned(w: &sys::ImGuiWindow) -> bool {
    w.Flags & sys::ImGuiWindowFlags_NoMove != 0
}

fn middle(w: &sys::ImGuiWindow) -> [f32; 2] {
    [w.Pos.x + w.Size.x * 0.5, w.Pos.y + w.Size.y * 0.5]
}

pub(super) fn inside(at: [f32; 2], r: Area) -> bool {
    let (from, to) = r.corners();
    (0..2).all(|i| at[i] >= from[i] && at[i] < to[i])
}

pub(super) fn holder() -> Holder {
    // SAFETY: reads the UI thread's context and the live windows it lists.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() || (*ctx).NavWindow.is_null() {
            return Holder::Nothing;
        }
        let root = (*(*ctx).NavWindow).RootWindowPopupTree;
        match root.as_ref() {
            Some(w) if pinned(w) => Holder::At(w.ID, middle(w)),
            _ => Holder::Other,
        }
    }
}

/// Keep the drawer above the page without taking the keyboard from it.
pub(super) fn drawer_window(raise: bool) -> u32 {
    // SAFETY: called within the drawer's live window on the UI thread.
    unsafe {
        let window = sys::igGetCurrentWindow();
        if raise {
            sys::igBringWindowToDisplayFront(window);
        }
        (*window).ID
    }
}

/// Whether the pointer is over a window of the frame: not over what floats
/// over it, or nothing.
pub(super) fn pointed() -> bool {
    // SAFETY: as [`holder`].
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() || (*ctx).HoveredWindow.is_null() {
            return false;
        }
        (*(*ctx).HoveredWindow).RootWindow.as_ref().is_some_and(pinned)
    }
}

/// The part `at` is in: the one drawn last, which lies over the others.
pub(super) fn part_at(parts: &[(Part, Area)], at: [f32; 2]) -> Option<Part> {
    parts.iter().rev().find(|(_, r)| inside(at, *r)).map(|(part, _)| *part)
}

/// Give the keyboard to the biggest window drawn in `r` last frame.
/// Whether there was one.
pub(super) fn take(ui: &Ui, r: Area, except: Option<u32>) -> bool {
    let mut best: Option<(f32, String)> = None;
    // SAFETY: as [`holder`]; a window's name lives as long as it does.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return false;
        }
        let list = &(*ctx).Windows;
        for i in 0..list.Size.max(0) as usize {
            let Some(w) = (*list.Data.add(i)).as_ref() else { continue };
            let child = w.Flags & sys::ImGuiWindowFlags_ChildWindow != 0;
            if !(w.WasActive || w.Active) || child || !pinned(w)
                || w.Name.is_null() || Some(w.ID) == except || !inside(middle(w), r)
            {
                continue;
            }
            let area = w.Size.x * w.Size.y;
            if best.as_ref().is_none_or(|(least, _)| area > *least) {
                best = Some((area, CStr::from_ptr(w.Name).to_string_lossy().into_owned()));
            }
        }
    }
    let Some((_, name)) = best else { return false };
    ui.set_window_focus(Some(&name));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pane_that_slid_out_lies_over_the_document() {
        let parts = [
            (Part::Pane(Place::Left), Area::new([0.0, 0.0], [200.0, 600.0])),
            (Part::Document, Area::new([204.0, 0.0], [800.0, 600.0])),
            (Part::Out, Area::new([204.0, 400.0], [800.0, 200.0])),
        ];
        assert_eq!(part_at(&parts, [100.0, 100.0]), Some(Part::Pane(Place::Left)));
        assert_eq!(part_at(&parts, [600.0, 300.0]), Some(Part::Document));
        assert_eq!(part_at(&parts, [600.0, 500.0]), Some(Part::Out));
        assert_eq!(part_at(&parts, [202.0, 10.0]), None, "the splitter is nobody's");
    }
}
