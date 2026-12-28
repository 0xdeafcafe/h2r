//! Child panes, their own scroll regions and the face inside a pane.

use dear_imgui_rs::{ChildFlags, StyleStackToken, StyleVar, Ui, WindowFlags, sys};

use crate::theme::{self, Around, Surface, SurfaceGuard};
use crate::ui::kit::tokens::density::space;

/// The scrolling body under a pane's pinned header, filter or commands.
pub(crate) fn body(ui: &Ui, id: &str, draw: impl FnOnce()) {
    body_with(ui, id, ChildFlags::NONE, draw);
}

/// A scrolling body with additional child flags.
pub(crate) fn body_with(ui: &Ui, id: &str, flags: ChildFlags, draw: impl FnOnce()) {
    let height = panel_height(ui);
    inset_with(ui, id, [0.0, height], WindowFlags::empty(), flags, draw);
}

/// A child at a screen position, such as a column of a split sheet.
pub(crate) fn placed(
    ui: &Ui,
    id: &str,
    at: [f32; 2],
    size: [f32; 2],
    flags: WindowFlags,
    child_flags: ChildFlags,
    draw: impl FnOnce(),
) {
    ui.set_cursor_screen_pos(at);
    child(ui, id, size, flags, child_flags, draw);
}

/// A pane beside others, with an inset and at least four lines of height.
pub(crate) fn beside(ui: &Ui, id: &str, width: f32, flags: WindowFlags, draw: impl FnOnce()) {
    let height = panel_height(ui);
    inset_with(ui, id, [width, height], flags, ChildFlags::NONE, draw);
}

fn panel_height(ui: &Ui) -> f32 {
    let four_lines = ui.text_line_height_with_spacing() * 4.0;
    ui.content_region_avail()[1].max(four_lines + 2.0 * space().window_padding[1])
}

/// A region that scrolls independently, keeping the caller's padding and
/// background. A zero width or height takes the available room.
pub(crate) fn scroll(
    ui: &Ui,
    id: &str,
    size: [f32; 2],
    flags: WindowFlags,
    child_flags: ChildFlags,
    _why: &str,
    draw: impl FnOnce(),
) {
    child(ui, id, size, flags, child_flags, draw);
}

/// A child filling its available room with additional child flags.
pub(crate) fn flagged(ui: &Ui, id: &str, flags: ChildFlags, draw: impl FnOnce()) {
    child(ui, id, [0.0; 2], WindowFlags::empty(), flags, draw);
}

/// Source text below its pinned tools, with horizontal scrolling.
pub(crate) fn code(ui: &Ui, id: &str, size: [f32; 2], draw: impl FnOnce()) {
    child(
        ui,
        id,
        size,
        WindowFlags::HORIZONTAL_SCROLLBAR,
        ChildFlags::NONE,
        draw,
    );
}

/// An independently scrolling child of the given size.
pub(crate) fn fixed(ui: &Ui, id: &str, size: [f32; 2], draw: impl FnOnce()) {
    child(ui, id, size, WindowFlags::empty(), ChildFlags::NONE, draw);
}

/// A column whose content starts inside one inset.
pub(crate) fn inset(ui: &Ui, id: &str, size: [f32; 2], draw: impl FnOnce()) {
    inset_with(ui, id, size, WindowFlags::empty(), ChildFlags::NONE, draw);
}

fn inset_with(
    ui: &Ui,
    id: &str,
    size: [f32; 2],
    flags: WindowFlags,
    child_flags: ChildFlags,
    draw: impl FnOnce(),
) {
    let _padding = Around::default().pair(sys::ImGuiStyleVar_WindowPadding, space().window_padding);
    child(
        ui,
        id,
        size,
        flags,
        child_flags | ChildFlags::ALWAYS_USE_WINDOW_PADDING,
        || {
            let _face = face(ui);
            draw();
        },
    );
}

/// A list that scrolls after `cap_rows` or half the viewport's height,
/// whichever gives the smaller viewport.
pub(crate) fn bounded(
    ui: &Ui,
    id: &str,
    width: f32,
    row_height: f32,
    rows: usize,
    cap_rows: usize,
    draw: impl FnOnce(),
) {
    let ceiling = ui.main_viewport().work_size()[1] * 0.5;
    let height = (row_height * rows.min(cap_rows).max(1) as f32).min(ceiling.max(row_height));
    fixed(ui, id, [width, height], || {
        let _face = face(ui);
        draw();
    });
}

/// A list showing whole rows above `reserve` points of pinned content.
pub(crate) fn list_above(ui: &Ui, id: &str, reserve: f32, row_h: f32, draw: impl FnOnce()) {
    let pitch = row_h.max(1.0);
    let rows = ((ui.content_region_avail()[1] - reserve) / pitch)
        .floor()
        .max(4.0);
    fixed(ui, id, [0.0, rows * pitch], draw);
}

fn child(
    ui: &Ui,
    id: &str,
    size: [f32; 2],
    flags: WindowFlags,
    child_flags: ChildFlags,
    draw: impl FnOnce(),
) {
    ui.child_window(id)
        .size(size)
        .flags(flags)
        .child_flags(child_flags)
        .build(ui, || {
            super::super::row::tree::scope(ui, draw);
            super::super::touch::settle_cursor(ui);
        });
}

/// Room kept free at the right of what is drawn, so fields stop short of
/// the scrollbar. Drop it in the window it was made in.
#[must_use]
pub(crate) struct RightRoom {
    window: *mut sys::ImGuiWindow,
    room: f32,
}

impl RightRoom {
    pub(crate) fn new(_ui: &Ui, room: f32) -> Self {
        // SAFETY: a `Ui` is only given out inside a frame, where there is a
        // current window, and that window lives until the frame ends.
        let window = unsafe { sys::igGetCurrentWindow() };
        let it = Self { window, room };
        it.move_edge(-room);
        it
    }

    fn move_edge(&self, by: f32) {
        // SAFETY: as in `new`; both rectangles are made afresh by the next
        // Begin of this window.
        unsafe {
            (*self.window).ContentRegionRect.Max.x += by;
            (*self.window).WorkRect.Max.x += by;
        }
    }
}

impl Drop for RightRoom {
    fn drop(&mut self) {
        self.move_edge(self.room);
    }
}

#[must_use]
pub(crate) struct Face<'ui> {
    _tips: StyleStackToken<'ui>,
    _surface: SurfaceGuard,
}

/// Paint the flat face of the current pane, inside its outer clip and
/// clear of its own scrollbars.
pub(crate) fn face(ui: &Ui) -> Face<'_> {
    let [x, y] = ui.window_pos();
    let dl = theme::paint();
    // SAFETY: the window and its draw list live through this Begin/End,
    // and the temporary clip is popped before returning.
    unsafe {
        let window = sys::igGetCurrentWindow();
        let clip = (*window).OuterRectClipped;
        let end = (*window).InnerRect.Max;
        let raw = (*window).DrawList;
        sys::ImDrawList_PushClipRect(raw, clip.Min, clip.Max, false);
        dl.add_rect([x, y], [end.x, end.y], theme::look_colour(theme::PANE))
            .filled(true)
            .build();
        sys::ImDrawList_PopClipRect(raw);
    }
    Face {
        _tips: ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R)),
        _surface: theme::surface(ui, Surface::Sidebar),
    }
}

/// Release the panel's keyboard capture so page shortcuts can run.
pub(crate) fn release_focus() {
    crate::ui::kit::focus::leave_text();
    // SAFETY: on the UI thread, in a frame. The named overload accepts a
    // null name to clear window focus.
    unsafe {
        sys::igSetWindowFocus_Str(std::ptr::null());
    }
}
