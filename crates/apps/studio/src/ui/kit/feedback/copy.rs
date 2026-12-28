//! A message area: one line of text that never grows past [`MESSAGE_W`] or
//! the room it is in, cut with an ellipsis, the whole text as its tooltip,
//! and a click that copies it and says "Copied". Errors and refusals use it
//! so a long one cannot stretch a dialog.
use dear_imgui_rs::{MouseButton, Ui};

use crate::theme;
use crate::ui::kit::{overlay, tips::Tip, touch};

/// The widest a message runs, points.
pub(crate) const MESSAGE_W: f32 = 440.0;

/// `text` in `colour` on one line. `id` keeps two messages of one window
/// apart. A click copies the whole text.
pub(crate) fn copy_line(ui: &Ui, id: &str, text: &str, colour: [f32; 4]) {
    // A newline in the text is a space in the line; the tooltip keeps it.
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let room = ui.content_region_avail()[0].clamp(1.0, MESSAGE_W);
    let shown = overlay::fit_text(ui, &flat, room);
    let height = ui.text_line_height();
    let origin = ui.cursor_screen_pos();
    let width = ui.calc_text_size(&shown)[0].clamp(1.0, room);
    let tip = Tip::new("Message", "Copies the full message").note(text);
    let on = touch::touch(ui, &format!("##message-{id}"), [width, height], &tip);
    let dl = theme::paint();
    dl.add_text(origin, theme::look_colour(colour), &shown);
    on.ring(ui, &dl, false);
    if on.pressed || (on.clicked && on.focused && !ui.is_mouse_released(MouseButton::Left)) {
        crate::ui::console::copy_text(ui, text);
        crate::ui::toast::push("Copied");
    }
}
