//! What a level with no sky of its own still has of one: the sun it was made
//! with, the ring, the planet and the moon behind it, its clouds, and what it
//! stands on. A sky of the level's own has its parts in place of these.

use serde_json::json;
use sky_light::environment::SkyChoice;
use sky_light::sky3d::{Body, BodyKind, distance_range};
use sky_light::world::{SkyWorld, WorldKind};
use timeline::host_clock::Instant;

use super::number;
use crate::app::environment::{self as env, CycleKind};
use crate::app::{App, clouds, sky_presets, sky3d, world_tag};
use crate::play::sun::SCALE_MAX;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::screens::world::{gauges, land, swatch};
use crate::ui::shell::Cx;

const DEGREES: &str = "\u{b0}";

/// How much of the sky is cloud, by name.
const COVERS: [(&str, f32); 4] = [("Clear", 0.0), ("Scattered", 0.3), ("Broken", 0.6), ("Overcast", 1.0)];

/// A row of the world: the value's name, its own, what it does, how far it
/// goes and its unit.
const WORLD: [(&str, &str, &str, [f32; 2], &str); 6] = [
    ("latitude", "Latitude", "How far north the level is. The sun is lower the further it is from 0", [-90.0, 90.0], DEGREES),
    ("tilt", "Tilt", "How far it leans: a planet towards its sun, or a ring's sun from the way it spins", [-90.0, 90.0], DEGREES),
    ("day", "Day of the year", "Counted from the first of January", [0.0, 366.0], ""),
    ("day_length_hours", "A day is", "How long one is, for a day that runs at the speed it has", [0.1, 48.0], "h"),
    ("axis", "Turns about", "Which way its north is, or the line a ring spins on", [0.0, 360.0], DEGREES),
    ("ring_width", "Ring's width", "Of its radius: how much of the sky it covers, and how long it hides the sun", [0.0, 1.0], ""),
];

/// The value whose drag goes on: only the first of its changes begins a step
/// of Undo.
#[derive(Default)]
pub(in crate::ui::screens) struct Own {
    dragged: Option<&'static str>,
}

impl Own {
    fn begins(&mut self, id: &'static str) -> bool {
        self.dragged.replace(id) != Some(id)
    }

    /// Before anything of a frame is drawn: what was let go of is done.
    pub(in crate::ui::screens) fn settle(&mut self, held: bool) {
        if !held {
            self.dragged = None;
        }
    }

    pub(in crate::ui::screens) fn clouds(&mut self, cx: &mut Cx<'_, '_>) -> Result<(), String> {
        let ui = cx.ui;
        let tag = match clouds::find(cx.app) {
            Ok(tag) => tag,
            Err(why) => {
                land::say(ui, Level::Info, &why);
                return Ok(());
            }
        };
        if let Some(why) = &tag.problem {
            land::say(ui, Level::Warning, why);
        }
        shared(cx, tag.item.as_ref().and_then(|item| item.shared(&tag.map)).as_deref());
        let mut done = Ok(());
        if let Some((cover, changed)) = clouds::cover(cx.app).filter(|_| tag.found()) {
            let mut share = cover * 100.0;
            let tip = Tip::new("Cover", "How much of the sky is cloud. The sun is dimmer under more of it");
            let mut moved = false;
            let back = land::property(ui, "sky-cover", tip, changed.then_some("what is saved"), |w| {
                moved = Number::new("sky-cover", tip, w).step(0.0, 0).ends([0.0, 100.0]).unit("%").show(ui, &mut share);
            });
            if back {
                done = clouds::set_cover(cx.app, None, true).map(drop);
            } else if moved {
                let begins = self.begins("sky-cover");
                done = clouds::set_cover(cx.app, Some(share / 100.0), begins).map(drop);
            }
            land::acts(ui, |w| {
                let each = ((w - 3.0 * space::ICON) / 4.0).floor();
                for (n, (name, cover)) in COVERS.into_iter().enumerate() {
                    if n > 0 {
                        ui.same_line_with_spacing(0.0, space::ICON);
                    }
                    let id = format!("sky-cover-{}", name.to_ascii_lowercase());
                    if Button::new(&id, name, &format!("{:.0} % of the sky is cloud", cover * 100.0)).width(each).show(ui) {
                        done = clouds::set_cover(cx.app, Some(cover), true).map(drop);
                    }
                }
            });
        } else if tag.item.is_none() {
            land::say(ui, Level::Info, "This level has no clouds");
        } else {
            land::say(ui, Level::Info, "The clouds are in the level the next time it is built");
        }
        let over = clouds::overrides(cx.app).len();
        if over > 0 {
            land::say(ui, Level::Warning, &format!("{over} of their numbers are set over what the level keeps"));
            let mut clear = false;
            land::acts(ui, |w| clear = Button::new("sky-clouds-let-go", "Let go of them", "The clouds are as the level keeps them again").width(w).show(ui));
            if clear {
                clouds::clear_overrides(cx.app);
            }
        }
        land::acts(ui, |w| {
            let half = land::half(w);
            let none = (!tag.found()).then_some("The level has no clouds to open");
            if Button::new("sky-clouds-open", "Open the clouds", "Their look, their height and their wind").width(half).off(none).show(ui) {
                clouds::open_editor(cx.app);
            }
            ui.same_line_with_spacing(0.0, space::WORD);
            if tag.item.is_none() {
                if Button::new("sky-clouds-add", "Add clouds", "Gives the level clouds of its own, for you to change").width(half).show(ui) {
                    done = clouds::add(cx.app).map(|said| cx.app.info(said));
                }
                return;
            }
            let off = clouds::plan_remove(cx.app).err();
            let does = "Takes them out of the level. Adding clouds brings the same ones back";
            if Button::new("sky-clouds-remove", "Remove", does).tone(Tone::Danger).width(half).off(off.as_deref()).show(ui) {
                done = clouds::remove(cx.app).map(|said| cx.app.info(said));
            }
        });
        done
    }

    pub(in crate::ui::screens) fn world(&mut self, cx: &mut Cx<'_, '_>) -> Result<(), String> {
        let ui = cx.ui;
        let tag = match world_tag::find(cx.app) {
            Ok(tag) => tag,
            Err(why) => {
                land::say(ui, Level::Info, &why);
                return Ok(());
            }
        };
        if let Some(why) = &tag.problem {
            land::say(ui, Level::Warning, why);
        }
        shared(cx, tag.item.as_ref().and_then(|item| item.shared(&tag.map)).as_deref());
        let mut done = Ok(());
        match world_tag::world_now(cx.app).filter(|_| tag.found()) {
            Some(world) => done = self.world_rows(cx, &world),
            None => land::say(ui, Level::Info, "A planet like Earth, with its noon where the sky the level was made with has the sun"),
        }
        land::acts(ui, |w| {
            if tag.item.is_none() {
                if Button::new("sky-world-add", "Give it its own", "A planet, a ring or neither, for you to change").width(w).show(ui) {
                    done = world_tag::add(cx.app).map(|said| cx.app.info(said));
                }
                return;
            }
            let off = world_tag::plan_remove(cx.app).err();
            let does = "The level stands on a planet like Earth again";
            if Button::new("sky-world-remove", "Take it away", does).tone(Tone::Danger).width(w).off(off.as_deref()).show(ui) {
                done = world_tag::remove(cx.app).map(|said| cx.app.info(said));
            }
        });
        done
    }

    fn world_rows(&mut self, cx: &mut Cx<'_, '_>, world: &SkyWorld) -> Result<(), String> {
        let ui = cx.ui;
        let kinds = [WorldKind::Planet, WorldKind::Ring, WorldKind::Fixed];
        let on = kinds.iter().position(|k| *k == world.kind).unwrap_or(0);
        let tip = Tip::new("Stands on", "What turns under the sun, which says the way the sun goes");
        if let Some(n) = land::one_of(ui, "sky-world-kind", tip, &["A planet", "A ring", "Nothing that turns"], on) {
            world_tag::set(cx.app, world_tag::with_kind(world, kinds[n]), true)?;
            return Ok(());
        }
        let usual = env::world_of(&SkyWorld::of(world.kind));
        let mut asked = None;
        for (value, name, does, ends, unit) in WORLD.into_iter().filter(|(value, ..)| world_tag::fits(world.kind, value)) {
            let set = world_tag::value(world, value);
            let mut now = set.unwrap_or(match value {
                "tilt" => usual.tilt.unwrap_or(0.0),
                "day" => usual.day,
                "day_length_hours" => usual.day_length_hours,
                "ring_width" => usual.ring_width,
                _ => 0.0,
            });
            // Only a ring's sun can be on either side of the way it spins.
            let least = if value == "tilt" && world.kind != WorldKind::Ring { 0.0 } else { ends[0] };
            let ends = [least.min(now), ends[1].max(now)];
            let (id, tip) = (format!("sky-world-{value}"), Tip::new(name, does));
            let mut moved = false;
            let back = land::property(ui, &id, tip, set.map(|_| "the usual one"), |w| {
                moved = Number::new(&id, tip, w).step(0.0, gauges::places(ends[0], ends[1])).ends(ends).unit(unit).show(ui, &mut now);
            });
            if back || moved {
                let mut next = *world;
                world_tag::set_value(&mut next, value, (!back).then_some(now));
                asked = Some((next, back || self.begins(value)));
            }
        }
        if world_tag::fits(world.kind, "ring_shadow") {
            let mut on = world.ring_shadow;
            if land::tick(ui, "sky-world-shadow", "Ring's shadow", "Hides the sun", "The far side of the ring passes before the sun, as in a short night", &mut on) {
                asked = Some((SkyWorld { ring_shadow: on, ..*world }, true));
            }
        }
        asked.map_or(Ok(()), |(next, begins)| world_tag::set(cx.app, next, begins))
    }
}

/// Whose a change is too, when other levels read the same.
fn shared(cx: &Cx<'_, '_>, others: Option<&str>) {
    if let Some(others) = others {
        land::say(cx.ui, Level::Warning, &format!("{others} has this too: a change is there as well"));
    }
}

/// Where the sun is and how strong it is.
pub(in crate::ui::screens) fn sun(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    let ui = cx.ui;
    if let Some(why) = super::held(cx.app) {
        land::say(ui, Level::Info, why);
        return Ok(());
    }
    let [towards, mut up] = env::sun_angles(cx.app, Instant::now());
    let mut towards = towards.rem_euclid(360.0);
    let draft = &cx.app.pairing.environment.draft;
    let (was, mut strength) = (draft.sun.is_some().then_some("where the day has it"), draft.strength);
    let (mut moved, mut back) = (false, false);
    let rows: [(&str, &str, &str, &mut f32, [f32; 2]); 2] = [
        ("sky-sun-towards", "Towards", "Which way it is: 0 is north, 90 west, 180 south", &mut towards, [0.0, 360.0]),
        ("sky-sun-up", "Height", "How far up it is", &mut up, [-90.0, 90.0]),
    ];
    for (id, name, does, value, ends) in rows {
        let tip = Tip::new(name, does);
        back |= land::property(ui, id, tip, was, |w| moved |= Number::new(id, tip, w).step(0.0, 1).ends(ends).unit(DEGREES).show(ui, value));
    }
    let tip = Tip::new("Strength", "How strong its light is by day: 1 is as the sky has it");
    let brighter = number(ui, "sky-sun-strength", tip, 1.0, &mut strength, [0.0, SCALE_MAX], 0.01, "\u{d7}");
    let mut shipped = false;
    let off = env::sun_is_the_skys(cx.app).then_some("It is there");
    land::acts(ui, |w| shipped = Button::new("sky-sun-shipped", "Where it was made", "The sun the level was lit by, at no hour of the day").width(w).off(off).show(ui));
    if shipped {
        env::sun_to_the_skys(cx.app)
    } else if back {
        env::reset_sun(cx.app).map(drop)
    } else if moved {
        env::set_sun(cx.app, towards, up).map(drop)
    } else if brighter {
        env::set_strength(cx.app, strength).map(drop)
    } else {
        Ok(())
    }
}

/// The ring, the planet and the moon: as they are painted, or in the round.
pub(in crate::ui::screens) fn bodies(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    let ui = cx.ui;
    let round = cx.app.pairing.environment.draft.sky == SkyChoice::Threed;
    let tip = Tip::new("Are", "Painted on the level's sky, or in the round, where the sun lights them and passes behind them");
    if let Some(n) = land::one_of(ui, "sky-bodies", tip, &["As they were painted", "In the round"], usize::from(round)) {
        let to = if n == 0 { SkyChoice::Original } else { SkyChoice::Threed };
        return sky3d::choose(cx.app, to).map(|said| cx.app.info(said));
    }
    if !round {
        return Ok(());
    }
    let picked = kept(cx);
    let bodies = cx.app.pairing.environment.draft.bodies.clone();
    let mut asked = None;
    for (n, body) in bodies.iter().enumerate() {
        row::group(ui, body.kind.label());
        let far = if body.kind.sphere() { distance_range(&bodies, n) } else { body.ranges().1 };
        if let Some(fields) = one(cx, n, body, far) {
            asked = Some((n, fields));
        }
    }
    if bodies.is_empty() {
        land::say(ui, Level::Info, "None of the level's sky was read as one");
    }
    let has = sky_presets::current(cx.app).is_some();
    let (mut back, mut again) = (false, false);
    land::acts(ui, |w| {
        let half = land::half(w);
        let off = (!has).then_some("They are not those of a kept sky");
        back = Button::new("sky-bodies-back", "Put them back", "As the sky they are from has them").width(half).off(off).show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
        again = Button::new("sky-bodies-again", "Read them again", "Finds them in the level's own sky").width(half).show(ui);
    });
    if let Some(name) = picked {
        sky3d::choose_preset(cx.app, &name).map(|said| cx.app.info(said))
    } else if back {
        sky3d::reset_to_preset(cx.app).map(|said| cx.app.info(said))
    } else if again {
        sky3d::resurvey(cx.app).map(|said| cx.app.info(said))
    } else {
        asked.map_or(Ok(()), |(n, fields)| sky3d::set_body(cx.app, n, &fields))
    }
}

/// The kept skies they can be from. The name of the one that was picked.
fn kept(cx: &mut Cx<'_, '_>) -> Option<String> {
    let ui = cx.ui;
    sky_presets::refresh(cx.app);
    let picker = &cx.app.pairing.environment.sky_picker;
    for why in &picker.problems {
        land::say(ui, Level::Warning, why);
    }
    let rows = match picker.rows.as_ref()? {
        Ok(rows) => rows,
        Err(why) => {
            land::say(ui, Level::Warning, why);
            return None;
        }
    };
    let skies: Vec<_> = sky_presets::grouped(rows, "").into_iter().flat_map(|group| group.entries).collect();
    let words: Vec<String> = skies
        .iter()
        .map(|sky| {
            let gone = sky.unavailable.is_some() || sky.refused.is_some();
            format!("{}, {}{}", sky.label, sky.family.label(), if gone { ": not to be had here" } else { "" })
        })
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let now = sky_presets::current(cx.app).map(|sky| sky.name.as_str());
    let on = skies.iter().position(|sky| Some(sky.name.as_str()) == now).unwrap_or(usize::MAX);
    let tip = Tip::new("From", "The sky they are taken from: this level's, or another of the games' or the real one's");
    let shown = words.get(on).copied().unwrap_or("The level's own sky");
    let mut picked = None;
    land::property(ui, "sky-bodies-from", tip, None, |w| picked = Combo::new("sky-bodies-from", tip, shown, w).choose(ui, &words, on));
    picked.filter(|n| *n != on).map(|n| skies[n].name.clone())
}

/// The numbers of one of them. What was changed, as `sky3d::set_body` takes
/// it.
fn one(cx: &Cx<'_, '_>, n: usize, body: &Body, far: (f32, f32)) -> Option<serde_json::Value> {
    let ui = cx.ui;
    let ring = body.kind == BodyKind::Ring;
    let (size, _, tilt) = body.ranges();
    let mut fields = serde_json::Map::new();
    let mut row = |field: &str, name: &str, does: &str, now: f32, ends: [f32; 2]| {
        let (id, tip, mut value) = (format!("sky-body-{n}-{field}"), Tip::new(name, does), now);
        let places = gauges::places(ends[0], ends[1]).max(1);
        land::property(ui, &id, tip, None, |w| {
            if Number::new(&id, tip, w).step(0.0, places).ends(ends).unit(DEGREES).show(ui, &mut value) {
                fields.insert(field.to_owned(), json!(value));
            }
        });
    };
    let does = if ring { "Which way the line it spins on goes: it turns the arch about the point overhead" } else { "Which way it is: 0 is north, 90 west" };
    row("yaw", "Towards", does, body.yaw.rem_euclid(360.0), [0.0, 360.0]);
    if ring {
        row("tilt", "Leans", "How far the arch leans over", body.tilt, [tilt.0, tilt.1]);
        row("size", "Width", "How wide its band is overhead", body.size, [size.0, size.1]);
    } else {
        row("pitch", "Height", "How far up it is", body.pitch, [-90.0, 90.0]);
        row("size", "Size", "How large it looks, from its middle to its edge", body.size, [size.0, size.1]);
    }
    let (id, now) = (format!("sky-body-{n}-far"), body.distance_km());
    let (name, does) = if ring { ("Radius", "From its middle to the band") } else { ("Far off", "It looks as large from further off, so it is a larger one") };
    let (tip, mut thousands) = (Tip::new(name, does), now / 1_000.0);
    land::property(ui, &id, tip, None, |w| {
        // From a few to millions: a point of a drag is a share of what it is.
        let field = Number::new(&id, tip, w).step(thousands * 0.005, usize::from(thousands < 1_000.0)).unit("thousand km");
        if field.show(ui, &mut thousands) {
            fields.insert("distance_km".to_owned(), json!((thousands * 1_000.0).clamp(far.0, far.1.max(far.0))));
        }
    });
    if ring {
        let (id, mut colour) = (format!("sky-body-{n}-colour"), body.colour);
        if swatch::colour(ui, &id, Tip::new("Colour", "Of the light it gives back to the level"), &mut colour, 1.0) {
            fields.insert("colour".to_owned(), json!(colour.map(|c| c.clamp(0.0, 1.0))));
        }
    }
    (!fields.is_empty()).then_some(serde_json::Value::Object(fields))
}

/// Whether the day runs or a script has it, for the note of the sun's band.
pub(in crate::ui::screens) fn sun_note(app: &App) -> &'static str {
    let draft = &app.pairing.environment.draft;
    match draft.kind {
        CycleKind::Scripted => "a script's",
        CycleKind::Cycle => "",
        CycleKind::Static if draft.sun.is_some() => "put there",
        CycleKind::Static if draft.hour.is_none() => "as it was made",
        CycleKind::Static => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_one_step_of_undo_until_it_is_let_go_of() {
        let mut own = Own::default();
        assert!(own.begins("tilt"));
        own.settle(true);
        assert!(!own.begins("tilt"), "the same drag");
        assert!(own.begins("day"), "another number");
        own.settle(false);
        assert!(own.begins("day"), "the next drag of it");
    }

    #[test]
    fn the_covers_go_from_clear_to_overcast() {
        assert_eq!((COVERS[0].1, COVERS[3].1), (0.0, 1.0));
        assert!(COVERS.windows(2).all(|w| w[0].1 < w[1].1));
    }

    #[test]
    fn every_number_a_world_has_is_a_row() {
        let mut world = SkyWorld::of(WorldKind::Ring);
        for (name, _, does, ends, _) in WORLD {
            assert!(world_tag::set_value(&mut world, name, Some(ends[1])), "{name}");
            assert!(!does.is_empty() && ends[0] < ends[1]);
        }
    }
}
