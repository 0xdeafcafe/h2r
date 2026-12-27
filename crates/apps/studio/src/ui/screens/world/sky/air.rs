//! What the air holds: fog over the whole map or a part of it, rain, snow,
//! lightning and the wind.

use sky_edit::air::MAX_DRY;
use sky_edit::{Area, Fog, Low, Op, Shape, Sky, Tint, Volume, Weather};

use super::dials::Dials;
use super::number;
use crate::app::pools;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// Fog as it is added: thin near one, and half of what is far off.
fn haze(sky: &Sky) -> Fog {
    Fog::everywhere(sky.new_id("fog"), 40.0, 700.0, 0.55)
}

/// The list of fogs when there is more than one, and the numbers of the
/// `picked` one.
pub(super) fn fogs(cx: &mut Cx<'_, '_>, dials: &Dials<'_>, picked: &mut Option<String>) -> Vec<Op> {
    let ui = cx.ui;
    let sky = dials.sky;
    let mut asked = Vec::new();
    if sky.fog.len() > 1 {
        for fog in &sky.fog {
            let on = picked.as_ref() == Some(&fog.id);
            let (name, does) = if fog.hidden { ("Show", "Puts it back in the air") } else { ("Hide", "Takes it out of the air and keeps it here") };
            let note = match (&fog.hidden, &fog.area) {
                (true, _) => "hidden",
                (_, Area::Everywhere) => "everywhere",
                (_, Area::Inside(_)) => "a part",
            };
            let row = Row::new(&format!("sky-fog-{}", fog.id), &pools::words(&fog.id))
                .icon(Icon::Fog)
                .list()
                .selected(on, cx.focused)
                .dim(fog.hidden)
                .note(note)
                .does("Its numbers are under the list. Where two overlap, the higher in the list leads")
                .trail_on_hover(Icon::Show, name, does)
                .show(ui);
            if row.trail {
                asked.push(Op::PutFog { fog: Fog { hidden: !fog.hidden, ..fog.clone() }, at: None });
            } else if row.clicked {
                *picked = Some(fog.id.clone());
            }
        }
    }
    let on = picked.as_ref().and_then(|id| sky.fog.iter().find(|f| &f.id == id)).or(sky.fog.first());
    if let Some(fog) = on {
        asked.extend(dials.show(cx, &fog.id, &["starts", "full", "thickest"]));
        let mut next = fog.clone();
        let mut changed = colour(cx, dials, &mut next, &mut asked);
        changed |= low(cx, &mut next);
        changed |= area(cx, &mut next);
        if changed {
            asked.push(Op::PutFog { fog: next, at: None });
        }
    }
    land::acts(ui, |w| {
        let half = land::half(w);
        let full = (sky.fog.len() >= sky_edit::doc::MAX_FOGS).then_some("A map holds no more than this");
        if Button::new("sky-fog-add", "Add fog", "Fog over the whole map, for you to change").width(half).off(full).show(ui) {
            let fog = haze(sky);
            *picked = Some(fog.id.clone());
            asked.push(Op::PutFog { fog, at: Some(0) });
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        let off = on.is_none().then_some("There is no fog");
        if Button::new("sky-fog-remove", "Remove", "Takes this fog out of the map").tone(Tone::Danger).width(half).off(off).show(ui)
            && let Some(fog) = on
        {
            asked.push(Op::Remove { id: fog.id.clone() });
        }
    });
    asked
}

fn colour(cx: &mut Cx<'_, '_>, dials: &Dials<'_>, fog: &mut Fog, asked: &mut Vec<Op>) -> bool {
    let own = matches!(fog.colour, Tint::Own(_));
    let tip = Tip::new("Takes", "The colour of the sky low over the horizon, whichever way one looks, or one of its own");
    let picked = land::choice(cx.ui, "sky-fog-takes", tip, &["The sky's colour", "Its own"], usize::from(own));
    if own {
        asked.extend(dials.show(cx, &fog.id, &["colour"]));
    }
    let Some(n) = picked else { return false };
    fog.colour = if n == 0 { Tint::Sky } else { Tint::Own([0.45, 0.5, 0.55].into()) };
    true
}

/// Whether it lies low, and to what height.
fn low(cx: &mut Cx<'_, '_>, fog: &mut Fog) -> bool {
    let ui = cx.ui;
    let ground = cx.app.session.camera().target[2];
    let mut base = fog.low.map(|l| l.base);
    let tip = Tip::new("Lies under", "It is whole up to this height and thins out over it, as in a valley");
    let mut changed = land::optional(ui, "sky-fog-low", tip, "Any height", ground, &mut base, |n| n.step(0.05, 1).unit("units"));
    if changed {
        let fall = fog.low.map_or(2.0, |l| l.fall);
        fog.low = base.map(|base| Low { base, fall });
    }
    if let Some(low) = &mut fog.low {
        let tip = Tip::new("Thins over", "This much higher a third of it is left");
        changed |= number(ui, "sky-fog-fall", tip, 2.0, &mut low.fall, [0.01, 200.0], 0.05, "units");
    }
    changed
}

/// Where it is: everywhere, or in a box. One is put round what the camera
/// looks at.
fn area(cx: &mut Cx<'_, '_>, fog: &mut Fog) -> bool {
    let ui = cx.ui;
    let part = matches!(fog.area, Area::Inside(_));
    let tip = Tip::new("Is", "Over the whole map, or in a part of it. One who stands in it sees it all round");
    let mut changed = false;
    if let Some(n) = land::choice(ui, "sky-fog-area", tip, &["Everywhere", "In a part"], usize::from(part)) {
        let [x, y, z] = cx.app.session.camera().target;
        let shape = Shape::Rectangle { at: [x, y], size: [24.0, 24.0], turn: 0.0 };
        fog.area = if n == 0 { Area::Everywhere } else { Area::Inside(Volume { shape, floor: z - 4.0, ceiling: z + 8.0 }) };
        if n == 1 && fog.soft == 0.0 {
            fog.soft = 6.0;
        }
        changed = true;
    }
    let Area::Inside(volume) = &mut fog.area else { return changed };
    if let Shape::Rectangle { at, size, turn } = &mut volume.shape {
        changed |= land::pair(ui, "sky-fog-at", Tip::new("Middle", "Where its middle is, in world units"), at);
        let mut to = *size;
        if land::pair(ui, "sky-fog-size", Tip::new("Size", "How far across it is each way, in world units"), &mut to) {
            *size = to.map(|v| v.max(0.5));
            changed = true;
        }
        changed |= number(ui, "sky-fog-turn", Tip::new("Turned", "From above, against the clock"), 0.0, turn, [-180.0, 180.0], 0.5, "\u{b0}");
    }
    let (floor, ceiling) = (volume.floor, volume.ceiling);
    changed |= number(ui, "sky-fog-floor", Tip::new("Floor", "The height it is over"), floor, &mut volume.floor, [-1_000.0, ceiling - 0.1], 0.05, "units");
    changed |= number(ui, "sky-fog-ceiling", Tip::new("Ceiling", "The height it is under"), ceiling, &mut volume.ceiling, [floor + 0.1, 1_000.0], 0.05, "units");
    let tip = Tip::new("Soft edge", "It comes in over this far, half of it either side of the edge");
    changed | number(ui, "sky-fog-soft", tip, 6.0, &mut fog.soft, [0.0, 200.0], 0.05, "units")
}

/// Rain, snow and lightning: how much, and what goes with it once there is
/// some.
pub(super) fn weather(cx: &mut Cx<'_, '_>, dials: &Dials<'_>) -> Vec<Op> {
    let ui = cx.ui;
    let sky = dials.sky;
    let mut asked = Vec::new();
    let falls = |n: &sky_edit::Number| n.is_keyed() || n.at(0.0) > 0.0;
    asked.extend(dials.show(cx, "rain", &["amount"]));
    if falls(&sky.weather.rain.amount) {
        asked.extend(dials.show(cx, "rain", &["speed"]));
    }
    asked.extend(dials.show(cx, "snow", &["amount"]));
    if falls(&sky.weather.snow.amount) {
        asked.extend(dials.show(cx, "snow", &["speed"]));
    }
    asked.extend(dials.show(cx, "lightning", &["often"]));
    let mut next: Weather = sky.weather.clone();
    let mut changed = false;
    if falls(&sky.weather.lightning.often) {
        asked.extend(dials.show(cx, "lightning", &["strength"]));
        changed |= land::tick(ui, "sky-thunder", "Sound", "Thunder", "Heard after the flash, by how far off it is", &mut next.lightning.thunder);
    }
    if falls(&sky.weather.rain.amount) || falls(&sky.weather.snow.amount) {
        let dry = format!("{} of {MAX_DRY}", sky.weather.dry.len());
        let tip = Tip::new("Kept dry", "Places neither falls: under a roof, in a cave. An agent puts them down");
        crate::ui::screens::world::properties::shown(ui, "sky-dry", tip, &dry);
    }
    if changed {
        asked.push(Op::Weather { weather: next });
    }
    asked
}

/// What the game does not draw of what the sky has: said once, under it.
pub(super) fn not_drawn(cx: &Cx<'_, '_>, sky: &Sky, parts: &[(&str, &str)]) {
    if let Some(words) = lacks(sky, parts) {
        land::say(cx.ui, Level::Info, &words);
    }
}

fn lacks(sky: &Sky, parts: &[(&str, &str)]) -> Option<String> {
    let rows = sky.shows();
    let no = |part: &str| rows.iter().any(|r| r.part == part && r.shows == sky_edit::Shows::No);
    let names: Vec<&str> = parts.iter().filter(|(part, _)| no(part)).map(|(_, name)| *name).collect();
    let (last, rest) = names.split_last()?;
    let list = if rest.is_empty() { (*last).to_owned() } else { format!("{} or {last}", rest.join(", ")) };
    Some(format!("The game does not draw {list} yet. The map keeps it for when it does"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_sky_has_and_the_game_lacks_is_said() {
        let parts = [("rain", "rain"), ("snow", "snow"), ("lightning", "lightning")];
        let mut sky = Sky::default();
        assert_eq!(lacks(&sky, &parts), None);
        sky.weather.rain.amount = 0.5.into();
        assert!(lacks(&sky, &parts).unwrap().contains("draw rain yet"));
        sky.weather.lightning.often = 2.0.into();
        assert!(lacks(&sky, &parts).unwrap().contains("rain or lightning"));
    }

    #[test]
    fn fog_that_is_added_is_one_the_sky_takes() {
        let mut sky = Sky::default();
        for _ in 0..2 {
            sky.apply(&Op::PutFog { fog: haze(&sky), at: Some(0) }).unwrap();
        }
        assert_eq!(sky.fog.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["fog-2", "fog-1"]);
    }
}
