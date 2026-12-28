//! A map's time of day, as saved with the map
//! (docs/apps/studio/light-lens.md, "Time of day"): the hour its sun
//! stands at, or the day it walks and how fast, or that its script moves
//! the sun, the sun's strength and the cloud layer's fields set over its
//! own (the cover first). Studio's time-of-day bar and Environment tool write it (`studio::app::environment`'s store); the game reads it at
//! every map load (`game_render::sky_light_package::ensure`), so a map
//! loads at its own time of day, paired or not.
//!
//! One JSON file a map: `<data root>/environment/<map>.json` ([`path`]),
//! naming the package it was saved for (`"package"`, Studio's edit target;
//! absent in a file saved before the field).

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
    /// The local package the save is for (`"package"`): the edit target
    /// when Studio saved it. `None` in a file saved before the field, or
    /// in a doc not yet saved.
    pub package: Option<String>,
    /// The sky the map is seen under (`"sky"`: `original` or `3d`).
    pub sky: SkyChoice,
    /// The sky preset picked (`"sky": {"preset": "delta_halo"}`, a
    /// `sky-preset` item of the `content/sky` package): the bodies a map
    /// load resolves when the doc holds none of its own (`"bodies"` are the
    /// preset's, tuned). `None`: the map's own sky's preset
    /// (`level_light::sky_preset_package::default_for`).
    pub preset: Option<String>,
    /// The owner's edits of single bodies (`"edits"`), keyed by the body's
    /// identity and applied after the preset (the pick, else the map's own)
    /// has resolved ([`crate::selection`]). Kept apart from the pick, so a
    /// pick of another preset keeps the edits whose bodies it holds.
    pub edits: Vec<crate::selection::BodyEdit>,
    /// The 3D sky's bodies (`"bodies"`, [`crate::sky3d`]). With `resolved`
    /// false they are the sky itself: the level's own ring, planet and moon
    /// as its sky model paints them, as the owner placed them (a map with
    /// no preset). With `resolved` true they are only a host's view of the
    /// pick and edits, made by the one resolution
    /// ([`crate::preset::SkyPreset::resolve_with_edits`]), and are not
    /// saved. Drawn only under [`SkyChoice::Threed`]; kept when the map
    /// switches back, so the 3D sky returns as it was left.
    pub bodies: Vec<crate::sky3d::Body>,
    /// The sky is the pick (else the map's own preset) and the edits,
    /// resolved by the host: `bodies` is not part of the file.
    pub resolved: bool,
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
    /// What the level's own sky, one whose clock stands, gives its clouds
    /// and its mist (`"own_light"`). `None`: it has no such sky.
    pub own_light: Option<crate::own_light::OwnLight>,
    /// The contrast and the strength of colour the map is drawn with under
    /// Dynamic lighting (`"grade"`). Not in the file when it is retail's.
    pub grade: crate::grade::Grade,
}

impl Default for EnvDoc {
    fn default() -> Self {
        Self {
            package: None,
            sky: SkyChoice::Original,
            preset: None,
            edits: Vec::new(),
            bodies: Vec::new(),
            resolved: false,
            kind: CycleKind::Static,
            hour: None,
            sun: None,
            period_minutes: 24.0,
            start_hour: 6.0,
            strength: 1.0,
            clouds: BTreeMap::new(),
            exposure: crate::exposure::ExposureDoc::default(),
            night: BTreeMap::new(),
            own_light: None,
            grade: crate::grade::Grade::default(),
        }
    }
}

impl EnvDoc {
    /// The file's JSON: the sky as the pick and the edits when the host
    /// resolves it ([`Self::resolved`]), else as the bodies. `package`
    /// only when the doc names one.
    pub fn json(&self) -> Value {
        let mut v = self.json_without_sky_parts();
        if let Some(id) = &self.package {
            v["package"] = json!(id);
        }
        if !self.resolved {
            v["bodies"] = crate::sky3d::json(&self.bodies);
        }
        if let Some(light) = &self.own_light {
            v["own_light"] = light.json();
        }
        if self.grade != crate::grade::Grade::default() {
            v["grade"] = self.grade.json();
        }
        if !self.edits.is_empty() {
            v["edits"] = crate::selection::edits_json(&self.edits);
        }
        v
    }

    /// Whether `other` saves as the same file.
    pub fn same_file(&self, other: &Self) -> bool {
        self.json() == other.json()
    }

    fn json_without_sky_parts(&self) -> Value {
        json!({
            "sky": match &self.preset {
                None => json!(self.sky.name()),
                Some(p) => json!({"choice": self.sky.name(), "preset": p}),
            },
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
                let choice = match m.get("choice") {
                    None | Some(Value::Null) => SkyChoice::Threed,
                    Some(Value::String(t)) => SkyChoice::parse(t).ok_or_else(|| format!("sky.choice is original or 3d, not {t:?}"))?,
                    Some(other) => return Err(format!("sky.choice is original or 3d, not {other}")),
                };
                (choice, preset)
            }
            Some(_) => return Err("sky is original, 3d or {preset}".into()),
        };
        let bodies = match v.get("bodies") {
            None | Some(Value::Null) => Vec::new(),
            Some(b) => crate::sky3d::from_json(b)?,
        };
        let mut edits = match v.get("edits") {
            None | Some(Value::Null) => Vec::new(),
            Some(e) => crate::selection::edits_from_json(e)?,
        };
        // A sky is its bodies or a pick with edits. An older file saved the
        // bodies a pick resolved to beside the pick: those are edits of
        // every field of each, keyed by the body's identity.
        let mut bodies = bodies;
        if !bodies.is_empty() && !edits.is_empty() {
            return Err("a sky is a list of bodies or a pick with edits, not both".into());
        }
        if !bodies.is_empty() && preset.is_some() {
            edits = crate::selection::edits_of_snapshot(&bodies);
            bodies.clear();
        }
        let resolved = bodies.is_empty() && (preset.is_some() || !edits.is_empty() || sky == SkyChoice::Threed);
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
        let package = match v.get("package") {
            None | Some(Value::Null) => None,
            Some(Value::String(id)) if !id.is_empty() => Some(id.clone()),
            Some(_) => return Err("package is a package id".into()),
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
        let own_light = match v.get("own_light") {
            None | Some(Value::Null) => None,
            Some(light) => Some(crate::own_light::OwnLight::from_json(light)?),
        };
        let grade = match v.get("grade") {
            None | Some(Value::Null) => d.grade,
            Some(grade) => crate::grade::Grade::from_json(grade)?,
        };
        let doc = Self {
            own_light,
            grade,
            package,
            exposure,
            night,
            sky,
            preset,
            edits,
            bodies,
            resolved,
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

    /// [`Self::from_json`] for a file already saved: a file whose sky does not
    /// check (an old body list whose moon is as large as its planet, a pick
    /// of the wrong type) is repaired, never dropped whole: the time of day,
    /// the sun, the clouds and the rest are kept, the sky's saved bodies, then
    /// edits, then choice set aside in that order until it reads. What was
    /// set aside is said. A fault outside the sky is still the file's error.
    pub fn from_json_repairing(v: &Value) -> Result<(Self, Vec<String>), String> {
        let first = match Self::from_json(v) {
            Ok(doc) => return Ok((doc, Vec::new())),
            Err(why) => why,
        };
        for (set_aside, kept) in [(&["bodies"][..], "its pick"), (&["bodies", "edits"][..], "its pick"), (&["sky", "bodies", "edits"][..], "the original sky")] {
            let mut cut = v.clone();
            if let Some(m) = cut.as_object_mut() {
                for key in set_aside {
                    m.remove(*key);
                }
            }
            if let Ok(doc) = Self::from_json(&cut) {
                return Ok((doc, vec![format!("the saved sky does not read ({first}): its {} are set aside and the map keeps {kept}", set_aside.join(" and "))]));
            }
        }
        Err(first)
    }

    /// [`Self::from_json_repairing`] for a file's text.
    pub fn parse_repairing(text: &str) -> Result<(Self, Vec<String>), String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        Self::from_json_repairing(&v)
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
        self.own_light.as_ref().map_or(Ok(()), crate::own_light::OwnLight::check)?;
        self.grade.check()?;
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
        Start {
            clouds: self.clouds.clone(),
            night: self.night.clone(),
            own_light: self.own_light,
            grade: self.grade,
            sky: self.sky,
            preset: self.preset.clone(),
            edits: self.edits.clone(),
            bodies: if self.resolved { Vec::new() } else { self.bodies.clone() },
            exposure: self.exposure,
            ..sun
        }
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
    /// What the level's own sky gives its clouds and mist
    /// ([`EnvDoc::own_light`]).
    pub own_light: Option<crate::own_light::OwnLight>,
    /// The map's own contrast and strength of colour ([`EnvDoc::grade`]).
    pub grade: crate::grade::Grade,
    /// The sky the map is seen under.
    pub sky: SkyChoice,
    /// The sky preset picked ([`EnvDoc::preset`]).
    pub preset: Option<String>,
    /// The owner's edits of single bodies ([`EnvDoc::edits`]).
    pub edits: Vec<crate::selection::BodyEdit>,
    /// The 3D sky's own bodies ([`EnvDoc::bodies`]) when the sky is not
    /// resolved from a preset: empty then.
    pub bodies: Vec<crate::sky3d::Body>,
    /// The adaptive exposure's settings ([`EnvDoc::exposure`]).
    pub exposure: crate::exposure::ExposureDoc,
}

/// The saved doc of `map` under `data_root`: `Ok(None)` when none is saved.
///
/// A file whose sky does not read is repaired ([`EnvDoc::from_json_repairing`]),
/// so one bad sky never costs the map its time of day and clouds; use
/// [`load_repairing`] to hear what was set aside.
pub fn load(data_root: &Path, map: &str) -> Result<Option<EnvDoc>, String> {
    load_repairing(data_root, map).map(|(doc, _)| doc)
}

/// [`load`] with what was set aside to make the file read.
pub fn load_repairing(data_root: &Path, map: &str) -> Result<(Option<EnvDoc>, Vec<String>), String> {
    let file = path(data_root, map);
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((None, Vec::new())),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let (doc, said) = EnvDoc::parse_repairing(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok((Some(doc), said.into_iter().map(|s| format!("{}: {s}", file.display())).collect()))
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
        let light = crate::own_light::OwnLight { lamp: [0.3, 0.1, 0.0], above: [0.1; 3], below: [0.0; 3], through: 1.0 };
        let own = EnvDoc { own_light: Some(light), ..EnvDoc::default() };
        assert_eq!(EnvDoc::parse(&own.to_text()).unwrap(), own, "what the level's own sky gives is saved with it");
        assert_eq!(own.start().own_light, Some(light));
        assert!(EnvDoc::default().json().get("own_light").is_none());
        let quiet = EnvDoc { grade: crate::grade::Grade { contrast: 0.1, colour: 0.85 }, ..EnvDoc::default() };
        assert_eq!(EnvDoc::parse(&quiet.to_text()).unwrap(), quiet, "a map's contrast and colour are saved with it");
        assert_eq!(quiet.start().grade, quiet.grade, "and go to the map's load");
        assert!(EnvDoc::default().json().get("grade").is_none(), "retail's are not written");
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

    /// A pick is saved apart from the edits; a file of the older shape (the
    /// bodies a pick resolved to, saved beside it) reads as edits of every
    /// field; a wrong-typed choice is refused, never read as the 3D sky.
    #[test]
    fn the_pick_and_the_edits_are_saved_apart() {
        use crate::selection::{BodyEdit, BodyKey};
        use crate::sky3d::{Body, BodyKind};
        let key = BodyKey { kind: BodyKind::Moon, source: Some(r"x\shaders\moon".into()) };
        let edit = BodyEdit::new(key.clone(), serde_json::from_value(json!({"yaw": 40.0})).unwrap());
        let doc = EnvDoc { sky: SkyChoice::Threed, preset: Some("delta_halo".into()), edits: vec![edit.clone()], resolved: true, ..EnvDoc::default() };
        let v = doc.json();
        assert!(v.get("bodies").is_none(), "a resolved sky saves no bodies: {v}");
        assert_eq!(v["edits"][0]["yaw"], json!(40.0));
        assert_eq!(EnvDoc::parse(&doc.to_text()).unwrap(), doc);
        // The host's view of it is not part of the file.
        let seen = EnvDoc { bodies: vec![Body::of(BodyKind::Moon)], ..doc.clone() };
        assert!(seen.same_file(&doc) && seen.start().bodies.is_empty());
        assert_eq!(seen.start().edits, vec![edit]);
        // The older shape: the bodies beside the pick.
        let mut moon = Body::of(BodyKind::Moon);
        moon.source = Some(r"X\Shaders\Moon".into());
        let old = EnvDoc { sky: SkyChoice::Threed, preset: Some("earth_coast".into()), bodies: vec![moon], ..EnvDoc::default() };
        let read = EnvDoc::from_json(&old.json()).unwrap();
        assert!(read.resolved && read.bodies.is_empty() && read.edits.len() == 1, "{read:?}");
        assert_eq!(read.edits[0].key, key, "keyed by identity, not by place or spelling");
        // Not both ways at once.
        let both = json!({"sky": "3d", "bodies": [{"kind": "ring"}], "edits": [{"kind": "ring", "yaw": 3}]});
        assert!(EnvDoc::from_json(&both).is_err());
        for bad in [json!({"sky": {"choice": false}}), json!({"sky": {"choice": 3}}), json!({"edits": [{"kind": "ring"}]})] {
            assert!(EnvDoc::from_json(&bad).is_err(), "{bad}");
        }
        // No bodies saved under the 3D sky: the host resolves.
        assert!(EnvDoc::from_json(&json!({"sky": "3d"})).unwrap().resolved);
        assert!(!EnvDoc::from_json(&json!({"sky": "original"})).unwrap().resolved);
    }

    /// A sky that does not read never costs the map its other settings.
    #[test]
    fn a_bad_sky_is_set_aside_and_the_rest_kept() {
        // A moon as large as its planet: refused as a whole, repaired on load.
        let bad = json!({
            "sky": {"choice": "3d", "preset": "delta_halo"},
            "bodies": [{"kind": "planet", "radius_km": 1000.0}, {"kind": "moon", "radius_km": 5000.0}],
            "hour": 19.5, "strength": 1.5, "clouds": {"coverage": 0.4}
        });
        assert!(EnvDoc::from_json(&bad).is_err());
        let (doc, said) = EnvDoc::from_json_repairing(&bad).unwrap();
        assert_eq!((doc.hour, doc.strength, doc.cloud_cover()), (Some(19.5), 1.5, Some(0.4)));
        assert_eq!((doc.sky, doc.preset.as_deref()), (SkyChoice::Threed, Some("delta_halo")), "the pick survives the bodies");
        assert!(doc.bodies.is_empty() && said.len() == 1 && said[0].contains("set aside"), "{said:?}");
        // A sky of the wrong shape altogether: the original sky, the rest kept.
        let (doc, said) = EnvDoc::from_json_repairing(&json!({"sky": {"choice": false, "preset": "x y"}, "hour": 7.0})).unwrap();
        assert_eq!((doc.sky, doc.preset, doc.hour), (SkyChoice::Original, None, Some(7.0)));
        assert_eq!(said.len(), 1);
        // A fault outside the sky is the file's.
        assert!(EnvDoc::from_json_repairing(&json!({"hour": 99, "sky": "3d"})).is_err());
        // And the file on disk reads the same way.
        let dir = std::env::temp_dir().join(format!("sky-light-env-repair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(DIR)).unwrap();
        std::fs::write(path(&dir, "m"), bad.to_string()).unwrap();
        let (doc, said) = load_repairing(&dir, "m").unwrap();
        assert_eq!(doc.unwrap().hour, Some(19.5));
        assert_eq!(said.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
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
    fn the_package_is_written_when_named_and_an_old_file_reads_without_it() {
        let old = EnvDoc::from_json(&json!({"cycle": "cycle", "start_hour": 7.0})).unwrap();
        assert_eq!((old.package.as_deref(), old.start_hour), (None, 7.0), "a file from before the field");
        assert!(old.json().get("package").is_none(), "no package, no field");
        let named = EnvDoc { package: Some("my-map".to_owned()), ..old };
        assert_eq!(named.json()["package"], "my-map");
        assert_eq!(EnvDoc::parse(&named.to_text()).unwrap(), named);
        for bad in [json!({"package": 3}), json!({"package": ""})] {
            assert!(EnvDoc::from_json(&bad).is_err(), "{bad}");
        }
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
