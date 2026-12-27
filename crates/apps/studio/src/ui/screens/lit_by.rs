//! What an object's picture is lit by, among the tools of a screen that has
//! one (docs/apps/studio/level-lights.md, "The light of an object's
//! picture"): on or off, and the spot of the open level it is taken from.
//! Every screen's picture is in the same light.

use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const FROM_W: f32 = 112.0;
/// How wide [`light_tools`] are.
pub(super) const LIGHT_TOOLS_W: f32 = size::TOOL + bar::NEXT + FROM_W;

/// The light button and the list beside it, under their ids. `keys` turn it
/// on and off, and step through the list.
pub(super) fn light_tools(cx: &mut Cx<'_, '_>, [on, from]: [&str; 2], keys: [Bound; 2]) {
    let ui = cx.ui;
    if Tool::new(on, Icon::Light, "Light", "The light picked beside it, or its plain colours").switch(cx.app.lit()).key(keys[0]).show(ui) {
        cx.actions.push(cx.app.other_light());
    }
    bar::next(ui);
    lit_from(cx, from, FROM_W, keys[1], true);
}

/// The list alone, `width` wide, among the tools of a `bar` or by itself.
pub(super) fn lit_from(cx: &mut Cx<'_, '_>, id: &str, width: f32, key: Bound, bar: bool) {
    let ui = cx.ui;
    let lights = cx.app.object_light_choices();
    let names: Vec<&str> = lights.iter().map(|l| l.name.as_str()).collect();
    let now = cx.app.object_light().name;
    let on = names.iter().position(|n| *n == now).unwrap_or(names.len());
    let note = cx.app.object_lights_wait().map(|why| format!("Daylight alone: {why}")).unwrap_or_default();
    let tip = Tip::new("Lit from", "The floor whose light it stands in: a spot of the open level, as the game would light it there").note(&note).key(key);
    let mut list = Combo::new(id, tip, &now, width);
    if bar {
        list = list.bar();
    }
    if let Some(n) = list.choose(ui, &names, on) {
        // It is one of the list.
        let _ = cx.app.pick_object_light(Some(names[n]));
    }
}
