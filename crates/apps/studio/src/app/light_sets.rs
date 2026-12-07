//! The Environment tool's power tools (docs/apps/studio/light-lens.md, "Quick row",
//! "A/B" and "Term views"): the owner's most-turned dials pinned in one row,
//! named dial sets saved per map with an A|B flip, and one-click views of
//! Dynamic's terms.
//!
//! Every dial is read by its name from the game's last `render.param` list
//! (`Engine::params`), so a dial the game renames or drops falls out of the
//! row and out of an applied set (listed as `missing`) instead of breaking
//! it. A set holds only the dials set when it was saved: applying it sets
//! those and puts every other set dial back to the game's default, so a set
//! is the whole look, not a delta.
//!
//! Sets are read and written through [`SetStore`] alone, and [`store`]
//! picks the one in use. A file per map under the data root is the target
//! today; repointing it (to an `atmosphere` tag) is a new [`SetStore`] and
//! one line in [`store`].
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::app::App;
use crate::play::engine::{Engine, Lighting};

/// The Quick row's dials, in the owner's order. Only those the game lists
/// are drawn ([`quick`]); the sun's follow them ([`SunDial`]).
pub const QUICK: &[&str] = &[
    "gi.sky",
    "gi.lamps",
    "gi.glow",
    "gi.water",
    "gi.exposure",
    "gi.shoulder",
    "gi.floor",
    "vol.density",
    "vol.g",
    "vol.sun",
    "vol.lamps",
    "clouds.coverage",
    "clouds.opacity",
    "clouds.height",
    "clouds.altitude",
    "sky.authored",
    "sky.cloud",
    "atmo.rayleigh",
    "atmo.mie",
];

/// One of the Sun strip's values in the Quick row: drawn when the game
/// declares the sun's `render.param`s (`sun.yaw`, `sun.pitch`), set through
/// the strip's `render.sun` (`Engine::sun`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SunDial {
    Yaw,
    Pitch,
    Time,
}

impl SunDial {
    pub fn name(self) -> &'static str {
        match self {
            Self::Yaw => "sun.yaw",
            Self::Pitch => "sun.pitch",
            Self::Time => "sun.time",
        }
    }
}

/// One entry of the Quick row.
#[derive(Clone, Debug, PartialEq)]
pub enum Quick {
    /// A `render.param` the game lists, by name.
    Param(String),
    Sun(SunDial),
}

impl Quick {
    pub fn name(&self) -> &str {
        match self {
            Self::Param(n) => n,
            Self::Sun(s) => s.name(),
        }
    }
}

fn listed<'a>(params: &'a [Value], name: &str) -> Option<&'a Value> {
    params.iter().find(|p| p["name"].as_str() == Some(name))
}

/// The Quick row for the game's list `params`: [`QUICK`] in its order, kept
/// only where the game lists the dial, then the sun's yaw and pitch (each
/// when the game declares it) and the time of day (when it declares both).
pub fn quick(params: &[Value]) -> Vec<Quick> {
    let mut row: Vec<Quick> =
        QUICK.iter().filter(|n| listed(params, n).is_some()).map(|n| Quick::Param((*n).to_owned())).collect();
    let yaw = listed(params, SunDial::Yaw.name()).is_some();
    let pitch = listed(params, SunDial::Pitch.name()).is_some();
    if yaw {
        row.push(Quick::Sun(SunDial::Yaw));
    }
    if pitch {
        row.push(Quick::Sun(SunDial::Pitch));
    }
    if yaw && pitch {
        row.push(Quick::Sun(SunDial::Time));
    }
    row
}

/// A one-click view of Dynamic's light: all of it, or one term alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Term {
    /// Every term: both view dials at the game's default.
    Dynamic,
    /// The lightmap's ambient alone (`lightmap.view` 5).
    Ambient,
    /// The live sky term alone (`gi.view` 1).
    Sky,
    /// The live bounce alone (`gi.view` 2).
    Bounce,
}

pub const LIGHTMAP_VIEW: &str = "lightmap.view";
pub const GI_VIEW: &str = "gi.view";

impl Term {
    pub const ALL: [Term; 4] = [Term::Dynamic, Term::Ambient, Term::Sky, Term::Bounce];

    /// The name `light.view` takes.
    pub fn name(self) -> &'static str {
        match self {
            Self::Dynamic => "dynamic",
            Self::Ambient => "ambient",
            Self::Sky => "sky",
            Self::Bounce => "bounce",
        }
    }

    /// The lens's label. Dynamic's is "All terms": the A/B slots already
    /// name a "Dynamic", and a control's name is its own in the lens.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dynamic => "All terms",
            Self::Ambient => "Ambient term",
            Self::Sky => "Sky term",
            Self::Bounce => "Bounce term",
        }
    }

    pub fn parse(text: &str) -> Option<Term> {
        Self::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(text.trim()))
    }

    /// The view dials the term sets: a value, or `None` for the game's
    /// default (every term).
    pub fn sets(self) -> [(&'static str, Option<f64>); 2] {
        match self {
            Self::Dynamic => [(LIGHTMAP_VIEW, None), (GI_VIEW, None)],
            Self::Ambient => [(LIGHTMAP_VIEW, Some(5.0)), (GI_VIEW, None)],
            Self::Sky => [(LIGHTMAP_VIEW, None), (GI_VIEW, Some(1.0))],
            Self::Bounce => [(LIGHTMAP_VIEW, None), (GI_VIEW, Some(2.0))],
        }
    }
}

/// A row's value: the set one, else the game's.
fn value_of(row: &Value) -> Option<f64> {
    row["value"].as_f64().or_else(|| row["default"].as_f64())
}

/// The term the view dials show now, `None` when they show something no
/// term is (another `lightmap.view` or `gi.view` term).
pub fn term_now(params: &[Value]) -> Option<Term> {
    let view = |n: &str| listed(params, n).and_then(value_of).map_or(0, |v| v.round() as i64);
    match (view(LIGHTMAP_VIEW), view(GI_VIEW)) {
        (0, 0) => Some(Term::Dynamic),
        (5, 0) => Some(Term::Ambient),
        (0, 1) => Some(Term::Sky),
        (0, 2) => Some(Term::Bounce),
        _ => None,
    }
}

/// The sets a term asks of the game's list `params`: each view dial the game
/// lists. Refused when the game lists neither, or not the one the term
/// turns on.
pub fn plan_term(term: Term, params: &[Value]) -> Result<Vec<(String, Option<f64>)>, String> {
    let mut out = Vec::new();
    for (name, value) in term.sets() {
        match listed(params, name) {
            Some(_) => out.push((name.to_owned(), value)),
            None if value.is_some() => return Err(format!("the game lists no {name}: it cannot show {}", term.name())),
            None => {}
        }
    }
    if out.is_empty() {
        return Err(format!("the game lists neither {LIGHTMAP_VIEW} nor {GI_VIEW}"));
    }
    Ok(out)
}

/// The Sun strip's pose a set keeps (degrees, strength).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunPose {
    pub yaw: f32,
    pub pitch: f32,
    pub scale: f32,
}

/// A named set of dials, saved per map.
#[derive(Clone, Debug, PartialEq)]
pub struct DialSet {
    pub name: String,
    /// The lighting it was saved under (`graphics.lighting`), when chosen.
    pub lighting: Option<Lighting>,
    /// Each dial set when it was saved, by name.
    pub values: BTreeMap<String, f64>,
    /// The Sun strip's pose, when it was set.
    pub sun: Option<SunPose>,
}

impl DialSet {
    pub fn json(&self) -> Value {
        json!({
            "name": self.name,
            "lighting": self.lighting.map(Lighting::name),
            "values": self.values,
            "sun": self.sun.map(|s| json!({"yaw": s.yaw, "pitch": s.pitch, "scale": s.scale})),
        })
    }

    /// A set from its JSON; `None` without a name.
    pub fn from_json(v: &Value) -> Option<DialSet> {
        let name = v["name"].as_str().filter(|n| !n.trim().is_empty())?.to_owned();
        let values = v["values"]
            .as_object()
            .map(|o| o.iter().filter_map(|(k, v)| v.as_f64().map(|n| (k.clone(), n))).collect())
            .unwrap_or_default();
        let sun = match (v["sun"]["yaw"].as_f64(), v["sun"]["pitch"].as_f64()) {
            (Some(yaw), Some(pitch)) => Some(SunPose {
                yaw: yaw as f32,
                pitch: pitch as f32,
                scale: v["sun"]["scale"].as_f64().unwrap_or(1.0) as f32,
            }),
            _ => None,
        };
        Some(DialSet { name, lighting: v["lighting"].as_str().and_then(Lighting::parse), values, sun })
    }
}

/// The set of the dials as `e` holds them now: every listed dial set this
/// session (a finite value), the lighting chosen and the Sun strip's pose
/// once set.
pub fn capture(name: &str, e: &Engine) -> DialSet {
    let values = e
        .params
        .iter()
        .flatten()
        .filter(|row| row["set"].as_bool().unwrap_or(false))
        .filter_map(|row| {
            let v = row["value"].as_f64().filter(|v| v.is_finite())?;
            Some((row["name"].as_str()?.to_owned(), v))
        })
        .collect();
    let sun = e.sun.touched.then_some(SunPose { yaw: e.sun.yaw, pitch: e.sun.pitch, scale: e.sun.scale });
    DialSet { name: name.trim().to_owned(), lighting: e.lighting, values, sun }
}

/// What applying a set does to the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Apply {
    /// `render.param` sets: a value, or `None` for the game's default.
    pub params: Vec<(String, Option<f64>)>,
    /// Dials of the set the game does not list (renamed or gone).
    pub missing: Vec<String>,
    pub lighting: Option<Lighting>,
    pub sun: Option<SunPose>,
}

impl Apply {
    pub fn json(&self) -> Value {
        json!({
            "params": self.params.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>(),
            "missing": self.missing,
            "lighting": self.lighting.map(Lighting::name),
            "sun": self.sun.map(|s| json!({"yaw": s.yaw, "pitch": s.pitch, "scale": s.scale})),
        })
    }
}

/// The sets applying `set` asks of the game's list `params`: each of its
/// dials the game lists, unless it already holds that value; every other
/// dial set now back to its default.
pub fn plan_apply(set: &DialSet, params: &[Value]) -> Apply {
    let mut out = Vec::new();
    for row in params {
        let Some(name) = row["name"].as_str() else { continue };
        let is_set = row["set"].as_bool().unwrap_or(false);
        match set.values.get(name) {
            Some(v) => {
                if !(is_set && row["value"].as_f64() == Some(*v)) {
                    out.push((name.to_owned(), Some(*v)));
                }
            }
            None if is_set => out.push((name.to_owned(), None)),
            None => {}
        }
    }
    let missing = set.values.keys().filter(|n| listed(params, n).is_none()).cloned().collect();
    Apply { params: out, missing, lighting: set.lighting, sun: set.sun }
}

/// Puts `a` on the game: the sets through `Engine::set_param` (sent at the
/// next frame), the lighting and the Sun strip's pose.
pub fn apply_to(e: &mut Engine, a: &Apply) {
    for (name, value) in &a.params {
        e.set_param(name, *value);
    }
    if let Some(l) = a.lighting
        && e.lighting != Some(l)
    {
        e.choose_lighting(l);
    }
    if let Some(s) = a.sun {
        e.sun.set_yaw(s.yaw);
        e.sun.set_pitch(s.pitch);
        e.sun.set_scale(s.scale);
    }
}

/// Where sets are read and written. [`store`] picks the one in use.
pub trait SetStore {
    /// The map's sets, in the order saved; none when nothing is saved.
    fn load(&self, map: &str) -> Result<Vec<DialSet>, String>;
    /// Replaces the map's sets.
    fn save(&self, map: &str, sets: &[DialSet]) -> Result<(), String>;
    /// Where the map's sets live, for the lens and `light.sets`.
    fn place(&self, map: &str) -> String;
}

/// A JSON file a map under `dir`: `<dir>/<map>.json`.
pub struct FileStore {
    pub dir: PathBuf,
}

impl FileStore {
    fn path(&self, map: &str) -> PathBuf {
        self.dir.join(format!("{map}.json"))
    }
}

impl SetStore for FileStore {
    fn load(&self, map: &str) -> Result<Vec<DialSet>, String> {
        let path = self.path(map);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(v["sets"].as_array().into_iter().flatten().filter_map(DialSet::from_json).collect())
    }

    fn save(&self, map: &str, sets: &[DialSet]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let path = self.path(map);
        let v = json!({"format": 1, "map": map, "sets": sets.iter().map(DialSet::json).collect::<Vec<_>>()});
        let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
        std::fs::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
    }

    fn place(&self, map: &str) -> String {
        self.path(map).display().to_string()
    }
}

/// The store sets go through: the one place to repoint them.
pub fn store(app: &App) -> impl SetStore {
    FileStore { dir: app.data_root().join("light-sets") }
}

/// The map's bare name: `ascension` for `maps/Ascension.map`.
pub fn bare(map: &str) -> String {
    let file = map.rsplit(['/', '\\']).next().unwrap_or(map);
    file.strip_suffix(".map").unwrap_or(file).to_ascii_lowercase()
}

/// The map sets are kept for: the paired game's, else the level Here.
pub fn map_of(app: &App) -> Option<String> {
    let game = app.pairing.published.as_ref().and_then(|p| p["map"].as_str()).map(str::to_owned);
    game.or_else(|| crate::app::places::here_map(app)).map(|m| bare(&m)).filter(|m| !m.is_empty())
}

/// What an A or B slot flips to.
#[derive(Clone, Debug, PartialEq)]
pub enum Snapshot {
    /// One of the lighting choices, the dials left as they are.
    Lighting(Lighting),
    /// A named set of the map's.
    Set(String),
}

impl Snapshot {
    pub fn label(&self) -> String {
        match self {
            Self::Lighting(l) => l.label().to_owned(),
            Self::Set(n) => n.clone(),
        }
    }

    pub fn json(&self) -> Value {
        match self {
            Self::Lighting(l) => json!({"lighting": l.name()}),
            Self::Set(n) => json!({"set": n}),
        }
    }
}

/// The power tools' state between frames (on `Bridge::light_tools`).
#[derive(Debug)]
pub struct LightTools {
    pub a: Snapshot,
    pub b: Snapshot,
    /// Whether B is the slot on.
    pub on_b: bool,
    /// The map's sets as last read: the map and its sets.
    cache: Option<(String, Vec<DialSet>)>,
    /// The per-light inspector (`app::light_inspect`).
    pub inspect: super::light_inspect::Inspector,
}

impl Default for LightTools {
    fn default() -> Self {
        LightTools {
            a: Snapshot::Lighting(Lighting::Retail),
            b: Snapshot::Lighting(Lighting::Dynamic),
            on_b: false,
            cache: None,
            inspect: Default::default(),
        }
    }
}

impl LightTools {
    pub fn slot(&self, b: bool) -> &Snapshot {
        if b { &self.b } else { &self.a }
    }

    pub fn set_slot(&mut self, b: bool, s: Snapshot) {
        if b {
            self.b = s;
        } else {
            self.a = s;
        }
    }

    pub fn ab_json(&self) -> Value {
        json!({"a": self.a.json(), "b": self.b.json(), "on": if self.on_b { "b" } else { "a" }})
    }
}

/// The map's sets, read through the store once and kept until a write.
pub fn sets(app: &mut App) -> Result<(String, Vec<DialSet>), String> {
    let map = map_of(app).ok_or("no level open and no game paired: sets are kept per map")?;
    if let Some((m, s)) = &app.pairing.light_tools.cache
        && *m == map
    {
        return Ok((map, s.clone()));
    }
    let loaded = store(app).load(&map)?;
    app.pairing.light_tools.cache = Some((map.clone(), loaded.clone()));
    Ok((map, loaded))
}

fn write(app: &mut App, map: &str, sets: Vec<DialSet>) -> Result<(), String> {
    store(app).save(map, &sets)?;
    app.pairing.light_tools.cache = Some((map.to_owned(), sets));
    Ok(())
}

/// Saves the dials as they are now as the set `name` of the map, replacing
/// one of that name.
pub fn save(app: &mut App, name: &str) -> Result<DialSet, String> {
    if name.trim().is_empty() {
        return Err("a set needs a name".into());
    }
    if app.pairing.engine.params.is_none() {
        return Err("the game has not listed its dials yet: nothing to save".into());
    }
    let (map, mut all) = sets(app)?;
    let set = capture(name, &app.pairing.engine);
    match all.iter_mut().find(|s| s.name == set.name) {
        Some(old) => *old = set.clone(),
        None => all.push(set.clone()),
    }
    write(app, &map, all)?;
    Ok(set)
}

/// Deletes the map's set `name`; a slot that named it goes back to its
/// lighting default.
pub fn delete(app: &mut App, name: &str) -> Result<(), String> {
    let (map, mut all) = sets(app)?;
    let before = all.len();
    all.retain(|s| s.name != name);
    if all.len() == before {
        return Err(format!("{map} has no set {name:?}"));
    }
    write(app, &map, all)?;
    let t = &mut app.pairing.light_tools;
    for (b, fallback) in [(false, Lighting::Retail), (true, Lighting::Dynamic)] {
        if *t.slot(b) == Snapshot::Set(name.to_owned()) {
            t.set_slot(b, Snapshot::Lighting(fallback));
        }
    }
    Ok(())
}

/// Puts `snap` on the game: a lighting choice, or a set of the map's.
pub fn apply(app: &mut App, snap: &Snapshot) -> Result<Apply, String> {
    let a = match snap {
        Snapshot::Lighting(l) => Apply { params: Vec::new(), missing: Vec::new(), lighting: Some(*l), sun: None },
        Snapshot::Set(name) => {
            let (map, all) = sets(app)?;
            let set = all.iter().find(|s| s.name == *name).ok_or_else(|| format!("{map} has no set {name:?}"))?;
            let params =
                app.pairing.engine.params.as_deref().ok_or("the game has not listed its dials yet: nothing to set")?;
            plan_apply(set, params)
        }
    };
    apply_to(&mut app.pairing.engine, &a);
    Ok(a)
}

/// The A|B toggle: turns slot `b` (or A) on and applies it.
pub fn choose(app: &mut App, b: bool) -> Result<Apply, String> {
    let snap = app.pairing.light_tools.slot(b).clone();
    let a = apply(app, &snap)?;
    app.pairing.light_tools.on_b = b;
    Ok(a)
}

/// The flip key: the other slot on.
pub fn flip(app: &mut App) -> Result<Apply, String> {
    let b = !app.pairing.light_tools.on_b;
    choose(app, b)
}

/// A term view on the game: its view dials set, and Dynamic chosen (the
/// terms are Dynamic's).
pub fn view(app: &mut App, term: Term) -> Result<Vec<(String, Option<f64>)>, String> {
    let params = app.pairing.engine.params.as_deref().ok_or("the game has not listed its dials yet")?;
    let sets = plan_term(term, params)?;
    let e = &mut app.pairing.engine;
    for (name, value) in &sets {
        e.set_param(name, *value);
    }
    if e.lighting != Some(Lighting::Dynamic) {
        e.choose_lighting(Lighting::Dynamic);
    }
    Ok(sets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::engine::{Ask, params_of};

    fn s(name: &str, value: Option<f64>) -> (String, Option<f64>) {
        (name.to_owned(), value)
    }

    fn row(name: &str, value: f64, set: bool) -> Value {
        json!({"name": name, "value": value, "default": 0.0, "about": "", "set": set})
    }

    /// A game's list: some of the Quick row's dials, out of order, with
    /// others between them.
    fn list() -> Vec<Value> {
        vec![
            row("gi.floor", 0.03, false),
            row("lightmap.scale", 1.0, false),
            row("vol.g", 0.4, false),
            row("gi.sky", 1.0, false),
            row("clouds.coverage", 0.5, false),
            row("atmo.mie", 1.0, false),
            row("sun.yaw", f64::NAN, false),
            row("sun.pitch", f64::NAN, false),
            row("gi.view", 0.0, false),
            row("lightmap.view", 0.0, false),
        ]
    }

    #[test]
    fn the_quick_row_is_the_owners_order_of_what_the_game_lists() {
        let names: Vec<String> = quick(&list()).iter().map(|q| q.name().to_owned()).collect();
        assert_eq!(
            names,
            ["gi.sky", "gi.floor", "vol.g", "clouds.coverage", "atmo.mie", "sun.yaw", "sun.pitch", "sun.time"]
        );
        // A dial the game does not list is not drawn; no sun params, no sun.
        let few = vec![row("gi.lamps", 1.0, false), row("vol.density", 0.1, false), row("sun.yaw", 0.0, false)];
        assert_eq!(quick(&few), [Quick::Param("gi.lamps".into()), Quick::Param("vol.density".into()), Quick::Sun(SunDial::Yaw)]);
        assert!(quick(&[]).is_empty());
    }

    #[test]
    fn each_term_sets_its_view_dial_and_resets_the_other() {
        let l = list();
        assert_eq!(plan_term(Term::Ambient, &l).unwrap(), [s("lightmap.view", Some(5.0)), s("gi.view", None)]);
        assert_eq!(plan_term(Term::Sky, &l).unwrap(), [s("lightmap.view", None), s("gi.view", Some(1.0))]);
        assert_eq!(plan_term(Term::Bounce, &l).unwrap(), [s("lightmap.view", None), s("gi.view", Some(2.0))]);
        assert_eq!(plan_term(Term::Dynamic, &l).unwrap(), [s("lightmap.view", None), s("gi.view", None)]);
        // Without gi.view the live terms cannot show; Ambient still can.
        let no_gi: Vec<Value> = l.iter().filter(|r| r["name"] != "gi.view").cloned().collect();
        assert!(plan_term(Term::Sky, &no_gi).unwrap_err().contains("gi.view"));
        assert_eq!(plan_term(Term::Ambient, &no_gi).unwrap(), [s("lightmap.view", Some(5.0))]);
        assert!(plan_term(Term::Dynamic, &[]).is_err());
        assert_eq!(Term::parse("Bounce"), Some(Term::Bounce));
        assert_eq!(Term::parse("lit"), None);
    }

    #[test]
    fn the_term_now_is_read_from_the_view_dials() {
        let mut l = list();
        assert_eq!(term_now(&l), Some(Term::Dynamic));
        l[8] = row("gi.view", 2.0, true);
        assert_eq!(term_now(&l), Some(Term::Bounce));
        l[9] = row("lightmap.view", 5.0, true);
        assert_eq!(term_now(&l), None, "two terms at once is no one view");
        l[8] = row("gi.view", 0.0, false);
        assert_eq!(term_now(&l), Some(Term::Ambient));
    }

    /// A set is the dials set when saved; applied, it sets those, resets
    /// the other set ones and names the dials the game no longer lists.
    #[test]
    // Engine's private fields rule out a struct literal here.
    #[allow(clippy::field_reassign_with_default)]
    fn a_set_saves_and_applies_by_name() {
        let mut e = Engine::default();
        let mut l = list();
        l[3] = row("gi.sky", 1.6, true);
        l[2] = row("vol.g", 0.7, true);
        e.params = Some(params_of(&json!({"params": l})));
        e.lighting = Some(Lighting::Dynamic);
        let warm = capture(" warm ", &e);
        assert_eq!(warm.name, "warm");
        assert_eq!(warm.values, BTreeMap::from([("gi.sky".to_owned(), 1.6), ("vol.g".to_owned(), 0.7)]));
        assert_eq!((warm.lighting, warm.sun), (Some(Lighting::Dynamic), None));

        // The game now: gi.sky back at default, gi.floor set, vol.g renamed.
        let now = vec![row("gi.sky", 1.0, false), row("gi.floor", 0.1, true), row("vol.phase", 0.4, false)];
        let mut old = warm.clone();
        old.values.insert("gone.dial".into(), 3.0);
        let a = plan_apply(&old, &now);
        assert_eq!(a.params, [s("gi.sky", Some(1.6)), s("gi.floor", None)]);
        assert_eq!(a.missing, ["gone.dial", "vol.g"]);
        // A dial already at the set's value is not sent again.
        let same = vec![row("gi.sky", 1.6, true)];
        assert!(plan_apply(&warm, &same).params.is_empty());

        e.params = Some(now);
        e.lighting = Some(Lighting::Retail);
        e.asks.clear();
        apply_to(&mut e, &a);
        assert_eq!(
            e.asks,
            [
                Ask::Param { name: "gi.sky".into(), value: json!(1.6) },
                Ask::Param { name: "gi.floor".into(), value: Value::Null },
                Ask::Lighting(Lighting::Dynamic),
            ]
        );
    }

    #[test]
    fn sets_round_trip_through_the_file_store() {
        let dir = std::env::temp_dir().join(format!("h2e-light-sets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = FileStore { dir: dir.clone() };
        assert!(store.load("ascension").unwrap().is_empty(), "no file: no sets");
        let sets = vec![
            DialSet {
                name: "warm".into(),
                lighting: Some(Lighting::Dynamic),
                values: BTreeMap::from([("gi.sky".to_owned(), 1.6), ("clouds.coverage".to_owned(), 0.35)]),
                sun: Some(SunPose { yaw: 40.0, pitch: 25.0, scale: 1.2 }),
            },
            DialSet { name: "flat".into(), lighting: None, values: BTreeMap::new(), sun: None },
        ];
        store.save("ascension", &sets).unwrap();
        assert_eq!(store.load("ascension").unwrap(), sets);
        assert!(store.load("headlong").unwrap().is_empty(), "sets are per map");
        assert!(store.place("ascension").ends_with("ascension.json"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_map_is_kept_by_its_bare_name() {
        assert_eq!(bare("maps/Ascension.map"), "ascension");
        assert_eq!(bare("05a_deltaapproach"), "05a_deltaapproach");
    }
}
