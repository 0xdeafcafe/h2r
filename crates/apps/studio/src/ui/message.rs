//! A message area: one line of text that never grows past [`MAX_WIDTH`] or
//! the room it is in, cut with an ellipsis, the whole text as its tooltip,
//! and a click that copies it and says "Copied". Errors and refusals use it
//! so a long one cannot stretch a dialog.
use dear_imgui_rs::{MouseCursor, Ui};

use crate::theme;

/// The widest a message runs, points.
pub const MAX_WIDTH: f32 = 440.0;

/// The tooltip's wrap width for a long message.
const TIP_WIDTH: f32 = 420.0;

/// `text` in `colour` on one line. `id` keeps two messages of one window
/// apart. A click copies the whole text.
pub fn line(ui: &Ui, id: &str, text: &str, colour: [f32; 4]) {
    // A newline in the text is a space in the line; the tooltip keeps it.
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let room = ui.content_region_avail()[0].clamp(1.0, MAX_WIDTH);
    let shown = crate::ui::controls::fit_text(ui, &flat, room);
    let height = ui.text_line_height();
    let origin = ui.cursor_screen_pos();
    let width = ui.calc_text_size(&shown)[0].clamp(1.0, room);
    ui.invisible_button(format!("##message-{id}"), [width, height]);
    let hovered = ui.is_item_hovered();
    theme::paint().add_text(origin, colour, &shown);
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
        ui.tooltip(|| {
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + TIP_WIDTH);
            ui.text(text);
        });
    }
    if ui.is_item_clicked() {
        crate::ui::console::copy_text(ui, text);
        crate::ui::toast::push("Copied");
    }
}
