//! The sky's numbers and colours as rows. Each may be the same all day, or
//! have keys: the key at its right puts one at the hour the sky stands at, and
//! a change then is for that hour.

use sky_edit::{Dial, Kind, Op, Sky, Worth};

use crate::fields::colour::STRONGEST;
use crate::ui::kit::colour::{Along, ColourField, Gradient, Kept};
use crate::ui::kit::field::Number;
use crate::ui::kit::layout::{self, Len};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::keyed::{self, HAS_KEYS, RUNS};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// A key this near to the hour is the one the pane is at.
const NEAR: f32 = 0.02;

/// What a row says.
#[derive(Debug, PartialEq)]
struct Words {
    name: &'static str,
    does: &'static str,
    /// Where its bar is full. A larger number still fits.
    most: f32,
}

/// What a dial is a part of: a part of the sky, the kind of a layer, or fog.
fn part_of<'a>(sky: &Sky, part: &'a str) -> &'a str {
    match sky.layer(part).map(|l| &l.kind) {
        Some(Kind::Stars(_)) => "stars",
        Some(Kind::Moon(_) | Kind::Planet(_)) => "orb",
        Some(Kind::Ring(_)) => "ring",
        Some(Kind::Clouds(_)) => "clouds",
        Some(Kind::Far(_)) => "far",
        Some(Kind::Piece(_)) => "piece",
        None if sky.fog.iter().any(|f| f.id == part) => "fog",
        None => part,
    }
}

/// Which colour on the way up a dial is of, and whether it is how far up.
fn stop(field: &str) -> Option<(&'static str, bool)> {
    const NAMES: [&str; sky_edit::gradient::MAX_STOPS] = ["On the way up", "The 2nd", "The 3rd", "The 4th", "The 5th", "The 6th", "The 7th", "The 8th"];
    let of = field.strip_prefix("stop")?;
    let (at, up) = of.strip_suffix("_up").map_or((of, false), |at| (at, true));
    let at: usize = at.parse().ok()?;
    Some((*NAMES.get(at.checked_sub(1)?)?, up))
}

/// `None` for a number no row was written for.
fn words(part: &str, field: &str) -> Option<Words> {
    let (name, does, most) = match (part, field) {
        ("sun", "strength") => ("Sun strength", "How strong the light of the sun is: 1 is full daylight", 4.0),
        ("sun", "colour") => ("Sun colour", "Its colour overhead. It reddens by itself when it is low", 0.0),
        ("sun", "size") => ("Size", "How far across its disc is. 0 shows none", 20.0),
        ("sun", "glow") => ("Glow", "How bright the sky round it is", 1.0),
        ("sun", "redden") => ("Reddens", "How much the air reddens and dims it when it is low", 1.0),
        ("sky", "top") => ("Overhead", "The colour straight up", 0.0),
        ("sky", field) if stop(field).is_some() => {
            let (name, up) = stop(field)?;
            match up {
                false => (name, "A colour between the horizon's and the one overhead", 0.0),
                true => ("That is", "How far up it is. Low keeps the horizon's colour in a narrow band", 90.0),
            }
        }
        ("sky", "horizon") => ("Horizon", "The colour at the horizon. Fog in the sky's colour takes it too", 0.0),
        ("sky", "below") => ("Below", "The colour under the horizon", 0.0),
        ("sky", "colour") => ("Colour", "What is behind everything", 0.0),
        ("sky", "strength") => ("Strength", "How bright it is", 4.0),
        ("sky", "darkens") => ("Darkens", "How much of it goes when the sun does", 1.0),
        ("sky", "turn") => ("Turned", "Which way the picture faces", 360.0),
        ("sky", "tint") => ("Tint", "A colour over the picture", 0.0),
        ("light", "strength") => ("Sky's light", "How much light the sky gives beside the sun", 4.0),
        ("light", "above") => ("From above", "The light from straight up", 0.0),
        ("light", "below") => ("From below", "The light the ground gives back", 0.0),
        ("light", "moon") => ("Moonlight", "How strong a full moon is, of full daylight", 1.0),
        ("light", "moon_colour") => ("Its colour", "What moonlight is on the ground", 0.0),
        ("rain", "amount") => ("Rain", "How much falls: 0 is none, 1 as heavy as it gets", 1.0),
        ("rain", "speed") => ("Rain falls at", "How fast it comes down", 10.0),
        ("snow", "amount") => ("Snow", "How much falls: 0 is none, 1 as heavy as it gets", 1.0),
        ("snow", "speed") => ("Snow falls at", "How fast it comes down", 5.0),
        ("ash", "amount") => ("Ash", "How much falls: 0 is none, 1 as heavy as it gets", 1.0),
        ("ash", "speed") => ("Ash falls at", "How fast it comes down", 5.0),
        ("lightning", "often") => ("Lightning", "How often it strikes", 20.0),
        ("lightning", "strength") => ("Flash", "How bright a strike is, of full daylight", 4.0),
        ("wind", "towards") => ("Blows towards", "0 is north, 90 west. Clouds go this way", 360.0),
        ("wind", "speed") => ("Speed", "How fast it blows", 20.0),
        ("wind", "gusts") => ("Gusts", "How uneven it is", 1.0),
        ("fog", "starts") => ("Starts at", "How far off it begins", 500.0),
        ("fog", "full") => ("Full at", "How far off it is at its thickest", 1_000.0),
        ("fog", "thickest") => ("Thickest", "How much of what is there it hides at its thickest", 1.0),
        ("fog", "takes") => ("Takes the light", "How much of the light that falls on it the air gives back. 0 is black", 1.0),
        ("fog", "colour") => ("Colour", "The fog's own colour", 0.0),
        ("fog", "beyond_starts") => ("Starts", "How far off the second fog begins", 500.0),
        ("fog", "beyond_full") => ("Full at", "How far off the second fog is at its thickest", 1_000.0),
        ("fog", "beyond_thickest") => ("Hides", "How much of what the first leaves it hides at its thickest", 1.0),
        ("fog", "beyond_colour") => ("Colour", "The second fog's own colour", 0.0),
        ("clouds", "strength") => ("Shows", "How much of them is seen", 1.0),
        (_, "strength") => ("Strength", "How bright it is", 4.0),
        (_, "tint") => ("Tint", "A colour over it", 0.0),
        ("clouds", "cover") => ("Cover", "The share of the sky they cover", 1.0),
        ("clouds", "height") => ("Height", "How high they are over the map", 1_000.0),
        ("clouds", "drift") => ("Drift", "How fast they go, the wind's way", 20.0),
        ("clouds", "moonlit") => ("Moonlit", "How much of the moon's colour they take on the side to it", 1.0),
        ("orb", "azimuth") => ("Towards", "Which way it is: 0 is north, 90 west", 360.0),
        ("orb", "up") => ("Height", "How far up it is", 90.0),
        ("orb", "roll") => ("Rolled", "How far it is turned over", 360.0),
        ("orb", "size") => ("Size", "How far across it is", 40.0),
        ("orb", "phase") => ("Phase", "How much of it is lit: 0 is new, 1 full", 1.0),
        ("orb", "edge") => ("Soft edge", "How far its edge takes to go", 4.0),
        ("orb", "dark") => ("Dark parts", "The colour of its picture's dark places", 0.0),
        ("orb", "on_ground") => ("On the ground", "How much of its light the level takes", 1.0),
        ("orb", "on_clouds") => ("On clouds", "How much of its light clouds take", 1.0),
        ("orb", "glow") => ("Glow", "How bright the air round it is, of itself", 1.0),
        ("orb", "glow_reach") => ("Glow reaches", "How far out from its edge the glow goes", 90.0),
        ("orb", "glow_colour") => ("Glow colour", "The colour of the light round it", 0.0),
        ("stars", "size") => ("Size", "How far across the largest is", 1.0),
        ("piece", "x") => ("North", "How far north its middle is", 2_000.0),
        ("piece", "y") => ("West", "How far west its middle is", 2_000.0),
        ("piece", "z") => ("Up", "How far up its middle is", 2_000.0),
        ("piece", "heading") => ("Heading", "How far it is turned round, from above", 360.0),
        ("piece", "tip") => ("Tips", "How far its front is tipped down", 180.0),
        ("piece", "roll") => ("Rolls", "How far it leans to a side", 180.0),
        ("piece", "size") => ("Size", "Times its own size", 4.0),
        ("piece", "haze") => ("Into the haze", "How much of it is lost in the horizon's colour", 1.0),
        ("piece", "foot") => ("At its foot", "How much more of it is lost at its foot", 1.0),
        ("far", "high") => ("Height", "How high the highest stands over the horizon", 30.0),
        ("far", "haze") => ("Haze", "How much the air takes of them: more is further off", 1.0),
        _ => return None,
    };
    Some(Words { name, does, most })
}

/// How a unit is written, how far a point of a drag goes, and its decimals.
fn unit(unit: &'static str) -> (&'static str, f32, usize) {
    match unit {
        "degrees" => ("\u{b0}", 0.25, 1),
        "units" => ("units", 0.5, 1),
        "units a second" => ("units a second", 0.02, 2),
        "a minute" => ("a minute", 0.05, 1),
        _ => ("", 0.005, 2),
    }
}

/// Every dial of a sky as it is at an hour.
pub(in crate::ui::screens) struct Dials<'a> {
    pub sky: &'a Sky,
    pub hour: f32,
    /// The hour is on its way: a key would be put at another each frame.
    pub runs: bool,
    all: Vec<Dial>,
}

impl<'a> Dials<'a> {
    pub(in crate::ui::screens) fn new(sky: &'a Sky, hour: f32, runs: bool) -> Self {
        Self { sky, hour, runs, all: sky.dials(hour) }
    }

    /// Whether the dial `name` has a key at this hour.
    pub(in crate::ui::screens) fn has_key(&self, name: &str) -> bool {
        self.all.iter().any(|d| d.name == name && d.keys.iter().any(|k| (k - self.hour).abs() < NEAR))
    }

    /// Why a number of `part` cannot be changed now: it has keys, and the hour
    /// is on its way.
    pub(in crate::ui::screens) fn held(&self, part: &str) -> Option<&'static str> {
        let keyed = |d: &Dial| !d.keys.is_empty() && d.name.rsplit_once('.').is_some_and(|(of, _)| of == part);
        (self.runs && self.all.iter().any(keyed)).then_some(RUNS)
    }

    /// The hours anything has a key at.
    pub(in crate::ui::screens) fn keys(&self) -> Vec<f32> {
        let mut keys: Vec<f32> = self.all.iter().flat_map(|d| d.keys.iter().copied()).collect();
        keys.sort_by(f32::total_cmp);
        keys.dedup();
        keys
    }

    /// The rows of `part`, all of them or those named in `only`. What a press
    /// or a drag asked for.
    pub(in crate::ui::screens) fn show(&self, cx: &Cx<'_, '_>, part: &str, only: &[&str]) -> Option<Op> {
        let mut asked = None;
        for dial in &self.all {
            let Some((of, field)) = dial.name.rsplit_once('.') else { continue };
            if of == part && (only.is_empty() || only.contains(&field)) {
                asked = self.row(cx, dial, of, field, None).or(asked);
            }
        }
        asked
    }

    /// An inspector can give its rows their own order and shorter labels.
    pub(in crate::ui::screens) fn show_named(&self, cx: &Cx<'_, '_>, part: &str, fields: &[(&str, &str)]) -> Option<Op> {
        let mut asked = None;
        for &(field, name) in fields {
            let id = format!("{part}.{field}");
            if let Some(dial) = self.all.iter().find(|dial| dial.name == id) {
                let name = (!name.is_empty()).then_some(name);
                asked = self.row(cx, dial, part, field, name).or(asked);
            }
        }
        asked
    }

    fn row(&self, cx: &Cx<'_, '_>, dial: &Dial, part: &str, field: &str, name: Option<&str>) -> Option<Op> {
        let ui = cx.ui;
        let said = words(part_of(self.sky, part), field)?;
        let id = format!("sky-{part}-{field}");
        let keyed = !dial.keys.is_empty();
        let here = dial.keys.iter().any(|k| (k - self.hour).abs() < NEAR);
        let off = (keyed && self.runs).then_some(RUNS);
        let tip = Tip::new(name.unwrap_or(said.name), said.does).note(if keyed { HAS_KEYS } else { "" });
        let (mut worth, mut changed, mut flipped) = (dial.worth, false, false);
        land::property(ui, &id, tip, None, |width| {
            let cells = [Len::REST, Len::Is(size::field())];
            layout::across(ui, [width, size::field()], &cells, space::icon(), |n, slot| {
                if n == 1 {
                    flipped = keyed::key(ui, &id, here, keyed, self.runs.then_some(RUNS));
                    return;
                }
                let w = slot.width();
                changed = match &mut worth {
                    Worth::Number { value, range: [lo, hi], unit: of } => {
                        let (of, step, decimals) = unit(*of);
                        let of = if part == "sun" && field == "strength" { "×" } else { of };
                        let ends = [*lo, said.most.max(*value).min(*hi)];
                        let field_number = Number::new(&id, tip, w).off(off);
                        if field == "drift" && part_of(self.sky, part) == "clouds" {
                            let metres = crate::ui::screens::world::metres::METRES;
                            let mut speed = *value * metres;
                            let changed = field_number.ends(ends.map(|v| v * metres)).step(0.1, 1).unit("m/s").show(ui, &mut speed);
                            if changed {
                                *value = (speed / metres).clamp(*lo, *hi);
                            }
                            changed
                        } else {
                            field_number.ends(ends).step(step, decimals).unit(of).show(ui, value)
                        }
                    }
                    Worth::Colour(value) => {
                        let colour = ColourField::new(&id, tip, w, Kept::Light).strong(STRONGEST).off(off);
                        let colour = if part == "sun" { colour.picker_name("Sun colour") } else { colour };
                        colour.show(ui, value).changed
                    }
                };
            });
        });
        if flipped {
            return self.sky.flip_key(&dial.name, self.hour).ok();
        }
        if changed {
            return self.sky.turn_dial(&dial.name, self.hour, worth).ok();
        }
        if keyed { self.day_of(cx, &dial.name, &id) } else { None }
    }

    /// A colour with keys all through its day, each of them a stop to drag.
    fn day_of(&self, cx: &Cx<'_, '_>, name: &str, id: &str) -> Option<Op> {
        let ui = cx.ui;
        let mut value = self.sky.colour(name)?;
        let id = format!("{id}-day");
        let tip =
            Tip::new("Over the day", "Its colour from one midnight to the next. Double click the bar for another stop, and pull one off it to take it out");
        let mut changed = false;
        land::property(ui, &id, tip, None, |w| {
            let bar = Gradient { along: Along::HOURS, kept: Kept::Light, most: STRONGEST, ..Gradient::new(&id, tip, w) };
            changed = bar.show_as(ui, &mut value, |keyed, hour| sky_edit::day::at(keyed, hour as f32)).changed;
        });
        changed.then(|| Op::Colour { name: name.to_owned(), value })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dial_of_every_preset_has_words() {
        for (name, sky) in sky_edit::presets::all() {
            for dial in sky.dials(12.0) {
                let (part, field) = dial.name.rsplit_once('.').unwrap();
                assert!(words(part_of(&sky, part), field).is_some(), "{name}: {}", dial.name);
            }
        }
    }

    #[test]
    fn every_number_of_a_piece_and_of_a_plain_sky_has_words() {
        let ship = sky_edit::Piece::new(sky_edit::Cut::Own { mesh: "ship".into() }, [0.0; 3]);
        let sky = Sky { backdrop: sky_edit::Backdrop::Plain([0.0; 3].into()), layers: vec![sky_edit::Layer::new("ship", Kind::Piece(ship))], ..Sky::default() };
        for dial in sky.dials(12.0) {
            let (part, field) = dial.name.rsplit_once('.').unwrap();
            assert!(words(part_of(&sky, part), field).is_some(), "{}", dial.name);
        }
    }

    #[test]
    fn a_glow_and_moonlight_with_colours_of_their_own_have_words() {
        let mut orb = sky_edit::Orb::new(sky_edit::Place::AcrossSun { on: 0.0 }, 2.0);
        orb.halo.colour = Some([1.0; 3].into());
        (orb.phase, orb.dark) = (Some(0.5.into()), Some([0.1; 3].into()));
        let mut sky = Sky { layers: vec![sky_edit::Layer::new("moon", Kind::Moon(orb))], ..Sky::default() };
        sky.light.moon_colour = Some([1.0; 3].into());
        let names: Vec<String> = sky.dials(12.0).into_iter().map(|d| d.name).collect();
        for name in ["moon.glow_colour", "moon.phase", "moon.dark", "light.moon_colour"] {
            assert!(names.iter().any(|n| n == name), "{name}");
            let (part, field) = name.rsplit_once('.').unwrap();
            assert!(words(part_of(&sky, part), field).is_some(), "{name}");
        }
    }

    #[test]
    fn a_layer_goes_by_its_kind_and_not_by_its_name() {
        let mut sky = Sky::default();
        sky.layers = vec![sky_edit::Layer::new("sun-2", Kind::Clouds(sky_edit::Clouds::default()))];
        assert_eq!((part_of(&sky, "sun-2"), part_of(&sky, "sun")), ("clouds", "sun"));
    }

    #[test]
    fn the_keys_of_the_day_are_each_marked_once() {
        let (_, sky) = sky_edit::presets::all().into_iter().find(|(name, _)| *name == "a day that runs").unwrap();
        let keys = Dials::new(&sky, 12.0, false).keys();
        assert!(!keys.is_empty() && keys.windows(2).all(|p| p[0] < p[1]), "{keys:?}");
    }
}
