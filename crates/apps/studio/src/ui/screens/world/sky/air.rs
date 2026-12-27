//! What falls out of the air: rain, snow and lightning. Its fog is the Fog
//! tool's (`world::fog`).

use sky_edit::air::MAX_DRY;
use sky_edit::{Op, Sky, Weather};

use super::dials::Dials;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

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
}
