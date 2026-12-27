//! What of a layer a built sky does not do, in words for the one who makes
//! it. The renderer draws a sky tag's model as it was built, all of it with
//! one movement (`crates/extensions/level-objects/src/sky.rs`).

use sky_edit::{Clock, Held, Kind, Sky, day};

/// A line for each thing the layer `id` of `sky` has that the sky built of it
/// has not; none for a layer that is all there, and none for one that is not
/// in it. `baked`: the level is one of the disc, whose light was baked under
/// another sky.
pub fn not_done(sky: &Sky, id: &str, baked: bool) -> Vec<String> {
    let Some(layer) = sky.layer(id) else { return Vec::new() };
    if layer.hidden {
        return vec!["It is hidden, so a build leaves it out".into()];
    }
    let hour = sky.day.hour(0.0);
    let of = |n: &sky_edit::Number| day::at(n, hour);
    let mut out: Vec<String> = Vec::new();
    let mut say = |why: &str| out.push(why.into());
    let part = format!("{id}.");
    let keyed = sky.dials(hour).iter().any(|d| d.name.starts_with(&part) && !d.keys.is_empty());
    let runs = matches!(sky.day.clock, Clock::Runs { .. });
    if keyed {
        say("Its keys do not run: the sky stands as it is at the hour the level is built at");
    } else if runs && !matches!(layer.kind, Kind::Piece(_)) {
        say("It stands as it is at the hour the level is built at, while the day runs");
    }
    if sky.behind_all_the_same().contains(&id) {
        say("It is painted, so it is behind every piece, wherever it is in the list");
    }
    match &layer.kind {
        Kind::Clouds(clouds) => {
            if of(&clouds.drift) != 0.0 {
                say("It does not drift: it is painted on the sky");
            }
        }
        Kind::Moon(orb) => {
            if baked && of(&sky.light.moon) * of(&orb.lights.ground) > 0.0 && !sky.light.keeps_level {
                say("The level's shadows were baked in it: they stay where they lie, and only their colours follow it");
            }
        }
        Kind::Piece(piece) => {
            if piece.held == Held::Level && sky.follows != 0.0 {
                say("It is not held to the level: a sky goes with the eye all in one, or not at all");
            }
            if piece.faces && sky.follows != 1.0 {
                say("It faces the middle of the level, and does not turn to one who goes about");
            }
        }
        Kind::Stars(_) | Kind::Planet(_) | Kind::Ring(_) | Kind::Far(_) => {}
    }
    out
}
