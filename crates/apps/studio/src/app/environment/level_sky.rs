//! The sky a level has of its own (docs/apps/studio/water-and-sky.md, "In the
//! editor"): one `sky_edit::Sky`, the one home of its sun, light, fog, weather
//! and wind.
//!
//! What the game itself can be set to (the hour, the way and the strength of
//! the sun, the night) is worked out from it into the environment's draft and
//! file ([`EnvDoc`]), so the time bar, the sun handle and `env.set` change
//! this document while there is one.

use std::path::Path;
use std::sync::Arc;

use level_packs::water_sheets::Mirror;
use level_picture::dress::{Dome, Falls};
use sky_edit::{Clock, Day, Now, Op, Sky, Veils};
use sky_light::own_light::OwnLight;
use skybox::Picture;
use starter_map::sky as built;

use super::super::mood::Held;
use super::level_docs::{self, Own};
use super::{CycleKind, Dragged, EnvDoc, PATH_SNAP_DEGREES, Sent, SunAt};
use crate::app::App;
use crate::app::environment_undo::{self, Step};
use crate::app::sky_scene::{self, Skies};

/// Rows of the picture while a control is dragged. The page draws it in the
/// frame that asks.
const ROWS_DRAGGED: usize = if cfg!(feature = "native") { 256 } else { 64 };
/// Rows once it rests: a build's own, but in the page, which builds none. An
/// unoptimised test draws few.
pub(super) const ROWS_AT_REST: usize = if cfg!(test) {
    64
} else if cfg!(feature = "native") {
    built::ROWS
} else {
    512
};
/// Texels a side of a face of what water mirrors.
const MIRROR: u32 = 32;
/// The furthest a map's light may be from the one it was baked under and
/// still be the same, in degrees.
const SAME_WAY: f32 = 0.5;
/// The strongest sun the game takes.
const STRONGEST: f32 = 2.0;

/// Before the number of a drag, as the control its step is of. No dial has a
/// space in its name.
const DRAG: &str = "drag ";

/// Why a level with none has nothing to change.
pub(crate) const NONE: &str = "This level has no sky of its own yet: start one from a preset first";

/// What a map made here says of itself.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Made {
    /// Where a build takes the fog.
    pub eye: [f32; 3],
    /// What it was last built under.
    pub worn: Option<built::Worn>,
}

impl Made {
    /// For the map `name` whose documents are in `sources`; `None` for a level
    /// no build can put under a sky.
    pub fn of(sources: &Path, name: &str) -> Option<Made> {
        let eye = starter_map::own_eye(sources.parent()?.parent()?, name)?;
        Some(Made { eye, worn: built::read_worn(sources) })
    }
}

/// A sky as Studio draws it.
#[derive(Debug)]
pub(super) struct Drawn {
    /// Over the level's own sky; only where a build can put it there.
    pub dome: Option<Dome>,
    /// The air as a build gives it to a map made here.
    pub air: Option<Veils>,
    /// What the map would be built under.
    pub key: Option<String>,
    /// The light level ground gets, linear.
    pub on_level: [f32; 3],
    pub mirror: Mirror,
    /// The document, when it has any weather.
    pub falls: Option<Sky>,
    pub notes: Vec<String>,
    /// The pieces that are not in it yet: their levels are being read.
    pub reading: Vec<String>,
}

/// Draws `sky` as it stands when the map starts. `eye` is a map's that was
/// made here; a level of the disc has none, and its fog document has its air
/// (`app::level_fog`). `skies` is what
/// its pieces are cut from, while a disc is open.
pub(super) fn draw(
    sky: &Sky,
    loaded: &built::Loaded,
    eye: Option<[f32; 3]>,
    skies: Option<&Skies>,
    fine: bool,
) -> Result<Drawn, String> {
    let hour = sky.day.hour(0.0);
    let now = sky.drawn(hour, 0.0, loaded.pictures()).map_err(|e| e.to_string())?;
    let light = now.light();
    let mirror = Mirror::new(MIRROR, &mirrored(MIRROR, |to| now.colour_without_sun(to)), light.casts().map(|l| l.way))?;
    let on_level = light.on([0.0, 0.0, 1.0]);
    let rows = if fine { ROWS_AT_REST } else { ROWS_DRAGGED };
    let (picture, air, key, mut notes) = match eye {
        Some(eye) => {
            let built::Dressed { dome, worn, notes, .. } =
                built::dress(sky, loaded, eye, rows).map_err(|e| e.to_string())?;
            let picture = Arc::unwrap_or_clone(dome.picture);
            let picture = Picture { width: picture.width, height: picture.height, rgba: picture.pixels };
            (picture, Some(now.as_built(eye)), fine.then_some(worn.key), notes)
        }
        None => {
            let round = now.panorama(rows, true).map_err(|e| e.to_string())?;
            let picture =
                Picture { width: round.width() as u32, height: round.height() as u32, rgba: round.to_rgba8() };
            (picture, None, None, loaded.missing.clone())
        }
    };
    let mut reading = Vec::new();
    let picture = match skies {
        _ if sky.pieces().next().is_none() => picture,
        Some(skies) => {
            let over = skies.over(sky, &loaded.files, hour, &picture);
            notes.extend(over.notes);
            reading = over.reading;
            over.picture
        }
        None => {
            notes.push(format!("the pieces are not drawn: {}", sky_scene::NO_DISC));
            picture
        }
    };
    let dome = Dome { width: picture.width, height: picture.height, rgba: picture.rgba };
    let falls = Falls::any(sky).then(|| sky.clone());
    Ok(Drawn { dome: Some(dome), air, key, on_level, mirror, falls, notes, reading })
}

/// The six faces of a cube, +x -x +y -y +z -z, rows from the top, as the
/// game's cube maps have them.
/// How wide a piece of the sky a texel of a [`mirrored`] cube is the mean of:
/// the cosine of 12 degrees.
const SEEN_AT_ONCE: f32 = 0.978;

/// The sky as water mirrors it. Calm water draws a few texels over all of a
/// lake, so a cloud's one bright texel would be an outline on it: each texel is
/// the mean of the sky round it. Under the horizon is what is as far over it,
/// for a wave that leans away shows the next wave with the sky in it, and with
/// no step between the two there is no line where they meet.
fn mirrored(side: u32, colour: impl Fn([f32; 3]) -> [f32; 3]) -> Vec<[f32; 3]> {
    let ways = faces(side, |to| to);
    // The last of the horizon's haze is no colour of the sky's.
    let sky: Vec<_> = ways.iter().filter(|to| to[2] > 0.03).map(|&to| (to, colour(to))).collect();
    let texel = |to: &[f32; 3]| {
        let over = [to[0], to[1], to[2].abs()];
        let (mut sum, mut whole) = ([0.0f32; 3], 0.0f32);
        for (way, colour) in &sky {
            let near = over[0] * way[0] + over[1] * way[1] + over[2] * way[2] - SEEN_AT_ONCE;
            if near > 0.0 {
                whole += near;
                sum = std::array::from_fn(|i| sum[i] + near * colour[i]);
            }
        }
        sum.map(|v| v / whole.max(f32::EPSILON))
    };
    ways.iter().map(texel).collect()
}

fn faces(side: u32, colour: impl Fn([f32; 3]) -> [f32; 3]) -> Vec<[f32; 3]> {
    let at = |i: u32| 2.0 * (i as f32 + 0.5) / side as f32 - 1.0;
    let mut out = Vec::with_capacity(6 * (side * side) as usize);
    for face in 0..6 {
        for (t, s) in (0..side).flat_map(|y| (0..side).map(move |x| (y, x))).map(|(y, x)| (at(y), at(x))) {
            let to: [f32; 3] = match face {
                0 => [1.0, -t, -s],
                1 => [-1.0, -t, s],
                2 => [s, 1.0, t],
                3 => [s, -1.0, -t],
                4 => [s, -t, 1.0],
                _ => [-s, -t, -1.0],
            };
            let long = to.iter().map(|v| v * v).sum::<f32>().sqrt();
            out.push(colour(to.map(|v| v / long)));
        }
    }
    out
}

/// The part of an [`EnvDoc`] a level's own sky decides; the default is a level
/// with none.
#[derive(Clone, Debug, Default, PartialEq)]
struct Light(EnvDoc);

impl Light {
    fn of(own: &Own) -> Light {
        own.sky.doc.as_ref().map_or_else(Light::default, |sky| Light::under(own, sky, &own.loaded))
    }

    /// With `sky` as the level's own.
    fn under(own: &Own, sky: &Sky, loaded: &built::Loaded) -> Light {
        let today = sky.today();
        let mut doc = EnvDoc { strength: today.strength, night: today.night, ..EnvDoc::default() };
        match today.cycle {
            Some([from, minutes]) => (doc.kind, doc.start_hour, doc.period_minutes) = (CycleKind::Cycle, from, minutes),
            None => doc.sun = today.sun.map(|[yaw, pitch]| [yaw.rem_euclid(360.0), pitch]),
        }
        let hour = sky.day.hour(0.0);
        // What the clouds and the mist are lit by. A day that runs has the
        // renderer's own sun and moon at each hour.
        if doc.kind == CycleKind::Static && !sky.light.keeps_level {
            doc.own_light = own_light(sky, hour, loaded.pictures());
        }
        // A level of the disc has it in its sky tag, or keeps its own.
        if own.tag_has_light() {
            if sky.light.keeps_level {
                (doc.kind, doc.sun, doc.strength) = (CycleKind::Static, None, 1.0);
            } else if let Ok((lamp, _)) = built::lamp(sky, hour, loaded.pictures()) {
                doc.strength = (lamp.power / own.tag_power).clamp(0.0, STRONGEST);
                if doc.kind == CycleKind::Static {
                    doc.sun = Some([lamp.azimuth.rem_euclid(360.0), lamp.up]);
                }
            }
            return Light(doc);
        }
        // A map that was built under this sky has its light already: only
        // what moved since is set over it.
        if let Some(worn) = own.made.as_ref().and_then(|m| m.worn.as_ref())
            && let Ok((lamp, _)) = built::lamp(sky, hour, loaded.pictures())
        {
            doc.strength = (lamp.power / worn.lamp.power.max(1e-3)).clamp(0.0, STRONGEST);
            if doc.kind == CycleKind::Static {
                let way = |l: &built::Lamp| sky_edit::way(l.azimuth, l.up);
                let moved = super::degrees_between(way(&lamp), way(&worn.lamp)) > SAME_WAY;
                doc.sun = moved.then_some([lamp.azimuth.rem_euclid(360.0), lamp.up]);
            }
        }
        Light(doc)
    }

    /// Puts it over `doc`, whose sky, bodies and exposure stay.
    fn over(self, doc: &EnvDoc) -> EnvDoc {
        let EnvDoc { kind, hour, sun, start_hour, strength, night, own_light, period_minutes, .. } = self.0;
        // How long a day would take is kept while the clock stands.
        let period_minutes = if kind == CycleKind::Cycle { period_minutes } else { doc.period_minutes };
        EnvDoc { kind, hour, sun, period_minutes, start_hour, strength, night, own_light, ..doc.clone() }
    }
}

/// What `sky` gives the clouds and the mist at `hour`, linear.
fn own_light(sky: &Sky, hour: f32, pictures: sky_edit::Pictures<'_>) -> Option<OwnLight> {
    given_by(&sky.drawn(hour, 0.0, pictures).ok()?).map(|(_, own)| own)
}

/// What a sky gives the clouds and the mist now, and the way to its sun or
/// moon; up with neither.
pub(super) fn given_by(now: &Now<'_>) -> Option<([f32; 3], OwnLight)> {
    let light = now.light();
    let (way, lamp) = light.casts().map_or(([0.0, 0.0, 1.0], [0.0; 3]), |lamp| (lamp.way, lamp.colour));
    let own = OwnLight { lamp, above: light.above, below: light.below, through: now.through_clouds.clamp(0.0, 1.0) };
    own.check().is_ok().then_some((way, own))
}

/// Where the light would stand and how strong it would be, and what the clouds
/// and the mist would have of it, with `sky`, which names no file, as the
/// level's own.
pub(super) fn light_under(own: &Own, sky: &Sky) -> ((SunAt, f32), Option<OwnLight>) {
    let doc = Light::under(own, sky, &built::Loaded::default()).0;
    let at = match (doc.sun, doc.kind) {
        (Some(angles), _) => SunAt::Angles(angles),
        (None, CycleKind::Cycle) => SunAt::Hour(doc.start_hour),
        (None, _) => SunAt::Own,
    };
    ((at, doc.strength), doc.own_light)
}

/// `doc` as the game is to read it: the sky tag a level of the disc gets has
/// the sun and how strong it is, so the file says neither again.
pub(super) fn for_game(own: &Own, doc: EnvDoc) -> EnvDoc {
    if own.sky.doc.is_some() && own.tag_has_light() { EnvDoc { sun: None, strength: 1.0, ..doc } } else { doc }
}

/// The environment's draft follows the sky. `by_hand`: an edit, which Dynamic
/// lighting shows; a level that opens stays under the light it opened in.
pub(super) fn settle(app: &mut App, by_hand: bool) -> Option<Sent> {
    let env = &mut app.pairing.environment;
    let hour = env.own.sky.doc.as_ref()?.day.hour(0.0);
    let draft = Light::of(&env.own).over(&env.draft);
    // A clock that runs is left running by what does not touch it.
    if draft.kind != CycleKind::Cycle || draft != env.draft {
        env.hour = hour;
    }
    if draft == env.draft {
        return None;
    }
    env.draft = draft;
    if by_hand { super::apply(app).ok() } else { Some(super::put(app)) }
}

/// Writes the sky's light into the environment file of `map`, which the game
/// reads when it loads it. What else that file has stays as it was saved. A
/// level whose sky was taken away has the light the editor shows.
pub(super) fn keep_light(app: &mut App, map: &str) -> Result<(), String> {
    let package = super::save_target(app)?;
    let store = super::store(app);
    let saved = store.load(map)?;
    let env = &mut app.pairing.environment;
    let shown = env.own.sky.doc.is_none() && env.map.as_deref() == Some(map);
    let light = if shown { Light(env.draft.clone()) } else { Light::of(&env.own) };
    let doc = for_game(&env.own, light.over(&saved.clone().unwrap_or_default()));
    if saved.is_none() && doc == EnvDoc::default() {
        return Ok(());
    }
    let doc = EnvDoc { package: Some(package), ..doc };
    if saved.as_ref() == Some(&doc) {
        return Ok(());
    }
    store.save(map, &doc)?;
    if env.map.as_deref() == Some(map) {
        env.saved = Some(doc);
    }
    Ok(())
}

/// Writes how the level's mood has its picture drawn into the environment file
/// of its map, where the rest of a mood is written as it goes. What else that
/// file has stays as it was saved.
pub(super) fn keep_picture(app: &mut App) -> Result<(), String> {
    let env = &app.pairing.environment;
    let Some(map) = env.own.map().map(str::to_owned) else { return Ok(()) };
    let shown = env.map.as_deref() == Some(map.as_str());
    let mood = env.own.mood().and_then(Held::picture);
    let picture = if shown { Some((env.draft.grade, env.draft.exposure)) } else { mood };
    let Some((grade, exposure)) = picture else { return Ok(()) };
    let store = super::store(app);
    let saved = store.load(&map)?;
    let was = saved.clone().unwrap_or_default();
    if (was.grade, was.exposure) == (grade, exposure) {
        return Ok(());
    }
    let doc = EnvDoc { package: Some(super::save_target(app)?), grade, exposure, ..was };
    store.save(&map, &doc)?;
    let env = &mut app.pairing.environment;
    if shown {
        env.saved = Some(doc);
    }
    Ok(())
}

/// The documents of the level `map` were read. One that was built under its
/// sky since the environment file was written has more of the light in it than
/// that file knew, and the game would set the rest over it a second time: the
/// file is written again.
pub(super) fn opened(app: &mut App, sources: Option<&Path>, map: &str) {
    let own = &mut app.pairing.environment.own;
    let Some(sky) = &own.sky.doc else { return };
    if let Some(sources) = sources {
        own.loaded = Arc::new(built::load(sources, sky));
    }
    let built = own.made.as_ref().is_some_and(|made| made.worn.is_some());
    settle(app, false);
    if built && let Err(why) = keep_light(app, map) {
        app.error(format!("{map}: the light of its sky is not in the environment file: {why}"));
    }
}

/// The sky is `sky` from here on.
fn put(app: &mut App, sky: Option<Sky>) -> Option<Sent> {
    // With no piece in the sky its files are not read as a piece takes them.
    let files = |sky: &Sky| (skybox::files::named(sky), sky.pieces().next().is_some());
    let had = app.pairing.environment.own.sky.doc.as_ref().map(files);
    let others = had != sky.as_ref().map(files);
    if let Some(sky) = sky.as_ref().filter(|_| others) {
        load_pictures(app, sky);
    }
    let own = &mut app.pairing.environment.own;
    own.sky.put(sky);
    own.sky_moved();
    settle(app, true)
}

fn load_pictures(app: &mut App, sky: &Sky) {
    // The folder is made to put a file in, not to look for none.
    let sources = (!skybox::files::named(sky).is_empty()).then(|| level_docs::folder(app).ok()).flatten();
    let loaded = sources.map(|sources| built::load(&sources, sky)).unwrap_or_default();
    app.pairing.environment.own.loaded = Arc::new(loaded);
}

/// The sky before a step, with what it had set.
#[derive(Clone, Debug, PartialEq)]
pub struct Before {
    sky: Option<Box<Sky>>,
    draft: Box<EnvDoc>,
    hour: f32,
    /// Which control the step is of: two in a row are one step. None for a
    /// step that stands alone.
    control: Option<String>,
}

impl Before {
    fn now(app: &App, control: Option<String>) -> Before {
        let env = &app.pairing.environment;
        Before {
            sky: env.own.sky.doc.clone().map(Box::new),
            draft: Box::new(env.draft.clone()),
            hour: env.hour,
            control,
        }
    }

    /// The sky there was. None where the level had the one it was built with.
    pub(crate) fn sky(&self) -> Option<&Sky> {
        self.sky.as_deref()
    }

    pub(crate) fn joins(&self, other: &Before) -> bool {
        self.control.is_some() && self.control == other.control
    }

    /// Whether it is of one drag, by its number ([`App::level_sky_drag`]).
    pub(crate) fn is_drag(&self) -> bool {
        self.control.as_deref().is_some_and(|c| c.starts_with(DRAG))
    }

    /// Puts it back, and answers the step the other way. The draft's clouds
    /// stay: they are no part of the sky, and have steps of their own.
    pub(crate) fn put_back(self, app: &mut App) -> Result<Before, String> {
        let inverse = Before::now(app, None);
        let env = &mut app.pairing.environment;
        let clouds = std::mem::take(&mut env.draft.clouds);
        (env.draft, env.hour) = (*self.draft, self.hour);
        env.draft.clouds = clouds;
        let sent = put(app, self.sky.map(|sky| *sky));
        if sent.is_none() {
            super::apply(app)?;
        }
        Ok(inverse)
    }
}

/// The control an op is of. An op that adds, takes away or orders is a step of
/// its own.
fn control(sky: &Sky, op: &Op) -> Option<String> {
    let known = |id: &str| sky.layer(id).is_some() || sky.fog.iter().any(|f| f.id == id);
    match op {
        Op::Number { name, .. } | Op::Colour { name, .. } => Some(name.clone()),
        Op::PutLayer { layer, .. } => known(&layer.id).then(|| layer.id.clone()),
        Op::PutFog { fog, .. } => known(&fog.id).then(|| fog.id.clone()),
        Op::Day { .. } => Some("day".into()),
        Op::Sun { .. } => Some("sun".into()),
        Op::Backdrop { .. } => Some("backdrop".into()),
        Op::Turn { .. } => Some("turn".into()),
        Op::Follows { .. } => Some("follows".into()),
        Op::Light { .. } => Some("light".into()),
        Op::Weather { .. } => Some("weather".into()),
        Op::Wind { .. } => Some("wind".into()),
        Op::Horizon { .. } | Op::Remove { .. } | Op::Order { .. } => None,
    }
}

fn note(app: &mut App, control: Option<String>) {
    let step = Step::LevelSky(Before::now(app, control));
    environment_undo::note(app, step);
}

/// Does `op`, a step of Undo. Answers what the renderer was told.
fn edit(app: &mut App, op: &Op) -> Result<Option<Sent>, String> {
    edit_all(app, std::slice::from_ref(op))
}

/// Does all of `ops` or none, as one step of Undo.
fn edit_all(app: &mut App, ops: &[Op]) -> Result<Option<Sent>, String> {
    edit_as(app, ops, |sky| if let [op] = ops { control(sky, op) } else { None })
}

/// The same, as a step of what `of` names.
fn edit_as(app: &mut App, ops: &[Op], of: impl FnOnce(&Sky) -> Option<String>) -> Result<Option<Sent>, String> {
    level_docs::follow(app)?;
    let sky = app.pairing.environment.own.sky.open()?.ok_or(NONE)?;
    let mut next = sky.clone();
    for op in ops {
        next.apply(op).map_err(|e| e.to_string())?;
    }
    if next == *sky {
        return Ok(None);
    }
    let control = of(sky);
    note(app, control);
    Ok(put(app, Some(next)))
}

/// Does all of `ops` or none, and answers the sky before: the caller has it
/// in a step of its own. `None` when nothing changed.
pub(in crate::app) fn unlisted(app: &mut App, ops: &[Op]) -> Result<Option<Before>, String> {
    if ops.is_empty() {
        return Ok(None);
    }
    level_docs::follow(app)?;
    let sky = app.pairing.environment.own.sky.open()?.ok_or(NONE)?;
    let mut next = sky.clone();
    for op in ops {
        next.apply(op).map_err(|e| e.to_string())?;
    }
    if next == *sky {
        return Ok(None);
    }
    let was = Before::now(app, None);
    put(app, Some(next));
    Ok(Some(was))
}

/// Gives the level `sky` as its own, and answers the sky before, as
/// [`unlisted`] does.
pub(in crate::app) fn wear_unlisted(app: &mut App, sky: Sky) -> Result<Option<Before>, String> {
    level_docs::follow(app)?;
    if app.pairing.environment.own.sky.open()? == Some(&sky) {
        return Ok(None);
    }
    let was = Before::now(app, None);
    put(app, Some(sky));
    Ok(Some(was))
}

fn day(app: &App) -> Result<Day, String> {
    app.pairing.environment.own.sky.doc.as_ref().map(|sky| sky.day).ok_or_else(|| NONE.to_owned())
}

/// Whether the level's sun, clock and light are its own sky's.
pub(super) fn decides(app: &App) -> bool {
    app.pairing.environment.own.sky.doc.is_some()
}

/// The clock at `hour`: a still one stands there, a running one goes on from
/// there.
pub(super) fn stand_at(app: &mut App, hour: f32) -> Result<Option<Sent>, String> {
    let day = day(app)?;
    let clock = match day.clock {
        Clock::Still { .. } => Clock::Still { hour },
        Clock::Runs { minutes, .. } => Clock::Runs { from: hour, minutes },
    };
    edit(app, &Op::Day { day: Day { clock, ..day } })
}

pub(super) const NO_SCRIPT: &str = "this level has a sky of its own: its clock stands or runs, and no script moves its sun";

/// What of the clock is given, in one step: whether it runs, its hour, and
/// the minutes its day takes.
pub(super) fn set_clock(app: &mut App, runs: Option<bool>, hour: Option<f32>, minutes: Option<f32>) -> Result<Option<Sent>, String> {
    let day = day(app)?;
    let env = &app.pairing.environment;
    let hour = hour.unwrap_or_else(|| env.hour_now(timeline::host_clock::Instant::now())).clamp(0.0, sky_edit::day::HOURS);
    let (ran, was) = match day.clock {
        Clock::Runs { minutes, .. } => (true, minutes),
        Clock::Still { .. } => (false, env.draft.period_minutes),
    };
    let minutes = minutes.unwrap_or(was);
    let clock = if runs.unwrap_or(ran) { Clock::Runs { from: hour, minutes } } else { Clock::Still { hour } };
    let sent = edit(app, &Op::Day { day: Day { clock, ..day } })?;
    // A clock that stands takes the length when it runs.
    app.pairing.environment.draft.period_minutes = minutes;
    Ok(sent)
}

/// The clock running from the hour it stands at, or standing there.
pub(super) fn run(app: &mut App, on: bool) -> Result<Option<Sent>, String> {
    let day = day(app)?;
    let env = &app.pairing.environment;
    let hour = env.hour_now(timeline::host_clock::Instant::now()).clamp(0.0, sky_edit::day::HOURS);
    let clock = if on { Clock::Runs { from: hour, minutes: env.draft.period_minutes } } else { Clock::Still { hour } };
    // Starting or stopping the clock is a button press, never part of a scrub.
    edit_as(app, &[Op::Day { day: Day { clock, ..day } }], |_| None)
}

/// A day of `minutes`. A clock that stands takes it when it runs.
pub(super) fn take(app: &mut App, minutes: f32) -> Result<Option<Sent>, String> {
    let day = day(app)?;
    let env = &mut app.pairing.environment;
    if !matches!(day.clock, Clock::Runs { .. }) {
        env.draft.period_minutes = minutes;
        return Ok(None);
    }
    let from = env.hour_now(timeline::host_clock::Instant::now()).clamp(0.0, sky_edit::day::HOURS);
    edit(app, &Op::Day { day: Day { clock: Clock::Runs { from, minutes }, ..day } })
}

/// The sun dragged to `[yaw, pitch]` degrees: along its path the clock takes
/// the hour there, off it the sun stands where it was put.
pub(super) fn drag(app: &mut App, [yaw, pitch]: [f32; 2]) -> Result<Dragged, String> {
    let day = day(app)?;
    let way = sky_edit::way(yaw, pitch);
    if let Some(hour) = day.hour_at(way).filter(|h| super::degrees_between(day.sun(*h), way) <= PATH_SNAP_DEGREES) {
        return Ok(Dragged { hour: Some(hour), sent: stand_at(app, hour)? });
    }
    let hour = app.pairing.environment.hour_now(timeline::host_clock::Instant::now());
    let clock = Clock::Still { hour: hour.clamp(0.0, sky_edit::day::HOURS) };
    let path = sky_edit::Path::Fixed { azimuth: yaw.rem_euclid(360.0), up: pitch };
    Ok(Dragged { hour: None, sent: edit(app, &Op::Day { day: Day { clock, path } })? })
}

/// A sun that was put somewhere goes along a path again.
pub(super) fn let_go(app: &mut App) -> Result<Option<Sent>, String> {
    let day = day(app)?;
    match day.path {
        sky_edit::Path::Fixed { .. } => edit(app, &Op::Day { day: Day { path: Day::default().path, ..day } }),
        sky_edit::Path::Arc { .. } => Ok(None),
    }
}

/// How the level's own sky stands to the map as it was last built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Built {
    /// The level has no sky tag to change, so the game keeps what it has.
    Never,
    /// A level of the disc: its package has the sky, and the game puts it in
    /// when it loads the level.
    Given,
    /// The map in the package has it.
    Yes,
    /// The map in the package has another, or none: building it again gives it
    /// this one.
    No,
    /// The picture is still being drawn.
    Drawing,
}

/// What the panes and the socket call.
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The sky the open level has of its own.
    pub fn level_sky(&self) -> Option<&Sky> {
        self.pairing.environment.own.sky.doc.as_ref()
    }

    /// Whether this level has a sky document that has reached its package.
    pub(crate) fn level_sky_kept(&self) -> bool {
        let sky = &self.pairing.environment.own.sky;
        sky.doc.is_some() && !sky.waits() && sky.unread.is_none()
    }

    /// The sky's picture, light and air at `hour`; the hour it stands at with
    /// none.
    pub fn level_sky_now(&self, hour: Option<f32>) -> Option<Now<'_>> {
        let own = &self.pairing.environment.own;
        let sky = own.sky.doc.as_ref()?;
        sky.drawn(hour.unwrap_or_else(|| sky.day.hour(0.0)), 0.0, own.loaded.pictures()).ok()
    }

    /// Gives the level a sky of its own, from a preset ([`sky_edit::presets`])
    /// or plain; in place of the one it has. One step of Undo.
    pub fn level_sky_start(&mut self, preset: Option<&str>) -> Result<(), String> {
        level_docs::follow(self)?;
        self.pairing.environment.own.sky.open()?;
        let sky = match preset {
            None => Sky::default(),
            Some(name) => sky_edit::presets::named(name).ok_or_else(|| {
                let names: Vec<&str> = sky_edit::presets::all().into_iter().map(|(name, _)| name).collect();
                format!("There is no sky preset {name:?}: pick one of {}", names.join(", "))
            })?,
        };
        self.level_sky_wear(sky)
    }

    /// Gives the level `sky` as its own, in place of the one it has. One step
    /// of Undo.
    pub fn level_sky_wear(&mut self, sky: Sky) -> Result<(), String> {
        level_docs::follow(self)?;
        self.pairing.environment.own.sky.open()?;
        note(self, None);
        put(self, Some(sky));
        Ok(())
    }

    /// Takes the level's own sky away: it has the light it was built with
    /// again. The pictures stay in the package, so Undo brings it back whole.
    pub fn level_sky_drop(&mut self) -> Result<(), String> {
        level_docs::follow(self)?;
        if self.pairing.environment.own.sky.open()?.is_none() {
            return Ok(());
        }
        note(self, None);
        put(self, None);
        let env = &mut self.pairing.environment;
        env.draft = Light::default().over(&env.draft);
        super::apply(self).map(drop)
    }

    /// Does `op`. A drag of one control is one step of Undo.
    pub fn level_sky_edit(&mut self, op: &Op) -> Result<(), String> {
        self.level_sky_edit_all(std::slice::from_ref(op))
    }

    /// Does all of `ops` or none, as one step of Undo.
    pub fn level_sky_edit_all(&mut self, ops: &[Op]) -> Result<(), String> {
        if let Some(fog) = self.fog_in_new_wind(ops) {
            return self.wind_change(ops, fog);
        }
        edit_all(self, ops).map(drop)
    }

    /// The same while something is dragged: all of the drag `number` is one
    /// step.
    pub(in crate::app) fn level_sky_drag(&mut self, ops: &[Op], number: u64) -> Result<(), String> {
        if let Some(fog) = self.fog_in_new_wind(ops) {
            return self.wind_change(ops, fog);
        }
        edit_as(self, ops, |_| Some(format!("{DRAG}{number}"))).map(drop)
    }

    /// The pictures the sky names and the package lacks, and why.
    pub fn level_sky_missing(&self) -> &[String] {
        &self.pairing.environment.own.loaded.missing
    }

    /// Puts the picture `from` (PNG or JPEG) in the package, for the sky to
    /// name: its backdrop, or the art on a moon, a planet or a ring. Answers
    /// the name.
    #[cfg(feature = "native")]
    pub fn level_sky_add_picture(&mut self, from: &Path) -> Result<String, String> {
        let bytes = std::fs::read(from).map_err(|e| format!("{}: {e}", from.display()))?;
        self.level_sky_take_picture(from, &bytes)
    }

    /// [`Self::level_sky_add_picture`] of a file that was read: `from` names
    /// it, `bytes` are what it holds.
    pub fn level_sky_take_picture(&mut self, from: &Path, bytes: &[u8]) -> Result<String, String> {
        let said = |e: &dyn std::fmt::Display| format!("{}: {e}", from.display());
        let picture = image::load_from_memory(bytes).map_err(|e| said(&e))?;
        let picture = picture.to_rgba8();
        let most = sky_edit::art::MAX_SIDE as u32;
        if picture.width() > most || picture.height() > most {
            return Err(said(&format!("{} x {}; a side has {most} at the most", picture.width(), picture.height())));
        }
        let mut png = Vec::new();
        picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| said(&e))?;
        keep_file(self, from, "png", &png)
    }

    /// Whether the open map was built under the sky it has now.
    pub fn level_sky_built(&self) -> Built {
        let own = &self.pairing.environment.own;
        let Some(made) = &own.made else {
            return match own.given {
                _ if own.sky.waits() && own.autosave_pending() && !own.sky_tags().is_empty() => Built::Drawing,
                true => Built::Given,
                false => Built::Never,
            };
        };
        let worn = made.worn.as_ref().map(|w| w.key.as_str());
        if own.sky.doc.is_none() {
            return if worn.is_none() { Built::Yes } else { Built::No };
        }
        match own.sky_drawn.made.as_ref().and_then(|d| d.key.as_deref()) {
            _ if worn.is_none() => Built::No,
            None => Built::Drawing,
            Some(key) if Some(key) == worn => Built::Yes,
            Some(_) => Built::No,
        }
    }

    /// What a build could not do of the sky, in its words.
    pub fn level_sky_notes(&self) -> &[String] {
        self.pairing.environment.own.sky_drawn.made.as_ref().map_or(&[], |d| &d.notes)
    }

    /// The pieces that are not drawn yet, by id: the page is reading the
    /// levels they are of.
    pub fn level_sky_reading(&self) -> &[String] {
        self.pairing.environment.own.sky_drawn.made.as_ref().map_or(&[], |d| &d.reading)
    }

    /// Why the sky's file cannot be read, or what of the level's own sky and
    /// water could not be written or drawn.
    pub fn level_sky_problem(&self) -> Option<&str> {
        let own = &self.pairing.environment.own;
        own.sky.unread.as_deref().or(own.problem())
    }

    /// Whether the World screen's Sky or Water pane is in front: Undo and Redo
    /// are the level's own light, sky and water while one is.
    pub fn level_docs_in_front(&mut self, on: bool) {
        self.pairing.environment.own.in_front = on;
    }
}

/// Where the sky's own files are kept: made when there is none yet.
pub(in crate::app) fn folder(app: &mut App) -> Result<std::path::PathBuf, String> {
    level_docs::folder(app)
}

/// Puts `bytes`, made of the file `from`, among the sky's own files. Answers
/// the name the sky calls it by: that of the same file when it is there.
pub(crate) fn keep_file(app: &mut App, from: &Path, ending: &str, bytes: &[u8]) -> Result<String, String> {
    let stem = from.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let sources = level_docs::folder(app)?;
    for name in names(&stem) {
        let at = if ending == "glb" { built::mesh_file(&sources, &name) } else { built::picture_file(&sources, &name) };
        let at = at.map_err(|e| e.to_string())?;
        match hostfs::read(&at) {
            Ok(there) if there == bytes => return Ok(name),
            Ok(_) => {}
            Err(_) => {
                content::store::write_atomic(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))?;
                // A sky that named it before it was there has it now, and so
                // does the package's item for it.
                if let Some(sky) = app.level_sky().cloned() {
                    load_pictures(app, &sky);
                    app.pairing.environment.own.sky.touch();
                }
                return Ok(name);
            }
        }
    }
    Err(format!("{}: the package has too many files of that name", from.display()))
}

/// `stem` as a file's name, then with a number after it.
fn names(stem: &str) -> impl Iterator<Item = String> {
    let plain: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ') { c } else { '-' })
        .take(56)
        .collect();
    let plain = if plain.trim().is_empty() { "picture".to_owned() } else { plain.trim().to_owned() };
    std::iter::once(plain.clone()).chain((2..=99).map(move |n| format!("{plain}-{n}")))
}

#[cfg(test)]
#[path = "level_sky_tests.rs"]
mod tests;
