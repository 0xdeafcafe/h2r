//! A map's time of day, as saved with the map
//! (docs/apps/studio/light-lens.md, "Time of day"): the hour its sun
//! stands at, or the day it walks and how fast, or that its script moves
//! the sun, the sun's strength and the cloud layer's fields set over its
//! own (the cover first). Studio's time-of-day bar and Environment tool write it (`studio::app::environment`'s store); the game reads it at
//! every map load (`game_render::sky_light_package::ensure`), so a map
//! loads at its own time of day, paired or not.
//!
//! One JSON file a map: `<data root>/environment/<map>.json` ([`path`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The folder under a data root that holds a file a map.
pub const DIR: &str = "environment";

/// Whether `name` can name a preset (its file's stem): lower case letters,
/// digits and `_`.
pub fn valid_preset_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The cloud field that is the cover (`clouds.coverage`).
pub const COVERAGE: &str = "coverage";

/// The longest day a cycle takes, in game minutes.
pub const PERIOD_MAX: f32 = 24.0 * 60.0;

/// The strongest sun (the Sun strip's scale range, 0 to this).
pub const STRENGTH_MAX: f32 = 2.0;

/// The map's file under `data_root`: `<data_root>/environment/<map>.json`.
pub fn path(data_root: &Path, map: &str) -> PathBuf {
    data_root.join(DIR).join(format!("{map}.json"))
}

/// The game's clock speed for a day of `minutes` game minutes, in clock
/// hours a game second (`sun.time.speed`); 0 for none.
pub fn speed_of(minutes: f32) -> f64 {
    if minutes > 0.0 { 24.0 / (f64::from(minutes) * 60.0) } else { 0.0 }
}

/// How the map's sun moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CycleKind {
    /// It stands: at a chosen hour, at a sun dragged off the day's path,
    /// or the sky's own sun (retail).
    #[default]
    Static,
    /// It walks a day of `period_minutes` from `start_hour`.
    Cycle,
    /// The map's script moves it (`time_of_day_*`, `sun_*`).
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
            Self::Static => "The sun stands: at the hour chosen, where it was dragged, or the sky's own sun (retail)",
            Self::Cycle => "The sun walks a day of the period, from the start hour, on the game's clock",
            Self::Scripted => "The map's script moves the sun (time_of_day_set, time_of_day_fade, sun_set, sun_sweep)",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(text))
    }
}

/// Which sky a map is seen under (Studio's Environment, Sky section): the
/// retail sky model as it is, or the 3D sky (docs/engine/native-render/
/// notes/2026-12-07-3d-sky.md): the ring and planets as distant bodies that
/// the sun passes behind. An option the user picks per map and can switch
/// back; the original is the default and what a map with no saved
/// environment has. It changes nothing under Retail or Evolved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkyChoice {
    #[default]
    Original,
    Threed,
}

impl SkyChoice {
    pub const ALL: [SkyChoice; 2] = [SkyChoice::Original, SkyChoice::Threed];

    /// The saved word.
    pub fn name(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Threed => "3d",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(text))
    }
}

/// A map's environment as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvDoc {
    /// The sky the map is seen under (`"sky"`: `original` or `3d`).
    pub sky: SkyChoice,
    /// The sky preset picked (`"sky": {"preset": "delta_halo"}`, a
    /// `sky-preset` item of the `content/sky` package): the bodies a map
    /// load resolves when the doc holds none of its own (`"bodies"` are the
    /// preset's, tuned). `None`: the map's own sky's preset
    /// (`level_light::sky_preset_package::default_for`).
    pub preset: Option<String>,
    /// The 3D sky's bodies (`"bodies"`, [`crate::sky3d`]): the level's own
    /// ring, planet and moon as its sky model paints them, as the owner
    /// placed them. Drawn only under [`SkyChoice::Threed`]; kept when the
    /// map switches back, so the 3D sky returns as it was left.
    pub bodies: Vec<crate::sky3d::Body>,
    pub kind: CycleKind,
    /// Static: the hour the sun stands at; `None` is the sky's own sun.
    pub hour: Option<f32>,
    /// Static: a sun dragged off the day's path, `[yaw, pitch]` in
    /// degrees (z up, yaw about z from +x). It stands in place of `hour`.
    pub sun: Option<[f32; 2]>,
    /// Cycle: minutes of game time a day takes.
    pub period_minutes: f32,
    /// Cycle: the hour it starts at.
    pub start_hour: f32,
    /// The sun's strength at full daylight (the Sun strip's scale).
    pub strength: f32,
    /// The map's cloud layer's fields set over its own, by the
    /// `sky_clouds::FIELDS` name (`coverage`: the share of the sky that is
    /// cloud, 0 clear to 1 overcast): the game's `clouds.<field>` params.
    /// Empty: the layer's own. Kept here until the cloud layer is a tag
    /// (Studio's `app::clouds::CloudStore`).
    pub clouds: BTreeMap<String, f32>,
    /// The adaptive exposure under Dynamic lighting (`"exposure"`,
    /// [`crate::exposure::ExposureDoc`]).
    pub exposure: crate::exposure::ExposureDoc,
    /// The night's dials set over the preset, by [`crate::night::DIALS`]
    /// name (`night.floor`, `moon.strength`, `night.sky.up.b` ...): the
    /// game's `render.param`s of the same names. Empty: the preset, which
    /// is Halo's night look. Game-neutral: Halo 1, 2 and 3 maps alike.
    pub night: crate::night::Set,
}

impl Default for EnvDoc {
    fn default() -> Self {
        Self {
            sky: SkyChoice::Original,
            preset: None,
            bodies: Vec::new(),
            kind: CycleKind::Static,
            hour: None,
            sun: None,
            period_minutes: 24.0,
            start_hour: 6.0,
            strength: 1.0,
            clouds: BTreeMap::new(),
            exposure: crate::exposure::ExposureDoc::default(),
            night: BTreeMap::new(),
        }
    }
}

impl EnvDoc {
    pub fn json(&self) -> Value {
        json!({
            "sky": match &self.preset {
                None => json!(self.sky.name()),
                Some(p) => json!({"choice": self.sky.name(), "preset": p}),
            },
            "bodies": crate::sky3d::json(&self.bodies),
            "cycle": self.kind.name(),
            "hour": self.hour,
            "sun": self.sun.map(|[yaw, pitch]| json!({"yaw": yaw, "pitch": pitch})),
            "period_minutes": self.period_minutes,
            "start_hour": self.start_hour,
            "strength": self.strength,
            "clouds": self.clouds,
            "exposure": self.exposure.json(),
            "night": self.night,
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
        let (sky, preset) = match v.get("sky") {
            None | Some(Value::Null) => (d.sky, None),
            Some(Value::String(t)) => (SkyChoice::parse(t).ok_or_else(|| format!("sky is original or 3d, not {t:?}"))?, None),
            Some(Value::Object(m)) => {
                if let Some(k) = m.keys().find(|k| !["choice", "preset"].contains(&k.as_str())) {
                    return Err(format!("sky has no field {k:?} (choice, preset)"));
                }
                let preset = match m.get("preset") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(n)) => Some(n.clone()),
                    Some(_) => return Err("sky.preset is a preset's name".into()),
                };
                // A pick with no choice is the 3D sky: a preset is a 3D sky's.
                let choice = match m.get("choice").and_then(Value::as_str) {
                    None => SkyChoice::Threed,
                    Some(t) => SkyChoice::parse(t).ok_or_else(|| format!("sky.choice is original or 3d, not {t:?}"))?,
                };
                (choice, preset)
            }
            Some(_) => return Err("sky is original, 3d or {preset}".into()),
        };
        let bodies = match v.get("bodies") {
            None | Some(Value::Null) => Vec::new(),
            Some(b) => crate::sky3d::from_json(b)?,
        };
        let hour = match v.get("hour") {
            None | Some(Value::Null) => None,
            Some(x) => Some(x.as_f64().ok_or("hour is a number or null")? as f32),
        };
        let sun = match v.get("sun") {
            None | Some(Value::Null) => None,
            Some(s) => {
                let angle = |k: &str| s.get(k).and_then(Value::as_f64).map(|f| f as f32);
                match (angle("yaw"), angle("pitch")) {
                    (Some(yaw), Some(pitch)) => Some([yaw, pitch]),
                    _ => return Err("sun is {yaw, pitch} in degrees, or null".into()),
                }
            }
        };
        let mut clouds = BTreeMap::new();
        match v.get("clouds") {
            None | Some(Value::Null) => {}
            Some(Value::Object(m)) => {
                for (k, x) in m {
                    clouds.insert(k.clone(), x.as_f64().ok_or_else(|| format!("clouds.{k} is a number"))? as f32);
                }
            }
            Some(_) => return Err("clouds is {field: number}".into()),
        }
        let exposure = match v.get("exposure") {
            None | Some(Value::Null) => d.exposure,
            Some(e) => crate::exposure::ExposureDoc::from_json(e)?,
        };
        let mut night = crate::night::Set::new();
        match v.get("night") {
            None | Some(Value::Null) => {}
            Some(Value::Object(m)) => {
                for (k, x) in m {
                    night.insert(k.clone(), x.as_f64().ok_or_else(|| format!("night.{k} is a number"))? as f32);
                }
            }
            Some(_) => return Err("night is {dial: number}".into()),
        }
        let doc = Self {
            exposure,
            night,
            sky,
            preset,
            bodies,
            kind,
            hour,
            sun,
            clouds,
            period_minutes: num("period_minutes", d.period_minutes)?,
            start_hour: num("start_hour", d.start_hour)?,
            strength: num("strength", d.strength)?,
        };
        doc.check()?;
        Ok(doc)
    }

    /// Hours in 0..=24, a period above 0 and at most [`PERIOD_MAX`], a
    /// strength in 0..=[`STRENGTH_MAX`], a sun's pitch in -90..=90.
    pub fn check(&self) -> Result<(), String> {
        let hour_ok = |h: f32| h.is_finite() && (0.0..=24.0).contains(&h);
        if self.hour.is_some_and(|h| !hour_ok(h)) {
            return Err("hour is 0 to 24".into());
        }
        if !hour_ok(self.start_hour) {
            return Err("start_hour is 0 to 24".into());
        }
        if let Some([yaw, pitch]) = self.sun
            && !(yaw.is_finite() && pitch.is_finite() && (-90.0..=90.0).contains(&pitch))
        {
            return Err("sun's pitch is -90 to 90 degrees and its yaw a number".into());
        }
        crate::sky3d::check(&self.bodies)?;
        self.exposure.check()?;
        crate::night::check(&self.night)?;
        if let Some(p) = &self.preset
            && !valid_preset_name(p)
        {
            return Err(format!("sky.preset is a preset's name (lower case letters, digits and _), not {p:?}"));
        }
        if let Some((k, _)) = self.clouds.iter().find(|(_, v)| !v.is_finite()) {
            return Err(format!("clouds.{k} is a number"));
        }
        if self.cloud_cover().is_some_and(|c| !(0.0..=1.0).contains(&c)) {
            return Err("clouds.coverage is 0 (clear) to 1 (overcast)".into());
        }
        if !(self.period_minutes.is_finite() && self.period_minutes > 0.0 && self.period_minutes <= PERIOD_MAX) {
            return Err(format!("period_minutes is above 0 and at most {PERIOD_MAX}"));
        }
        if !(self.strength.is_finite() && (0.0..=STRENGTH_MAX).contains(&self.strength)) {
            return Err(format!("strength is 0 to {STRENGTH_MAX}"));
        }
        Ok(())
    }

    /// The cloud cover set over the layer's, 0 to 1.
    pub fn cloud_cover(&self) -> Option<f32> {
        self.clouds.get(COVERAGE).copied()
    }

    /// The text a file holds.
    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(&self.json()).unwrap_or_default() + "\n"
    }

    /// The doc a file's text holds.
    pub fn parse(text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        Self::from_json(&v)
    }

    /// What the game sets at a map load for this doc ([`Start`]).
    pub fn start(&self) -> Start {
        let scale = Some(self.strength).filter(|s| (*s - 1.0).abs() > 1e-6);
        let sun = match self.kind {
            CycleKind::Static => match (self.sun, self.hour) {
                (Some(sun), _) => Start { angles: Some(sun), scale, ..Start::default() },
                (None, Some(h)) => Start { time: Some(h), speed: Some(0.0), scale, ..Start::default() },
                (None, None) => Start { scale, ..Start::default() },
            },
            CycleKind::Cycle => Start {
                time: Some(self.start_hour),
                speed: Some(speed_of(self.period_minutes) as f32),
                scale,
                ..Start::default()
            },
            CycleKind::Scripted => Start { scale, ..Start::default() },
        };
        Start { clouds: self.clouds.clone(), night: self.night.clone(), sky: self.sky, preset: self.preset.clone(), bodies: self.bodies.clone(), exposure: self.exposure, ..sun }
    }
}

/// What a map load puts on the live sun for a saved doc: `sun.time`,
/// `sun.time.speed`, the sun's angles (degrees), its strength and the
/// cloud cover. A `None`
/// leaves that one to the map's sky and script.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    pub time: Option<f32>,
    pub speed: Option<f32>,
    pub angles: Option<[f32; 2]>,
    pub scale: Option<f32>,
    /// The cloud fields set over the layer's (`clouds.<field>`).
    pub clouds: BTreeMap<String, f32>,
    /// The night's dials set over the preset ([`EnvDoc::night`]); every
    /// other dial goes back to the preset at the map load.
    pub night: crate::night::Set,
    /// The sky the map is seen under.
    pub sky: SkyChoice,
    /// The sky preset picked ([`EnvDoc::preset`]).
    pub preset: Option<String>,
    /// The 3D sky's bodies ([`EnvDoc::bodies`]).
    pub bodies: Vec<crate::sky3d::Body>,
    /// The adaptive exposure's settings ([`EnvDoc::exposure`]).
    pub exposure: crate::exposure::ExposureDoc,
}

/// The saved doc of `map` under `data_root`: `Ok(None)` when none is saved.
pub fn load(data_root: &Path, map: &str) -> Result<Option<EnvDoc>, String> {
    let file = path(data_root, map);
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    EnvDoc::parse(&text).map(Some).map_err(|e| format!("{}: {e}", file.display()))
}

/// Writes `doc` as `map`'s file under `data_root`, after its check.
pub fn save(data_root: &Path, map: &str, doc: &EnvDoc) -> Result<(), String> {
    doc.check()?;
    let file = path(data_root, map);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&file, doc.to_text()).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doc_round_trips_and_refuses_out_of_range() {
        let doc = EnvDoc { kind: CycleKind::Static, hour: Some(17.5), sun: Some([200.0, 12.0]), clouds: BTreeMap::from([(COVERAGE.to_owned(), 0.7)]), ..EnvDoc::default() };
        assert_eq!(EnvDoc::parse(&doc.to_text()).unwrap(), doc);
        assert_eq!(EnvDoc::default().sky, SkyChoice::Original, "the original sky is the default");
        let threed = EnvDoc { sky: SkyChoice::Threed, bodies: vec![crate::sky3d::Body::of(crate::sky3d::BodyKind::Ring)], ..EnvDoc::default() };
        assert_eq!(EnvDoc::parse(&threed.to_text()).unwrap(), threed, "the 3D sky is saved with the map's environment");
        assert_eq!(threed.start().sky, SkyChoice::Threed);
        assert_eq!(threed.start().bodies, threed.bodies, "the bodies go to the map's load");
        assert!(EnvDoc::from_json(&json!({"bodies": [{"kind": "comet"}]})).is_err());
        assert_eq!(EnvDoc::from_json(&json!({"sky": "original"})).unwrap().sky, SkyChoice::Original, "and switched back");
        assert!(EnvDoc::from_json(&json!({"sky": "flat"})).is_err());
        let tuned = EnvDoc { exposure: crate::exposure::ExposureDoc { day_max: 0.75, rate: 0.05, ..Default::default() }, ..EnvDoc::default() };
        assert_eq!(EnvDoc::parse(&tuned.to_text()).unwrap(), tuned, "the exposure is saved with the map's environment");
        assert_eq!(tuned.start().exposure, tuned.exposure, "and goes to the map's load");
        assert!(EnvDoc::from_json(&json!({"exposure": {"rate": 9}})).is_err());
        let dim = EnvDoc { night: crate::night::Set::from([("night.floor".to_owned(), 0.05), ("moon.strength".to_owned(), 0.2)]), ..EnvDoc::default() };
        assert_eq!(EnvDoc::parse(&dim.to_text()).unwrap(), dim, "a map's night dials are saved with its environment");
        assert_eq!(dim.start().night, dim.night, "and go to the map's load");
        assert!(EnvDoc::default().night.is_empty(), "the preset is the default");
        let picked = EnvDoc::from_json(&json!({"sky": {"preset": "delta_halo"}})).unwrap();
        assert_eq!((picked.sky, picked.preset.as_deref()), (SkyChoice::Threed, Some("delta_halo")), "a pick is a 3D sky");
        assert_eq!(EnvDoc::parse(&picked.to_text()).unwrap(), picked, "the pick round trips in the file");
        assert_eq!(picked.json()["sky"], json!({"choice": "3d", "preset": "delta_halo"}));
        assert_eq!(picked.start().preset.as_deref(), Some("delta_halo"));
        let off = EnvDoc::from_json(&json!({"sky": {"choice": "original", "preset": "earth_coast"}})).unwrap();
        assert_eq!((off.sky, off.preset.as_deref()), (SkyChoice::Original, Some("earth_coast")), "switched back, the pick kept");
        assert_eq!(EnvDoc::default().json()["sky"], json!("original"), "no pick: the saved word is as it was");
        for bad in [json!({"sky": {"preset": "Delta Halo"}}), json!({"sky": {"preset": 3}}), json!({"sky": {"dial": 1}}), json!({"sky": 3})] {
            assert!(EnvDoc::from_json(&bad).is_err(), "{bad}");
        }
        let d = EnvDoc::from_json(&json!({"cycle": "scripted"})).unwrap();
        assert_eq!(d, EnvDoc { kind: CycleKind::Scripted, ..EnvDoc::default() });
        for bad in [
            json!({"hour": 25}),
            json!({"start_hour": -1}),
            json!({"period_minutes": 0}),
            json!({"strength": 3}),
            json!({"sun": {"yaw": 0, "pitch": 120}}),
            json!({"sun": {"yaw": 0}}),
            json!({"clouds": {"coverage": 1.5}}),
            json!({"clouds": {"wind.x": "fast"}}),
            json!({"night": {"night.floor": 0.9}}),
            json!({"night": {"night.glow": 0.1}}),
            json!({"night": {"night.floor": "dim"}}),
        ] {
            assert!(EnvDoc::from_json(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_map_load_starts_at_the_saved_time() {
        let fixed = EnvDoc { hour: Some(18.0), ..EnvDoc::default() }.start();
        assert_eq!(fixed, Start { time: Some(18.0), speed: Some(0.0), ..Start::default() });
        let cycle = EnvDoc { kind: CycleKind::Cycle, start_hour: 6.0, period_minutes: 24.0, strength: 1.5, ..EnvDoc::default() };
        let s = cycle.start();
        assert_eq!((s.time, s.scale, s.angles), (Some(6.0), Some(1.5), None));
        assert!((s.speed.unwrap() - 1.0 / 60.0).abs() < 1e-6, "an hour a minute: {s:?}");
        let dragged = EnvDoc { hour: Some(9.0), sun: Some([45.0, 30.0]), ..EnvDoc::default() }.start();
        assert_eq!(dragged, Start { angles: Some([45.0, 30.0]), ..Start::default() });
        assert_eq!(EnvDoc::default().start(), Start::default(), "the sky's own sun: nothing set");
        assert_eq!(EnvDoc { kind: CycleKind::Scripted, ..EnvDoc::default() }.start(), Start::default());
        let clouds = BTreeMap::from([(COVERAGE.to_owned(), 0.8), ("wind.x".to_owned(), 3.0)]);
        let cloudy = EnvDoc { kind: CycleKind::Scripted, clouds: clouds.clone(), ..EnvDoc::default() };
        assert_eq!(cloudy.cloud_cover(), Some(0.8));
        assert_eq!(cloudy.start(), Start { clouds, ..Start::default() });
    }

    #[test]
    fn the_file_lives_under_the_data_root_and_reads_none_before_a_save() {
        let dir = std::env::temp_dir().join(format!("sky-light-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(&dir, "ascension").unwrap(), None);
        let doc = EnvDoc { kind: CycleKind::Cycle, period_minutes: 12.0, start_hour: 5.25, ..EnvDoc::default() };
        save(&dir, "ascension", &doc).unwrap();
        assert!(path(&dir, "ascension").ends_with("environment/ascension.json"));
        assert_eq!(load(&dir, "ascension").unwrap(), Some(doc));
        std::fs::write(path(&dir, "broken"), r#"{"cycle": "spin"}"#).unwrap();
        assert!(load(&dir, "broken").unwrap_err().contains("cycle is static"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
