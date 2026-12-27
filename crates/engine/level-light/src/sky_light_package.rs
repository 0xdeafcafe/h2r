//! The `content/sky` package's `sky-light` items as the sky light and
//! atmosphere of a map load (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Sky light" and "Dials"). The map's cloud layer and world are its
//! `clds` and `wrld` tags, not package items (`crate::sky_tags`).
//!
//! The map loader reads the package ([`DIR`]) and hands the renderer the
//! last `sky-light` item whose `maps` take the map loaded
//! (`native_render::atmosphere::set_look`); a map no item takes has the
//! renderer's defaults (`set_look(None)`). A package that does not read
//! leaves the map on the defaults and the load logs why once. Nothing in
//! it is read by the simulation, so the item has client scope and peers
//! need not agree.
//!
//! [`ensure`] installs the item once per map load, from the same call as the
//! sky tags' (`native_world_glue`'s `load_bsp`). `render.clouds` on the
//! agent carries [`state`] as its `sky_light` key: the item in force with
//! the session's dial overrides, its file and what did not read, which
//! Studio's Save to map reads.
//!
//! The same load puts the map's saved time of day and cloud cover in force
//! ([`start_environment`], `<data root>/environment/<map>.json`,
//! `sky_light::environment`; docs/apps/studio/light-lens.md, "Time of day"):
//! `sun.time` and `sun.time.speed`, a dragged sun's angles, the sun's
//! strength and `clouds.coverage`, so a map loads at its own time of day
//! with Studio paired or not.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use content::package::{Kind, MANIFEST_FILE, Manifest, MapScope, Maps};
use serde_json::{Value, json};
use sky_light::SkyLight;
use sky_light::environment::{EnvDoc, Start};

/// The package's folder, under the working directory (the checkout's top).
pub const DIR: &str = "content/sky";

/// The map's bare name: `ascension` for `maps/Ascension.map`, or for
/// `maps\ascension` (the cache header's name is already bare).
pub fn bare(map: &str) -> String {
    let file = map.rsplit(['/', '\\']).next().unwrap_or(map);
    file.strip_suffix(".map").unwrap_or(file).to_ascii_lowercase()
}

/// The scope word a map name falls under: campaign levels start with their
/// number (`03a_oldmombasa`).
fn scope_of(map: &str) -> MapScope {
    match map {
        "mainmenu" => MapScope::Mainmenu,
        "shared" | "single_player_shared" => MapScope::Shared,
        m if m.starts_with(|c: char| c.is_ascii_digit()) => MapScope::Campaign,
        _ => MapScope::Multiplayer,
    }
}

/// Whether an item's `maps` take `map` (a bare name).
pub fn takes(maps: &Maps, map: &str) -> bool {
    match maps {
        Maps::Scope(MapScope::All) => true,
        Maps::Scope(s) => *s == scope_of(map),
        Maps::Names(names) => names.iter().any(|n| bare(n) == map),
    }
}

/// What one read of the package gave for one map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    /// The map's item, when one takes the map and reads.
    pub item: Option<SkyLight>,
    /// The file [`Self::item`] was read from.
    pub source: Option<PathBuf>,
    /// Why the package or an item did not read.
    pub problems: Vec<String>,
}

/// Reads the package in `dir` for `map`: its manifest, then the file of each
/// `sky-light` item that takes the map (the last one wins).
pub fn load_dir(dir: &Path, map: &str) -> Loaded {
    let map = bare(map);
    let mut out = Loaded::default();
    let manifest = std::fs::read_to_string(dir.join(MANIFEST_FILE))
        .map_err(|e| e.to_string())
        .and_then(|text| Manifest::from_toml(&text).map_err(|e| e.to_string()));
    let manifest = match manifest {
        Ok(m) => m,
        Err(e) => {
            out.problems.push(format!("{}: {e}", dir.display()));
            return out;
        }
    };
    for item in manifest.items.iter().filter(|i| i.kind == Kind::SkyLight && takes(&i.maps, &map)) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a sky-light item has no source".into());
            continue;
        };
        let path = dir.join(source);
        let read = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| SkyLight::parse(&text));
        match read {
            Ok(light) => {
                out.item = Some(light);
                out.source = Some(path);
            }
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

/// The renderer's look for an item (`native_render::atmosphere::Look`).
#[cfg(feature = "gpu")]
pub fn look_of(s: &SkyLight) -> native_render::atmosphere::Look {
    native_render::atmosphere::Look {
        authored: s.authored,
        cloud: s.cloud,
        repaint: s.repaint,
        rayleigh: s.rayleigh,
        mie: s.mie,
        albedo: s.albedo,
        scale: s.scale,
        aerial: s.aerial,
    }
}

/// The item for a renderer look.
#[cfg(feature = "gpu")]
fn item_of(l: native_render::atmosphere::Look) -> SkyLight {
    SkyLight {
        format: sky_light::FORMAT,
        authored: l.authored,
        cloud: l.cloud,
        repaint: l.repaint,
        rayleigh: l.rayleigh,
        mie: l.mie,
        albedo: l.albedo,
        scale: l.scale,
        aerial: l.aerial,
    }
}

/// Puts the item [`load_dir`] gives for `map` in force (none: the
/// defaults), and logs once what did not read.
pub fn install(dir: &Path, map: &str) -> Loaded {
    let loaded = load_dir(dir, map);
    for problem in &loaded.problems {
        logging::gap!((), "sky light package: {problem}; {map} keeps the default sky light");
    }
    #[cfg(feature = "gpu")]
    native_render::atmosphere::set_look(loaded.item.as_ref().map(look_of));
    loaded
}

/// One map load's install.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub map: String,
    /// The map load (`render_bridge::native_map_work::generation`).
    pub generation: u64,
    /// The package's folder read.
    pub package: PathBuf,
    pub loaded: Loaded,
    /// The map's saved environment put in force, or why it did not read.
    pub environment: Result<Option<EnvDoc>, String>,
}

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

/// Puts the item of map `map` at map load `generation` in force, once per
/// load, reading the package at `package` (the checkout's [`DIR`]). A later
/// call for the same load does nothing.
pub fn ensure_in(map: &str, generation: u64, package: PathBuf) {
    ensure_for_match(map, generation, package, || false);
}

/// Read the active match only on the first BSP of a new map load. Going
/// through a portal between BSPs must not wind the clock back to dawn.
pub fn ensure_for_match(map: &str, generation: u64, package: PathBuf, cycle: impl FnOnce() -> bool) {
    ensure_for_level(map, generation, package, cycle, &Level::default());
}

/// How a match uses a level's saved environment. A mode can supply a
/// faster day for maps without a configured sun, leaving edits in force.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MatchClock {
    Map,
    Animate,
    Fallback { start_hour: f32, period_minutes: f32 },
}

impl From<bool> for MatchClock {
    fn from(enabled: bool) -> Self {
        if enabled { Self::Animate } else { Self::Map }
    }
}

/// What a map load knows of the level beyond its name: the game its preset
/// routes by (`sky_preset_package::At`) and whether its sky preset is bound to
/// the load (`native_render::sky_paint::Pending::generation`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    /// `h1`, `h2` or `h3`; `None` when the host does not know (Studio's
    /// session names a level by its stem alone).
    pub game: Option<String>,
    /// The sky preset resolves only from this load's skies: the game's, whose
    /// `generation` is the object load's (`sky_paint::begin_map`). Studio's
    /// counter is its own, so it does not bind.
    pub bound: bool,
}

/// [`ensure_for_match`] for a level whose [`Level`] is known.
pub fn ensure_for_level<C: Into<MatchClock>>(map: &str, generation: u64, package: PathBuf, cycle: impl FnOnce() -> C, level: &Level) {
    {
        let installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
        if installed.as_ref().is_some_and(|i| i.map == map && i.generation == generation) {
            return;
        }
    }
    let loaded = install(&package, map);
    let environment = start_for_level(
        &content::store::default_data_root(), map, Some(package.as_path()), cycle().into(), level, level.bound.then_some(generation),
    );
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Installed { map: map.to_owned(), generation, package, loaded, environment });
}

/// The agent's sky for the running game (`render.environment`), held over
/// the map's saved environment across loads of the same map: a reload brings
/// the level up under it, its preset's far items loaded with the level. The
/// user's environment file is never written. A load of another map, or
/// [`release`], drops it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hold {
    /// The map (bare name) it was put for.
    pub map: String,
    pub sky: Option<sky_light::environment::SkyChoice>,
    /// A preset pick (`None` the map's own) with the owner's edits over it.
    pub selection: Option<(Option<String>, Vec<sky_light::selection::BodyEdit>)>,
    /// The 3D sky's own bodies; the selection and these replace each other.
    pub bodies: Option<Vec<sky_light::sky3d::Body>>,
}

static HELD: Mutex<Option<Hold>> = Mutex::new(None);

impl Hold {
    /// `newer` over `self`: what it gives replaces what `self` gave.
    pub fn merged(mut self, newer: Hold) -> Hold {
        self.map = newer.map;
        if newer.sky.is_some() {
            self.sky = newer.sky;
        }
        if newer.selection.is_some() {
            self.selection = newer.selection;
            self.bodies = None;
        }
        if newer.bodies.is_some() {
            self.bodies = newer.bodies;
            self.selection = None;
        }
        self
    }

    /// The saved [`Start`] with this hold over its sky, preset, edits and bodies.
    pub fn over(&self, mut start: Start) -> Start {
        use sky_light::environment::SkyChoice;
        if let Some(sky) = self.sky {
            start.sky = sky;
        }
        if let Some((pick, edits)) = &self.selection {
            start.preset = pick.clone();
            start.edits = edits.clone();
            start.bodies.clear();
        }
        if let Some(bodies) = &self.bodies {
            start.preset = None;
            start.edits.clear();
            start.bodies = bodies.clone();
        }
        if (self.selection.is_some() || self.bodies.is_some()) && self.sky.is_none() {
            start.sky = SkyChoice::Threed;
        }
        start
    }
}

/// Holds `hold` over the map's saved environment for this running game,
/// merged over what was held for the same map.
pub fn hold(hold: Hold) {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let merged = match held.take() {
        Some(old) if old.map == hold.map => old.merged(hold),
        _ => hold,
    };
    *held = Some(merged);
}

/// The map the agent's sky is held for, if any.
pub fn held_map() -> Option<String> {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|h| h.map.clone())
}

/// Drops the held sky: the next load of the map reads its saved environment alone.
pub fn release() {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The saved start of `map` with the held sky over it; a hold for another map is dropped.
fn held_over(map: &str, start: Start) -> Start {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    match held.as_ref() {
        Some(h) if h.map == map => h.over(start),
        Some(_) => {
            *held = None;
            start
        }
        None => start,
    }
}

/// Puts the saved environment of the map in force again, no hold over it
/// (`render.environment {reset:true}`): [`release`] first. `false` when no map is installed.
pub fn reapply(level: &Level) -> bool {
    let Some(i) = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
    let environment = start_for_level(
        &content::store::default_data_root(), &i.map, Some(i.package.as_path()), MatchClock::Map, level, level.bound.then_some(i.generation),
    );
    if let Some(now) = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        now.environment = environment;
    }
    true
}

/// The cloud fields the last map load set from its saved environment, so
/// the next map without them gives the layer's own back.
static CLOUDS_SET: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Reads `map`'s saved environment under `data_root` and puts its
/// [`Start`] on the live sun and the clouds: the time of day and the
/// clock's speed, or a dragged sun's angles, the sun's strength and the
/// cloud fields set over the layer's (`sky_clouds::set_override`). Nothing saved: the map's own sky. A file that does not
/// read is logged once and changes nothing.
pub fn start_environment(data_root: &Path, map: &str) -> Result<Option<EnvDoc>, String> {
    start_environment_in(data_root, map, None)
}

/// The sky preset a map load draws the 3D sky from, when the saved
/// environment holds no bodies of its own: the picked preset, else the map's
/// own sky's (`sky_preset_package::pick_for`), read from the package at
/// `package`. `None` under the original sky, with bodies saved, with no
/// package, or when no preset takes the map; a pick the package lacks is
/// logged once.
#[cfg(test)]
fn preset_for(start: &Start, map: &str, package: Option<&Path>) -> Option<crate::sky_selection::Plan> {
    preset_at(start, map, package, crate::sky_preset_package::At::default())
}

/// [`preset_for`] for a level of `at.game`, its sky `at.slot` when known.
fn preset_at(start: &Start, map: &str, package: Option<&Path>, at: crate::sky_preset_package::At<'_>) -> Option<crate::sky_selection::Plan> {
    if start.sky != sky_light::environment::SkyChoice::Threed || !start.bodies.is_empty() {
        return None;
    }
    let presets = crate::sky_preset_package::load_dir(package?);
    for problem in &presets.problems {
        logging::warn!(target: "environment", "sky presets: {problem}");
    }
    match crate::sky_selection::plan_at(&presets, map, at, start.preset.as_deref(), &start.edits) {
        Ok(found) => found,
        Err(why) => {
            logging::warn!(target: "environment", "map environment: {why}; {map} draws no 3D sky bodies");
            None
        }
    }
}

/// [`start_environment`] with the package its sky presets are read from:
/// the map's saved 3D sky with no bodies of its own draws its preset's
/// ([`preset_for`]).
pub fn start_environment_in(data_root: &Path, map: &str, package: Option<&Path>) -> Result<Option<EnvDoc>, String> {
    start_for_match(data_root, map, package, false)
}

/// An authored cycle or a script always keeps its clock.
fn match_start(doc: Option<&EnvDoc>, cycle: MatchClock) -> Start {
    use sky_light::environment::CycleKind;
    let mut start = doc.map(EnvDoc::start).unwrap_or_default();
    if doc.is_some_and(|d| d.kind != CycleKind::Static) {
        return start;
    }
    let (hour, minutes) = match cycle {
        MatchClock::Map => return start,
        MatchClock::Animate => {
            let defaults = EnvDoc::default();
            let d = doc.unwrap_or(&defaults);
            (d.hour.unwrap_or(d.start_hour), d.period_minutes)
        }
        MatchClock::Fallback { start_hour, period_minutes } => {
            // A sky of the level's own whose clock stands is its sun too.
            if start.time.is_some() || start.angles.is_some() || start.own_light.is_some() {
                return start;
            }
            (start_hour, period_minutes)
        }
    };
    start.angles = None;
    start.time = Some(hour);
    start.speed = Some(sky_light::environment::speed_of(minutes) as f32);
    start
}

fn start_for_match(
    data_root: &Path,
    map: &str,
    package: Option<&Path>,
    cycle: bool,
) -> Result<Option<EnvDoc>, String> {
    start_for_level(data_root, map, package, cycle.into(), &Level::default(), None)
}

/// [`start_for_match`] for `level`; `generation` binds the map's sky preset
/// to that map load (`sky_paint::Pending::generation`).
fn start_for_level(
    data_root: &Path,
    map: &str,
    package: Option<&Path>,
    cycle: MatchClock,
    level: &Level,
    generation: Option<u64>,
) -> Result<Option<EnvDoc>, String> {
    let map = bare(map);
    let doc = sky_light::environment::load_repairing(data_root, &map).map(|(doc, repaired)| {
        // A sky that did not read was set aside; the rest of the file stands.
        for said in &repaired {
            logging::warn!(target: "environment", "map environment: {said}");
        }
        doc
    });
    let start = match &doc {
        Ok(saved) => match_start(saved.as_ref(), cycle),
        Err(why) => {
            // A bad saved file is the user's data, not unported code: a warning.
            logging::warn!(target: "environment", "map environment: {why}; {map} keeps its own sky");
            Start::default()
        }
    };
    let start = held_over(&map, start);
    let plan = preset_at(&start, &map, package, crate::sky_preset_package::At { game: level.game.as_deref(), slot: None });
    // The preset's layers and air, for a preset picked: its atmosphere dials
    // as the one overlay over the map's own item, the eye, the cloud layer
    // and the cards (`sky_preset_package::hand`). A map's own default sets
    // none: it draws the frame it drew before presets.
    let hand = plan.as_ref().zip(package).and_then(|(plan, dir)| {
        let (hand, own) = plan.hand(dir)?;
        for problem in &hand.problems {
            logging::warn!(target: "environment", "sky preset {:?}: {problem}", plan.label);
        }
        Some((hand, own))
    });
    put_start(&start, plan, hand, generation);
    doc
}

/// Takes back the cloud fields the last [`start_environment`] set over the
/// layer (`sky_clouds::set_override`), for a host whose layer is the map's
/// tag alone (Studio: `app::environment::seed`).
pub fn drop_start_clouds() {
    for field in std::mem::take(&mut *CLOUDS_SET.lock().unwrap_or_else(|e| e.into_inner())) {
        let _ = sky_clouds::set_override(&field, None);
    }
}

/// Puts one [`Start`] in force.
fn put_start(
    start: &Start,
    plan: Option<crate::sky_selection::Plan>,
    hand: Option<(crate::sky_preset_package::Hand, bool)>,
    generation: Option<u64>,
) {
    #[cfg(not(feature = "gpu"))]
    let _ = generation;
    #[cfg(not(feature = "gpu"))]
    let _ = &plan;
    // The preset's layers and air, before the map's saved cloud dials go over the layer.
    crate::sky_preset_package::apply(hand);
    #[cfg(feature = "gpu")]
    {
        use native_render::sun_live;
        native_render::day_cycle::set_sky_3d(start.sky == sky_light::environment::SkyChoice::Threed);
        native_render::sky_bodies::set_bodies(&start.bodies);
        // What the level's own sky gives its clouds and mist; a map with
        // none takes the last one's away.
        native_render::own_light::set(start.own_light);
        // The map's own adaptive exposure (a doc read from the file is checked).
        let _ = native_render::exposure::set_settings(start.exposure);
        // The saved night's dials over the preset; every other dial is the
        // preset's again, so a map's night never carries to the next.
        native_render::day_cycle::set_night(|n| *n = native_render::day_cycle::Night::from_set(&start.night));
        // The preset's bodies: resolved against the sky as it loads
        // (`sky_paint::set_preset`), or now when its bodies are fixed.
        native_render::sky_paint::set_preset(plan.map(|p| native_render::sky_paint::Pending { preset: p.preset, own: p.own, edits: p.edits, generation }));
        if let Some([yaw, pitch]) = start.angles {
            sun_live::set(yaw.to_radians(), pitch.to_radians());
        }
        if let Some(t) = start.time {
            sun_live::set_time(t);
        }
        if let Some(v) = start.speed {
            sun_live::set_speed(v);
        }
        if let Some(s) = start.scale {
            sun_live::set_scale(s);
        }
    }
    let had = std::mem::replace(
        &mut *CLOUDS_SET.lock().unwrap_or_else(|e| e.into_inner()),
        start.clouds.keys().cloned().collect(),
    );
    for field in had.iter().filter(|f| !start.clouds.contains_key(*f)) {
        let _ = sky_clouds::set_override(field, None);
    }
    for (field, v) in &start.clouds {
        if let Err(why) = sky_clouds::set_override(field, Some(*v)) {
            logging::warn!(target: "clouds", "the map's saved clouds.{field} not set: {why}");
        }
    }
}

/// `render.clouds`' `sky_light` key: the item in force (the renderer's
/// `atmosphere::in_force`, the loaded item with the session's dial
/// overrides), the overrides by `render.param` name, the item's file and
/// what did not read.
pub fn state() -> Value {
    let installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    #[cfg(feature = "gpu")]
    let (in_force, overrides) = (
        item_of(native_render::atmosphere::in_force()),
        native_render::atmosphere::overrides().into_iter().collect::<Vec<(&str, f32)>>(),
    );
    #[cfg(not(feature = "gpu"))]
    let (in_force, overrides) = (
        installed.as_ref().and_then(|i| i.loaded.item).unwrap_or_default(),
        Vec::<(&str, f32)>::new(),
    );
    report(installed.as_ref(), in_force, &overrides)
}

/// [`state`]'s reply for `installed`, `in_force` the item in force and
/// `overrides` the session's dials by `render.param` name.
pub fn report(installed: Option<&Installed>, in_force: SkyLight, overrides: &[(&str, f32)]) -> Value {
    let overrides: serde_json::Map<String, Value> =
        overrides.iter().map(|(name, v)| ((*name).to_owned(), json!(v))).collect();
    let layer = serde_json::to_value(in_force).unwrap_or(Value::Null);
    let yaml = in_force.to_yaml();
    let Some(i) = installed else {
        return json!({
            "map": null,
            "in_force": layer,
            "yaml": yaml,
            "overrides": overrides,
            "source": "none",
            "path": null,
            "problems": [],
            "package": null,
        });
    };
    json!({
        "map": i.map,
        "generation": i.generation,
        "in_force": layer,
        "yaml": yaml,
        "overrides": overrides,
        "source": if i.loaded.source.is_some() { "package" } else { "none" },
        "path": i.loaded.source,
        "problems": i.loaded.problems,
        "package": i.package,
        "environment": match &i.environment {
            Ok(doc) => doc.as_ref().map_or(Value::Null, EnvDoc::json),
            Err(why) => json!({"error": why}),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that put cloud overrides in the process-global state.
    static CLOUD_TURN: Mutex<()> = Mutex::new(());

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-sky-light-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const MANIFEST: &str = "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n\
        [[item]]\nkind = \"sky-light\"\nsource = \"all.light.yaml\"\nmaps = \"multiplayer\"\n\n\
        [[item]]\nkind = \"sky-light\"\nsource = \"ascension.light.yaml\"\nmaps = [\"ascension\"]\n";

    #[test]
    fn a_held_sky_goes_over_the_saved_start_and_another_map_drops_it() {
        use sky_light::environment::SkyChoice;
        let _turn = CLOUD_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let saved = Start::default();
        assert_eq!(saved.sky, SkyChoice::Original);
        let a = Hold { map: "coagulation".into(), selection: Some((Some("temple_storm".into()), Vec::new())), ..Hold::default() };
        let over = a.over(saved.clone());
        assert_eq!((over.sky, over.preset.as_deref()), (SkyChoice::Threed, Some("temple_storm")));
        // Bodies replace the selection; a sky given later stands beside it.
        let b = Hold { map: "coagulation".into(), bodies: Some(Vec::new()), sky: Some(SkyChoice::Original), ..Hold::default() };
        let m = a.merged(b);
        assert!(m.selection.is_none() && m.bodies.is_some());
        assert_eq!(m.over(saved.clone()).sky, SkyChoice::Original);
        release();
        hold(Hold { map: "coagulation".into(), selection: Some((Some("x".into()), Vec::new())), ..Hold::default() });
        assert_eq!(held_over("coagulation", saved.clone()).preset.as_deref(), Some("x"));
        assert_eq!(held_over("coagulation", saved.clone()).preset.as_deref(), Some("x"), "held across loads");
        assert_eq!(held_over("ascension", saved.clone()), saved);
        assert_eq!(held_map(), None, "a different map drops it");
        release();
    }

    #[test]
    fn a_map_takes_the_last_item_that_names_it_and_others_the_scope_item() {
        let d = temp("last");
        std::fs::write(d.join(MANIFEST_FILE), MANIFEST).unwrap();
        std::fs::write(d.join("all.light.yaml"), "format: 1\nrayleigh: 2.0\n").unwrap();
        std::fs::write(d.join("ascension.light.yaml"), "format: 1\nrayleigh: 3.0\nmie: 0.5\n").unwrap();
        let a = load_dir(&d, "maps/Ascension.map");
        assert_eq!(a.problems, Vec::<String>::new());
        let item = a.item.unwrap();
        assert_eq!((item.rayleigh, item.mie), (3.0, 0.5));
        assert_eq!(a.source, Some(d.join("ascension.light.yaml")));
        let z = load_dir(&d, "zanzibar").item.unwrap();
        assert_eq!((z.rayleigh, z.mie), (2.0, 1.0));
        assert_eq!(load_dir(&d, "03a_oldmombasa").item, None, "multiplayer scope is not a campaign map");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_item_is_named_and_leaves_the_map_on_the_defaults() {
        let d = temp("bad");
        std::fs::write(d.join(MANIFEST_FILE), MANIFEST).unwrap();
        std::fs::write(d.join("all.light.yaml"), "format: 1\nrayleigh: 9.0\n").unwrap();
        std::fs::write(d.join("ascension.light.yaml"), "format: 1\n").unwrap();
        let z = load_dir(&d, "zanzibar");
        assert_eq!((z.item, z.source), (None, None));
        assert_eq!(z.problems.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn scope_words_take_their_maps() {
        assert!(takes(&Maps::Scope(MapScope::Campaign), "03a_oldmombasa"));
        assert!(!takes(&Maps::Scope(MapScope::Campaign), "zanzibar"));
        assert!(takes(&Maps::Scope(MapScope::Multiplayer), "zanzibar"));
        assert!(takes(&Maps::Names(vec!["Ascension".into()]), "ascension"));
        assert!(takes(&Maps::Scope(MapScope::All), "anything"));
    }

    #[test]
    fn day_night_uses_the_authored_clock_only_for_the_match() {
        use sky_light::environment::{CycleKind, speed_of};
        let doc = EnvDoc {
            sky: sky_light::environment::SkyChoice::Threed,
            preset: Some("delta_halo".into()),
            hour: Some(17.5),
            period_minutes: 8.0,
            strength: 0.7,
            ..EnvDoc::default()
        };
        assert_eq!(match_start(None, MatchClock::Map), Start::default());
        assert_eq!(match_start(None, MatchClock::Animate).time, Some(6.0));
        assert_eq!(match_start(None, MatchClock::Animate).speed, Some(speed_of(24.0) as f32));
        let running = match_start(Some(&doc), MatchClock::Animate);
        assert_eq!(running.time, Some(17.5));
        assert_eq!(running.speed, Some(speed_of(8.0) as f32));
        assert_eq!(running.scale, Some(0.7));
        assert_eq!(running.sky, doc.sky);
        assert_eq!(running.preset, doc.preset);
        assert_eq!(match_start(Some(&doc), MatchClock::Map), doc.start());
        for kind in [CycleKind::Cycle, CycleKind::Scripted] {
            let authored = EnvDoc { kind, ..doc.clone() };
            assert_eq!(match_start(Some(&authored), MatchClock::Animate), authored.start());
        }
    }

    #[test]
    fn a_mode_can_supply_a_day_without_replacing_an_explicit_sun_or_schedule() {
        use sky_light::environment::{CycleKind, speed_of};
        let fallback = MatchClock::Fallback { start_hour: 14.0, period_minutes: 12.0 };
        let start = match_start(None, fallback);
        assert_eq!(start.time, Some(14.0));
        assert_eq!(start.speed, Some(speed_of(12.0) as f32));
        let doc = EnvDoc { strength: 0.7, ..EnvDoc::default() };
        assert_eq!(match_start(Some(&doc), fallback), Start { scale: Some(0.7), ..start });
        for saved in [
            EnvDoc { hour: Some(7.5), ..doc.clone() },
            EnvDoc { sun: Some([25.0, 30.0]), ..doc.clone() },
            EnvDoc { kind: CycleKind::Cycle, period_minutes: 45.0, ..doc.clone() },
            EnvDoc { kind: CycleKind::Scripted, ..doc.clone() },
            EnvDoc { own_light: sky_light::own_light::OwnLight::of_values([0.1; 10]), ..doc },
        ] {
            assert_eq!(match_start(Some(&saved), fallback), saved.start());
        }
    }

    #[test]
    fn a_map_load_reads_its_saved_environment() {
        let _turn = CLOUD_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let d = temp("environment");
        assert_eq!(start_environment(&d, "maps/Ascension.map"), Ok(None), "nothing saved: the map's own sky");
        let doc = EnvDoc {
            kind: sky_light::environment::CycleKind::Cycle,
            start_hour: 18.0,
            clouds: std::collections::BTreeMap::from([("coverage".to_owned(), 0.6)]),
            ..EnvDoc::default()
        };
        sky_light::environment::save(&d, "ascension", &doc).unwrap();
        assert_eq!(start_environment(&d, "maps/Ascension.map"), Ok(Some(doc)), "read by the map's bare name");
        std::fs::write(sky_light::environment::path(&d, "zanzibar"), "{\"cycle\": \"spin\"}").unwrap();
        assert!(start_environment(&d, "zanzibar").is_err(), "a bad file is named and changes nothing");
        let _ = sky_clouds::set_override("coverage", None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_host_whose_layer_is_the_tag_takes_the_files_cloud_fields_back() {
        let _turn = CLOUD_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let d = temp("environment-drop");
        let doc = EnvDoc {
            clouds: std::collections::BTreeMap::from([("coverage".to_owned(), 0.6), ("density".to_owned(), 0.2)]),
            ..EnvDoc::default()
        };
        sky_light::environment::save(&d, "coagulation", &doc).unwrap();
        start_environment(&d, "coagulation").unwrap();
        let has = |name: &str| sky_clouds::overrides().iter().any(|(n, _)| *n == name);
        assert!(has("density"), "the file's field is an override");
        drop_start_clouds();
        assert!(!has("density"), "none stays over the layer: {:?}", sky_clouds::overrides());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A map's saved 3D sky with no bodies of its own draws its preset: the
    /// pick, else the map's own sky's. The original sky, saved bodies or no
    /// package draw none, so a retail map with no pick is untouched.
    #[test]
    fn a_saved_3d_sky_with_no_bodies_takes_the_picked_or_own_preset() {
        use sky_light::environment::SkyChoice;
        let d = temp("preset-for");
        std::fs::create_dir_all(d.join("tags")).unwrap();
        std::fs::write(
            d.join(MANIFEST_FILE),
            "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n[[item]]\nkind = \"sky-preset\"\nsource = \"tags/delta_halo.skyp.yaml\"\nmaps = [\"coagulation\"]\n\n[[item]]\nkind = \"sky-preset\"\nsource = \"tags/earth_coast.skyp.yaml\"\nmaps = [\"zanzibar\"]\n",
        )
        .unwrap();
        std::fs::write(d.join("tags/delta_halo.skyp.yaml"), "format: 1\nlabel: Delta Halo\nbodies: [{kind: ring}]\n").unwrap();
        std::fs::write(d.join("tags/earth_coast.skyp.yaml"), "format: 1\nlabel: Earth coast\nbodies: [{kind: moon}]\n").unwrap();
        let threed = Start { sky: SkyChoice::Threed, ..Start::default() };
        let label = |s: &Start, map: &str| preset_for(s, map, Some(d.as_path())).map(|p| (p.label, p.own));
        assert_eq!(label(&threed, "coagulation"), Some(("Delta Halo".to_owned(), true)), "the map's own sky's preset");
        let pick = Start { preset: Some("earth_coast".into()), ..threed.clone() };
        assert_eq!(label(&pick, "coagulation"), Some(("Earth coast".to_owned(), false)), "a pick put on another map");
        assert_eq!(label(&threed, "ascension"), None, "no preset takes the map");
        assert_eq!(label(&Start::default(), "coagulation"), None, "the original sky is untouched");
        let tuned = Start { bodies: vec![sky_light::sky3d::Body::of(sky_light::sky3d::BodyKind::Ring)], ..threed.clone() };
        assert_eq!(label(&tuned, "coagulation"), None, "saved bodies are the map's own");
        assert!(preset_for(&threed, "coagulation", None).is_none(), "no package");
        let missing = Start { preset: Some("nope".into()), ..threed };
        assert_eq!(label(&missing, "coagulation"), None, "a pick the package lacks draws none");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn no_package_reads_nothing_and_names_why() {
        let loaded = load_dir(&std::env::temp_dir().join("h2-no-such-sky-light-package"), "ascension");
        assert_eq!(loaded.item, None);
        assert_eq!(loaded.problems.len(), 1);
    }

    #[test]
    fn the_report_names_the_item_its_file_and_the_overrides() {
        let none = report(None, SkyLight::default(), &[]);
        assert_eq!((none["map"].clone(), none["source"].clone()), (Value::Null, json!("none")));
        assert_eq!(none["in_force"]["rayleigh"], json!(1.0));
        let installed = Installed {
            map: "ascension".into(),
            generation: 2,
            package: "content/sky".into(),
            loaded: Loaded {
                item: Some(SkyLight { mie: 0.5, ..SkyLight::default() }),
                source: Some("content/sky/ascension.light.yaml".into()),
                problems: Vec::new(),
            },
            environment: Ok(None),
        };
        let in_force = SkyLight { mie: 2.0, ..SkyLight::default() };
        let r = report(Some(&installed), in_force, &[("atmo.mie", 2.0)]);
        assert_eq!(r["source"], json!("package"));
        assert_eq!(r["path"], json!("content/sky/ascension.light.yaml"));
        assert_eq!(r["in_force"]["mie"], json!(2.0));
        assert_eq!(r["overrides"]["atmo.mie"], json!(2.0));
        assert!(r["yaml"].as_str().unwrap().contains("mie: 2.0"));
    }

    /// Studio's Save to map names the keys it writes
    /// (`studio::play::look`); the table matches the renderer's.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_fields_match_the_renderers_dials() {
        let ours: Vec<(&str, &str)> = sky_light::FIELDS.iter().map(|f| (f.param, f.key)).collect();
        let theirs: Vec<(&str, &str)> = native_render::atmosphere::FIELDS.iter().map(|f| (f.0, f.1)).collect();
        assert_eq!(ours, theirs);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_defaults_are_the_renderers() {
        assert_eq!(look_of(&SkyLight::default()), native_render::atmosphere::Look::default());
    }
}
