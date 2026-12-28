//! What a page says while it reads and when something failed, by the names of
//! the native build's (`ui/states.rs`), whose buttons run the native app.

use dear_imgui_rs::Ui;

use crate::app::panel_state::Fix;
use crate::ui::kit::feedback::{self, Level};

/// Nothing to show here, and why.
pub(super) fn empty(ui: &Ui, what: &str) {
    crate::ui::kit::words::wrapped(ui, what);
}

pub(super) fn loading_step(ui: &Ui, step: &str) {
    crate::ui::kit::words::muted(ui, step);
}

/// `what` failed, for the reason `raw`.
pub(super) fn failed(ui: &Ui, what: &str, raw: impl AsRef<str>) {
    feedback::message(ui, Level::Error, &format!("{what}: {}", raw.as_ref()), ui.content_region_avail()[0]);
}

thread_local! {
    static PRESSED: std::cell::Cell<Option<Fix>> = const { std::cell::Cell::new(None) };
}

/// Ask for `fix` once the frame is built.
pub(crate) fn press_fix(fix: Fix) {
    PRESSED.set(Some(fix));
}

/// What [`press_fix`] asked for in this frame.
pub(crate) fn pressed_fix() -> Option<Fix> {
    PRESSED.take()
}
