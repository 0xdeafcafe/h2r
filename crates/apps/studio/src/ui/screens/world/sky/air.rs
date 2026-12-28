//! What falls out of the air: rain, snow, ash and lightning. Its fog is the Fog
//! tool's (`world::fog`).

use sky_edit::air::{Lightning, MAX_DRY};
use sky_edit::{Op, Sky, Weather};

use super::dials::Dials;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// The furthest a row takes lightning, in world units. A document may have it
/// further off.
const FURTHEST: f32 = 3_000.0;

/// Rain, snow, ash and lightning: how much, and what goes with it once there is
/// some.
pub(super) fn weather(cx: &mut Cx<'_, '_>, dials: &Dials<'_>) -> Vec<Op> {
    let ui = cx.ui;
    let sky = dials.sky;
    let mut asked = Vec::new();
    let falls = [("rain", &sky.weather.rain), ("snow", &sky.weather.snow), ("ash", &sky.weather.ash)];
    for (part, fall) in falls {
        asked.extend(dials.show(cx, part, &["amount"]));
        if some(&fall.amount) {
            asked.extend(dials.show(cx, part, &["speed"]));
        }
    }
    asked.extend(dials.show(cx, "lightning", &["often"]));
    let mut next: Weather = sky.weather.clone();
    let mut changed = false;
    if some(&sky.weather.lightning.often) {
        asked.extend(dials.show(cx, "lightning", &["strength"]));
        changed |= how_far(cx, &mut next.lightning);
        changed |= land::tick(ui, "sky-thunder", "Sound", "Thunder", "Heard after the flash, by how far off it is", &mut next.lightning.thunder);
    }
    if falls.iter().any(|(_, fall)| some(&fall.amount)) {
        let dry = format!("{} of {MAX_DRY}", sky.weather.dry.len());
        let tip = Tip::new("Kept dry", "Places nothing falls in: under a roof, in a cave. An agent puts them down. A build keeps the ground under the level's own roofs dry too");
        crate::ui::screens::world::properties::shown(ui, "sky-dry", tip, &dry);
        if let Some(dry) = cx.app.sky_dry() {
            let does = "Places Retail and an original Xbox keep dry: under the level's roofs, and those of \"Kept dry\". Many are joined into as many as the game takes. Counted in the level as it was last saved";
            crate::ui::screens::world::properties::shown(ui, "sky-roofs", Tip::new("Dry under roofs", does), &dry.said());
        }
    }
    if changed {
        asked.push(Op::Weather { weather: next });
    }
    asked
}

fn some(number: &sky_edit::Number) -> bool {
    number.is_keyed() || number.at(0.0) > 0.0
}

/// Between how near and how far off it strikes. Whether either changed.
fn how_far(cx: &Cx<'_, '_>, lightning: &mut Lightning) -> bool {
    let ui = cx.ui;
    let Lightning { near, far, .. } = *lightning;
    let mut changed = false;
    let tip = Tip::new("Nearest", "How near a strike can be. Its thunder comes sooner and louder the nearer it is");
    land::property(ui, "sky-lightning-near", tip, None, |w| {
        changed |= Number::new("sky-lightning-near", tip, w).ends([0.0, far]).step(2.0, 0).unit("units").show(ui, &mut lightning.near);
    });
    let tip = Tip::new("Furthest", "How far off a strike can be");
    land::property(ui, "sky-lightning-far", tip, None, |w| {
        changed |= Number::new("sky-lightning-far", tip, w).ends([near, FURTHEST.max(far)]).step(2.0, 0).unit("units").show(ui, &mut lightning.far);
    });
    changed
}

/// Which look of the game draws what the sky has: said once, under it.
pub(super) fn who_draws_it(cx: &Cx<'_, '_>, sky: &Sky) {
    if let Some(words) = drawn_by(sky) {
        land::say(cx.ui, Level::Info, &words);
    }
}

fn drawn_by(sky: &Sky) -> Option<String> {
    let weather = &sky.weather;
    let falls = [("rain", &weather.rain), ("snow", &weather.snow), ("ash", &weather.ash)];
    let falls: Vec<&str> = falls.iter().filter(|(_, fall)| some(&fall.amount)).map(|(name, _)| *name).collect();
    let mut lacks = Vec::new();
    if some(&weather.lightning.often) {
        lacks.push("lightning");
    }
    if weather.sound.is_some() {
        lacks.push("sound");
    }
    let mut said = match falls[..] {
        [] if lacks.is_empty() => return None,
        [] => "Evolve has all of it.".to_owned(),
        [one] => format!("Evolve has the {one} in the air. Retail and an original Xbox have Halo 2's own flat sheets in its place."),
        _ => format!("Evolve has the {} in the air. Retail and an original Xbox have Halo 2's own flat sheets, of the heavier alone.", falls.join(" and the ")),
    };
    if !lacks.is_empty() {
        let verb = if lacks.len() == 1 { "is" } else { "are" };
        said.push_str(&format!(" The {} {verb} in Evolve only.", lacks.join(" and the ")));
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_look_of_the_game_is_said_of_what_the_sky_has() {
        let mut sky = Sky::default();
        assert_eq!(drawn_by(&sky), None);
        sky.weather.ash.amount = 0.5.into();
        let ash = drawn_by(&sky).unwrap();
        assert!(ash.contains("has the ash in the air") && !ash.contains("only"), "{ash}");
        sky.weather.rain.amount = 0.2.into();
        sky.weather.lightning.often = 2.0.into();
        let both = drawn_by(&sky).unwrap();
        assert!(both.contains("the rain and the ash") && both.contains("the heavier alone"), "{both}");
        assert!(both.ends_with("The lightning is in Evolve only."), "{both}");
        sky.weather.sound = Some("sound\\invented".into());
        assert!(drawn_by(&sky).unwrap().ends_with("The lightning and the sound are in Evolve only."));
    }
}
