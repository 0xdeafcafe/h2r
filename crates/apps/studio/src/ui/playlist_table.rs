//! The question before a playlist save replaces map variants that were not
//! read (`app::playlist_table`).

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::theme;
use crate::ui::kit::button::{Button, ButtonKind};
use crate::ui::kit::menu::{Foot, dialog_foot_buttons};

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
    crate::ui::kit::words::body(ui, &ask.why);
    crate::ui::kit::words::warning(ui, "Saving replaces that file with the map variants the entries have here.");
    drop(wrap);
    ui.spacing();
    let cancel = Button::from_label("Cancel###playlist-table-cancel", ButtonKind::Ghost)
        .does("Leaves the file as it is");
    let replace = Button::from_label("Replace and save", ButtonKind::Danger)
        .does("Writes these map variants over the ones in the file");
    if let Some(answer) = dialog_foot_buttons(ui, &[(Foot::Leaves, cancel), (Foot::Does, replace)], None, Some(Foot::Leaves)) {
        app.playlist_table_answer(answer == Foot::Does);
        ui.close_current_popup();
    }
}
