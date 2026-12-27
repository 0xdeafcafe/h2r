//! What the renderer adds to any sky, the level's own or not: the air, the
//! night, and how the eye gets used to the light.

use native_render::day_cycle;
use sky_light::exposure::{RATE_MAX, RATE_MIN, STOPS_MAX, TARGET_MAX, TARGET_MIN};
use sky_light::night::{DIALS, Dial};

use crate::app::environment::{self as env, ExposureDoc, night};
use crate::play::look::{self, Group, SavePlan};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::screens::world::{gauges, land, swatch};
use crate::ui::shell::Cx;

/// The air as it is kept for the level. `set` is what of it was set then: a
/// change after it asks again.
#[derive(Default)]
enum Keep {
    #[default]
    No,
    Asked {
        plan: SavePlan,
        set: serde_json::Value,
    },
    Kept {
        set: serde_json::Value,
    },
}

#[derive(Default)]
pub(super) struct Air {
    keep: Keep,
}

impl Air {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Result<(), String> {
        let ui = cx.ui;
        let all = cx.app.light_dials();
        if !gauges::rows(cx, &all, Group::Atmosphere) {
            land::say(ui, Level::Info, "The air of this level is not read yet");
            return Ok(());
        }
        if !all.iter().any(|d| d.group == Group::Atmosphere && d.set) {
            self.keep = Keep::No;
            return Ok(());
        }
        let now = cx.app.air_set();
        if matches!(&self.keep, Keep::Asked { set, .. } | Keep::Kept { set } if *set != now) {
            self.keep = Keep::No;
        }
        match &self.keep {
            Keep::No => self.ask(cx, now),
            Keep::Asked { plan, .. } => {
                for line in asks(plan) {
                    land::say(ui, Level::Info, &line);
                }
                let (mut write, mut leave) = (false, false);
                land::acts(ui, |w| {
                    let half = land::half(w);
                    write = Button::new("sky-air-write", "Keep it", "Writes it down for this level").tone(Tone::Primary).width(half).show(ui);
                    ui.same_line_with_spacing(0.0, space::WORD);
                    leave = Button::new("sky-air-leave", "Not now", "Writes nothing. The air stays as it is until the level is closed").width(half).show(ui);
                });
                if write {
                    look::write(plan)?;
                    self.keep = Keep::Kept { set: now };
                } else if leave {
                    self.keep = Keep::No;
                }
                Ok(())
            }
            Keep::Kept { .. } => {
                land::say(ui, Level::Done, "Kept. The level has this air the next time it is loaded");
                Ok(())
            }
        }
    }

    fn ask(&mut self, cx: &mut Cx<'_, '_>, set: serde_json::Value) -> Result<(), String> {
        let ui = cx.ui;
        let off = look::save_off(&cx.app.pairing.engine);
        let does = "Says what it writes first. What is set here is gone with the level until it is kept";
        let mut keep = false;
        land::acts(ui, |w| keep = Button::new("sky-air-keep", "Keep for this level", does).width(w).off(off.as_deref()).show(ui));
        if keep {
            self.keep = Keep::Asked { plan: cx.app.air_plan()?, set };
        }
        Ok(())
    }
}

/// What a plan writes, in lines to read before it does.
fn asks(plan: &SavePlan) -> Vec<String> {
    let file = plan.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut lines = vec![if plan.changes.is_empty() { format!("{file} has these numbers already") } else { format!("In {file}: {}", plan.changes.join(", ")) }];
    if plan.new_item {
        lines.push(format!("{} gets an air of its own. The other levels keep theirs", plan.map));
    }
    lines
}

/// What the row of a night's number says: its name, what it does and its
/// unit. A colour's three are told by their stem.
fn night_words(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let degrees = "\u{b0}";
    Some(match name {
        "moon.on" => ("Moonlight", "The moon lights the night", ""),
        "moon.strength" => ("Moon's strength", "How strong its light is, of full daylight", ""),
        "moon.colour" => ("Moon's blue", "How blue its light is: 0 is white, 1 as blue as a night in a film", ""),
        "moon.offset" => ("Moon stands", "How far from the place across from the sun", degrees),
        "ring.shine" => ("Ring's light", "How much light the ring in the sky gives back at night", "\u{d7}"),
        "night.floor" => ("At the least", "The share of the day's sky that the darkest night keeps", ""),
        "night.sky.up" => ("From above", "The light of the open sky at night", ""),
        "night.sky.down" => ("From below", "The light the ground gives back at night", ""),
        "night.fog" => ("Fog", "The colour the fog has at night", ""),
        "night.dusk.day" => ("Dusk begins", "How high the sun is when the night begins to come", degrees),
        "night.dusk.night" => ("Night at", "How high the sun is when it is all night", degrees),
        "night.dawn.night" => ("Dawn begins", "How high the sun is when the night begins to go", degrees),
        "night.dawn.day" => ("Day at", "How high the sun is when it is all day", degrees),
        _ => return None,
    })
}

const PRESET: &str = "as every night is";

pub(super) fn the_night(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    let ui = cx.ui;
    let set = cx.app.pairing.environment.draft.night.clone();
    let own = day_cycle::night().strength_on(&env::world(cx.app));
    let mut asked: Vec<(&'static str, Option<f32>)> = Vec::new();
    for d in DIALS {
        let held = set.get(d.name).copied();
        match gauges::channel(d.name) {
            Some((stem, 0)) => night_colour(cx, stem, &set, &mut asked),
            Some(_) => {}
            None => night_number(cx, d, held, own, &mut asked),
        }
    }
    let mut back = false;
    let off = set.is_empty().then_some("Nothing of the night was changed");
    land::acts(ui, |w| back = Button::new("sky-night-back", "Put the night back", "All of it, as every night is").width(w).off(off).show(ui));
    if back {
        return night::reset(cx.app).map(drop);
    }
    asked.into_iter().try_for_each(|(name, value)| night::set(cx.app, name, value).map(drop))
}

/// `n` from the least to the most that `d` can be.
fn between<'a>(n: Number<'a>, d: &Dial) -> Number<'a> {
    n.step(0.0, gauges::places(d.min, d.max)).ends([d.min, d.max])
}

fn night_number(cx: &Cx<'_, '_>, d: &'static Dial, held: Option<f32>, own: f32, asked: &mut Vec<(&'static str, Option<f32>)>) {
    let ui = cx.ui;
    let Some((name, does, unit)) = night_words(d.name) else { return };
    let (id, tip) = (format!("sky-{}", d.name), Tip::new(name, does));
    if d.name == "moon.on" {
        let mut on = held.unwrap_or(d.default) > 0.5;
        if land::tick(ui, &id, name, "Is on", does, &mut on) {
            // Lit is what every night is: that is no change to keep.
            asked.push((d.name, (!on).then_some(0.0)));
        }
        return;
    }
    if d.default.is_nan() {
        let mut value = held;
        if land::optional(ui, &id, tip, "The world's own", own.clamp(d.min, d.max), &mut value, |n| between(n, d).unit(unit)) {
            asked.push((d.name, value));
        }
        return;
    }
    let mut value = held.unwrap_or(d.default);
    if land::number(ui, &id, tip, d.default, &mut value, |n| between(n, d).unit(unit)) {
        asked.push((d.name, (value != d.default).then_some(value)));
    }
}

fn night_colour(cx: &Cx<'_, '_>, stem: &str, set: &sky_light::night::Set, asked: &mut Vec<(&'static str, Option<f32>)>) {
    let ui = cx.ui;
    let Some((name, does, _)) = night_words(stem) else { return };
    let mut parts = DIALS.iter().filter(|d| gauges::channel(d.name).is_some_and(|(of, _)| of == stem));
    let (Some(r), Some(g), Some(b)) = (parts.next(), parts.next(), parts.next()) else { return };
    let parts = [r, g, b];
    let mut value = parts.map(|d| set.get(d.name).copied().unwrap_or(d.default));
    let was = parts.iter().any(|d| set.contains_key(d.name)).then_some(PRESET);
    let (id, tip) = (format!("sky-{stem}"), Tip::new(name, does));
    let most = parts.iter().fold(1.0, |most: f32, d| most.max(d.max));
    let mut moved = false;
    let back = land::property(ui, &id, tip, was, |w| moved = swatch::colour_in(ui, &id, tip, &mut value, w, most, None));
    if back || moved {
        asked.extend(parts.iter().zip(value).map(|(d, v)| (d.name, (!back).then_some(v.clamp(d.min, d.max)))));
    }
}

pub(super) fn the_eye(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    let ui = cx.ui;
    land::say(ui, Level::Info, "Evolve lightens and darkens the picture as an eye does, no further than this");
    let now = cx.app.pairing.environment.draft.exposure;
    let (mut next, usual) = (now, ExposureDoc::default());
    let row = |id: &str, name: &str, does: &str, usual: f32, value: &mut f32, ends: [f32; 2], places: usize, unit: &'static str| {
        let off = (ends[0] >= ends[1]).then_some("The numbers beside it leave it no room");
        land::number(ui, id, Tip::new(name, does), usual, value, |n| n.step(0.0, places).ends(ends).unit(unit).off(off));
    };
    let stops = "stops";
    let does = "How bright the picture is brought to: 0 is all white, and each one under it half as bright";
    row("sky-eye-target", "Aims for", does, usual.target, &mut next.target, [TARGET_MIN, TARGET_MAX], 2, stops);
    let does = "How far a bright place is darkened by day";
    row("sky-eye-day-min", "Day, darker by", does, usual.day_min, &mut next.day_min, [now.night_min, now.day_max], 2, stops);
    let does = "How far a dark place is lightened by day";
    row("sky-eye-day-max", "Day, lighter by", does, usual.day_max, &mut next.day_max, [now.day_min, now.night_max], 2, stops);
    let does = "How far a bright place is darkened by night: at least as far as by day";
    row("sky-eye-night-min", "Night, darker by", does, usual.night_min, &mut next.night_min, [-STOPS_MAX, now.day_min], 2, stops);
    let does = "How far a dark place is lightened by night: at least as far as by day";
    row("sky-eye-night-max", "Night, lighter by", does, usual.night_max, &mut next.night_max, [now.day_max, STOPS_MAX], 2, stops);
    let does = "How much of the way there it goes each tick, thirty of them a second";
    row("sky-eye-rate", "How fast", does, usual.rate, &mut next.rate, [RATE_MIN, RATE_MAX], 3, "");
    if next == now { Ok(()) } else { env::set_exposure(cx.app, next) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_of_the_night_has_words() {
        for d in DIALS {
            let name = gauges::channel(d.name).map_or(d.name, |(stem, _)| stem);
            let (words, does, _) = night_words(name).unwrap_or_else(|| panic!("{name}"));
            assert!(!words.is_empty() && !does.is_empty() && does != words, "{name}");
        }
    }

    #[test]
    fn a_plan_says_its_file_and_what_changes_in_it() {
        let mut plan =
            SavePlan { map: "lockout".into(), file: "content/sky/lockout.light.yaml".into(), changes: vec!["mie: 1 -> 2".into()], new_item: false, files: vec![] };
        assert_eq!(asks(&plan), ["In lockout.light.yaml: mie: 1 -> 2"]);
        (plan.new_item, plan.changes) = (true, vec![]);
        assert_eq!(asks(&plan), ["lockout.light.yaml has these numbers already", "lockout gets an air of its own. The other levels keep theirs"]);
    }
}
