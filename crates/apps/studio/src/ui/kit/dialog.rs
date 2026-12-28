//! A modal frame over the current view, centred in the work area. Its
//! title stays in place while the body scrolls. A page supplies the body
//! and either tracks whether it is open or owns the popup itself.

use dear_imgui_rs::{Key, PopupQueryFlags, StyleColor, StyleVar, Ui, WindowFlags, sys};

use super::tips::{self, Bound, Tip};
use super::tokens::{self as t, size, space};
use crate::theme;

/// Width available to a content-sized form before its first layout.
/// Keep enough room for inputs and let them scroll on narrower screens.
pub(crate) fn dialog_width(ui: &Ui, preferred: f32) -> f32 {
    let outer = space::dialog_margin() + space::dialog_inset()[0];
    (ui.main_viewport().work_size()[0] - 2.0 * outer).max(size::DIALOG_BODY_MIN).min(preferred)
}

fn dialog_bounds(work: [f32; 2], mut min: [f32; 2], mut max: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    for axis in 0..2 {
        let room = (work[axis] - 2.0 * space::dialog_margin()).max(1.0);
        max[axis] = max[axis].min(room);
        min[axis] = min[axis].min(max[axis]);
    }
    (min, max)
}

/// A picker's dialog, up while `want` is. A pick, the title's close
/// button and Escape all dismiss it. Only a pick runs the caller's action.
/// `want` can also be set by an agent method. `min` and `max` bound its size.
pub(crate) fn dialog(ui: &Ui, id: &str, want: &mut bool, min: [f32; 2], max: [f32; 2], body: impl FnOnce() -> bool) {
    dialog_with(ui, id, want, [min, max], WindowFlags::empty(), body);
}

/// A fixed-width dialog that fits its changing content up to
/// `max_height`. It scrolls when the content takes more room.
#[cfg(feature = "native")]
pub(crate) fn fitted_dialog(ui: &Ui, id: &str, want: &mut bool, width: f32, max_height: f32, body: impl FnOnce() -> bool) {
    dialog_with(ui, id, want, [[width, 0.0], [width, max_height]], WindowFlags::ALWAYS_AUTO_RESIZE, body);
}

fn dialog_with(
    ui: &Ui,
    id: &str,
    want: &mut bool,
    bounds: [[f32; 2]; 2],
    flags: WindowFlags,
    body: impl FnOnce() -> bool,
) {
    let up = ui.is_popup_open(id);
    if *want && !up {
        ui.open_popup(id);
    } else if !*want {
        // A pick made elsewhere dismisses the modal without drawing an
        // empty box or running the body's actions.
        if up {
            close_popup_unshown(id);
        }
        return;
    }
    let mut open = true;
    let Some(modal) = begin(ui, id, Some(&mut open), bounds, flags, Bound::Own("Escape")) else {
        *want = false;
        return;
    };
    // Escape is a list's while one is open over the dialog.
    let under = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP_ID);
    let picked = body();
    let close = (ui.is_key_pressed(Key::Escape) && !under) || picked;
    if close {
        ui.close_current_popup();
    }
    drop(modal);
    *want = open && !close;
}

/// Close the popup in the current window without beginning it, along with
/// any opened over it.
pub(crate) fn close_popup_unshown(id: &str) {
    let Ok(name) = std::ffi::CString::new(id) else { return };
    // SAFETY: reads and edits the UI thread's own context; the stack is
    // only walked up to its size.
    unsafe {
        let popup = sys::igGetID_Str(name.as_ptr());
        let stack = &(*sys::igGetCurrentContext()).OpenPopupStack;
        let level = (0..stack.Size).find(|&n| (*stack.Data.add(n as usize)).PopupId == popup);
        if let Some(level) = level {
            sys::igClosePopupToLevel(level, true);
        }
    }
}

/// A content-sized dialog whose caller owns its popup and close logic.
/// Pass a flag for title-bar dismissal. Fixed-width canvases remain
/// reachable on small screens.
pub(crate) fn auto_dialog<'ui>(ui: &'ui Ui, id: &'ui str, open: Option<&'ui mut bool>) -> Option<DialogSurface<'ui>> {
    if !ui.is_popup_open(id) {
        return None;
    }
    let bounds = [[0.0; 2], [f32::MAX; 2]];
    let flags = WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::HORIZONTAL_SCROLLBAR;
    begin(ui, id, open, bounds, flags, Bound::None)
}

/// The body styles are dropped in declaration order before ending the
/// modal. The font for the title belongs to the window that began it.
#[must_use]
pub(crate) struct DialogSurface<'ui> {
    _controls: dear_imgui_rs::ColorStackToken<'ui>,
    _tips: dear_imgui_rs::StyleStackToken<'ui>,
    _density: theme::DensityGuard,
    _body: dear_imgui_rs::FontStackToken<'ui>,
    _modal: dear_imgui_rs::ModalPopupToken<'ui>,
    _title: dear_imgui_rs::FontStackToken<'ui>,
}

fn begin<'ui>(
    ui: &'ui Ui,
    id: &'ui str,
    open: Option<&'ui mut bool>,
    [min, max]: [[f32; 2]; 2],
    flags: WindowFlags,
    close_key: Bound,
) -> Option<DialogSurface<'ui>> {
    place_dialog(ui, min, max);
    let regular = ui.current_font();
    let title = theme::push_title_at(ui, size::DIALOG_TITLE_FONT);
    let padding = space::dialog_inset();
    let title_pad = [padding[0], (size::DIALOG_TITLE - size::DIALOG_TITLE_FONT) * 0.5];
    let closable = open.is_some();
    super::focus::before_popup(ui, id);
    let modal = {
        let _look = theme::Around::default()
            .colour(StyleColor::TitleBg, t::PANE)
            .colour(StyleColor::TitleBgActive, t::PANE)
            .colour(StyleColor::Border, t::DIALOG_LINE)
            .one(sys::ImGuiStyleVar_WindowRounding, size::DIALOG_RADIUS)
            .one(sys::ImGuiStyleVar_WindowBorderSize, size::DIALOG_BORDER)
            .pair(sys::ImGuiStyleVar_WindowPadding, padding)
            .pair(sys::ImGuiStyleVar_FramePadding, title_pad);
        let popup = ui.begin_modal_popup_config(id).flags(flags | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_MOVE);
        match open {
            Some(open) => popup.opened(open),
            None => popup,
        }.begin()?
    };
    if closable {
        close_tip(ui, title_pad, close_key);
    }
    Some(DialogSurface {
        _body: ui.push_font(regular),
        _density: theme::density(ui, theme::Density::Comfortable),
        _tips: ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R)),
        _controls: ui.push_style_color(StyleColor::Border, theme::look_colour(t::FIELD_LINE)),
        _modal: modal,
        _title: title,
    })
}

fn close_tip(ui: &Ui, [pad_x, pad_y]: [f32; 2], key: Bound) {
    // Dear ImGui draws the native close button at the title's top right,
    // the font's size on each side inside the title's frame padding.
    let [x, y] = ui.window_pos();
    let right = x + ui.window_size()[0] - pad_x;
    let top = y + pad_y;
    let min = [right - size::DIALOG_TITLE_FONT, top];
    let max = [right, top + size::DIALOG_TITLE_FONT];
    if super::touch::over(ui, min, max) {
        tips::offer(ui, &Tip::new("Close", "Dismisses this dialog").key(key), min, max);
    }
}

fn place_dialog(ui: &Ui, min: [f32; 2], max: [f32; 2]) {
    let viewport = ui.main_viewport();
    let [x, y] = viewport.work_pos();
    let [w, h] = viewport.work_size();
    let (min, max) = dialog_bounds([w, h], min, max);
    // SAFETY: sets only the next window's bounds and position on the UI
    // thread. Centring in the work area also follows a viewport resize.
    unsafe {
        sys::igSetNextWindowSizeConstraints(
            sys::ImVec2_c { x: min[0], y: min[1] },
            sys::ImVec2_c { x: max[0], y: max[1] },
            None,
            std::ptr::null_mut(),
        );
        sys::igSetNextWindowPos(
            sys::ImVec2_c { x: x + w * 0.5, y: y + h * 0.5 },
            sys::ImGuiCond_Always,
            sys::ImVec2_c { x: 0.5, y: 0.5 },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogs_fit_the_work_area_without_expanding_short_prompts() {
        let picker = ([560.0, 420.0], [760.0, 760.0]);
        assert_eq!(dialog_bounds([1280.0, 900.0], picker.0, picker.1), picker);
        assert_eq!(dialog_bounds([500.0, 360.0], picker.0, picker.1), ([468.0, 328.0], [468.0, 328.0]));
        assert_eq!(dialog_bounds([640.0, 360.0], [360.0, 0.0], [560.0, 400.0]), ([360.0, 0.0], [560.0, 328.0]));
    }

    #[test]
    fn dismissing_a_nested_picker_keeps_the_decision_dialog_and_its_inset() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([500.0, 360.0], 1.0) else {
            return;
        };
        let outer = "Edit target###test-target";
        let inner = "Choose###test-picker";
        let mut frames = 0;
        for frame in 0..3 {
            h.draw(|ui| {
                ui.window("Host###nested-test").build(|| {
                    if frame == 0 {
                        ui.open_popup(outer);
                    }
                    let font = ui.current_font();
                    let parent = auto_dialog(ui, outer, None).expect("still awaiting an explicit answer");
                    assert_eq!(ui.current_font(), font);
                    // Inside the 16 pt work area margin, each dialog has
                    // a 12 by 8 pt inset below its 56 pt head.
                    assert_eq!(dialog_width(ui, 760.0), 444.0);
                    assert_eq!(dialog_width(ui, 300.0), 300.0);
                    let origin = ui.cursor_pos();
                    assert_eq!(origin, [12.0, 64.0]);
                    ui.dummy([310.0, 30.0]);
                    let next = ui.cursor_pos();
                    if frame == 0 {
                        ui.open_popup(inner);
                    }
                    // ImGui closes the child when its open flag clears.
                    let mut show_child = frame == 0;
                    {
                        let child = auto_dialog(ui, inner, Some(&mut show_child));
                        assert_eq!(child.is_some(), frame == 0);
                        if child.is_some() {
                            assert_eq!(ui.cursor_pos(), origin);
                            ui.dummy([200.0, 50.0]);
                        }
                    }
                    assert_eq!(ui.cursor_pos(), next);
                    assert_eq!(ui.current_font(), font);
                    if frame == 2 {
                        assert!(!ui.is_popup_open(inner));
                        ui.close_current_popup();
                    }
                    drop(parent);
                    assert_eq!(ui.is_popup_open(outer), frame != 2);
                    frames += 1;
                });
            }).unwrap();
        }
        assert_eq!(frames, 3);
    }

    #[test]
    fn dialogs_keep_the_title_above_a_scrolling_body_and_dismiss_without_a_pick() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([500.0, 360.0], 1.0) else {
            return;
        };
        let mut want = true;
        let mut drawn = 0;
        for frame in 0..4 {
            if frame == 3 {
                want = false;
            }
            h.draw(|ui| {
                let _compact = theme::density(ui, theme::Density::Compact);
                let _flush = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([0.0; 2]));
                ui.window("Host###dialog-host").build(|| {
                    let font = ui.current_font();
                    dialog(ui, "Choose a map###dialog-test", &mut want, [560.0, 420.0], [760.0; 2], || {
                        drawn += 1;
                        assert_eq!(theme::current_density(), theme::Density::Comfortable);
                        assert_eq!(ui.current_font(), font);
                        let [x, y] = ui.window_pos();
                        let [px, py] = theme::WINDOW_PADDING;
                        let height = theme::PANE_HEAD_H;
                        assert_eq!(([px, py], height), ([12.0, 8.0], 56.0));
                        theme::section(ui, "Maps");
                        assert_eq!(ui.item_rect_min(), [x + px, y + height + py]);
                        ui.dummy([1.0, 800.0]);
                        if frame == 2 {
                            assert_eq!(ui.window_size(), [468.0, 328.0]);
                            assert!(ui.scroll_max_y() > 0.0);
                        }
                        false
                    });
                    assert_eq!(theme::current_density(), theme::Density::Compact);
                    assert_eq!(ui.clone_style().window_padding(), [0.0; 2]);
                    assert_eq!(ui.current_font(), font);
                });
            }).unwrap();
        }
        assert_eq!(drawn, 3, "a dismissal must not execute dialog actions");
        assert!(!want);
    }
}
