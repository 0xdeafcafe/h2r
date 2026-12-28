//! What an object's picture is lit by, among the tools of a screen that has
//! one (docs/apps/studio/level-lights.md, "The light of an object's
//! picture"): on or off, which light it stands in and its brightness.
//! Every screen's picture is in the same light, and what moves by itself in
//! one goes by the same clock (`app::object_clock`), which stands beside it.

use dear_imgui_rs::Ui;

use crate::app::object_light::{BRIGHTNESS, Brightness};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::field::{Combo, Number, with_button};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Len, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::app::pose_background::Backdrop;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

const FROM_W: f32 = size::DIALOG_LABEL;
/// How wide the light tools are with Brightness in the list.
pub(super) const LIGHT_TOOLS_W: f32 = size::TOOL + space::ICON + FROM_W;
const BRIGHTNESS_W: f32 = size::LABEL_W;
pub(super) const LIGHT_TOOLS_WIDE: f32 = LIGHT_TOOLS_W + space::ICON + BRIGHTNESS_W;
const TIME_W: f32 = size::OBJECT_CLOCK;
const CLOCK_TOOLS: f32 = size::TOOL + space::ICON + TIME_W;
pub(super) const BACKDROP_W: f32 = size::OBJECT_BACKDROP;

pub(super) fn backdrop(cx: &mut Cx<'_, '_>, id: &str, width: f32) -> Option<Backdrop> {
    let current = cx.app.model_view.backdrop;
    let picked = pick_backdrop(cx.ui, id, width, current, true);
    if let Some(backdrop) = picked {
        if cx.app.pose.background == current.background() {
            cx.app.pose.background = backdrop.background();
        }
        cx.app.model_view.backdrop = backdrop;
    }
    picked
}

pub(super) fn pick_backdrop(ui: &Ui, id: &str, width: f32, current: Backdrop, with_level: bool) -> Option<Backdrop> {
    let labels = ["Grid", "Plain", "Level"];
    let tips = ["Blue world-unit lines and a soft floor shadow", "An even dark background", "The open level, with the current preview light"];
    let on = Backdrop::ALL.iter().position(|&b| b == current).unwrap_or(0);
    let mut picked = None;
    Combo::new(id, Tip::new("Backdrop", "Choose what the preview stands against"), labels[on], width)
        .list(ui, || {
            for (i, label) in labels.into_iter().enumerate() {
                let off = (!with_level && Backdrop::ALL[i] == Backdrop::Level).then_some("The level backdrop needs a disc material");
                if MenuRow::new(&format!("{id}-{i}"), label).does(tips[i]).radio(i == on).off(off).show(ui) {
                    picked = Some(Backdrop::ALL[i]);
                }
            }
        });
    picked
}

/// How wide [`time_tools`] are, with the gap after them.
pub(super) fn time_tools_w(swing: Option<f64>) -> f32 {
    if swing.is_some() { CLOCK_TOOLS + bar::strip_rule_width() + 2.0 * space::ICON } else { 0.0 }
}

/// The clock of what moves by itself in a picture, under its ids: whether it
/// runs, and where it is in a `swing`. Nothing for a picture that stands.
pub(super) fn time_tools(cx: &mut Cx<'_, '_>, [run, at]: [&str; 2], swing: Option<f64>, key: Bound) {
    let Some(swing) = swing else { return };
    let ui = cx.ui;
    let cells = [Len::Is(size::TOOL), Len::Is(TIME_W)];
    ui.group(|| layout::across(ui, [CLOCK_TOOLS, size::TOOL], &cells, space::ICON, |n, slot| {
        if n == 0 {
            run_tool(cx, run, key);
        } else {
            slot.stick(Stick::Centre, [slot.width(), size::field()]).draw(ui, |field| {
                time_field(cx, at, field.width(), swing);
            });
        }
    }));
    bar::gap(cx.ui);
}

/// The button that runs the clock, or stops it.
pub(super) fn run_tool(cx: &mut Cx<'_, '_>, id: &str, key: Bound) {
    let clock = &mut cx.app.object_clock;
    let runs = clock.runs();
    if run_button(cx.ui, id, runs, key) {
        clock.run(!runs);
    }
}

pub(super) fn run_button(ui: &Ui, id: &str, runs: bool, key: Bound) -> bool {
    let (icon, name) = if runs { (Icon::Pause, "Stop") } else { (Icon::Play, "Run") };
    Tool::new(id, icon, name, "Run or stop what moves in the material").switch(runs).key(key).show(ui)
}

/// Where the clock is in a `swing`, to drag.
pub(super) fn time_field(cx: &mut Cx<'_, '_>, id: &str, width: f32, swing: f64) {
    let clock = &mut cx.app.object_clock;
    let mut at = clock.within(swing) as f32;
    let tip = Tip::new("Time", "Drag or type a point in the material loop").note("Every picture of an object shows this time");
    if Number::new(id, tip, width).step(0.02, 2).unit("s").ends([0.0, swing as f32]).show(cx.ui, &mut at) {
        clock.stand_at(f64::from(at));
    }
}

/// The light button and selector. The number sits in the selector's menu
/// when the bar only has room for the compact group.
pub(super) fn light_tools(cx: &mut Cx<'_, '_>, [on, from]: [&str; 2], keys: [Bound; 2], inline: bool) {
    let ui = cx.ui;
    let cells = [Len::Is(size::TOOL), Len::Is(FROM_W), Len::Is(BRIGHTNESS_W)];
    let (width, count) = if inline { (LIGHT_TOOLS_WIDE, 3) } else { (LIGHT_TOOLS_W, 2) };
    ui.group(|| layout::across(ui, [width, size::TOOL], &cells[..count], space::ICON, |n, slot| match n {
        0 => {
            if Tool::new(on, Icon::Light, "Light", "Switch between lighting and plain colours").switch(cx.app.lit()).key(keys[0]).show(ui) {
                cx.actions.push(cx.app.other_light());
            }
        }
        1 => light_list(cx, from, slot.width(), keys[1], true, !inline),
        _ => {
            slot.stick(Stick::Centre, [slot.width(), size::field()]).draw(ui, |field| {
                brightness(cx, &format!("{from}-brightness"), field.width());
            });
        }
    }));
}

/// The selector in a settings row, beside a Brightness row of its own.
pub(super) fn lit_from(cx: &mut Cx<'_, '_>, id: &str, width: f32, key: Bound, bar: bool) {
    light_list(cx, id, width, key, bar, false);
}

fn light_list(cx: &mut Cx<'_, '_>, id: &str, width: f32, key: Bound, bar: bool, footer: bool) {
    let ui = cx.ui;
    let lights = cx.app.object_light_choices();
    let mut names: Vec<&str> = lights.iter().map(|l| l.name.as_str()).collect();
    names.push("Backdrop default");
    let now = cx.app.object_light().name;
    let on = if cx.app.preview_light.picked.is_none() {
        names.len() - 1
    } else {
        names.iter().position(|n| *n == now).unwrap_or(names.len())
    };
    let note = cx.app.object_lights_wait().unwrap_or_default().to_owned();
    let tip = Tip::new("Lit from", "Choose the light that falls on the object").note(&note).key(key);
    let list = Combo::new(id, tip, &now, width);
    let list = if bar { list.bar() } else { list };
    let picked = if footer {
        list.choose_with_footer(ui, &names, on, |width| {
            menu::group(ui, "Brightness");
            brightness(cx, &format!("{id}-brightness"), width);
        })
    } else {
        list.choose(ui, &names, on)
    };
    if let Some(n) = picked {
        let _ = cx.app.pick_object_light(lights.get(n).map(|light| light.name.as_str()));
    }
}

pub(super) fn brightness(cx: &mut Cx<'_, '_>, id: &str, width: f32) {
    let mode = cx.app.preview_light.brightness;
    let mut value = mode.resolve(cx.app.preview_auto_brightness);
    let off = (!cx.app.lit()).then_some("The light is off");
    let tip = Tip::new("Brightness", "Drag or type to set the brightness by hand");
    let auto_id = format!("{id}-auto");
    let auto = Button::new(&auto_id, "Auto", "Set brightness from the object's materials")
        .beside_field().off(off).tone(if mode == Brightness::Auto { Tone::Primary } else { Tone::Plain });
    let (changed, reset) = with_button(cx.ui, width, auto, |width| {
        Number::new(id, tip, width).step(1.0, 0).unit("%").ends(BRIGHTNESS).off(off).show(cx.ui, &mut value)
    });
    if off.is_none() {
        if reset {
            cx.app.preview_light.brightness = Brightness::Auto;
        } else if changed {
            cx.app.preview_light.brightness = Brightness::Manual(value.round());
        }
    }
}
