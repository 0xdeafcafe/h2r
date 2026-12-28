//! The browser has the current disc only.
use crate::ui::kit::{bar, button::Button};
use crate::ui::shell::Cx;

pub(crate) fn entry(cx: &mut Cx<'_, '_>) {
    Button::new(
        "hud-sandbox",
        "Halo / Halo 2 / Halo 3",
        "Design, Weapons and Compare",
    )
    .off(Some(
        "Open desktop Studio with the imported games to edit other HUDs",
    ))
    .show(cx.ui);
    bar::next(cx.ui);
}
