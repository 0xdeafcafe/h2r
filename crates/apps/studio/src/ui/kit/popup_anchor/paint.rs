//! Popup and tooltip edges, shadows and the opening fade.

use std::cell::Cell;

use dear_imgui_rs::sys;

use crate::theme::{self, ACCENT, ANIM_POPUP, Paint, RULE, TOOLTIP_SWAP, black};

thread_local! {
    /// The window whose edge is in the accent this frame (0: none).
    static ACCENT_EDGE: Cell<u32> = const { Cell::new(0) };
}

/// The window being drawn takes the accent for its edge: it has the
/// keyboard, and the rest of the page is under it.
pub(crate) fn accent_edge() {
    // SAFETY: reads the current window's id on the UI thread's context.
    let id = unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindowRead();
        if window.is_null() { 0 } else { (*window).ID }
    };
    ACCENT_EDGE.set(id);
}

/// Finish each popup, dialog and tooltip with its own edge.
/// Draw after the last window ends so each edge stays above its contents.
pub(crate) fn paint_edges() {
    let accent = ACCENT_EDGE.replace(0);
    let floating = sys::ImGuiWindowFlags_Tooltip | sys::ImGuiWindowFlags_Popup;
    // SAFETY: reads the UI thread's context after every window of the
    // frame has ended and appends to the live draw lists of its windows
    // before the frame is rendered; the clip push is popped in turn.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return;
        }
        let list = &(*ctx).Windows;
        for i in 0..list.Size.max(0) as usize {
            let w = *list.Data.add(i);
            if w.is_null() || !(*w).Active || (*w).Hidden || (*w).DrawList.is_null() {
                continue;
            }
            let flags = (*w).Flags;
            // A child window inside a popup is not a surface of its own;
            // a sub-menu (a child menu) is.
            let child = flags & sys::ImGuiWindowFlags_ChildWindow != 0
                && flags & sys::ImGuiWindowFlags_ChildMenu == 0;
            if flags & floating == 0 || child {
                continue;
            }
            let (p, s) = ((*w).Pos, (*w).Size);
            let (a, b) = ([p.x, p.y], [p.x + s.x, p.y + s.y]);
            let dl = Paint((*w).DrawList);
            sys::ImDrawList_PushClipRectFullScreen(dl.0);
            let tip = flags & sys::ImGuiWindowFlags_Tooltip != 0;
            let edge = if accent != 0 && (*w).ID == accent {
                ACCENT
            } else if tip {
                crate::ui::kit::tokens::TOOLTIP_LINE
            } else if flags & sys::ImGuiWindowFlags_Modal != 0 {
                crate::ui::kit::tokens::DIALOG_LINE
            } else {
                RULE
            };
            popup_shadow(&dl, a, b, if tip { 8.0 / 15.0 } else { 0.6 });
            dl.outline(a, b, theme::look_colour(edge));
            sys::ImDrawList_PopClipRect(dl.0);
        }
    }
}

/// A square shadow offset four points down. Paint only the part outside
/// the popup since its contents are already in this window's draw list.
/// The falloff samples a 12 point CSS blur (sigma 6) at one point steps.
fn popup_shadow(dl: &Paint, [x, y]: [f32; 2], [r, b]: [f32; 2], opacity: f32) {
    let opacity = if theme::is_light() { opacity * 0.5 } else { opacity };
    for step in -4..18 {
        let d = step as f32;
        // The shifted rectangle may start inside the window at the top.
        let top = y + 4.0 - d;
        let bottom = b + 4.0 + d;
        let weight = (-0.5 * ((d + 0.5) / 6.0).powi(2)).exp();
        let shade = black(opacity * weight / 15.04);
        let slab = |l, t, right, foot| {
            if l < right && t < foot {
                dl.add_rect([l, t], [right, foot], shade)
                    .filled(true)
                    .build();
            }
        };
        slab(x - d, top, x, bottom);
        slab(r, top, r + d, bottom);
        slab(x, top, r, y);
        slab(x.max(x - d), b, r.min(r + d), bottom);
    }
}

thread_local! {
    /// The ImGui time a tooltip was last on screen ([`fade`]).
    static TIP_SHOWN: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Fade every popup and tooltip in as it opens: its vertices' alpha from 0
/// to 1 over [`ANIM_POPUP`], without moving the hit targets. Keyed by the window's id, from
/// its first shown frame (an auto-sized popup's hidden measuring frame is
/// not drawn, so the fade starts where it lands). A tooltip within
/// [`TOOLTIP_SWAP`] of the last shows at once. Called after
/// [`paint_edges`], so the edge fades with its surface.
pub(crate) fn fade() {
    let floating = sys::ImGuiWindowFlags_Tooltip | sys::ImGuiWindowFlags_Popup;
    // SAFETY: reads the UI thread's context after every window of the
    // frame has ended, and rewrites the alpha of vertices already in those windows' draw lists, before the frame is
    // rendered; nothing is added or removed.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return;
        }
        let now = (*ctx).Time;
        let recent = TIP_SHOWN
            .with(Cell::get)
            .is_some_and(|at| now - at < TOOLTIP_SWAP);
        let list = &(*ctx).Windows;
        let mut tip_up = false;
        for i in 0..list.Size.max(0) as usize {
            let w = *list.Data.add(i);
            if w.is_null() || !(*w).Active || (*w).Hidden || (*w).DrawList.is_null() {
                continue;
            }
            let flags = (*w).Flags;
            let child = flags & sys::ImGuiWindowFlags_ChildWindow != 0
                && flags & sys::ImGuiWindowFlags_ChildMenu == 0;
            if flags & floating == 0 || child {
                continue;
            }
            let tooltip = flags & sys::ImGuiWindowFlags_Tooltip != 0;
            tip_up |= tooltip;
            let rise = if tooltip && recent && (*w).Appearing {
                0.0
            } else {
                ANIM_POPUP
            };
            let t = theme::motion::fade_ui_current((*w).ID, rise);
            if t >= 1.0 {
                continue;
            }
            let dl = (*w).DrawList;
            let vtx = &mut (*dl).VtxBuffer;
            for k in 0..vtx.Size.max(0) as usize {
                let v = &mut *vtx.Data.add(k);
                let a = ((v.col >> 24) as f32 * t).round() as u32;
                v.col = (v.col & 0x00FF_FFFF) | (a.min(255) << 24);
            }
        }
        if tip_up {
            TIP_SHOWN.with(|c| c.set(Some(now)));
        }
    }
}
