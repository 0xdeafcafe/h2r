//! A dialog the app closes while the window shows it (`shell.dialog`,
//! `app::dialogs`): its flag is off but ImGui still holds the popup open,
//! so the window begins it once more and closes it. Without this a closed
//! dialog's popup would sit open and block the window.

use dear_imgui_rs::Ui;

use super::{imports_dialog, light_dialog, new_map_dialog, new_tag};
use crate::app::App;

/// Closes each dialog popup whose state says closed.
pub(super) fn close_stale(ui: &Ui, app: &App) {
    for (open, popup) in [
        (app.dialogs.new_map.is_some(), new_map_dialog::POPUP),
        (app.light_bake.dialog.open, light_dialog::POPUP),
        (app.imports.open, imports_dialog::POPUP),
        (app.edits.new_tag.is_some(), new_tag::POPUP),
    ] {
        if !open && ui.is_popup_open(popup) {
            if let Some(_stale) = ui.begin_modal_popup_config(popup).begin() {
                ui.close_current_popup();
            }
        }
    }
}
