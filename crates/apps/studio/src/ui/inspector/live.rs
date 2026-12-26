//! **In the game**: the selected object's state in the paired game, over
//! its placement's Properties or its tag (`play/live_object.rs`). Read
//! only: a placement's object is moved, removed and remade by editing the
//! placement.
use dear_imgui_rs::Ui;

use super::fact_rows;
use crate::app::App;
use crate::play::live_object;
use crate::theme;
use crate::ui::controls;

/// Draw the section when the selection has an object in the game. True
/// when that object is all there is to show: a loose one whose tag the
/// open map does not have.
pub(super) fn section(ui: &Ui, app: &App) -> bool {
    let Some(object) = live_object::selected(app) else {
        return false;
    };
    if theme::fold(ui, "In the game", true) {
        fact_rows(ui, &object.rows());
        if object.stale {
            controls::note(ui, "The game has stopped sending: this is the last that came", Some(theme::WARN));
        }
    }
    let alone = app.selection().is_none() && object.tag.is_none();
    if alone {
        controls::note(ui, "The open map has no tag for this object", None);
    }
    alone
}
