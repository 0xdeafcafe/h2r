//! The question before a playlist save replaces map variants that were not
//! read (`app::playlist_table`).

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::ui::kit::button::{Button, ButtonKind};
use crate::ui::kit::dialog::{Dialog, Foot};

const POPUP: &str = "Replace the map variants?###playlist-table";

/// Draw the dialog while a save waits on it.
pub fn draw(ui: &Ui, app: &mut App) {
    let Some(ask) = &app.playlist_table.ask else {
        return;
    };
    let why = ask.why.clone();
    let mut want = true;
    Dialog::new(POPUP).show(ui, &mut want, |d| {
        d.body(|| d.ask(&why, "Saving replaces that file with the map variants the entries have here."));
        let cancel = Button::from_label("Cancel###playlist-table-cancel", ButtonKind::Ghost).does("Leaves the file as it is");
        let replace = Button::from_label("Replace and save", ButtonKind::Danger).does("Writes these map variants over the ones in the file");
        if let Some(answer) = d.buttons(&[(Foot::Does, replace), (Foot::Leaves, cancel)]) {
            app.playlist_table_answer(answer == Foot::Does);
            return true;
        }
        false
    });
}
