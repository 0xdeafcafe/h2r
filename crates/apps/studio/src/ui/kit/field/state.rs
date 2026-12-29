//! Shared state for read-only values and the well under an editable field.

use std::cell::Cell;

use dear_imgui_rs::{MouseCursor, StyleColor, Ui, sys};

use crate::theme::{
    Around, CONTROL_BORDER, CONTROL_BORDER_HOVER, CONTROL_R, DIM, FAINT, FLAT_BUTTON, INPUT, TEXT, WELL_HOVER, pop_colours, pop_vars,
    push_colour,
};
use crate::ui::kit::tokens::density::{Density, control_h, current_density};

/// A read-only scope (docs/apps/studio/design-standards.md, "Control
/// states"): the widgets drawn while it lives take no input and look it.
/// Tag data keeps the lined well and its value ink. Elsewhere the text
/// reads [`FAINT`] without a frame. Both use the not-allowed cursor and
/// lose the scrub handle and choice chevron ([`read_only_now`]).
pub struct ReadOnly<'ui> {
    on: Option<(&'ui Ui, [f32; 2])>,
    _off: Option<dear_imgui_rs::DisabledToken<'ui>>,
}

impl ReadOnly<'_> {
    /// Leave the scope now.
    pub fn end(self) {}
}

impl Drop for ReadOnly<'_> {
    fn drop(&mut self) {
        let Some((ui, start)) = self.on else { return };
        pop_colours(3);
        pop_vars(2);
        READ_ONLY.with(|d| d.set(d.get().saturating_sub(1)));
        // The not-allowed cursor over what the scope drew.
        let end = ui.item_rect_max();
        let lo = [start[0].min(ui.item_rect_min()[0]), start[1]];
        if ui.is_window_hovered() && ui.is_mouse_hovering_rect(lo, end) {
            ui.set_mouse_cursor(Some(MouseCursor::NotAllowed));
        }
    }
}

thread_local! {
    /// How many [`ReadOnly`] scopes are open.
    static READ_ONLY: Cell<u32> = const { Cell::new(0) };
}

/// Whether a [`ReadOnly`] scope is open: a control drawn now draws its
/// read-only look.
pub fn read_only_now() -> bool {
    READ_ONLY.with(Cell::get) > 0
}

thread_local! {
    static ROW_SELECTED: Cell<bool> = const { Cell::new(false) };
}

/// A list can draw nested field rows. Restore the parent selection on exit.
pub(crate) fn field_row(selected: bool) -> impl Drop {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ROW_SELECTED.set(self.0);
        }
    }
    Restore(ROW_SELECTED.replace(selected))
}

pub(crate) fn unset_ink() -> [f32; 4] {
    if current_density() == Density::Form { DIM } else { FAINT }
}

/// Native inputs and painted choices share the same face: its fill and
/// the line round it.
pub(crate) fn form_well(hot: bool) -> ([f32; 4], [f32; 4]) {
    let strong = hot || ROW_SELECTED.get();
    if strong { (WELL_HOVER, CONTROL_BORDER_HOVER) } else { (INPUT, CONTROL_BORDER) }
}

/// Whether the input in this ID scope owns the current edit.
pub(crate) fn editing_input(ui: &Ui, id: &str) -> bool {
    // SAFETY: reads the active widget in this UI thread's current frame.
    let active = unsafe { dear_imgui_rs::sys::igGetActiveID() };
    active == ui.get_id(id).raw()
}

/// The words of the input `id` were changed from outside it. One that is being
/// typed in keeps its own and would put them back: it reads the new ones.
pub(crate) fn read_again(ui: &Ui, id: &str) {
    if !editing_input(ui, id) {
        return;
    }
    // SAFETY: the text state of the active input, on the UI thread's context.
    unsafe {
        let state = &raw mut (*dear_imgui_rs::sys::igGetCurrentContext()).InputTextState;
        dear_imgui_rs::sys::ImGuiInputTextState_ReloadUserBufAndMoveToEnd(state);
    }
}

thread_local! {
    /// The box under the input being drawn is the kit's.
    static BOXED: Cell<bool> = const { Cell::new(false) };
}

/// While it lives an input draws no box of its own ([`field_input`]): the
/// kit draws one round it (`ui::kit::field`).
pub(crate) fn boxed() -> impl Drop {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            BOXED.set(self.0);
        }
    }
    Restore(BOXED.replace(true))
}

/// Scope the well to the input, leaving its popup and nearby commands alone.
pub(crate) fn field_input<T>(ui: &Ui, id: &str, draw: impl FnOnce() -> T) -> T {
    if current_density() != Density::Form || BOXED.get() {
        return draw();
    }
    let [x, y] = ui.cursor_screen_pos();
    let end = [x + ui.calc_item_width(), y + control_h()];
    let editing = editing_input(ui, id);
    let hot = editing || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, y], end));
    let (fill, line) = form_well(hot);
    // A combo begun in draw can return with its popup still open.
    // The field's box has already been painted, so drop the raw stack
    // guard as soon as draw returns.
    let _well = Around::default()
        .one(sys::ImGuiStyleVar_FrameRounding, CONTROL_R)
        .one(sys::ImGuiStyleVar_FrameBorderSize, 1.0)
        .colour(StyleColor::Border, line)
        .colour(StyleColor::BorderShadow, FLAT_BUTTON)
        .colour(StyleColor::FrameBg, fill)
        .colour(StyleColor::FrameBgHovered, fill)
        .colour(StyleColor::FrameBgActive, fill);
    draw()
}

/// Open a [`ReadOnly`] scope when `on`.
pub fn read_only(ui: &Ui, on: bool) -> ReadOnly<'_> {
    if !on {
        return ReadOnly { on: None, _off: None };
    }
    // SAFETY: pushed on the UI thread, popped by the guard in the same frame.
    unsafe { dear_imgui_rs::sys::igPushStyleVar_Float(dear_imgui_rs::sys::ImGuiStyleVar_DisabledAlpha, 1.0) };
    // SAFETY: as above.
    unsafe { dear_imgui_rs::sys::igPushStyleVar_Float(dear_imgui_rs::sys::ImGuiStyleVar_FrameBorderSize, 0.0) };
    push_colour(StyleColor::Text, if current_density() == Density::Form { TEXT } else { FAINT });
    push_colour(StyleColor::FrameBg, FLAT_BUTTON);
    push_colour(StyleColor::FrameBgHovered, FLAT_BUTTON);
    READ_ONLY.with(|d| d.set(d.get() + 1));
    ReadOnly { on: Some((ui, ui.cursor_screen_pos())), _off: Some(ui.begin_disabled_with_cond(true)) }
}
