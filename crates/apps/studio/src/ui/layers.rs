//! Native shading controls for the shared World Show menu.
use scenario_edit::native_view::Lighting;
use crate::app::Action;
use crate::ui::{kit::menu, shell::Cx};

pub(super) fn shading(cx: &mut Cx<'_, '_>) {
    const DOES: [&str; 5] = [
        "Draws the level as the game does",
        "Draws each surface in its plain colour",
        "Draws the baked light alone",
        "Colours the level by the resolution of its baked light",
        "Draws the shape that players and shots hit",
    ];
    let ui = cx.ui;
    menu::sub(ui, "show-shading", "Shading", "Shows the level's light, flat colours or collision", None, || {
        let modes = Lighting::ALL;
        let words = modes.map(Lighting::name);
        let at = modes.iter().position(|mode| *mode == cx.app.lighting).unwrap_or(0);
        if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &words, &DOES, "viewport-shading", at) {
            cx.actions.push(Action::SetLighting(modes[i]));
        }
    });
}
