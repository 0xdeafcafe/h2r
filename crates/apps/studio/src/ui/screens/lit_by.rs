//! What an object's picture is lit by, among the tools of a screen that has
//! one (docs/apps/studio/level-lights.md, "The light of an object's
//! picture"): on or off, and the spot of the open level it is taken from.
//! Every screen's picture is in the same light, and what moves by itself in
//! one goes by the same clock (`app::object_clock`), which stands beside it.

use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::app::pose_background::Backdrop;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const FROM_W: f32 = 112.0;
/// How wide [`light_tools`] are.
pub(super) const LIGHT_TOOLS_W: f32 = size::TOOL + bar::NEXT + FROM_W;
const TIME_W: f32 = 84.0;
pub(super) const BACKDROP_W: f32 = 82.0;

pub(super) fn backdrop(cx: &mut Cx<'_, '_>, id: &str, width: f32) -> Option<Backdrop> {
    let labels = ["Grid", "Plain", "Level"];
    let tips = ["Blue world-unit lines and a soft floor shadow", "An even dark background", "The open level, with the current preview light"];
    let current = cx.app.model_view.backdrop;
    let on = Backdrop::ALL.iter().position(|&b| b == current).unwrap_or(0);
    let mut picked = None;
    Combo::new(id, Tip::new("Backdrop", "Choose what the preview stands against"), labels[on], width)
        .bar()
        .list(cx.ui, || {
            for (i, label) in labels.into_iter().enumerate() {
                if MenuRow::new(&format!("{id}-{i}"), label).does(tips[i]).radio(i == on).show(cx.ui) {
                    picked = Some(Backdrop::ALL[i]);
                }
            }
        });
    if let Some(backdrop) = picked {
        if cx.app.pose.background == current.background() {
            cx.app.pose.background = backdrop.background();
        }
        cx.app.model_view.backdrop = backdrop;
    }
    picked
}

/// How wide [`time_tools`] are, with the gap after them.
pub(super) fn time_tools_w(swing: Option<f64>) -> f32 {
    if swing.is_some() { size::TOOL + bar::NEXT + TIME_W + bar::GAP } else { 0.0 }
}

/// The clock of what moves by itself in a picture, under its ids: whether it
/// runs, and where it is in a `swing`. Nothing for a picture that stands.
pub(super) fn time_tools(cx: &mut Cx<'_, '_>, [run, at]: [&str; 2], swing: Option<f64>, key: Bound) {
    let Some(swing) = swing else { return };
    run_tool(cx, run, key);
    bar::next(cx.ui);
    bar::centred(cx.ui, size::FIELD, || time_field(cx, at, TIME_W, swing));
    bar::gap(cx.ui);
}

/// The button that runs the clock, or stops it.
pub(super) fn run_tool(cx: &mut Cx<'_, '_>, id: &str, key: Bound) {
    let clock = &mut cx.app.object_clock;
    let runs = clock.runs();
    let (icon, name) = if runs { (Icon::Pause, "Stop") } else { (Icon::Play, "Run") };
    if Tool::new(id, icon, name, "What moves by itself in its materials: a glow that swings, a texture that slides").switch(runs).key(key).show(cx.ui) {
        clock.run(!runs);
    }
}

/// Where the clock is in a `swing`, to drag.
pub(super) fn time_field(cx: &mut Cx<'_, '_>, id: &str, width: f32, swing: f64) {
    let clock = &mut cx.app.object_clock;
    let mut at = clock.within(swing) as f32;
    let tip = Tip::new("Time", "How far the slowest of what moves in it is. Drag it to see it come round").note("Every picture of an object shows this time");
    if Number::new(id, tip, width).step(0.02, 2).unit("s").ends([0.0, swing as f32]).show(cx.ui, &mut at) {
        clock.stand_at(f64::from(at));
    }
}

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
