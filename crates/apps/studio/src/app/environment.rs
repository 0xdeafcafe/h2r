//! The map's time of day (docs/apps/studio/light-lens.md, "Time of day"):
//! the hour, the cycle type and its speed, a sun dragged off the day's
//! path, kept per map through one store ([`EnvironmentStore`], picked by
//! [`store`]), previewed by Studio's own viewport ([`preview`]) and put on
//! the renderer's own state live. The Sky pane, The day and the viewport's sun handle
//! (`viewport::daylight`), the Sky tool (`ui::screens::world::sky`) and
//! `env.get` / `env.set` / `env.sun` (`api::environment`) call the same
//! functions here. The saved doc is `sky_light::environment::EnvDoc`,
//! which the renderer takes at every map load.
//!
//! The day's shape is the game's own: the sun where the map's world has it
//! at the hour (`native_render::day_cycle::World::sun_at`, the world from
//! the map's `wrld` tag, `app::world_tag`, [`world`]) and the moon after it
//! sets (`day_cycle::light_of`). A static hour goes out as `sun.time`
//! (or, on a game without it, the Sun strip's `render.sun` pose of
//! `sun_cycle::pose`); a cycle as `sun.time` and `sun.time.speed`, which
//! the game advances on its own ticks; a dragged sun as the Sun strip's
//! yaw and pitch; a scripted map leaves the sun to its script.
#[cfg(feature = "native")]
pub mod clusters;
#[cfg_attr(all(feature = "native", not(test)), allow(dead_code))]
pub(crate) mod level_clouds;
pub(crate) mod level_docs;
pub(crate) mod level_look;
pub mod level_roofs;
pub(crate) mod level_sky;
pub(crate) mod level_water;
#[cfg(feature = "native")]
pub mod shadows;
pub mod night;
pub(in crate::app) mod grade;
mod own_light;

use std::path::PathBuf;

use hostfs as fs;
#[cfg(feature = "native")]
use level_frame::Sun;
use native_render::day_cycle::{self, Night, World};
use native_render::sun_cycle::{self, Pose};
use serde_json::{Value, json};
pub use sky_light::environment::{CycleKind, EnvDoc, PERIOD_MAX, speed_of};
pub use sky_light::exposure::ExposureDoc;
use timeline::host_clock::Instant;

use crate::app::App;
use crate::app::light_sets;
use crate::play::engine::Lighting;
#[cfg(feature = "native")]
use crate::viewport::level::Inputs;

/// The renderer's cycle params (`native_render::hot_params`), written in
/// this process (`play::local`).
/// The clock's speed, in clock hours a second (0: the time stands).
pub const PERIOD_PARAM: &str = "sun.time.speed";
/// The time of day in clock hours (NaN: the tag's sun).
pub const START_PARAM: &str = "sun.time";

/// The time bar's presets: a name and its hour.
pub const PRESETS: [(&str, f32); 4] = [("Dawn", 6.5), ("Noon", 12.0), ("Dusk", 17.5), ("Night", 0.0)];

/// The time bar's cycle speeds: a name and the game minutes a day takes.
pub const SPEEDS: [(&str, f32); 5] =
    [("Day = 1 min", 1.0), ("Day = 6 min", 6.0), ("Day = 24 min", 24.0), ("Day = 2 h", 120.0), ("Real time", PERIOD_MAX)];

/// How close (degrees) a dragged sun must come to the day's path for the
/// time bar to take the hour there; further off, the sun is custom.
pub const PATH_SNAP_DEGREES: f32 = 3.0;

/// Plain words for a time of day and the hour each means: what `env.set`
/// takes for `time` besides a number, so "evening" is 18:30.
pub const TIME_WORDS: [(&str, f32); 14] = [
    ("dawn", 6.0),
    ("sunrise", 6.5),
    ("morning", 9.0),
    ("midday", 12.0),
    ("noon", 12.0),
    ("afternoon", 15.0),
    ("golden hour", 17.0),
    ("sunset", 17.5),
    ("evening", 18.5),
    ("dusk", 19.5),
    ("twilight", 19.5),
    ("night", 22.0),
    ("midnight", 0.0),
    ("late night", 2.0),
];

/// The hour `text` names: a word of [`TIME_WORDS`] ("evening", "at
/// dusk"), a clock (`18:30`, `6pm`, `6:30 am`) or a number of hours.
pub fn hour_of(text: &str) -> Option<f32> {
    let t = text.trim().to_lowercase();
    let t = t.strip_prefix("at ").unwrap_or(&t).trim();
    let t = t.strip_prefix("the ").unwrap_or(t).trim();
    if let Some((_, h)) = TIME_WORDS.iter().find(|(w, _)| *w == t) {
        return Some(*h);
    }
    let (clock, pm) = match (t.strip_suffix("pm"), t.strip_suffix("am")) {
        (Some(c), _) => (c.trim(), Some(true)),
        (_, Some(c)) => (c.trim(), Some(false)),
        _ => (t, None),
    };
    let (h, m) = match clock.split_once(':') {
        Some((h, m)) => (h.trim().parse::<f32>().ok()?, m.trim().parse::<f32>().ok()?),
        None => (clock.parse::<f32>().ok()?, 0.0),
    };
    if !(0.0..60.0).contains(&m) {
        return None;
    }
    let h = match pm {
        Some(_) if !(1.0..=12.0).contains(&h) => return None,
        Some(true) if h < 12.0 => h + 12.0,
        Some(false) if h == 12.0 => 0.0,
        _ => h,
    };
    let hour = h + m / 60.0;
    (0.0..=24.0).contains(&hour).then_some(hour)
}


/// The sub-panels' parameters, by name prefix: each reuses the game's own
/// dials (`play::look::dials`) whose names start so.
pub const PANELS: [(&str, &[&str]); 4] = [
    ("Sky & atmosphere", &["sky.", "atmo.", "haze."]),
    ("Clouds", &["clouds."]),
    ("Fog & rays", &["fog.", "rays.", "shafts."]),
    ("Lightmaps", &["lightmap."]),
];

/// The panel a parameter's name falls in, if any.
pub fn panel_of(name: &str) -> Option<&'static str> {
    PANELS.iter().find(|(_, prefixes)| prefixes.iter().any(|p| name.starts_with(p))).map(|(label, _)| *label)
}

/// The Sun strip's time (0 dawn, 0.5 noon, 1 dusk) of `hour`; `None` at
/// night, which the strip's arc does not reach.
pub fn strip_time(hour: f32) -> Option<f32> {
    let t = (hour - sun_cycle::SUNRISE) / (sun_cycle::SUNSET - sun_cycle::SUNRISE);
    (0.0..=1.0).contains(&t).then_some(t)
}

/// The hour of the Sun strip's time `t`.
pub fn hour_of_strip(t: f32) -> f32 {
    sun_cycle::SUNRISE + (sun_cycle::SUNSET - sun_cycle::SUNRISE) * t.clamp(0.0, 1.0)
}

/// `hour` as `HH:MM`.
pub fn clock(hour: f32) -> String {
    let m = (hour.rem_euclid(24.0) * 60.0).round() as u32 % (24 * 60);
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// The sun's path over the day: one pose an hour, 0 to 24.
pub fn path() -> Vec<(f32, Pose)> {
    (0..=24).map(|h| (h as f32, sun_cycle::pose(h as f32))).collect()
}

/// Every read and write of a map's environment. The lighting coordinator's
/// `atmosphere` tag takes the file's place by a new store and [`store`].
/// The cloud layer is not in it: it is the map's `clds` tag
/// (`app::clouds`), so a save writes no cloud fields.
pub trait EnvironmentStore {
    /// The map's saved environment; `None` when nothing is saved.
    fn load(&self, map: &str) -> Result<Option<EnvDoc>, String>;
    fn save(&self, map: &str, doc: &EnvDoc) -> Result<(), String>;
    /// Where the map's environment lives, for the section and `env.get`.
    fn place(&self, map: &str) -> String;
}

/// A JSON file a map under the data root:
/// `<root>/environment/<map>.json` (`sky_light::environment::path`), the
/// file the game reads at a map load.
pub struct FileStore {
    pub root: PathBuf,
}

impl EnvironmentStore for FileStore {
    fn load(&self, map: &str) -> Result<Option<EnvDoc>, String> {
        let file = sky_light::environment::path(&self.root, map);
        let said = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
        match fs::read_to_string(&file) {
            // A sky that does not read costs the map no time of day.
            Ok(text) => EnvDoc::parse_repairing(&text).map(|(doc, _)| Some(doc)).map_err(|e| said(&e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(said(&e)),
        }
    }

    fn save(&self, map: &str, doc: &EnvDoc) -> Result<(), String> {
        let doc = EnvDoc { clouds: Default::default(), ..doc.clone() };
        doc.check()?;
        let file = sky_light::environment::path(&self.root, map);
        content::store::write_atomic(&file, doc.to_text().as_bytes()).map_err(|e| format!("{}: {e}", file.display()))
    }

    fn place(&self, map: &str) -> String {
        sky_light::environment::path(&self.root, map).display().to_string()
    }
}

/// The store in use: a file a map under the data root's `environment`.
pub fn store(app: &App) -> Box<dyn EnvironmentStore> {
    Box::new(FileStore { root: app.data_root() })
}

/// What the section holds between frames (on `Bridge::environment`).
#[derive(Debug, Default)]
pub struct EnvState {
    #[cfg(feature = "native")]
    pub shadows: shadows::Shadows,
    /// Cluster light on the paired game (docs/apps/studio/cluster-light.md).
    #[cfg(feature = "native")]
    pub clusters: clusters::Clusters,
    /// The map the draft is of.
    pub map: Option<String>,
    /// The map's saved environment, as last read or written.
    pub saved: Option<EnvDoc>,
    /// The environment being edited; on the game once applied.
    pub draft: EnvDoc,
    /// The timeline's hour (a static hour, or the cycle's start).
    pub hour: f32,
    /// When a cycle was last put on the game, and the hour it stood at.
    pub cycle_from: Option<(Instant, f32)>,
    /// The last load, save or apply's outcome.
    pub said: Option<String>,
    /// The map's world as the preview draws it, by map and the tag
    /// document's revision ([`world`]).
    pub world: Option<((String, u64), World)>,
    /// The cloud layer the last cloud edit began on, and the number the map's
    /// newest step had then (`app::clouds::take_back`).
    #[cfg(feature = "native")]
    pub cloud_began: Option<(sky_clouds::SkyClouds, u64)>,
    /// The tool's edits in the order made, for Cmd+Z
    /// (`app::environment_undo`).
    pub history: crate::app::environment_undo::History,
    /// The map's `clds` tag as `app::clouds::find` last read it.
    #[cfg(feature = "native")]
    pub clouds_tag: Option<crate::app::clouds::CloudTag>,
    /// The map's `wrld` tag as `app::world_tag::find` last read it.
    #[cfg(feature = "native")]
    pub world_tag: Option<crate::app::world_tag::WorldTag>,
    /// The world set over the source while the open map holds no `wrld`
    /// tag (`app::world_tag::set`).
    pub world_draft: Option<sky_light::world::SkyWorld>,
    /// What of the sky the viewport last picked (the sun handle, the sky,
    /// the clouds), for the inspector's Sky panels.
    pub picked: Option<SkyPick>,
    /// The kept skies a level's bodies can be from (`app::sky_presets`).
    #[cfg(feature = "native")]
    pub sky_picker: crate::app::sky_presets::Picker,
    /// The `clouds.<field>` overrides Studio wrote to the renderer's cloud state for
    /// edits kept in the draft (`app::clouds::mirror`), reset when the map
    /// changes.
    pub cloud_live: Vec<String>,
    /// The map's cloud layer was removed (`app::clouds::remove`): the
    /// viewport draws none until Add, whatever the open map's tag still
    /// holds before its next build. Reset when the map changes.
    pub cloud_removed: bool,
    /// The clouds are hidden until ick closes or another map opens
    /// (`app::clouds::set_hidden`). The level keeps them.
    pub cloud_hidden: bool,
    /// A layer shown in place of the map's for a moment, and when it was
    /// asked for last (`app::clouds::show_now`).
    pub cloud_look: Option<(sky_clouds::SkyClouds, Instant)>,
    /// The drag on the clouds in the sky (`app::clouds_hands`).
    pub cloud_hold: Option<crate::app::clouds_hands::Held>,
    /// The map's script that moves the sun or the clouds, by map and the
    /// count of definitions read ([`scripted_by`]).
    pub scripted: Option<(String, usize, Option<String>)>,
    /// The sky tag's sun as last read, by the tag document's and the
    /// world's revisions ([`tag_sun`]).
    pub tag_sun: Option<((u64, u64), Option<([f32; 3], [f32; 3])>)>,
    /// The sky and the water the level has of its own.
    pub own: level_docs::Own,
    /// The levels that were closed, or opened again by a build, before the
    /// game was given the water as it is.
    pub(super) owed: level_docs::Owed,
}

/// What of the sky a click in the viewport picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyPick {
    Sky,
    Clouds,
    Sun,
}

impl SkyPick {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sky => "sky",
            Self::Clouds => "clouds",
            Self::Sun => "sun",
        }
    }
}

/// The script calls that move the sun or the clouds: a map whose scripts
/// call one is driven by its script in game.
pub const SCRIPT_CALLS: [&str; 9] = [
    "time_of_day_set",
    "time_of_day_speed",
    "time_of_day_fade",
    "sun_set",
    "sun_sweep",
    "sun_strength",
    "sun_reset",
    "cloud_cover_set",
    "cloud_cover_fade",
];

/// The first of the map's scripts (as the Scripts tool read them) that
/// calls one of [`SCRIPT_CALLS`], by name; read again when the map or its
/// definitions change.
pub fn scripted_by(app: &mut App) -> Option<String> {
    let (map, count, found) = {
        let Ok(l) = app.scripts_loaded() else { return None };
        let key = (l.map.clone(), l.entries.len());
        if let Some((m, n, found)) = &app.pairing.environment.scripted
            && (m, n) == (&key.0, &key.1)
        {
            return found.clone();
        }
        let calls = |source: &str| {
            SCRIPT_CALLS.iter().any(|c| {
                source.match_indices(c).any(|(i, _)| {
                    let after = source[i + c.len()..].chars().next();
                    source[..i].ends_with('(') && !after.is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
                })
            })
        };
        let found = l.entries.iter().find(|e| calls(&e.source.source)).map(|e| e.source.name.clone());
        (key.0, key.1, found)
    };
    app.pairing.environment.scripted = Some((map, count, found.clone()));
    found
}

/// What the clock and the tool's foot say while the draft differs from
/// what is saved: the change is live in the picture and in no file.
pub const UNSAVED: &str = "Preview \u{b7} unsaved";

impl EnvState {
    /// Whether the draft's time of day differs from what is saved (the
    /// draft's cloud fields are the `clds` tag's, saved by `app::clouds`,
    /// and the package it names is the save's, not an edit).
    pub fn dirty(&self) -> bool {
        let timed = |d: &EnvDoc| EnvDoc { clouds: Default::default(), package: None, ..d.clone() };
        // The file is as the game reads it, which leaves out what the level's
        // own sky puts in its tag.
        let draft = level_sky::for_game(&self.own, timed(&self.draft));
        self.saved.as_ref().map_or(!draft.same_file(&EnvDoc::default()), |s| !timed(s).same_file(&draft))
    }

    /// The cloud layer's draft over its source while the open map holds no
    /// `clds` tag (`app::clouds`, [`Wrote::Draft`](crate::app::clouds::Wrote)):
    /// the item whose source it saves into. `None` with no such draft, or
    /// with the tag in the open map (an ordinary tag edit, the map's own).
    /// Counted apart from the time of day ([`EnvState::dirty`]): the
    /// unsaved-edits list (`app::pending_edits`) and the tool's header ask
    /// about it on its own.
    #[cfg(feature = "native")]
    pub fn cloud_draft(&self) -> Option<&crate::app::sky_tags::Item> {
        let t = self.clouds_tag.as_ref().filter(|t| t.doc.is_none() && self.map.as_ref() == Some(&t.map))?;
        t.item.as_ref().filter(|_| !self.draft.clouds.is_empty())
    }

    /// The world's draft over its source while the open map holds no
    /// `wrld` tag (`app::world_tag::set`): the item whose source it saves
    /// into, as [`EnvState::cloud_draft`] is for the clouds.
    #[cfg(feature = "native")]
    pub fn world_source_draft(&self) -> Option<&crate::app::sky_tags::Item> {
        self.world_draft?;
        let t = self.world_tag.as_ref().filter(|t| t.doc.is_none() && self.map.as_ref() == Some(&t.map))?;
        t.item.as_ref()
    }

    /// Whether anything of the map's environment is unsaved: the time of
    /// day, or a cloud or world draft over its source.
    pub fn any_unsaved(&self) -> bool {
        // The browser edits no cloud tag and no world tag.
        #[cfg(not(feature = "native"))]
        let drafts = false;
        #[cfg(feature = "native")]
        let drafts = self.cloud_draft().is_some() || self.world_source_draft().is_some();
        self.dirty() || drafts
    }

    /// Whether the environment is saved, from the real comparison: a live
    /// change reads [`UNSAVED`] even where a saved file exists.
    pub fn status_word(&self) -> &'static str {
        if self.dirty() {
            UNSAVED
        } else if self.saved.is_some() {
            "Saved"
        } else {
            "The game's own"
        }
    }

    /// The hour the game's sun stands at, as Studio reckons it: a running
    /// cycle's from when it was put on the game, else the timeline's.
    pub fn hour_now(&self, now: Instant) -> f32 {
        match (self.draft.kind, self.cycle_from) {
            (CycleKind::Cycle, Some((at, from))) => {
                sun_cycle::hour_at(from, self.draft.period_minutes, now.duration_since(at).as_secs_f32())
            }
            _ => self.hour,
        }
    }

    /// Where the sun stands now in the draft: the sky's own, an hour of
    /// the day, or a dragged sun's angles.
    pub fn sun_at(&self, now: Instant) -> SunAt {
        match self.draft.kind {
            CycleKind::Scripted => SunAt::Own,
            CycleKind::Cycle => SunAt::Hour(self.hour_now(now)),
            CycleKind::Static => match (self.draft.sun, self.draft.hour) {
                (Some(a), _) => SunAt::Angles(a),
                (None, Some(h)) => SunAt::Hour(h),
                (None, None) => SunAt::Own,
            },
        }
    }

    /// Whether the cycle runs (the bar's Play).
    pub fn playing(&self) -> bool {
        self.draft.kind == CycleKind::Cycle
    }

    /// Takes `doc` as the draft, the timeline at its hour.
    fn take(&mut self, doc: EnvDoc) {
        self.hour = match doc.kind {
            CycleKind::Cycle => doc.start_hour,
            _ => doc.hour.unwrap_or(12.0),
        };
        self.cycle_from = (doc.kind == CycleKind::Cycle).then(|| (Instant::now(), self.hour));
        self.draft = doc;
    }
}

/// Where the sun stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SunAt {
    /// The sky tag's own sun (retail).
    Own,
    /// Where the map's world has it at this clock hour.
    Hour(f32),
    /// Dragged off the day's path: `[yaw, pitch]`, degrees.
    Angles([f32; 2]),
}

/// The direction toward a sun of `[yaw, pitch]` degrees (z up, yaw about z
/// from +x), as the game's `sun.yaw` and `sun.pitch` have it.
pub fn dir_of([yaw, pitch]: [f32; 2]) -> [f32; 3] {
    native_render::sun_live::sun_direction(yaw.to_radians(), pitch.to_radians())
}

/// The `[yaw, pitch]` degrees of a direction, yaw 0 to 360.
pub fn angles_of(d: [f32; 3]) -> [f32; 2] {
    let (yaw, pitch) = day_cycle::angles(d);
    [yaw.to_degrees().rem_euclid(360.0), pitch.to_degrees()]
}

/// The angle between two directions, degrees.
pub fn degrees_between(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let len = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    (dot / (len(a) * len(b))).clamp(-1.0, 1.0).acos().to_degrees()
}

/// The map's world from the `content/sky` package's `wrld` tag item that
/// takes the map (`app::world_tag::of_package`), the tag the game's map
/// load puts in force (`game_core::sky_tag_store`): else a planet whose
/// noon sun is the sky tag's. With a session, [`world`] reads the tag as
/// Studio edits it.
#[cfg(feature = "native")]
pub fn world_of_map(map: &str) -> World {
    crate::app::world_tag::of_package(map).map_or_else(World::default, |w| world_of(&w))
}

/// The renderer's world for a `wrld` tag's world (`game_core::sky_tag_store::world_of`).
pub fn world_of(s: &sky_light::world::SkyWorld) -> World {
    use day_cycle::Kind as K;
    let kind = match s.kind {
        sky_light::world::WorldKind::Planet => K::Planet,
        sky_light::world::WorldKind::Ring => K::Ring,
        sky_light::world::WorldKind::Fixed => K::Fixed,
    };
    let d = World::of_kind(kind);
    World {
        kind,
        latitude: s.latitude,
        tilt: s.tilt.or(d.tilt),
        day: s.day.unwrap_or(d.day),
        day_length_hours: s.day_length_hours.unwrap_or(d.day_length_hours),
        axis: s.axis,
        ring_shadow: s.ring_shadow,
        ring_width: s.ring_width.unwrap_or(d.ring_width),
    }
}

/// The map's world: its `wrld` tag as Studio edits it
/// (`app::world_tag::world_now`), else a planet whose noon sun is the sky
/// tag's. Read again when the map or the tag document changes.
pub fn world(app: &mut App) -> World {
    let key = (light_sets::map_of(app).unwrap_or_default(), app.tags.rev());
    if let Some((k, w)) = &app.pairing.environment.world
        && *k == key
    {
        return *w;
    }
    #[cfg(not(feature = "native"))]
    let w = World::default();
    #[cfg(feature = "native")]
    let w = crate::app::world_tag::world_now(app).map_or_else(World::default, |s| world_of(&s));
    app.pairing.environment.world = Some((key, w));
    w
}

/// Puts the map's world in force in the renderer (`day_cycle::set_world`),
/// when it is not already: the sun, the moon and the stars turn on it at
/// the next frame, with no game. Called once a frame and by each edit of
/// the world ([`world_tag::set`](crate::app::world_tag::set)). Nothing
/// is put in force while no map holds the environment.
pub fn sync_world(app: &mut App) {
    if app.pairing.environment.map.is_none() {
        return;
    }
    let w = world(app);
    if day_cycle::world() != w {
        day_cycle::set_world(Some(w));
    }
}

/// The time bar's day lengths: [`SPEEDS`], with Real time the map's world's
/// day (`wrld` `day_length_hours`, or its kind's), at most [`PERIOD_MAX`].
pub fn speeds(app: &mut App) -> [(&'static str, f32); 5] {
    let day = (world(app).day_length_hours * 60.0).clamp(1.0, PERIOD_MAX);
    let mut out = SPEEDS;
    out[4].1 = day;
    out
}

/// The sky tag's sun: toward it, and its colour. The document's live sky
/// (`ui::sky::live_atmosphere`), else the scene's; `None` with no sky.
/// Read again only when the tag document or the world changes.
pub fn tag_sun(app: &mut App) -> Option<([f32; 3], [f32; 3])> {
    let key = (app.tags.rev(), app.session.world_rev());
    if let Some((k, sun)) = app.pairing.environment.tag_sun
        && k == key
    {
        return sun;
    }
    let live = crate::ui::sky::live_atmosphere(&app.tags);
    let sun = live
        .as_ref()
        .and_then(|a| a.sun.as_ref())
        .or_else(|| app.session.scene().and_then(|s| s.atmosphere.sun.as_ref()))
        .map(|sun| (sun.direction, sun.color));
    app.pairing.environment.tag_sun = Some((key, sun));
    sun
}

/// The time of day (the Environment's draft, which the bar drives), the
/// sky tag's sun, the map's cloud layer and the Lighting the game would
/// start under.
#[cfg(feature = "native")]
pub(crate) fn level_inputs(app: &mut App, now: Instant) -> Inputs {
    let sun_of = |at: SunAt| match at {
        SunAt::Own => Sun::Own,
        SunAt::Hour(h) => Sun::Hour(h),
        SunAt::Angles(a) => Sun::Angles(a),
    };
    let sun = sun_of(app.pairing.environment.sun_at(now));
    let tag_sun = tag_sun(app).map(|(dir, _)| dir);
    // The layer in force: `clouds::sync` makes it the panels' layer.
    // The loaded layer, not `sky_clouds::get` (which has the render
    // overrides over it): the frame puts the look's layer back in the
    // global state (`Look::put_in_force`), and the overrides, which the
    // renderer applies itself, must not be written into it.
    let clouds = sky_clouds::loaded();
    let painted = sky_clouds::painted();
    let lighting = match app.pairing.engine.lighting_shown() {
        Lighting::Retail => native_render::Lighting::Retail,
        Lighting::Dynamic => native_render::Lighting::Dynamic,
    };
    // The Sun strip (`world.sun`) is the game's `render.sun` under
    // Dynamic: once set, the Draft takes the same sun, so both pictures
    // stand under one clock (docs/apps/studio/game-view.md, "Sun").
    let live = &app.pairing.engine.sun;
    let (sun, sun_scale) = if lighting == native_render::Lighting::Dynamic && live.touched {
        let at = if live.by_time {
            Sun::Hour(crate::play::sun::time_to_hours(live.time))
        } else {
            Sun::Angles([live.yaw, live.pitch])
        };
        (at, live.scale)
    } else {
        (sun, 1.0)
    };
    // A look that is pointed at has a light of its own, and the lighting that
    // giving it to the level chooses.
    let looked = app.pairing.environment.own.look().map(|look| (look.light, look.own_light));
    let own_light = looked.map_or(app.pairing.environment.draft.own_light, |(_, own)| own);
    let (sun, sun_scale, lighting) = looked.map_or((sun, sun_scale, lighting), |((at, strength), _)| {
        (sun_of(at), strength, native_render::Lighting::Dynamic)
    });
    let dressing = app.pairing.environment.own.dressing();
    let air = app.level_haze();
    Inputs { sun, sun_scale, tag_sun, clouds, own_light, painted, lighting, look: app.lighting, dressing, air }
}

/// The sun's direction for `at` on `world` with the tag's sun `tag`.
pub fn sun_dir(world: &World, tag: [f32; 3], at: SunAt) -> [f32; 3] {
    match at {
        SunAt::Own => tag,
        SunAt::Hour(h) => native_render::sky_bodies::sun_at(world, tag, h).0,
        SunAt::Angles(a) => dir_of(a),
    }
}

/// The hour at which the map's world puts the sun nearest `dir`, when
/// that is within [`PATH_SNAP_DEGREES`]; `None` off the day's path (and
/// on a fixed world, whose sun never moves, for any sun but the tag's).
pub fn hour_on_path(world: &World, tag: [f32; 3], dir: [f32; 3]) -> Option<f32> {
    let off = |h: f32| degrees_between(native_render::sky_bodies::sun_at(world, tag, h).0, dir);
    // Every five minutes, then a third of a minute about the best.
    let mut best = (0.0f32, f32::MAX);
    for i in 0..288 {
        let h = i as f32 / 12.0;
        let d = off(h);
        if d < best.1 {
            best = (h, d);
        }
    }
    for i in -15..=15 {
        let h = (best.0 + i as f32 / 180.0).rem_euclid(24.0);
        let d = off(h);
        if d < best.1 {
            best = (h, d);
        }
    }
    (best.1 <= PATH_SNAP_DEGREES).then_some(best.0)
}

/// The moon's light in Studio's preview over the sun's: enough to see by
/// and to show its direction (the game's is `moon.strength`, 1/25, over a
/// night floor its exposure lifts).
pub const PREVIEW_MOON: f32 = 0.3;
/// The open sky's light at night over the day's, in the preview.
pub const PREVIEW_NIGHT: f32 = 0.14;
/// A low sun's tint and the twilight's.
const WARM: [f32; 3] = [1.0, 0.62, 0.38];

/// What Studio's viewport draws a time of day with
/// (`scenario_edit::render::DayLight`): each a ratio over the tag's own
/// sun, so at the tag's sun, at full strength and with no cloud set, the
/// picture is the map's exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preview {
    /// Toward the light that casts: the sun, or the moon at night.
    pub to_light: [f32; 3],
    /// Toward the true sun.
    pub to_sun: [f32; 3],
    /// The moon, when it casts.
    pub moon: Option<[f32; 3]>,
    /// The casting light's colour and strength over the tag's sun's.
    pub light: [f32; 3],
    /// The open sky's light over the tag's.
    pub ambient: [f32; 3],
    /// The painted sky's colour over the tag's.
    pub sky: [f32; 3],
    /// How much of the sun nothing in the sky hides.
    pub seen: f32,
    /// The tag's sun.
    pub tag: [f32; 3],
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// A sun at `elevation` degrees: its light's tint (warm near the horizon).
fn sun_tint(elevation: f32) -> [f32; 3] {
    mix3([1.0; 3], WARM, 1.0 - day_cycle::smoothstep(2.0, 20.0, elevation))
}

/// The open sky's light with the sun at `elevation` degrees: full by day,
/// warm at twilight, and dim at night.
fn sky_light(elevation: f32, night: &Night) -> [f32; 3] {
    let level = PREVIEW_NIGHT + (1.0 - PREVIEW_NIGHT) * day_cycle::smoothstep(-10.0, 8.0, elevation);
    let twilight = day_cycle::smoothstep(-8.0, 0.0, elevation) * (1.0 - day_cycle::smoothstep(4.0, 18.0, elevation));
    let tint = mix3([1.0; 3], WARM, 0.6 * twilight);
    let tint = mix3(tint, night.colour, 1.0 - day_cycle::smoothstep(-12.0, -2.0, elevation));
    tint.map(|c| c * level)
}

/// The preview for the sun at `at` on `world`, the tag's sun `tag`, the
/// sun's `strength` and the cloud `cover` (now, and the cover the map's
/// lighting was baked under; each 0 to 1) when they differ: the light
/// moves by the cover's weather (`clouds::Weather::change`) and the sky
/// greys as the cover grows. `None` when nothing differs from the map's
/// own.
pub fn preview(world: &World, night: &Night, tag: [f32; 3], at: SunAt, strength: f32, cover: Option<(f32, f32)>) -> Option<Preview> {
    if at == SunAt::Own && cover.is_none() && (strength - 1.0).abs() < 1e-6 {
        return None;
    }
    // Under the 3D sky with a ring, the ring's day carries the sun and turns
    // the bodies (`sky_bodies::sun_at`), as in game.
    let (sun, visible, moon, hours) = match at {
        SunAt::Own => (tag, 1.0, None, None),
        SunAt::Hour(h) => {
            let (s, v) = native_render::sky_bodies::sun_at(world, tag, h);
            (s, v, native_render::sky_bodies::moon_at(world, tag, h, night.offset, native_render::sun_live::orbit_days()), Some(h))
        }
        SunAt::Angles(a) => {
            let s = dir_of(a);
            (s, 1.0, Some(s.map(|c| -c)), None)
        }
    };
    let visible = native_render::sky_bodies::eclipse(sun, visible, hours, native_render::sun_live::orbit_days());
    let light = day_cycle::light_of(sun, visible, moon, night, night.strength_on(world));
    let elevation = day_cycle::angles(sun).1.to_degrees();
    let tag_elevation = day_cycle::angles(tag).1.to_degrees();
    let ratio = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| a[i] / b[i].max(1e-3)) };
    let mut colour = match light.moon {
        Some(c) => c.map(|c| c * PREVIEW_MOON * light.weight / night.strength_on(world).max(1e-6)),
        None => ratio(sun_tint(elevation), sun_tint(tag_elevation)).map(|c| c * light.weight),
    }
    .map(|c| c * strength);
    let mut ambient = ratio(sky_light(elevation, night), sky_light(tag_elevation, night));
    let mut sky = ambient;
    if let Some((c, built)) = cover {
        let w = crate::app::clouds::Weather::change(built, c);
        colour = std::array::from_fn(|i| colour[i] * w.sun * w.tint[i]);
        ambient = std::array::from_fn(|i| ambient[i] * w.ambient[i]);
        let grey = 0.8 * (c.clamp(0.0, 1.0) - built.clamp(0.0, 1.0)).max(0.0);
        sky = mix3(sky, [luminance(sky) * 0.8; 3], grey);
        sky = sky.map(|v| v * luminance(w.ambient));
    }
    Some(Preview { to_light: light.to_light, to_sun: sun, moon: light.moon.map(|_| light.to_light), light: colour, ambient, sky, seen: light.seen, tag })
}

/// The preview of the draft now, for the viewport: `None` with no sky
/// sun or nothing changed.
pub fn preview_now(app: &mut App, now: Instant) -> Option<Preview> {
    let (tag, _) = tag_sun(app)?;
    let w = world(app);
    let env = &app.pairing.environment;
    let (at, strength) = (env.sun_at(now), env.draft.strength);
    #[cfg(not(feature = "native"))]
    let cover = None;
    #[cfg(feature = "native")]
    let cover = crate::app::clouds::cover_over_built(app).filter(|(c, built)| (c - built).abs() > 1e-6);
    preview(&w, &day_cycle::night(), tag, at, strength, cover)
}

/// The sky the page's own picture shows over the level now: the ready-made
/// look that is pointed at, else the level's own.
#[cfg(any(test, not(feature = "native")))]
fn picture_sky(app: &App, now: Instant) -> Option<sky_edit::Now<'_>> {
    let looked = app.pairing.environment.own.look().map(|look| &*look.sky);
    let looked = looked.and_then(|sky| sky.drawn(sky.day.hour(0.0), 0.0, sky_edit::Pictures::default()).ok());
    looked.or_else(|| app.level_sky_now(Some(app.pairing.environment.hour_now(now).rem_euclid(24.0))))
}

/// The light that sky gives the level's clouds, and the way to its sun or
/// moon. `None` under the map's own sky, and under one that leaves the level
/// its light.
#[cfg(any(test, not(feature = "native")))]
pub(crate) fn picture_clouds_light(app: &App, now: Instant) -> Option<([f32; 3], sky_light::own_light::OwnLight)> {
    let own = &app.pairing.environment.own;
    if own.look().map(|look| &*look.sky).or_else(|| app.level_sky())?.light.keeps_level {
        return None;
    }
    level_sky::given_by(&picture_sky(app, now)?)
}

/// The light the page's own picture shows the level in now: the sky's the
/// level has of its own, else the time of day over the map's. `None` for the
/// light the level is modelled in.
#[cfg(any(test, not(feature = "native")))]
pub(crate) fn picture_light(app: &mut App, now: Instant) -> Option<scenario_edit::render::DayLight> {
    use scenario_edit::render::{AMBIENT_SHARE, DayLight, SUN_SHARE};
    if let Some(sky) = picture_sky(app, now) {
        let light = sky.light();
        let lamp = light.casts();
        return Some(DayLight {
            to_light: lamp.map_or([0.0, 0.0, 1.0], |l| l.way),
            light: lamp.map_or([0.0; 3], |l| l.colour.map(|c| c / SUN_SHARE)),
            tag_to_sun: [0.0, 0.0, 1.0],
            ambient: light.above.map(|c| c / AMBIENT_SHARE),
            sky: [1.0; 3],
        });
    }
    let p = preview_now(app, now)?;
    Some(DayLight { to_light: p.to_light, light: p.light, tag_to_sun: p.tag, ambient: p.ambient, sky: p.sky })
}

/// The map the environment is kept for (the open level, else the paired
/// game's), with its saved doc read once it changes. A new map seeds the
/// renderer's state: its `sky-light` item (the atmosphere's look), its
/// saved time of day and its world.
pub fn ensure(app: &mut App) -> Result<String, String> {
    let map = light_sets::map_of(app).ok_or("no level open and no game paired: the environment is kept per map")?;
    if app.pairing.environment.map.as_deref() != Some(map.as_str()) {
        // The draft's cloud overrides were for the last map.
        #[cfg(feature = "native")]
        crate::app::clouds::reset_live(app);
        // The cloud layer is the map's `clds` tag (`app::clouds`), not the
        // file's: a file's cloud fields are dropped.
        let saved = store(app).load(&map).map(|s| s.map(|d| EnvDoc { clouds: Default::default(), ..d }));
        let env = &mut app.pairing.environment;
        env.map = Some(map.clone());
        #[cfg(feature = "native")]
        {
            env.cloud_began = None;
            env.clouds_tag = None;
            env.world_tag = None;
        }
        env.cloud_look = None;
        env.cloud_hold = None;
        env.cloud_removed = false;
        env.cloud_hidden = false;
        env.history.clear();
        env.world_draft = None;
        env.world = None;
        env.picked = None;
        match saved {
            Ok(s) => {
                env.saved = s.clone();
                env.take(s.unwrap_or_default());
                env.said = None;
            }
            Err(why) => {
                env.saved = None;
                env.take(EnvDoc::default());
                env.said = Some(why);
            }
        }
        #[cfg(feature = "native")]
        seed_look(&map);
        put(app);
        sync_world(app);
        // A sky saved as a pick and edits is made into bodies from the open
        // level's sky (a view of the selection: no undo step). With no level
        // survey yet, the bodies stay as the map's load put them.
        #[cfg(feature = "native")]
        let _ = super::sky3d::materialize(app);
    }
    // The level's own sky decides its light; a level with no document open
    // here has none.
    let _ = level_docs::follow(app);
    Ok(map)
}

/// Puts a newly opened map's sky light in force in the renderer: the item
/// that takes it (`level_light::sky_light_package`).
#[cfg(feature = "native")]
fn seed_look(map: &str) {
    static LOADS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    if let Some(dir) = crate::play::look::sky_dir_here() {
        let generation = LOADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        level_light::sky_light_package::ensure_in(map, generation, dir);
        // The saved file's cloud fields are not the layer (`ensure` drops
        // them from the draft): none stays over the layer as a render
        // override Studio's panels do not show.
        level_light::sky_light_package::drop_start_clouds();
    }
}

/// What [`apply`] sent: the params and the sun call, by name.
#[derive(Debug, Default, PartialEq)]
pub struct Sent {
    pub params: Vec<(String, Option<f64>)>,
    /// The `render.sun` yaw, pitch and scale, or `reset`.
    pub sun: Option<Value>,
    /// Lighting Dynamic was chosen to draw the live sun.
    pub lighting: bool,
}

impl Sent {
    /// Sets the renderer's parameter `name` and notes it.
    fn param(&mut self, e: &mut crate::play::engine::Engine, name: &str, v: Option<f64>) {
        e.set_param(name, v);
        self.params.push((name.to_owned(), v));
    }

    /// The sun's strength, when it differs from the strip's.
    fn strength(&mut self, e: &mut crate::play::engine::Engine, strength: f32) {
        if (e.sun.scale - strength).abs() > 1e-6 {
            e.sun.set_scale(strength);
            self.sun = Some(json!({"scale": strength}));
        }
    }

    /// A dragged sun: the Sun strip's yaw and pitch (which stop the game's
    /// clock) and the strength.
    fn angles(&mut self, e: &mut crate::play::engine::Engine, yaw: f32, pitch: f32, strength: f32) {
        e.sun.set_yaw(yaw);
        e.sun.set_pitch(pitch);
        e.sun.set_scale(strength);
        self.sun = Some(json!({"yaw": e.sun.yaw, "pitch": e.sun.pitch, "scale": e.sun.scale}));
    }

    /// Lighting Dynamic, which draws the live sun, chosen when it is not.
    fn dynamic(&mut self, e: &mut crate::play::engine::Engine) {
        if e.lighting != Some(Lighting::Dynamic) {
            e.choose_lighting(Lighting::Dynamic);
            self.lighting = true;
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "params": self.params.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>(),
            "sun": self.sun,
            "lighting": self.lighting.then_some("dynamic"),
        })
    }
}

/// Puts the draft in force on the renderer's own state: a static hour as
/// the clock's time (the sky's own sun when none), a cycle as its two
/// params, a scripted map's cycle off with the sun left alone. The sun and
/// the cycle draw under Lighting Dynamic, which is chosen when it is not.
pub fn apply(app: &mut App) -> Result<Sent, String> {
    let mut sent = put(app);
    if app.pairing.environment.draft.kind != CycleKind::Scripted {
        sent.dynamic(&mut app.pairing.engine);
    }
    Ok(sent)
}

/// [`apply`] without choosing the lighting: what a map's open puts in
/// force from its saved environment.
fn put(app: &mut App) -> Sent {
    let doc = app.pairing.environment.draft.clone();
    let mut sent = Sent::default();
    let e = &mut app.pairing.engine;
    match doc.kind {
        CycleKind::Static => match doc.hour {
            _ if doc.sun.is_some() => {
                let [yaw, pitch] = doc.sun.unwrap_or_default();
                sent.param(e, PERIOD_PARAM, None);
                sent.angles(e, yaw, pitch, doc.strength);
            }
            Some(h) => {
                sent.param(e, PERIOD_PARAM, None);
                sent.param(e, START_PARAM, Some(f64::from(h)));
                follow_hour(e, h);
                sent.strength(e, doc.strength);
            }
            None => {
                sent.param(e, PERIOD_PARAM, None);
                sent.param(e, START_PARAM, None);
                e.sun.reset();
                sent.sun = Some(json!({"reset": true}));
            }
        },
        CycleKind::Cycle => {
            sent.param(e, START_PARAM, Some(f64::from(doc.start_hour)));
            sent.param(e, PERIOD_PARAM, Some(speed_of(doc.period_minutes)));
            sent.strength(e, doc.strength);
        }
        CycleKind::Scripted => sent.param(e, PERIOD_PARAM, None),
    }
    // The map's sky: the original, or the 3D sky and its bodies.
    night::put(e, &mut sent, &doc.night);
    own_light::put(e, &mut sent, doc.own_light);
    grade::put(e, &mut sent, doc.grade);
    #[cfg(feature = "native")]
    {
        super::sky3d::put(&doc);
        super::sky3d::sync_air(app);
    }
    let env = &mut app.pairing.environment;
    env.cycle_from = (doc.kind == CycleKind::Cycle).then(|| (Instant::now(), doc.start_hour));
    sent
}

/// Whether anything in the Light and Sky panels is set away from the game's
/// own: a dial, the live sun, a lighting chosen, or a draft that moves the
/// sun off the sky's own (what Reset to game would clear).
pub fn overridden(app: &App) -> bool {
    let e = &app.pairing.engine;
    let d = &app.pairing.environment.draft;
    e.lighting.is_some()
        || e.sun.touched
        || any_dial_set()
        || !d.night.is_empty()
        || d.exposure != Default::default()
        || d.grade != Default::default()
        || d.kind == CycleKind::Cycle
        || d.hour.is_some()
        || d.sun.is_some()
        || (d.strength - 1.0).abs() > 1e-6
}

fn any_dial_set() -> bool {
    crate::play::local::hub().params().iter().any(|p| p.set)
}

/// Reset to game: every sun, sky, cloud and lighting setting back at the
/// game's own, here and on the game Studio started. The draft's time, sun
/// and strength go back to the sky's own (the sky choice and the saved file
/// stay); the renderer dials, the cloud overrides, the live sun and the
/// lighting choice are cleared, and each reset is sent to the game as the
/// change it is. A fresh game then looks as the game does.
pub fn reset_to_game(app: &mut App) {
    #[cfg(feature = "native")]
    crate::app::clouds::clear_overrides(app);
    app.pairing.engine.reset_to_game();
    let env = &mut app.pairing.environment;
    let mut doc = env.draft.clone();
    if doc.kind == CycleKind::Cycle {
        doc.kind = CycleKind::Static;
    }
    doc.hour = None;
    doc.sun = None;
    doc.strength = 1.0;
    doc.clouds.clear();
    doc.night.clear();
    doc.exposure = Default::default();
    doc.grade = Default::default();
    env.take(doc);
    env.said = Some("Reset to the game's own light".into());
    // A sky of the level's own is its light, not a setting over it.
    level_sky::settle(app, false);
    sync_world(app);
}

/// Moves the timeline to `hour`: a static map's sun stands there, a
/// cycle carries on from there. Live in the renderer's state at once (only
/// the clock's time goes out: a drag sends one a frame). Refused for a
/// scripted map, whose sun is its script's.
pub fn set_hour(app: &mut App, hour: f32) -> Result<Option<Sent>, String> {
    let hour = hour.clamp(0.0, 24.0);
    if level_sky::decides(app) {
        return level_sky::stand_at(app, hour);
    }
    if app.pairing.environment.draft.kind != CycleKind::Scripted {
        super::environment_undo::note_draft(app);
    }
    let env = &mut app.pairing.environment;
    let kind = env.draft.kind;
    match kind {
        CycleKind::Scripted => return Err("this scenario's sun is its script's (cycle scripted)".into()),
        CycleKind::Cycle => {
            env.draft.start_hour = hour;
            env.cycle_from = Some((Instant::now(), hour));
        }
        CycleKind::Static => env.draft.hour = Some(hour),
    }
    env.draft.sun = None;
    env.hour = hour;
    let mut sent = Sent::default();
    let e = &mut app.pairing.engine;
    sent.param(e, START_PARAM, Some(f64::from(hour)));
    if kind == CycleKind::Static {
        follow_hour(e, hour);
    }
    sent.dynamic(e);
    Ok(Some(sent))
}

/// A static hour takes over a sun the Sun strip holds (a custom sun's
/// angles, or its own time): the strip's sun is what the Draft draws once
/// touched ([`level_inputs`]), so it follows the bar.
fn follow_hour(e: &mut crate::play::engine::Engine, hour: f32) {
    if e.sun.touched {
        e.sun.set_time(hour / 24.0);
    }
}

pub const STRENGTH_IS_THE_SKYS: &str = "this level has a sky of its own, which has the sun's strength: change that (sun.strength)";

/// Whether the level's sun and clock are its own sky's (`level_sky`).
pub fn own_sky(app: &App) -> bool {
    level_sky::decides(app)
}

/// The clock of a level with a sky of its own, as one step of Undo: whether
/// it runs, the hour it stands at or runs from, and how long its day is. What
/// is not given stays.
pub fn set_clock(app: &mut App, kind: Option<CycleKind>, hour: Option<f32>, minutes: Option<f32>) -> Result<Option<Sent>, String> {
    let runs = match kind {
        None => None,
        Some(CycleKind::Static) => Some(false),
        Some(CycleKind::Cycle) => Some(true),
        Some(CycleKind::Scripted) => return Err(level_sky::NO_SCRIPT.into()),
    };
    level_sky::set_clock(app, runs, hour, minutes)
}

/// The cycle type, kept in the draft and put on the game.
pub fn set_kind(app: &mut App, kind: CycleKind) -> Result<Option<Sent>, String> {
    if level_sky::decides(app) {
        return match kind {
            CycleKind::Static => level_sky::run(app, false),
            CycleKind::Cycle => level_sky::run(app, true),
            CycleKind::Scripted => Err(level_sky::NO_SCRIPT.into()),
        };
    }
    super::environment_undo::note_draft(app);
    let env = &mut app.pairing.environment;
    env.draft.kind = kind;
    env.hour = match kind {
        CycleKind::Cycle => env.draft.start_hour,
        _ => env.draft.hour.unwrap_or(env.hour),
    };
    env.cycle_from = (kind == CycleKind::Cycle).then(|| (Instant::now(), env.hour));
    apply(app).map(Some)
}

/// What a sun drag did: the hour the bar took when the sun is on the
/// day's path, else none (a custom sun), and what went to the game.
#[derive(Debug, Default, PartialEq)]
pub struct Dragged {
    pub hour: Option<f32>,
    pub sent: Option<Sent>,
}

/// Moves the sun to `[yaw, pitch]` degrees (the viewport's sun handle,
/// `env.sun`). On the map's day path (within [`PATH_SNAP_DEGREES`]) the
/// time bar takes the hour there ([`set_hour`]); off it the sun stands
/// there as a custom sun (static, the cycle paused) until Reset
/// ([`reset_sun`]). Refused for a scripted map.
pub fn set_sun(app: &mut App, yaw: f32, pitch: f32) -> Result<Dragged, String> {
    if app.pairing.environment.draft.kind == CycleKind::Scripted {
        return Err("this scenario's sun is its script's (cycle scripted)".into());
    }
    if !(yaw.is_finite() && pitch.is_finite()) {
        return Err("yaw and pitch are degrees".into());
    }
    let pitch = pitch.clamp(-90.0, 90.0);
    if level_sky::decides(app) {
        return level_sky::drag(app, [yaw, pitch]);
    }
    super::environment_undo::note_draft(app);
    let dir = dir_of([yaw, pitch]);
    let w = world(app);
    if let Some((tag, _)) = tag_sun(app)
        && let Some(h) = hour_on_path(&w, tag, dir)
    {
        return set_hour(app, h).map(|sent| Dragged { hour: Some(h), sent });
    }
    let env = &mut app.pairing.environment;
    if env.draft.kind == CycleKind::Cycle {
        let now = env.hour_now(Instant::now());
        env.draft.kind = CycleKind::Static;
        env.draft.hour = Some(now);
        env.hour = now;
        env.cycle_from = None;
    }
    env.draft.sun = Some([yaw.rem_euclid(360.0), pitch]);
    let strength = app.pairing.environment.draft.strength;
    let mut sent = Sent::default();
    let e = &mut app.pairing.engine;
    sent.param(e, PERIOD_PARAM, None);
    sent.angles(e, yaw.rem_euclid(360.0), pitch, strength);
    sent.dynamic(e);
    Ok(Dragged { hour: None, sent: Some(sent) })
}

/// Drops a custom sun: the sun goes back to the time bar's hour.
pub fn reset_sun(app: &mut App) -> Result<Option<Sent>, String> {
    if level_sky::decides(app) {
        return level_sky::let_go(app);
    }
    let env = &mut app.pairing.environment;
    env.draft.sun = None;
    let hour = env.hour;
    if env.draft.kind == CycleKind::Scripted {
        return Ok(None);
    }
    set_hour(app, hour)
}

/// The bar's Play and Pause: Play runs the day from the hour the bar
/// stands at (cycle), Pause holds it where it is (static at that hour).
pub fn set_playing(app: &mut App, on: bool) -> Result<Option<Sent>, String> {
    if level_sky::decides(app) {
        return level_sky::run(app, on);
    }
    let env = &mut app.pairing.environment;
    if env.draft.kind == CycleKind::Scripted {
        return Err("this scenario's sun is its script's (cycle scripted)".into());
    }
    let hour = env.hour_now(Instant::now());
    super::environment_undo::note_draft(app);
    let env = &mut app.pairing.environment;
    env.draft.sun = None;
    if on {
        env.draft.start_hour = hour;
        set_kind(app, CycleKind::Cycle)
    } else {
        env.draft.hour = Some(hour);
        set_kind(app, CycleKind::Static)
    }
}

/// The cycle's speed: a day of `minutes` game minutes. A running cycle
/// carries on from where it is at the new speed.
pub fn set_speed(app: &mut App, minutes: f32) -> Result<Option<Sent>, String> {
    if !(minutes.is_finite() && minutes > 0.0 && minutes <= PERIOD_MAX) {
        return Err(format!("a day takes above 0 and at most {PERIOD_MAX} minutes"));
    }
    if level_sky::decides(app) {
        return level_sky::take(app, minutes);
    }
    let env = &mut app.pairing.environment;
    let running = env.draft.kind == CycleKind::Cycle;
    let hour = env.hour_now(Instant::now());
    super::environment_undo::note_draft(app);
    let env = &mut app.pairing.environment;
    env.draft.period_minutes = minutes;
    if !running {
        return Ok(None);
    }
    env.draft.start_hour = hour;
    env.hour = hour;
    env.cycle_from = Some((Instant::now(), hour));
    apply(app).map(Some)
}

/// The sun's strength at full daylight (1: the sky's own), 0 to the Sun
/// strip's most; in the renderer's state at once.
pub fn set_strength(app: &mut App, strength: f32) -> Result<Option<Sent>, String> {
    let most = crate::play::sun::SCALE_MAX;
    if !(strength.is_finite() && (0.0..=most).contains(&strength)) {
        return Err(format!("the sun's strength is 0 to {most}"));
    }
    if level_sky::decides(app) {
        return Err(STRENGTH_IS_THE_SKYS.into());
    }
    super::environment_undo::note_draft(app);
    app.pairing.environment.draft.strength = strength;
    apply(app).map(Some)
}

/// The sun's `[yaw, pitch]` at `now`, degrees: the preview's when the map's
/// world reads, else the day path's at this hour or the dragged sun's.
pub fn sun_angles(app: &mut App, now: Instant) -> [f32; 2] {
    if let Some(p) = preview_now(app, now) {
        return angles_of(p.to_sun);
    }
    match app.pairing.environment.sun_at(now) {
        SunAt::Angles(a) => a,
        SunAt::Hour(h) => {
            let p = sun_cycle::pose(h);
            [p.yaw, p.pitch]
        }
        SunAt::Own => app.pairing.engine.sun.tag.unwrap_or([0.0, 45.0]),
    }
}

/// Whether the sun is where the sky the level was made with has it: it stands
/// still at no hour, and was not dragged.
pub fn sun_is_the_skys(app: &App) -> bool {
    let draft = &app.pairing.environment.draft;
    draft.kind == CycleKind::Static && draft.hour.is_none() && draft.sun.is_none()
}

/// Puts the sun where the sky the level was made with has it, as one step of
/// Undo.
pub fn sun_to_the_skys(app: &mut App) -> Result<(), String> {
    if app.pairing.environment.draft.kind == CycleKind::Scripted {
        return Err("this scenario's sun is its script's (cycle scripted)".into());
    }
    super::environment_undo::note_draft(app);
    let env = &mut app.pairing.environment;
    env.draft.kind = CycleKind::Static;
    (env.draft.hour, env.draft.sun) = (None, None);
    env.cycle_from = None;
    apply(app).map(drop)
}

/// Sets how the eye adapts in the level, as one step of Undo. Refused for
/// limits that cross.
pub fn set_exposure(app: &mut App, next: ExposureDoc) -> Result<(), String> {
    next.check()?;
    super::environment_undo::note_draft(app);
    app.pairing.environment.draft.exposure = next;
    Ok(())
}

/// What a save of the map's environment wrote: where the store keeps it
/// and the package it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub place: String,
    pub package: String,
}

/// The package a save of the map's environment is for, as every Studio
/// save takes it (`App::save_package`): the edit target, else Unsorted
/// (`scratch`).
pub fn save_target(app: &App) -> Result<String, String> {
    app.save_package(None)
}

/// Saves the draft through the store, for the edit target; where it went.
pub fn save(app: &mut App) -> Result<String, String> {
    save_for_target(app).map(|s| s.place)
}

/// [`save`], answering the package too: the draft written with the edit
/// target as its `package` ([`save_target`], checked before anything is
/// written).
pub fn save_for_target(app: &mut App) -> Result<Saved, String> {
    let map = ensure(app)?;
    let package = save_target(app)?;
    #[cfg(feature = "native")]
    {
        super::sky3d::check_draft(app)?;
        super::sky3d::acquire_for_save(app)?;
    }
    let s = store(app);
    let env = &app.pairing.environment;
    let doc = EnvDoc { package: Some(package.clone()), ..level_sky::for_game(&env.own, env.draft.clone()) };
    s.save(&map, &doc)?;
    app.pairing.environment.draft.package = Some(package.clone());
    app.pairing.environment.saved = Some(doc);
    Ok(Saved { place: s.place(&map), package })
}

/// The Environment header's Save: the time of day when it differs from
/// its file ([`save`]), then each cloud or world draft over its source
/// (`app::clouds::save`, `app::world_tag::save`), so a save of the time
/// of day leaves no cloud or world edit behind. Where each part went; the
/// first part that does not save stops it, named in the refusal.
pub fn save_all(app: &mut App) -> Result<Vec<String>, String> {
    // Read the tags again, so a draft is seen whichever tab is in front.
    #[cfg(feature = "native")]
    let _ = (super::clouds::find(app), super::world_tag::find(app));
    let mut wrote = Vec::new();
    if app.pairing.environment.dirty() {
        wrote.push(save(app).map_err(|e| format!("time of day: {e}"))?);
    }
    #[cfg(feature = "native")]
    if app.pairing.environment.cloud_draft().is_some() {
        wrote.push(super::clouds::save(app).map_err(|e| format!("clouds: {e}"))?);
    }
    #[cfg(feature = "native")]
    if app.pairing.environment.world_source_draft().is_some() {
        wrote.push(super::world_tag::save(app).map_err(|e| format!("world: {e}"))?);
    }
    Ok(wrote)
}

/// The Environment header's Revert: the time of day back to its file
/// ([`revert`], put in force), and each cloud or world draft dropped
/// (`app::clouds::discard_draft`, `app::world_tag::discard_draft`). Why
/// a part could not be put back, if one could not.
pub fn revert_all(app: &mut App) -> Result<(), String> {
    let mut said = Ok(());
    if app.pairing.environment.dirty() {
        revert(app);
        said = apply(app).map(|_| ());
    }
    #[cfg(feature = "native")]
    {
        super::clouds::discard_draft(app).map_err(|e| format!("clouds: {e}"))?;
        super::world_tag::discard_draft(app).map_err(|e| format!("world: {e}"))?;
    }
    said
}

/// The draft back to what is saved (the default when nothing is).
pub fn revert(app: &mut App) {
    super::environment_undo::note_draft(app);
    let env = &mut app.pairing.environment;
    let doc = EnvDoc { clouds: env.draft.clouds.clone(), ..env.saved.clone().unwrap_or_default() };
    env.take(doc);
    #[cfg(feature = "native")]
    let _ = super::sky3d::materialize(app);
    // The level's own sky is saved by itself, and its light is still this.
    level_sky::settle(app, false);
}

/// Change only the renderer selection. Reapplying the draft would restart
/// a running day cycle, and would force a different lighting selection.
pub fn compare(app: &mut App, retail: bool) {
    let mode = if retail { Lighting::Retail } else { Lighting::Dynamic };
    app.pairing.engine.choose_lighting(mode);
}

/// `env.get`'s answer.
#[cfg(feature = "native")]
pub fn json(app: &mut App, now: Instant) -> Value {
    let map = ensure(app).ok();
    let place = map.as_deref().map(|m| store(app).place(m));
    app.pairing.engine.refresh(std::time::Instant::now());
    let params = app.pairing.engine.params.clone().unwrap_or_default();
    let panels: Vec<Value> = PANELS
        .iter()
        .map(|(label, _)| {
            let names: Vec<&str> = params
                .iter()
                .filter_map(|p| p["name"].as_str())
                .filter(|n| panel_of(n) == Some(*label))
                .collect();
            json!({"panel": label, "params": names})
        })
        .collect();
    let lights = app.pairing.light_tools.inspect.lights.as_ref().map(Vec::len);
    let w = world(app);
    let speeds = speeds(app);
    let cover = crate::app::clouds::cover(app);
    let clouds = crate::app::clouds::json(app);
    let world_tag = crate::app::world_tag::json(app);
    let tag = tag_sun(app).map(|(d, _)| d);
    let shown = preview_now(app, now);
    let sky = crate::app::sky3d::json(app);
    let shadows = app.pairing.environment.shadows.observe(now);
    let clusters = app.pairing.environment.clusters.observe();
    let env = &app.pairing.environment;
    let hour = env.hour_now(now);
    let pose = sun_cycle::pose(hour);
    let at = env.sun_at(now);
    let day_sun = tag.map(|t| {
        let d = sun_dir(&w, t, at);
        let [yaw, pitch] = angles_of(d);
        json!({
            "yaw": yaw,
            "pitch": pitch,
            "on_path": env.draft.sun.is_none(),
            "moon": shown.as_ref().and_then(|p| p.moon).map(angles_of),
            "light": shown.as_ref().map(|p| p.light),
            "ambient": shown.as_ref().map(|p| p.ambient),
        })
    });
    json!({
        "map": map,
        "place": place,
        "lighting": app.pairing.engine.lighting.map(Lighting::name),
        "shadows": shadows,
        "night": night::json(&env.draft.night),
        "exposure": env.draft.exposure.json(),
        "clusters": clusters,
        "selected_lighting": app.pairing.engine.lighting_shown().name(),
        "saved": env.saved.as_ref().map(EnvDoc::json),
        "draft": env.draft.json(),
        "dirty": env.dirty(),
        "hour": hour,
        "clock": clock(hour),
        "sun": {"yaw": pose.yaw, "pitch": pose.pitch, "light": pose.light},
        "world": day_cycle::Kind::word(w.kind),
        "day_sun": day_sun,
        "custom_sun": env.draft.sun.map(|[yaw, pitch]| json!({"yaw": yaw, "pitch": pitch})),
        "playing": env.playing(),
        "cloud_cover": cover.map(|(c, _)| c),
        "clouds": clouds,
        "world_tag": world_tag,
        "sky": sky,
        "speeds": speeds.iter().map(|(n, m)| json!({"name": n, "period_minutes": m})).collect::<Vec<_>>(),
        "presets": PRESETS.iter().map(|(n, h)| json!({"name": n, "hour": h})).collect::<Vec<_>>(),
        "panels": panels,
        "lights": lights,
        "said": env.said,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    /// The sun at an hour is one vector (`sky_light::sun`'s convention,
    /// towards the sun) for every consumer, and the shadow it casts falls
    /// away from where the icon stands.
    #[test]
    fn the_icon_the_bar_the_preview_the_game_and_the_cascades_share_one_sun() {
        let tag = sky_light::sun::to_sun((-50.0f32).to_radians(), 35.0f32.to_radians());
        let night = Night::default();
        let cam = frame_types::RenderCamera {
            position: [3.0, -7.0, 2.0],
            forward: [0.6, 0.8, -0.1],
            up: [0.0, 0.0, 1.0],
            fov: 1.1,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.2,
            far: 500.0,
        };
        for kind in [day_cycle::Kind::Planet, day_cycle::Kind::Ring] {
            let world = World::of_kind(kind);
            for hour in [7.5f32, 9.0, 12.0, 15.0, 16.5] {
                let icon = sun_dir(&world, tag, SunAt::Hour(hour));
                assert_eq!(icon, world.sun_at(tag, hour).0, "{kind:?} {hour}: the icon is the world's sun");
                if icon[2] < 0.1 {
                    continue;
                }
                // The viewport's handle and the Sun section's angles go through the shared conversion.
                let [yaw, pitch] = angles_of(icon);
                assert!(close(dir_of([yaw, pitch]), icon), "{kind:?} {hour}: {yaw} {pitch}");
                assert!(close(sky_light::sun::to_sun(yaw.to_radians(), pitch.to_radians()), icon));
                // Studio's daylight preview lights from it, and the wall facing it takes the more light (not the
                // greater ratio over the bake: the bake lights the walls by the tag's sun).
                let p = preview(&world, &night, tag, SunAt::Hour(hour), 1.0, None).expect("a time of day previews");
                assert_eq!((p.to_sun, p.to_light), (icon, icon), "{kind:?} {hour}");
                let day = scenario_edit::render::DayLight { to_light: p.to_light, light: p.light, tag_to_sun: tag, ambient: p.ambient, sky: p.sky };
                let flat = [icon[0], icon[1], 0.0];
                let len = flat[0].hypot(flat[1]);
                if len > 0.1 {
                    let toward = [flat[0] / len, flat[1] / len, 0.0];
                    let away = toward.map(|c| -c);
                    assert!(
                        scenario_edit::render::day_live(&day, toward)[0] > scenario_edit::render::day_live(&day, away)[0],
                        "{kind:?} {hour}: the wall facing the icon is the brighter"
                    );
                }
                // The game's clock puts the same sun on the same hour, and its cascades cast away from it.
                let mut live = native_render::sun_live::Live::new();
                live.set_time_at(Some(hour), 0);
                let light = live.light_at(tag, 0, &world, &night);
                assert_eq!((light.to_sun, light.to_light), (icon, icon), "{kind:?} {hour}: the game's sun");
                let c = native_render::sun_world::fit(&cam, light.to_light, 300.0)[0];
                let w = {
                    let r = c.rows[2];
                    let l = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
                    [r[0] / l, r[1] / l, r[2] / l]
                };
                // A post 10 high: the ground point along the light's depth axis from its top.
                let top = [2.0f32, 3.0, 10.0];
                let k = -top[2] / w[2];
                let shadow = [top[0] + w[0] * k, top[1] + w[1] * k];
                let off = [shadow[0] - top[0], shadow[1] - top[1]];
                assert!(
                    off[0] * icon[0] + off[1] * icon[1] < 0.0,
                    "{kind:?} {hour}: the post's shadow {off:?} falls away from the icon {icon:?}"
                );
            }
        }
    }

    #[test]
    fn plain_words_and_clocks_name_an_hour() {
        for (text, hour) in [
            ("evening", 18.5),
            ("Evening", 18.5),
            ("at dawn", 6.0),
            ("noon", 12.0),
            ("night", 22.0),
            ("18:30", 18.5),
            ("6pm", 18.0),
            ("6:30 am", 6.5),
            ("12am", 0.0),
            ("17.25", 17.25),
        ] {
            assert_eq!(hour_of(text), Some(hour), "{text}");
        }
        for text in ["tea time", "25", "13pm", "18:75"] {
            assert_eq!(hour_of(text), None, "{text}");
        }
    }

    #[test]
    fn the_store_round_trips_a_doc_and_drops_cloud_fields() {
        let root = std::env::temp_dir().join(format!("studio-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let s = FileStore { root: root.clone() };
        assert_eq!(s.load("ascension").unwrap(), None);
        let doc = EnvDoc { kind: CycleKind::Cycle, hour: Some(17.5), period_minutes: 12.0, start_hour: 5.25, strength: 1.4, ..EnvDoc::default() };
        s.save("ascension", &doc).unwrap();
        assert_eq!(s.load("ascension").unwrap(), Some(doc.clone()));
        assert_eq!(
            PathBuf::from(s.place("ascension")),
            root.join("environment/ascension.json")
        );
        let clouded = EnvDoc { clouds: [("coverage".to_owned(), 0.4)].into(), ..doc.clone() };
        sky_light::environment::save(&root, "ascension", &clouded).unwrap();
        s.save("ascension", &EnvDoc { start_hour: 9.0, ..clouded }).unwrap();
        assert_eq!(s.load("ascension").unwrap().unwrap().cloud_cover(), None, "the clouds are the clds tag's");
        let bad = EnvDoc { period_minutes: 0.0, ..doc };
        assert!(s.save("ascension", &bad).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn dir(yaw: f32, pitch: f32) -> [f32; 3] {
        dir_of([yaw, pitch])
    }

    #[test]
    fn a_dragged_sun_on_the_days_path_takes_its_hour_and_off_it_is_custom() {
        let world = World::default();
        let tag = dir(30.0, 60.0);
        for h in [7.0f32, 9.5, 12.0, 15.25, 17.0] {
            let on = world.sun_at(tag, h).0;
            let found = hour_on_path(&world, tag, on).expect("on the path");
            assert!(degrees_between(world.sun_at(tag, found).0, on) < 0.5, "{h} -> {found}");
        }
        assert!((hour_on_path(&world, tag, tag).unwrap() - 12.0).abs() < 0.05, "the tag's sun stands at noon");
        let noon = angles_of(world.sun_at(tag, 12.0).0);
        assert_eq!(hour_on_path(&world, tag, dir(noon[0], 10.0)), None, "under the noon sun, 50 degrees off the path: custom");
        let fixed = World::of_kind(day_cycle::Kind::Fixed);
        assert_eq!(hour_on_path(&fixed, tag, dir(0.0, 10.0)), None);
        let [yaw, pitch] = angles_of(dir(200.0, -30.0));
        assert!((yaw - 200.0).abs() < 1e-3 && (pitch + 30.0).abs() < 1e-3);
    }

    #[test]
    fn the_preview_is_the_maps_own_at_the_tags_sun_and_darkens_at_night() {
        let world = World::default();
        let night = Night::default();
        let tag = dir(30.0, 60.0);
        assert_eq!(preview(&world, &night, tag, SunAt::Own, 1.0, None), None, "nothing set: no preview");
        let noon = preview(&world, &night, tag, SunAt::Hour(12.0), 1.0, None).unwrap();
        for c in noon.light.into_iter().chain(noon.ambient).chain(noon.sky) {
            assert!((c - 1.0).abs() < 1e-3, "at the tag's sun the ratios are 1: {noon:?}");
        }
        assert!(degrees_between(noon.to_light, tag) < 0.1);
        let dusk = preview(&world, &night, tag, SunAt::Hour(17.8), 1.0, None).unwrap();
        assert!(dusk.ambient[2] < dusk.ambient[0], "dusk is warm: {dusk:?}");
        let midnight = preview(&world, &night, tag, SunAt::Hour(0.0), 1.0, None).unwrap();
        assert!(midnight.moon.is_some() && midnight.to_light[2] > 0.0, "the moon casts at midnight: {midnight:?}");
        assert!(midnight.ambient.iter().all(|c| *c < 0.3) && midnight.light.iter().all(|c| *c <= PREVIEW_MOON + 1e-3));
        assert!(midnight.ambient[2] > midnight.ambient[0], "night is cool");
        let overcast = preview(&world, &night, tag, SunAt::Hour(12.0), 1.0, Some((1.0, 0.0))).unwrap();
        assert!(overcast.light[0] < 0.2 && overcast.sky[0] < 1.0, "overcast dims the sun and the sky: {overcast:?}");
        assert!(overcast.ambient[2] > overcast.ambient[0] && overcast.ambient[0] < 1.0, "a cooler, dimmer sky light: {overcast:?}");
        let sky_grey = |p: &Preview| p.sky.iter().copied().fold(f32::MIN, f32::max) - p.sky.iter().copied().fold(f32::MAX, f32::min);
        let some = preview(&world, &night, tag, SunAt::Hour(12.0), 1.0, Some((0.6, 0.3))).unwrap();
        let more = preview(&world, &night, tag, SunAt::Hour(12.0), 1.0, Some((0.9, 0.3))).unwrap();
        assert!(more.light[0] < some.light[0] && more.ambient[0] < some.ambient[0], "more cover, less light: {some:?} {more:?}");
        assert!(sky_grey(&more) <= sky_grey(&some) + 1e-6, "and a greyer sky");
        let back = preview(&world, &night, tag, SunAt::Hour(12.0), 1.0, Some((0.3 + 1e-3, 0.3))).unwrap();
        assert!(back.light.iter().chain(&back.ambient).all(|c| (c - 1.0).abs() < 1e-2), "at the built cover the ratios are 1: {back:?}");
        let custom = preview(&world, &night, tag, SunAt::Angles([10.0, 45.0]), 1.0, None).unwrap();
        assert!(degrees_between(custom.to_light, dir(10.0, 45.0)) < 0.1);
    }

    #[test]
    fn the_timeline_maps_the_strip_to_the_day() {
        for i in 0..=48 {
            let t = i as f32 / 48.0;
            let h = hour_of_strip(t);
            assert!((strip_time(h).unwrap() - t).abs() < 1e-5);
        }
        assert_eq!(strip_time(3.0), None, "night is off the strip's arc");
        assert!(sun_cycle::pose(0.0).light == 0.0 && sun_cycle::pose(12.0).light == 1.0);
        assert_eq!(clock(17.5), "17:30");
        assert_eq!(clock(24.0), "00:00");
        assert_eq!(path().len(), 25);
    }

    #[test]
    fn a_cycle_advances_a_day_per_period_from_where_it_was_put() {
        let mut env = EnvState::default();
        env.draft = EnvDoc { kind: CycleKind::Cycle, period_minutes: 24.0, start_hour: 22.0, ..EnvDoc::default() };
        let at = Instant::now();
        env.cycle_from = Some((at, 22.0));
        let h = env.hour_now(at + std::time::Duration::from_secs(180));
        assert!((h - 1.0).abs() < 1e-3, "three minutes of a 24-minute day past 22:00: {h}");
        env.draft.kind = CycleKind::Static;
        env.hour = 9.0;
        assert_eq!(env.hour_now(at + std::time::Duration::from_secs(180)), 9.0);
    }

    #[test]
    fn the_panels_gather_their_dials_by_name() {
        assert_eq!(panel_of("atmo.mie"), Some("Sky & atmosphere"));
        assert_eq!(panel_of("fog.aerial"), Some("Fog & rays"));
        assert_eq!(panel_of("clouds.coverage"), Some("Clouds"));
        assert_eq!(panel_of("lightmap.scale"), Some("Lightmaps"));
    }

    #[test]
    fn the_status_comes_from_the_comparison_not_from_a_saved_file_existing() {
        let mut env = EnvState::default();
        assert_eq!(env.status_word(), "The game's own");
        env.saved = Some(EnvDoc { hour: Some(12.0), ..EnvDoc::default() });
        env.draft = EnvDoc { hour: Some(12.0), ..EnvDoc::default() };
        assert_eq!(env.status_word(), "Saved");
        // A live change over a saved file is not saved.
        env.draft.hour = Some(18.5);
        assert!(env.dirty());
        assert_eq!(env.status_word(), UNSAVED);
        env.saved = None;
        assert_eq!(env.status_word(), UNSAVED);
    }
}
