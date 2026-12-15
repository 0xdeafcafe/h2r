//! The Night section: every night dial (`sky_light::night::DIALS`), grouped,
//! each with a way back to its preset once set, and the whole preset at
//! once. The state and the setters are `app::environment::night`'s.
use dear_imgui_rs::Ui;
use sky_light::night::{DIALS, Dial};

use crate::app::App;
use crate::app::environment::{self as env, night};
use crate::theme::{self, ValueBar};
use crate::ui::controls::{self, Mark, ToolItem};

/// The section a dial is under.
fn group(name: &str) -> &'static str {
    let starts = |p: &str| name.starts_with(p);
    if starts("moon.") || starts("ring.") {
        "Moon"
    } else if name == "night.floor" || starts("night.sky.") {
        "Night sky"
    } else if starts("night.fog.") {
        "Night fog"
    } else if starts("night.dusk.") || starts("night.dawn.") {
        "Dusk and dawn"
    } else {
        "Other night values"
    }
}

/// A dial's short name; its `doc` is the tooltip.
fn label(name: &str) -> &str {
    match name {
        "moon.on" => "Moonlight",
        "moon.strength" => "Strength",
        "moon.colour" => "Blue-teal",
        "moon.offset" => "Offset",
        "ring.shine" => "Ring shine",
        "night.floor" => "Least light",
        "night.sky.up.r" => "Above R",
        "night.sky.up.g" => "Above G",
        "night.sky.up.b" => "Above B",
        "night.sky.down.r" => "Bounce R",
        "night.sky.down.g" => "Bounce G",
        "night.sky.down.b" => "Bounce B",
        "night.fog.r" => "Fog R",
        "night.fog.g" => "Fog G",
        "night.fog.b" => "Fog B",
        "night.dusk.day" => "Dusk from",
        "night.dusk.night" => "Dusk full",
        "night.dawn.night" => "Dawn from",
        "night.dawn.day" => "Dawn full",
        other => other,
    }
}

/// The decimals a dial is shown with, by how wide its range is.
fn decimals(d: &Dial) -> usize {
    match d.max - d.min {
        span if span > 20.0 => 0,
        span if span > 1.0 => 2,
        _ => 3,
    }
}

fn unit(name: &str) -> &'static str {
    if name == "moon.offset" || name.starts_with("night.dusk.") || name.starts_with("night.dawn.") { "\u{b0}" } else { "" }
}

/// Where a dial's bar stands, and the words over it when its value is the
/// world's own (`moon.strength` unset, at `own`).
fn standing(d: &Dial, set: Option<f32>, own: f32) -> (f32, Option<&'static str>) {
    match set {
        Some(v) => (v, None),
        None if d.default.is_nan() => (own.clamp(d.min, d.max), Some("World's own")),
        None => (d.default, None),
    }
}

/// Draws the section; with no map it draws nothing (the day says why).
pub(super) fn draw(ui: &Ui, app: &mut App) {
    if env::ensure(app).is_err() {
        return;
    }
    let set = app.pairing.environment.draft.night.clone();
    let own = native_render::day_cycle::night().strength_on(&env::world(app));
    let width = (ui.content_region_avail()[0] - theme::control_h() - theme::SEGMENT_GAP).clamp(120.0, 300.0);

    let mut changed = Vec::new();
    let mut under = "";
    for d in DIALS {
        let head = group(d.name);
        if head != under {
            theme::section(ui, head);
            under = head;
        }
        let held = set.get(d.name).copied();
        let (mut v, words) = standing(d, held, own);
        let id = format!("env-night-{}", d.name);
        if d.name == "moon.on" {
            let mut on = v > 0.5;
            if controls::toggle(ui, label(d.name), &id, &mut on) {
                changed.push((d.name, Some(if on { 1.0 } else { 0.0 })));
            }
        } else {
            let bar = ValueBar { label: label(d.name), lo: d.min, hi: d.max, decimals: decimals(d), unit: unit(d.name) };
            let moved = match words {
                Some(words) => controls::value_bar_shown(ui, &id, &mut v, width, bar, words),
                None => controls::value_bar(ui, &id, &mut v, width, bar),
            };
            if moved {
                changed.push((d.name, Some(v.clamp(d.min, d.max))));
            }
        }
        ui.set_item_tooltip(d.doc);
        if held.is_some() {
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
            let back = ToolItem::new(Mark::Font(theme::icon::UNDO), format!("{id}-reset"), "Back to the preset");
            if controls::icon_tool(ui, &back) {
                changed.push((d.name, None));
            }
        }
    }

    let reset = {
        let _off = theme::off_if(ui, set.is_empty(), "Nothing to reset: no night value is changed");
        controls::action(ui, "Reset night", "env-night-reset")
    };

    let mut said = None;
    for (name, value) in changed {
        said = night::set(app, name, value).err().or(said);
    }
    if reset {
        said = night::reset(app).err();
    }
    if said.is_some() {
        app.pairing.environment.said = said;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dial_has_a_section_and_a_short_name() {
        for d in DIALS {
            assert_ne!(group(d.name), "Other night values", "{}", d.name);
            assert_ne!(label(d.name), d.name, "{}", d.name);
        }
    }

    #[test]
    fn each_section_is_one_run_of_the_table() {
        let mut runs: Vec<&str> = DIALS.iter().map(|d| group(d.name)).collect();
        runs.dedup();
        let count = runs.len();
        runs.sort_unstable();
        runs.dedup();
        assert_eq!(runs.len(), count, "a heading is drawn once");
    }

    #[test]
    fn an_unset_moon_strength_shows_the_worlds_own() {
        let moon = sky_light::night::dial("moon.strength").unwrap();
        assert_eq!(standing(moon, None, 0.25), (0.25, Some("World's own")));
        assert_eq!(standing(moon, Some(0.5), 0.25), (0.5, None));
        let floor = sky_light::night::dial("night.floor").unwrap();
        assert_eq!(standing(floor, None, 0.25), (floor.default, None));
    }
}
