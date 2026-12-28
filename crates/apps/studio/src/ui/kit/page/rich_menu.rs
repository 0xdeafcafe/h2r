//! A detailed menu with a live switch and samples of its row states.

use std::cell::Cell;

use dear_imgui_rs::Ui;

use crate::{theme::{self, icon}, ui::kit::touch::Pose};
use crate::ui::kit::menu::{self, rich};
use crate::ui::kit::tokens::rich_menu::MENU_MIN_ROW_W;
use crate::ui::kit::touch::{busy, passed_by};

thread_local! {
    static GUIDES: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn draw(ui: &Ui) {
    super::heading(ui, "Detailed menu");
    let guides = GUIDES.get();
    if rich::rich_menu(ui, "View options", "kit-rich-options", "Lists ways to see the picture", || {
        vec![
            rich::MenuRow::group("View options"),
            rich::MenuItem::new(true, "kit-rich-guides", icon::MAP, "Guides", "Shows guides over the picture").switch(guides).row(),
            rich::MenuItem::new(false, "kit-rich-orbit", icon::FOCUS, "Orbit", "Orbits around the current object")
                .off(Some("Pick an object first"))
                .row(),
        ]
    }) == Some(true) {
        GUIDES.set(!guides);
    }

    let _skip = passed_by(ui);
    menu::popup_face(ui, || {
        for (pose, name, on, waiting) in [
            (Pose::Hovered, "Under the pointer", false, None),
            (Pose::Pressed, "Held", false, None),
            (Pose::Focused, "With keyboard focus", false, None),
            (Pose::Rest, "Selected", true, None),
            (Pose::Rest, "Busy", false, Some("Reading the level")),
        ] {
            let _pose = crate::ui::kit::touch::pose(Some(pose));
            let _busy = busy(ui, waiting);
            let item = rich::MenuItem::new((), format!("kit-rich-{name}"), icon::MAP, name, "Shows guides over the picture")
                .current(on)
                .shortcut("Cmd+G");
            rich::rich_row(ui, &item, MENU_MIN_ROW_W);
        }
    });
}
