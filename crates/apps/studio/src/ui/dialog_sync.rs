//! Reconcile the app's dialog flags with the popup stack
//! (`shell.dialog`, `app::dialogs`).

use dear_imgui_rs::Ui;

use super::{new_asset_dialog, new_map_dialog, new_tag};
use super::kit::dialog;
use crate::app::App;

/// Closes each dialog popup whose state says closed.
pub(super) fn close_stale(ui: &Ui, app: &App) {
    for (open, popup) in [
        (app.dialogs.new_map.is_some(), new_map_dialog::POPUP),
        (app.dialogs.asset_new.is_some(), new_asset_dialog::POPUP),
        (app.xbox.asks, super::xbox_dialog::POPUP),
        (app.edits.new_tag.is_some(), new_tag::POPUP),
    ] {
        if !open && ui.is_popup_open(popup) {
            dialog::close_popup_unshown(popup);
        }
    }
}
