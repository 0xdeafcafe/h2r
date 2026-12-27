//! The picker at the page's side, for the shell to place: it is a pane of
//! its own while there is one (`ui::screens::colour`).

use dear_imgui_rs::Ui;

use super::picker;

/// The page can have it, once a frame: only then is a pin offered.
pub(crate) fn room(ui: &Ui) {
    picker::room(ui);
}

/// The name of what it is open on, while it is docked.
pub(crate) fn name() -> Option<String> {
    picker::docked()
}

/// Whether it came, or went on to another colour, since the last call.
pub(crate) fn comes() -> bool {
    picker::comes()
}

/// Its parts, `width` across from the cursor.
pub(crate) fn show(ui: &Ui, width: f32) {
    picker::show_docked(ui, width);
}

/// Its pin: it floats beside its field, and so does the next colour.
pub(crate) fn float() {
    picker::float();
}

/// Its cross. The next colour is docked again.
pub(crate) fn close() {
    picker::close();
}
