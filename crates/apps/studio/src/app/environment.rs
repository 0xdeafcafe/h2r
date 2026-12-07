//! The Light lens's Environment section (docs/apps/studio/light-lens.md,
//! "Environment"): the map's time of day and its cycle type, kept per map
//! through one store ([`EnvironmentStore`], picked by [`store`]) and put on
//! the paired game live. The window's section (`ui::light_env`) and
//! `env.get` / `env.set` (`api::environment`) call the same functions here.
//!
//! The day's shape is the game's own (`native_render::sun_cycle::pose`):
//! a static hour goes out as the Sun strip's `render.sun` yaw, pitch and
//! scale; a cycle as the `sun.time` and `sun.time.speed` params,
//! which the game advances on its own ticks; a scripted map leaves the sun
//! to its script's `sun_*` calls.
use std::path::PathBuf;
use std::time::Instant;

use native_render::sun_cycle::{self, Pose};
use serde_json::{Value, json};

use crate::app::App;
use crate::app::light_sets;
use crate::play::engine::Lighting;

/// The game's cycle params (`game_core::hot_glue::declare_cycle_params`).
/// The game's clock speed, in clock hours a game second (0: the time stands).
pub const PERIOD_PARAM: &str = "sun.time.speed";
/// The game's time of day in clock hours (NaN: the tag's sun).
pub const START_PARAM: &str = "sun.time";

/// `sun.time.speed` for a day of `minutes` game minutes.
pub fn speed_of(minutes: f32) -> f64 {
    if minutes > 0.0 { 24.0 / (f64::from(minutes) * 60.0) } else { 0.0 }
}

/// The timeline's presets: a name and its hour.
pub const PRESETS: [(&str, f32); 4] = [("Sunrise", 6.5), ("Noon", 12.0), ("Sunset", 17.5), ("Night", 0.0)];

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

/// The longest cycle the section offers, in minutes (a day of game time).
pub const PERIOD_MAX: f32 = 24.0 * 60.0;

/// The sub-panels' parameters, by name prefix: each reuses the game's own
/// dials (`play::look::dials`) whose names start so.
pub const PANELS: [(&str, &[&str]); 4] = [
    ("Sky & atmosphere", &["sky.", "atmo.", "haze."]),
    ("Clouds", &["clouds."]),
    ("Fog & volumetrics", &["vol.", "fog.", "rays.", "shafts."]),
    ("Lightmaps", &["lightmap."]),
];

/// The panel a parameter's name falls in, if any.
pub fn panel_of(name: &str) -> Option<&'static str> {
    PANELS.iter().find(|(_, prefixes)| prefixes.iter().any(|p| name.starts_with(p))).map(|(label, _)| *label)
}

/// How the map's sun moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CycleKind {
    /// It stands: at a chosen hour, or the sky's own sun (retail).
    #[default]
    Static,
    /// It walks a day of `period_minutes` from `start_hour`.
    Cycle,
    /// The map's script moves it (`sun_set`, `sun_sweep`, ...).
    Scripted,
}

impl CycleKind {
    pub const ALL: [CycleKind; 3] = [CycleKind::Static, CycleKind::Cycle, CycleKind::Scripted];

    pub fn name(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Cycle => "cycle",
            Self::Scripted => "scripted",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Static => "Static",
            Self::Cycle => "Cycle",
            Self::Scripted => "Scripted",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Self::Static => "The sun stands: at the hour chosen, or the sky's own sun (retail)",
            Self::Cycle => "The sun walks a day of the period, from the start hour, on the game's clock",
            Self::Scripted => "The map's script moves the sun (sun_set, sun_sweep, sun_strength)",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(text))
    }
}

/// A map's environment as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvDoc {
    pub kind: CycleKind,
    /// Static: the hour the sun stands at; `None` is the sky's own sun.
    pub hour: Option<f32>,
    /// Cycle: minutes of game time a day takes.
    pub period_minutes: f32,
    /// Cycle: the hour it starts at.
    pub start_hour: f32,
    /// The sun's strength at full daylight (the Sun strip's scale).
    pub strength: f32,
}

impl Default for EnvDoc {
    fn default() -> Self {
        Self { kind: CycleKind::Static, hour: None, period_minutes: 24.0, start_hour: 6.0, strength: 1.0 }
    }
}

impl EnvDoc {
    pub fn json(&self) -> Value {
        json!({
            "cycle": self.kind.name(),
            "hour": self.hour,
            "period_minutes": self.period_minutes,
            "start_hour": self.start_hour,
            "strength": self.strength,
        })
    }

    /// A doc from its JSON (a missing field is the default's); refused when
    /// a field is out of range ([`EnvDoc::check`]).
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let d = Self::default();
        let num = |k: &str, or: f32| -> Result<f32, String> {
            match v.get(k) {
                None | Some(Value::Null) => Ok(or),
                Some(x) => x.as_f64().map(|f| f as f32).ok_or_else(|| format!("{k} is a number")),
            }
        };
        let kind = match v.get("cycle").and_then(Value::as_str) {
            None => d.kind,
            Some(t) => CycleKind::parse(t).ok_or_else(|| format!("cycle is static, cycle or scripted, not {t:?}"))?,
        };
        let hour = match v.get("hour") {
            None | Some(Value::Null) => None,
            Some(x) => Some(x.as_f64().ok_or("hour is a number or null")? as f32),
        };
        let doc = Self {
            kind,
            hour,
            period_minutes: num("period_minutes", d.period_minutes)?,
            start_hour: num("start_hour", d.start_hour)?,
            strength: num("strength", d.strength)?,
        };
        doc.check()?;
        Ok(doc)
    }

    /// Hours in 0..=24, a period above 0 and at most [`PERIOD_MAX`], a
    /// strength in 0..=2 (the Sun strip's range).
    pub fn check(&self) -> Result<(), String> {
        let hour_ok = |h: f32| h.is_finite() && (0.0..=24.0).contains(&h);
        if self.hour.is_some_and(|h| !hour_ok(h)) {
            return Err("hour is 0 to 24".into());
        }
        if !hour_ok(self.start_hour) {
            return Err("start_hour is 0 to 24".into());
        }
        if !(self.period_minutes.is_finite() && self.period_minutes > 0.0 && self.period_minutes <= PERIOD_MAX) {
            return Err(format!("period_minutes is above 0 and at most {PERIOD_MAX}"));
        }
        if !(self.strength.is_finite() && (0.0..=crate::play::sun::SCALE_MAX).contains(&self.strength)) {
            return Err(format!("strength is 0 to {}", crate::play::sun::SCALE_MAX));
        }
        Ok(())
    }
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
pub trait EnvironmentStore {
    /// The map's saved environment; `None` when nothing is saved.
    fn load(&self, map: &str) -> Result<Option<EnvDoc>, String>;
    fn save(&self, map: &str, doc: &EnvDoc) -> Result<(), String>;
    /// Where the map's environment lives, for the section and `env.get`.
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

impl EnvironmentStore for FileStore {
    fn load(&self, map: &str) -> Result<Option<EnvDoc>, String> {
        let path = self.path(map);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        EnvDoc::from_json(&v).map(Some).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn save(&self, map: &str, doc: &EnvDoc) -> Result<(), String> {
        doc.check()?;
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let path = self.path(map);
        let text = serde_json::to_string_pretty(&doc.json()).map_err(|e| e.to_string())?;
        std::fs::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
    }

    fn place(&self, map: &str) -> String {
        self.path(map).display().to_string()
    }
}

/// The store in use: a file a map under the data root's `environment`.
pub fn store(app: &App) -> Box<dyn EnvironmentStore> {
    Box::new(FileStore { dir: app.data_root().join("environment") })
}

/// What the section holds between frames (on `Bridge::environment`).
#[derive(Debug, Default)]
pub struct EnvState {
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
}

impl EnvState {
    /// Whether the draft differs from what is saved.
    pub fn dirty(&self) -> bool {
        self.saved.as_ref().map_or(self.draft != EnvDoc::default(), |s| *s != self.draft)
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

    /// Takes `doc` as the draft, the timeline at its hour.
    fn take(&mut self, doc: EnvDoc) {
        self.hour = match doc.kind {
            CycleKind::Cycle => doc.start_hour,
            _ => doc.hour.unwrap_or(12.0),
        };
        self.draft = doc;
        self.cycle_from = None;
    }
}

/// The map the environment is kept for (the paired game's, else the level
/// Here), with its saved doc read once it changes.
pub fn ensure(app: &mut App) -> Result<String, String> {
    let map = light_sets::map_of(app).ok_or("no level open and no game paired: the environment is kept per map")?;
    if app.pairing.environment.map.as_deref() != Some(map.as_str()) {
        let saved = store(app).load(&map);
        let env = &mut app.pairing.environment;
        env.map = Some(map.clone());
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
    }
    Ok(map)
}

/// Whether the paired game declares the cycle params.
pub fn cycle_declared(app: &App) -> bool {
    app.pairing.engine.param(PERIOD_PARAM).is_some() && app.pairing.engine.param(START_PARAM).is_some()
}

/// Why the draft cannot go on the game now, if it cannot.
pub fn apply_off(app: &App) -> Option<&'static str> {
    if app.pairing.published.is_none() {
        return Some("no game is paired (game.status says why)");
    }
    if app.pairing.environment.draft.kind == CycleKind::Cycle && !cycle_declared(app) {
        return Some("this game lists no sun.time.speed: it has no day/night cycle");
    }
    None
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
    /// Sets the game's parameter `name` and notes it.
    fn param(&mut self, e: &mut crate::play::engine::Engine, name: &str, v: Option<f64>) {
        e.set_param(name, v);
        self.params.push((name.to_owned(), v));
    }

    /// The Sun strip's pose at `hour`: yaw, pitch and the strength times
    /// the hour's daylight.
    fn pose(&mut self, e: &mut crate::play::engine::Engine, hour: f32, strength: f32) {
        let p = sun_cycle::pose(hour);
        e.sun.set_yaw(p.yaw);
        e.sun.set_pitch(p.pitch);
        e.sun.set_scale(strength * p.light);
        if let Some(t) = strip_time(hour) {
            e.sun.time = t;
        }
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

/// Puts the draft on the paired game: a static hour as the Sun strip's
/// pose (the sky's own sun when none), a cycle as its two params, a
/// scripted map's cycle off with the sun left alone. The sun and the cycle
/// draw under Lighting Dynamic, which is chosen when it is not.
pub fn apply(app: &mut App) -> Result<Sent, String> {
    if let Some(why) = apply_off(app) {
        return Err(why.to_owned());
    }
    let doc = app.pairing.environment.draft.clone();
    let declared = cycle_declared(app);
    let mut sent = Sent::default();
    let e = &mut app.pairing.engine;
    match doc.kind {
        CycleKind::Static => {
            if declared {
                sent.param(e, PERIOD_PARAM, None);
            }
            match doc.hour {
                Some(h) if declared => {
                    sent.param(e, START_PARAM, Some(f64::from(h)));
                    if (e.sun.scale - doc.strength).abs() > 1e-6 {
                        e.sun.set_scale(doc.strength);
                        sent.sun = Some(json!({"scale": doc.strength}));
                    }
                }
                Some(h) => sent.pose(e, h, doc.strength),
                None => {
                    if declared {
                        sent.param(e, START_PARAM, None);
                    }
                    e.sun.reset();
                    sent.sun = Some(json!({"reset": true}));
                }
            }
        }
        CycleKind::Cycle => {
            sent.param(e, START_PARAM, Some(f64::from(doc.start_hour)));
            sent.param(e, PERIOD_PARAM, Some(speed_of(doc.period_minutes)));
            if (e.sun.scale - doc.strength).abs() > 1e-6 {
                e.sun.set_scale(doc.strength);
                sent.sun = Some(json!({"scale": doc.strength}));
            }
        }
        CycleKind::Scripted => {
            if declared {
                sent.param(e, PERIOD_PARAM, None);
            }
        }
    }
    if doc.kind != CycleKind::Scripted {
        sent.dynamic(e);
    }
    let env = &mut app.pairing.environment;
    env.cycle_from = (doc.kind == CycleKind::Cycle).then(|| (Instant::now(), doc.start_hour));
    Ok(sent)
}

/// Moves the timeline to `hour`: a static map's sun stands there, a
/// cycle carries on from there. Live when a game is paired (only the sun's
/// pose, or the cycle's start, goes out: a drag sends one a frame).
/// Refused for a scripted map, whose sun is its script's.
pub fn set_hour(app: &mut App, hour: f32) -> Result<Option<Sent>, String> {
    let hour = hour.clamp(0.0, 24.0);
    let paired = app.pairing.published.is_some();
    let declared = cycle_declared(app);
    let env = &mut app.pairing.environment;
    let kind = env.draft.kind;
    match kind {
        CycleKind::Scripted => return Err("this map's sun is its script's (cycle scripted)".into()),
        CycleKind::Cycle => env.draft.start_hour = hour,
        CycleKind::Static => env.draft.hour = Some(hour),
    }
    env.hour = hour;
    if !paired {
        return Ok(None);
    }
    let strength = env.draft.strength;
    let mut sent = Sent::default();
    let e = &mut app.pairing.engine;
    if kind == CycleKind::Cycle {
        if !declared {
            return Err("this game lists no sun.time.speed: it has no day/night cycle".into());
        }
        sent.param(e, START_PARAM, Some(f64::from(hour)));
        app.pairing.environment.cycle_from = Some((Instant::now(), hour));
    } else if declared {
        sent.param(e, START_PARAM, Some(f64::from(hour)));
    } else {
        sent.pose(e, hour, strength);
    }
    sent.dynamic(&mut app.pairing.engine);
    Ok(Some(sent))
}

/// The cycle type, kept in the draft and put on the game.
pub fn set_kind(app: &mut App, kind: CycleKind) -> Result<Option<Sent>, String> {
    let env = &mut app.pairing.environment;
    env.draft.kind = kind;
    env.hour = match kind {
        CycleKind::Cycle => env.draft.start_hour,
        _ => env.draft.hour.unwrap_or(env.hour),
    };
    if app.pairing.published.is_none() {
        return Ok(None);
    }
    apply(app).map(Some)
}

/// Saves the draft through the store.
pub fn save(app: &mut App) -> Result<String, String> {
    let map = ensure(app)?;
    let s = store(app);
    let doc = app.pairing.environment.draft.clone();
    s.save(&map, &doc)?;
    app.pairing.environment.saved = Some(doc);
    Ok(s.place(&map))
}

/// The draft back to what is saved (the default when nothing is).
pub fn revert(app: &mut App) {
    let env = &mut app.pairing.environment;
    let doc = env.saved.clone().unwrap_or_default();
    env.take(doc);
}

/// `env.get`'s answer.
pub fn json(app: &mut App, now: Instant) -> Value {
    let map = ensure(app).ok();
    let place = map.as_deref().map(|m| store(app).place(m));
    let declared = cycle_declared(app);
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
    let env = &app.pairing.environment;
    let hour = env.hour_now(now);
    let pose = sun_cycle::pose(hour);
    json!({
        "map": map,
        "place": place,
        "paired": app.pairing.published.is_some(),
        "cycle_declared": declared,
        "lighting": app.pairing.engine.lighting.map(Lighting::name),
        "saved": env.saved.as_ref().map(EnvDoc::json),
        "draft": env.draft.json(),
        "dirty": env.dirty(),
        "hour": hour,
        "clock": clock(hour),
        "sun": {"yaw": pose.yaw, "pitch": pose.pitch, "light": pose.light},
        "presets": PRESETS.iter().map(|(n, h)| json!({"name": n, "hour": h})).collect::<Vec<_>>(),
        "panels": panels,
        "lights": lights,
        "said": env.said,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_store_round_trips_a_doc_and_reads_none_before_a_save() {
        let dir = std::env::temp_dir().join(format!("studio-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = FileStore { dir: dir.clone() };
        assert_eq!(s.load("ascension").unwrap(), None);
        let doc = EnvDoc { kind: CycleKind::Cycle, hour: Some(17.5), period_minutes: 12.0, start_hour: 5.25, strength: 1.4 };
        s.save("ascension", &doc).unwrap();
        assert_eq!(s.load("ascension").unwrap(), Some(doc.clone()));
        assert!(s.place("ascension").ends_with("ascension.json"));
        let bad = EnvDoc { period_minutes: 0.0, ..doc };
        assert!(s.save("ascension", &bad).is_err());
        std::fs::write(dir.join("broken.json"), r#"{"cycle": "spin"}"#).unwrap();
        assert!(s.load("broken").unwrap_err().contains("cycle is static"));
        let _ = std::fs::remove_dir_all(&dir);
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
    fn a_doc_reads_its_json_and_refuses_out_of_range() {
        let d = EnvDoc::from_json(&json!({"cycle": "scripted"})).unwrap();
        assert_eq!(d, EnvDoc { kind: CycleKind::Scripted, ..EnvDoc::default() });
        assert_eq!(EnvDoc::from_json(&d.json()).unwrap(), d);
        for bad in [json!({"hour": 25}), json!({"start_hour": -1}), json!({"period_minutes": 0}), json!({"strength": 3})] {
            assert!(EnvDoc::from_json(&bad).is_err(), "{bad}");
        }
        assert_eq!(panel_of("atmo.mie"), Some("Sky & atmosphere"));
        assert_eq!(panel_of("vol.g"), Some("Fog & volumetrics"));
        assert_eq!(panel_of("clouds.coverage"), Some("Clouds"));
        assert_eq!(panel_of("gi.sky"), None);
    }
}
