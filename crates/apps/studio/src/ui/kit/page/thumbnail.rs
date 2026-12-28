//! A thumbnail row with a chip and an action of its own.

use dear_imgui_rs::Ui;

use super::State;
use crate::theme;
use crate::ui::kit::tile::{RowThumb, ThumbRow, thumb_row};
use crate::ui::kit::tokens as t;

pub(super) fn draw(ui: &Ui, state: State, picked: &mut bool) {
    let _off = crate::ui::kit::touch::disabled::off(ui, state.off());
    let live = state == State::Live;
    let hit = thumb_row(ui, "kit-thumbnail", ThumbRow {
        thumb: Some(RowThumb::Glyph(theme::icon::BOX, t::LINK)),
        title: "Battle rifle",
        meta: if state == State::Changed { "Updated" } else { "Weapon" },
        chips: &["Tag"],
        trailing: Some((theme::icon::CLOSE, "Clears the selection")),
        selected: if live { *picked } else { state.on() },
    });
    if live && (hit.row || hit.trailing) {
        *picked = hit.row;
    }
}
