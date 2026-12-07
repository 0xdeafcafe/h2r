//! Placement of the AppKit child over the Rules pane. Capture the host clip
//! while drawing; inspect window order after Dear ImGui sorts the final frame.
use std::cell::Cell;

use dear_imgui_rs::{Context, Ui, sys};

#[derive(Clone, Copy)]
struct Slot {
    host: u32,
    min: [f32; 2],
    max: [f32; 2],
    logical: [f64; 4],
    clipped: bool,
}

thread_local! {
    static SLOT: Cell<Option<Slot>> = const { Cell::new(None) };
    static OBSTRUCTION: Cell<Option<&'static str>> = const { Cell::new(None) };
}

pub fn begin() {
    SLOT.set(None);
    OBSTRUCTION.set(None);
}

pub(crate) fn obstruct(reason: &'static str) {
    OBSTRUCTION.set(Some(reason));
}

fn logical_bounds(min: [f32; 2], max: [f32; 2], origin: [f32; 2]) -> [f64; 4] {
    let x = (min[0] - origin[0]).ceil();
    let y = (min[1] - origin[1]).ceil();
    let w = (max[0] - origin[0]).floor() - x;
    let h = (max[1] - origin[1]).floor() - y;
    [x as f64, y as f64, w as f64, h as f64]
}

pub(crate) fn reserve(ui: &Ui, min: [f32; 2], max: [f32; 2]) {
    let logical = logical_bounds(min, max, ui.main_viewport().pos());
    // SAFETY: the host is the current ImGui window inside its Begin scope.
    ui.with_bound_context(|| unsafe {
        let host = &*sys::igGetCurrentWindow();
        let clip = host.ClipRect;
        let clipped = min[0] < clip.Min.x
            || min[1] < clip.Min.y
            || max[0] > clip.Max.x
            || max[1] > clip.Max.y;
        SLOT.set(Some(Slot {
            host: host.ID,
            min,
            max,
            logical,
            clipped,
        }));
    });
}

/// Logical x, y, width, height and the reason a child must be hidden.
/// Called after rendering the *main* context, before presenting its surface.
pub fn placement(ctx: &Context) -> (Option<[f64; 4]>, Option<&'static str>) {
    let Some(slot) = SLOT.get() else {
        return (None, Some("hidden tab"));
    };
    let blocked = if slot.clipped || slot.logical[2] < 1.0 || slot.logical[3] < 1.0 {
        Some("clipped")
    } else {
        OBSTRUCTION.get().or_else(|| overlap(ctx, slot))
    };
    (Some(slot.logical), blocked)
}

fn overlap(ctx: &Context, slot: Slot) -> Option<&'static str> {
    // SAFETY: on the UI thread after Render. Windows is the sorted list
    // owned by this live context. No pointer is retained across frames.
    ctx.binding().with_bound_context(|| unsafe {
        let g = &*ctx.as_raw();
        if !sys::igGetTopMostPopupModal().is_null() {
            return Some("modal");
        }
        if g.DragDropActive || !g.MovingWindow.is_null() {
            return Some("drag");
        }
        let host = sys::igFindWindowByID(slot.host);
        if host.is_null() || (*host).Viewport.cast() != sys::igGetMainViewport() {
            return Some("unknown host");
        }
        let mut above = false;
        for i in 0..g.Windows.Size {
            let ptr = *g.Windows.Data.add(i as usize);
            if ptr == host {
                above = true;
                continue;
            }
            let w = &*ptr;
            if !w.Active || w.Hidden {
                continue;
            }
            if w.ResizeBorderHeld >= 0 {
                return Some("resize");
            }
            // Tooltips are rendered in a separate layer above ordinary
            // windows even if their index in the display list is lower.
            if !above && w.Flags & sys::ImGuiWindowFlags_Tooltip == 0 {
                continue;
            }
            let r = w.OuterRectClipped;
            if r.Min.x >= slot.max[0]
                || r.Max.x <= slot.min[0]
                || r.Min.y >= slot.max[1]
                || r.Max.y <= slot.min[1]
            {
                continue;
            }
            let mut parent = (*host).ParentWindow;
            while !parent.is_null() && parent != ptr {
                parent = (*parent).ParentWindow;
            }
            if parent.is_null() {
                return Some("overlap");
            }
        }
        (!above).then_some("unknown stacking")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_window_relative_edges_inward() {
        assert_eq!(
            logical_bounds([90.5, 88.25], [391.75, 299.0], [80.0, 60.0]),
            [11.0, 29.0, 300.0, 210.0]
        );
    }
}
