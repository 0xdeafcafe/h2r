//! A live picker using the dialog frame, with its launcher in each state.

use dear_imgui_rs::Ui;

use crate::ui::kit::button::Button;
use crate::ui::kit::dialog;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;

const ID: &str = "Pick a marker###kit-dialog-frame";

pub(super) fn draw(ui: &Ui, picked: &mut Option<&'static str>) {
    let mut shown = ui.is_popup_open(ID);
    super::states(ui, "kit-dialog-states", |row| {
        row("Dialog frame", &mut |state| {
            shown |= Button::new("kit-try-dialog", "Pick a marker", "Opens a scrollable list of markers")
                .off(state.off()).show(ui);
        });
    });

    if let Some(marker) = *picked {
        ui.text(marker);
    }

    let extent = [2.0 * size::LABEL_W, size::DIALOG_TITLE + 6.0 * size::row()];
    dialog::dialog(ui, ID, &mut shown, extent, extent, || {
        if Button::new("kit-close-dialog", "Close", "Leaves the marker as it is")
            .key(Bound::Own("Escape")).dialog(ui).show(ui)
        {
            return true;
        }
        for name in ["Camera", "Driver", "Gunner", "Headlights", "Left wheel", "Right wheel", "Tail lights"] {
            let hit = Row::new(name, name)
                .list().selected(*picked == Some(name), true)
                .does("Picks this sample marker").show(ui);
            if hit.clicked || hit.opened {
                *picked = Some(name);
                return true;
            }
        }
        false
    });
}
