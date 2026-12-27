//! The question before a playlist save replaces map variants that were not
//! read (`app::playlist_table`).

use dear_imgui_rs::{Key, Ui};

use super::controls;
use crate::app::App;
use crate::theme::{self, ButtonKind};
use crate::ui::kit::tips;

const POPUP: &str = "Replace the map variants?###playlist-table";

/// Draw the dialog while a save waits on it.
pub fn draw(ui: &Ui, app: &mut App) {
    let Some(ask) = &app.playlist_table.ask else {
        return;
    };
    if !ui.is_popup_open(POPUP) {
        ui.open_popup(POPUP);
    }
    let Some(_m) = crate::ui::kit::dialog::auto_dialog(ui, POPUP, None) else {
        return;
    };
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + crate::ui::kit::dialog::dialog_width(ui, 420.0));
    ui.text(&ask.why);
    ui.text_colored(theme::WARN, "Saving replaces that file with the map variants the entries have here.");
    drop(wrap);
    ui.spacing();
    let (cancel, replace) = controls::action_group(ui, |row| {
        let cancel = tips::told(row.ui(), row.ghost("Cancel", "playlist-table-cancel"), "Leaves the file as it is") || ui.is_key_pressed(Key::Escape);
        (cancel, tips::told(row.ui(), row.button("Replace and save", ButtonKind::Danger), "Writes these map variants over the ones in the file"))
    });
    if cancel || replace {
        app.playlist_table_answer(replace && !cancel);
        ui.close_current_popup();
    }
}
