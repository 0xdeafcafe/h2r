//! The Environment tool's dials (docs/apps/studio/light-lens.md; benches.md, G5): the
//! paired game's `render.param` parameters grouped as the lens draws them,
//! each with its control and range, and **Save to map**, which writes the
//! tuned cloud layer into the map's `sky-clouds` item and the tuned sky
//! light and atmosphere into its `sky-light` item, both of `content/sky`.
//!
//! The rows are the game's own: [`dials`] lists every parameter of the
//! game's last `render.param` list and no others. The game gives a name, a
//! value, a default and a line; the control and the range a dial drags over
//! are Studio's ([`control_of`]), the clouds' from the checks the layer
//! must pass (`sky_clouds::SkyClouds::check`). A range widens
//! to take a value outside it, so a map's item never pins a dial.
//!
//! A save is a [`SavePlan`]: the files it writes, each with its text before
//! and after, and a line per field. It is shown before it is written
//! ([`plan_save`], then [`write`]), and only the fields set this session
//! change: every other line of the item, its comments too, stays.
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use content::package::MANIFEST_FILE;

use super::engine::{CLOUDS_PREFIX, Engine, cloud_field};

/// A group of the lens, in the order drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// `sun.*`, drawn as the Sun strip (`world.sun`), not as dials.
    Sun,
    Lightmaps,
    Bounce,
    /// `vol.*`, Dynamic's froxel grid: haze, shafts and lamp volumes.
    Volumes,
    /// `sky.*`, `atmo.*` and `fog.aerial` ([`ATMOSPHERE`]): the `sky-light`
    /// item's dials.
    Atmosphere,
    Clouds,
    /// Any parameter no group above takes.
    Other,
}

impl Group {
    pub const ALL: [Group; 7] =
        [Group::Sun, Group::Lightmaps, Group::Bounce, Group::Atmosphere, Group::Volumes, Group::Clouds, Group::Other];

    pub fn id(self) -> &'static str {
        match self {
            Self::Sun => "sun",
            Self::Lightmaps => "lightmaps",
            Self::Bounce => "bounce",
            Self::Volumes => "volumes",
            Self::Atmosphere => "atmosphere",
            Self::Clouds => "clouds",
            Self::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sun => "Sun",
            Self::Lightmaps => "Lightmaps",
            Self::Bounce => "Live bounce",
            Self::Volumes => "Volumetrics",
            Self::Atmosphere => "Sky and atmosphere",
            Self::Clouds => "Clouds",
            Self::Other => "Other values",
        }
    }

    /// The group a parameter's name falls in.
    pub fn of(name: &str) -> Group {
        if atmosphere_key(name).is_some() {
            return Self::Atmosphere;
        }
        match name.split('.').next().unwrap_or_default() {
            "sun" => Self::Sun,
            "lightmap" => Self::Lightmaps,
            "gi" => Self::Bounce,
            "vol" => Self::Volumes,
            _ if name.starts_with(CLOUDS_PREFIX) => Self::Clouds,
            _ => Self::Other,
        }
    }
}

/// The `sky-light` item's dials: each `render.param` name with its YAML key
/// (`sky_light::FIELDS`; the game's `native_render::atmosphere::FIELDS`).
pub const ATMOSPHERE: &[(&str, &str)] = &[
    ("sky.authored", "authored"),
    ("sky.cloud", "cloud"),
    ("sky.repaint", "repaint"),
    ("atmo.rayleigh", "rayleigh"),
    ("atmo.mie", "mie"),
    ("atmo.albedo", "albedo"),
    ("atmo.scale", "scale"),
    ("fog.aerial", "aerial"),
];

/// The `sky-light` YAML key of an atmosphere parameter.
pub fn atmosphere_key(param: &str) -> Option<&'static str> {
    ATMOSPHERE.iter().find(|(p, _)| *p == param).map(|(_, k)| *k)
}

/// How a dial is drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// A slider over `min..=max`.
    Slider { min: f64, max: f64 },
    /// A switch: 1 on, 0 off.
    Switch,
    /// A menu of named values.
    Choice(&'static [(f64, &'static str)]),
}

impl Control {
    pub fn json(&self) -> Value {
        match self {
            Self::Slider { min, max } => json!({"kind": "slider", "min": min, "max": max}),
            Self::Switch => json!({"kind": "switch"}),
            Self::Choice(c) => json!({
                "kind": "choice",
                "choices": c.iter().map(|(v, label)| json!({"value": v, "label": label})).collect::<Vec<_>>(),
            }),
        }
    }
}

/// `lightmap.view`'s terms (`native_render::options::set_lightmap_view`).
const LIGHTMAP_VIEWS: &[(f64, &str)] = &[
    (0.0, "Light"),
    (1.0, "Ambient and vectors"),
    (2.0, "Sun term"),
    (3.0, "Shade"),
    (4.0, "Baked sun visibility"),
    (5.0, "Ambient"),
];

/// `gi.view`'s terms (`native_render::live_bounce::set_term`): Dynamic's
/// live light, or one of its terms alone.
const GI_VIEWS: &[(f64, &str)] =
    &[(0.0, "Light"), (1.0, "Sky"), (2.0, "Bounce"), (3.0, "Lamps"), (4.0, "Fill"), (5.0, "Exposure")];

/// The `*.source` params' values (`native_render::options::set_lightmap_source`,
/// `set_shadows_source`, `set_ao_source`): the Lighting row's, or one
/// forced over it for an A/B.
const LIGHTMAP_SOURCES: &[(f64, &str)] = &[(0.0, "Lighting row's"), (1.0, "Retail"), (2.0, "Rebaked")];
const SHADOWS_SOURCES: &[(f64, &str)] =
    &[(0.0, "Lighting row's"), (1.0, "Retail"), (2.0, "High"), (3.0, "Ultra"), (4.0, "Off")];
const AO_SOURCES: &[(f64, &str)] = &[(0.0, "Lighting row's"), (1.0, "Off"), (2.0, "Contact")];

/// The range a slider drags over, by parameter. The clouds' bounds are the
/// layer's checks where it has them, else a span the levels' items sit in.
fn range(name: &str) -> Option<(f64, f64)> {
    let field = name.strip_prefix(CLOUDS_PREFIX);
    Some(match (name, field) {
        ("lightmap.scale", _) => (0.0, 4.0),
        ("gi.sky" | "gi.lamps" | "gi.glow" | "gi.exposure", _) => (0.0, 4.0),
        ("gi.fill" | "gi.bounce.gain" | "gi.water", _) => (0.0, 2.0),
        ("gi.floor", _) => (0.0, 0.2),
        ("gi.bounces", _) => (0.0, 8.0),
        ("gi.shoulder", _) => (0.0, 1.5),
        ("gi.attached" | "vol.density" | "vol.sun" | "vol.planar", _) => (0.0, 4.0),
        ("vol.lamps", _) => (0.0, 256.0),
        ("vol.height", _) => (0.0, 200.0),
        ("vol.g", _) => (-0.95, 0.95),
        ("vol.sky", _) => (0.0, 2.0),
        ("vol.history", _) => (0.0, 1.0),
        ("sky.authored" | "sky.cloud" | "sky.repaint" | "atmo.albedo" | "fog.aerial", _) => (0.0, 1.0),
        ("atmo.rayleigh" | "atmo.mie", _) => (0.0, 8.0),
        ("atmo.scale", _) => (0.001, 2.0),
        ("moon.strength", _) => (0.0, 0.1),
        ("moon.colour", _) => (0.0, 2.0),
        ("moon.offset", _) => (-180.0, 180.0),
        ("night.floor", _) => (0.0, 0.2),
        (_, Some(f)) => match f {
            "coverage" | "detail" | "cloud_type" | "style" | "deck" | "ambient_bottom" | "edge" | "thin" | "powder"
            | "silver" | "cirrus" | "contrast" | "paint" | "side" | "paint_shape" | "paint_spread" | "paint_height"
            | "paint_slant" => (0.0, 1.0),
            "paint_mean" => (0.02, 0.95),
            "paint_clear_share" | "paint_opaque_share" => (0.0, 0.3),
            "paint_grain" => (0.0, 2.0),
            "paint_gain" => (0.1, 4.0),
            "paint_detail" => (0.0, 2.0),
            "shadow_tone.r" | "shadow_tone.g" | "shadow_tone.b" | "mid_tone.r" | "mid_tone.g" | "mid_tone.b" | "lit_tone.r"
            | "lit_tone.g" | "lit_tone.b" => (0.0, 1.0),
            "softness" => (0.1, 1.0),
            "opacity" => (0.0, 0.95),
            "blend_low_deg" | "blend_high_deg" => (0.0, 60.0),
            "altitude" => (-1000.0, 6000.0),
            "thickness" => (10.0, 3000.0),
            "density" => (0.001, 0.5),
            "wind.x" | "wind.y" => (-20.0, 20.0),
            "stretch" | "streak" | "cirrus_stretch" => (1.0, 16.0),
            "curl" | "bounce" => (0.0, 2.0),
            "shape_size" => (100.0, 8000.0),
            "detail_size" => (10.0, 1000.0),
            "weather_size" | "cirrus_size" => (1000.0, 60000.0),
            "sun_tint.r" | "sun_tint.g" | "sun_tint.b" | "ambient.r" | "ambient.g" | "ambient.b" => (0.0, 2.0),
            "sun_strength" | "shafts" => (0.0, 4.0),
            "sun_azimuth_deg" => (-180.0, 180.0),
            "sun_elevation_deg" => (-90.0, 90.0),
            "max_distance" => (1000.0, 40000.0),
            "horizon_fade_deg" => (0.0, 90.0),
            "sky_depth" => (0.99, 1.0),
            "edge_size" => (0.05, 4.0),
            "multi" => (0.0, 0.95),
            "sky_strength" => (0.0, 8.0),
            "cirrus_altitude" => (0.0, 10000.0),
            _ => return None,
        },
        _ => return None,
    })
}

/// The control of the parameter `name`, given its row (a row's own `min`
/// and `max` win) and its value now.
pub fn control_of(name: &str, row: &Value, value: Option<f64>) -> Control {
    match name {
        "gi.bounce" | "gi.bounce.view" | "gi.live" | "gi.exposure.auto" | "vol.on" | "vol.vr" | "clouds.full_res" | "moon.on"
        | "glow.lights" | "emitted.lights" | "flashlight.spot" => return Control::Switch,
        "gi.view" => return Control::Choice(GI_VIEWS),
        "lightmap.view" => return Control::Choice(LIGHTMAP_VIEWS),
        "lightmap.source" => return Control::Choice(LIGHTMAP_SOURCES),
        "shadows.source" => return Control::Choice(SHADOWS_SOURCES),
        "ao.source" => return Control::Choice(AO_SOURCES),
        _ => {}
    }
    let (mut min, mut max) = match (row["min"].as_f64(), row["max"].as_f64()) {
        (Some(lo), Some(hi)) if lo < hi => (lo, hi),
        _ => range(name).unwrap_or_else(|| match row["default"].as_f64() {
            Some(d) if d > 0.0 => (0.0, d * 4.0),
            Some(d) if d < 0.0 => (d * 4.0, -d * 4.0),
            _ => (0.0, 1.0),
        }),
    };
    if let Some(v) = value.filter(|v| v.is_finite()) {
        min = min.min(v);
        max = max.max(v);
    }
    Control::Slider { min, max }
}

/// One dial: a parameter of the game's.
#[derive(Clone, Debug, PartialEq)]
pub struct Dial {
    pub name: String,
    pub group: Group,
    pub label: String,
    /// The value in force: set here, else the game's (a cloud field's from
    /// the layer in force); `None` while the game has not said.
    pub value: Option<f64>,
    /// Set this session, so Reset has something to put back.
    pub set: bool,
    pub about: String,
    pub control: Control,
}

impl Dial {
    pub fn json(&self) -> Value {
        json!({
            "name": self.name, "label": self.label, "value": self.value, "set": self.set,
            "about": self.about, "control": self.control.json(),
        })
    }
}

/// The name a dial shows: the parameter without its group's prefix, words
/// spaced, the first capitalised (`clouds.wind.x` is `Wind x`).
pub(crate) fn label_of(name: &str, group: Group) -> String {
    let rest = match group {
        Group::Clouds => name.strip_prefix(CLOUDS_PREFIX).unwrap_or(name),
        Group::Lightmaps => name.strip_prefix("lightmap.").unwrap_or(name),
        Group::Bounce => name.strip_prefix("gi.").unwrap_or(name),
        Group::Volumes => name.strip_prefix("vol.").unwrap_or(name),
        Group::Atmosphere => name,
        Group::Sun => name.strip_prefix("sun.").unwrap_or(name),
        Group::Other => name,
    };
    let text = rest.replace(['_', '.'], " ");
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Every parameter of the game's last list, in its order, as a dial.
pub fn dials(e: &Engine) -> Vec<Dial> {
    let in_force = e.cloud_layer.as_ref().map(|l| &l["in_force"]);
    e.params
        .iter()
        .flatten()
        .map(|row| {
            let name = row["name"].as_str().unwrap_or_default().to_owned();
            let group = Group::of(&name);
            let set = row["set"].as_bool().unwrap_or(false);
            let value = match name.strip_prefix(CLOUDS_PREFIX) {
                Some(field) if !set => in_force.and_then(|l| cloud_field(l, field)),
                _ => row["value"].as_f64(),
            };
            Dial {
                control: control_of(&name, row, value),
                label: label_of(&name, group),
                about: row["about"].as_str().unwrap_or_default().to_owned(),
                name,
                group,
                value,
                set,
            }
        })
        .collect()
}

/// The lens as `light.params` answers it: each group with its dials (the
/// Sun's are the strip's, `world.sun`), and the cloud layer's map, source
/// and whether **Save to map** can run.
pub fn json(e: &Engine, paired: bool, offered: bool) -> Value {
    let all = dials(e);
    let groups: Vec<Value> = Group::ALL
        .iter()
        .map(|g| {
            let params: Vec<Value> = all.iter().filter(|d| d.group == *g).map(Dial::json).collect();
            json!({"id": g.id(), "label": g.label(), "params": params})
        })
        .collect();
    let layer = e.cloud_layer.as_ref();
    json!({
        "paired": paired,
        "offered": offered,
        "groups": groups,
        "sun": e.sun.json(),
        "lighting": e.lighting.map(super::engine::Lighting::name),
        "clouds": {
            "map": layer.map(|l| l["map"].clone()),
            "source": layer.map(|l| l["source"].clone()),
            "path": layer.map(|l| l["path"].clone()),
            "save": save_off(e),
        },
        "note": e.note,
    })
}

/// Why the cloud layer's **Save to map** cannot run now, or `None` when it
/// can (`clouds.save`).
pub fn clouds_off(e: &Engine) -> Option<String> {
    let Some(layer) = e.cloud_layer.as_ref() else {
        return Some("Waiting for the game's cloud layer".into());
    };
    if layer["map"].as_str().is_none() {
        return Some("The game has no map loaded".into());
    }
    if layer["in_force"].is_null() {
        return Some("This map has no cloud layer to save".into());
    }
    if !e.layer_fresh() {
        return Some("Waiting for the game to apply the last change".into());
    }
    if layer["overrides"].as_object().is_none_or(|o| o.is_empty()) {
        return Some("No cloud dial is set: nothing to save".into());
    }
    None
}

/// Why the sky light's **Save to map** cannot run now, or `None` when it can
/// (`sky_light.save`).
pub fn light_off(e: &Engine) -> Option<String> {
    let Some(layer) = e.cloud_layer.as_ref() else {
        return Some("Waiting for the game's sky light".into());
    };
    if layer["map"].as_str().is_none() {
        return Some("The game has no map loaded".into());
    }
    if !layer["sky_light"]["in_force"].is_object() {
        return Some("The game reports no sky light to save".into());
    }
    if !e.layer_fresh() {
        return Some("Waiting for the game to apply the last change".into());
    }
    if !pending(&LIGHT, &layer["sky_light"]) {
        return Some("No sky or atmosphere dial is set: nothing to save".into());
    }
    None
}

/// Why the tool's **Save to map** cannot run now, or `None` when it can:
/// the cloud layer and the sky light each save what is set in them, so it
/// is off only when neither has anything to write.
pub fn save_off(e: &Engine) -> Option<String> {
    let (clouds, light) = (clouds_off(e), light_off(e));
    let (Some(c), Some(l)) = (clouds, light) else {
        return None;
    };
    let waits = |s: &str| s.starts_with("Waiting") || s.starts_with("The game has no map");
    Some(if waits(&c) {
        c
    } else if waits(&l) {
        l
    } else {
        "No dial is set: nothing to save".into()
    })
}

/// The `content/sky` package above the working directory, when Studio runs
/// in a checkout.
pub fn sky_dir_here() -> Option<PathBuf> {
    let here = std::env::current_dir().ok()?;
    here.ancestors().map(|d| d.join("content/sky")).find(|d| d.join(content::package::MANIFEST_FILE).is_file())
}

/// One file a save writes.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChange {
    pub path: PathBuf,
    /// Its text now; `None`: the save makes it.
    pub before: Option<String>,
    pub after: String,
}

/// A save of the tuned cloud layer, before it is written.
#[derive(Clone, Debug, PartialEq)]
pub struct SavePlan {
    /// The map's bare name, as items name it.
    pub map: String,
    /// The item file the map takes after the save.
    pub file: PathBuf,
    /// The fields changed: `coverage: 0.2 -> 0.35`.
    pub changes: Vec<String>,
    /// Whether the save adds an item to the package's manifest: the map
    /// shared an item, or had none.
    pub new_item: bool,
    pub files: Vec<FileChange>,
}

impl SavePlan {
    pub fn json(&self) -> Value {
        json!({
            "map": self.map,
            "file": self.file,
            "new_item": self.new_item,
            "changes": self.changes,
            "files": self.files.iter().map(|f| json!({
                "path": f.path, "new": f.before.is_none(), "before": f.before, "after": f.after,
            })).collect::<Vec<_>>(),
        })
    }
}

/// The map's bare name: `ascension` for `maps/Ascension.map` (as
/// `game::sky_clouds_package` reads names).
pub(crate) fn bare(map: &str) -> String {
    let file = map.rsplit(['/', '\\']).next().unwrap_or(map);
    file.strip_suffix(".map").unwrap_or(file).to_ascii_lowercase()
}

/// Whether an item's `maps` take `map` (a bare name), as the game's loader
/// reads them (`sky_clouds_package::takes`).
pub(crate) fn takes(maps: &content::package::Maps, map: &str) -> bool {
    use content::package::{MapScope, Maps};
    let scope = match map {
        "mainmenu" => MapScope::Mainmenu,
        "shared" | "single_player_shared" => MapScope::Shared,
        m if m.starts_with(|c: char| c.is_ascii_digit()) => MapScope::Campaign,
        _ => MapScope::Multiplayer,
    };
    match maps {
        Maps::Scope(MapScope::All) => true,
        Maps::Scope(s) => *s == scope,
        Maps::Names(names) => names.iter().any(|n| bare(n) == map),
    }
}

/// A number as an item writes it: at most four decimals, a whole number
/// with its `.0`.
fn num(v: f64) -> String {
    let mut s = format!("{v:.4}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.push('0');
    }
    if s == "-0.0" { "0.0".into() } else { s }
}

/// The YAML value of the layer's field `key` (a whole vector for `wind`,
/// `sun_tint` and `ambient`).
fn yaml_value(in_force: &Value, key: &str) -> Option<String> {
    let v = &in_force[key];
    if let Some(parts) = v.as_array() {
        let parts: Option<Vec<String>> = parts.iter().map(|p| p.as_f64().map(num)).collect();
        return Some(format!("[{}]", parts?.join(", ")));
    }
    if let Some(b) = v.as_bool() {
        return Some(b.to_string());
    }
    v.as_f64().map(num)
}

/// `text` with its top-level `key` set to `value`: the line rewritten in
/// place (a comment after it kept, a block list under it folded into the
/// value), else added at the end. Answers the value it had.
fn set_key(text: &str, key: &str, value: &str) -> (String, Option<String>) {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let prefix = format!("{key}:");
    let before = match lines.iter().position(|l| l.starts_with(&prefix)) {
        Some(i) => {
            let rest = lines[i][prefix.len()..].to_owned();
            let (old, comment) = match rest.find(" #") {
                Some(at) => (rest[..at].trim().to_owned(), rest[at..].to_owned()),
                None => (rest.trim().to_owned(), String::new()),
            };
            let mut old = old;
            if old.is_empty() {
                let mut items = Vec::new();
                while i + 1 < lines.len()
                    && lines[i + 1].starts_with([' ', '\t'])
                    && lines[i + 1].trim_start().starts_with('-')
                {
                    items.push(lines.remove(i + 1).trim_start().trim_start_matches('-').trim().to_owned());
                }
                old = format!("[{}]", items.join(", "));
            }
            lines[i] = format!("{key}: {value}{comment}");
            Some(old)
        }
        None => {
            lines.push(format!("{key}: {value}"));
            None
        }
    };
    let mut out = lines.join("\n");
    out.push('\n');
    (out, before)
}

/// A kind of item a save writes into the package.
#[derive(Clone, Copy)]
struct Spec {
    kind: content::package::Kind,
    /// The kind's name in `package.toml`.
    word: &'static str,
    /// The file name's middle: `<map>.<suffix>.yaml`.
    suffix: &'static str,
    /// What the item is, for the plan's lines.
    noun: &'static str,
    /// The item's key a game override names (`wind.x` is `wind`;
    /// `atmo.mie` is `mie`).
    key_of: fn(&str) -> Option<String>,
}

const CLOUDS: Spec = Spec {
    kind: content::package::Kind::SkyClouds,
    word: "sky-clouds",
    suffix: "clouds",
    noun: "cloud layer",
    key_of: |field| Some(field.split('.').next().unwrap_or(field).to_owned()),
};

const LIGHT: Spec = Spec {
    kind: content::package::Kind::SkyLight,
    word: "sky-light",
    suffix: "light",
    noun: "sky light",
    key_of: |param| atmosphere_key(param).map(str::to_owned),
};

/// The keys of an item the session set, each once, in the game's order.
fn keys_of(spec: &Spec, state: &Value) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for field in state["overrides"].as_object().into_iter().flatten().map(|(k, _)| k.as_str()) {
        if let Some(key) = (spec.key_of)(field)
            && !keys.contains(&key)
        {
            keys.push(key);
        }
    }
    keys
}

/// Whether the item in `state` (a `render.clouds` answer, or its
/// `sky_light`) has a value in force and a dial set over it.
fn pending(spec: &Spec, state: &Value) -> bool {
    state["in_force"].is_object() && !keys_of(spec, state).is_empty()
}

/// A file name in `dir` for the map's own item that no file has.
fn free_name(dir: &Path, map: &str, suffix: &str) -> String {
    let first = format!("{map}.{suffix}.yaml");
    if !dir.join(&first).exists() {
        return first;
    }
    (2..).map(|n| format!("{map}-{n}.{suffix}.yaml")).find(|f| !dir.join(f).exists()).unwrap_or(first)
}

/// The save of the game's tuned cloud layer (`layer`, a `render.clouds`
/// answer) into the package in `layer.package`, else `fallback`.
///
/// The map's item is the last `sky-clouds` item whose `maps` take it. When
/// that item names this map alone, its file is edited; otherwise (it
/// covers other maps too, or no item takes the map) a file of the map's
/// own is made from the one in force and an item naming the map alone is
/// added after the others, so it wins and the other maps keep theirs. Only
/// the fields set this session (`layer.overrides`) change, each to its
/// value in force.
pub fn plan_save(layer: &Value, fallback: Option<&Path>) -> Result<SavePlan, String> {
    plan_item(&CLOUDS, layer, fallback, None)
}

/// The same save for the map's `sky-light` item: `layer` is a
/// `render.clouds` answer, whose `sky_light` is the item in force, its
/// file and the dials set (`sky_light_package::state`). A map no item
/// takes gets an item of its own made from the defaults in force.
pub fn plan_save_light(layer: &Value, fallback: Option<&Path>) -> Result<SavePlan, String> {
    plan_item(&LIGHT, &layer["sky_light"], fallback, None)
}

/// The lens's save: the cloud layer's and the sky light's, whichever has a
/// dial set, as one plan. Both items of a map that shares them are added to
/// one manifest, so its entry holds both.
pub fn plan_save_all(layer: &Value, fallback: Option<&Path>) -> Result<SavePlan, String> {
    let mut plan: Option<SavePlan> = None;
    let mut manifest: Option<String> = None;
    for (spec, state) in [(&CLOUDS, layer), (&LIGHT, &layer["sky_light"])] {
        if !pending(spec, state) {
            continue;
        }
        let next = plan_item(spec, state, fallback, manifest.as_deref())?;
        manifest = next.files.iter().find(|f| f.path.file_name().is_some_and(|n| n == MANIFEST_FILE)).map(|f| f.after.clone());
        plan = Some(match plan {
            None => next,
            Some(mut first) => {
                first.changes.extend(next.changes);
                first.new_item |= next.new_item;
                for f in next.files {
                    match first.files.iter_mut().find(|g| g.path == f.path) {
                        Some(g) => g.after = f.after,
                        None => first.files.push(f),
                    }
                }
                first
            }
        });
    }
    plan.ok_or_else(|| "no dial is set: nothing to save".into())
}

/// [`plan_save`] for any item kind. `manifest` is the manifest text an
/// earlier plan of the same save left (the plan adds its item to it).
fn plan_item(spec: &Spec, state: &Value, fallback: Option<&Path>, manifest: Option<&str>) -> Result<SavePlan, String> {
    use content::package::{Manifest, Maps};
    let map = bare(state["map"].as_str().ok_or("the game has no map loaded")?);
    let in_force = &state["in_force"];
    if !in_force.is_object() {
        return Err(format!("{map} has no {} in force to save", spec.noun));
    }
    let keys = keys_of(spec, state);
    if keys.is_empty() {
        return Err(format!("no {} dial is set: nothing to save", spec.noun));
    }
    let dir = state["package"]
        .as_str()
        .map(PathBuf::from)
        .filter(|d| d.join(MANIFEST_FILE).is_file())
        .or_else(|| fallback.map(Path::to_path_buf))
        .ok_or("no content/sky package: start Studio inside the checkout")?;
    let manifest_path = dir.join(MANIFEST_FILE);
    let on_disk =
        std::fs::read_to_string(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let manifest_text = manifest.map_or(on_disk.clone(), str::to_owned);
    let parsed = Manifest::from_toml(&manifest_text).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let item = parsed.items.iter().filter(|i| i.kind == spec.kind && takes(&i.maps, &map)).last();
    let own = item.filter(|i| matches!(&i.maps, Maps::Names(n) if !n.is_empty() && n.iter().all(|n| bare(n) == map)));
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));

    let (file, before, base, new_item) = match own.and_then(|i| i.source.as_deref()) {
        Some(source) => {
            let path = dir.join(source);
            let text = read(&path)?;
            (path, Some(text.clone()), text, false)
        }
        None => {
            let (from, text) = match item.and_then(|i| i.source.as_deref()) {
                Some(source) => (source.to_owned(), read(&dir.join(source))?),
                None => match state["path"].as_str().filter(|p| Path::new(p).is_file()) {
                    Some(p) => (p.to_owned(), read(Path::new(p))?),
                    None => ("the layer in force".to_owned(), state["yaml"].as_str().unwrap_or_default().to_owned()),
                },
            };
            let header = format!("# {map}'s own {}, saved from Studio's Environment tool over {from}.\n", spec.noun);
            (dir.join(free_name(&dir, &map, spec.suffix)), None, header + &text, true)
        }
    };
    let mut after = base;
    let mut changes = Vec::new();
    for key in keys {
        let value = yaml_value(in_force, &key).ok_or_else(|| format!("the {} in force has no {key}", spec.noun))?;
        let (text, old) = set_key(&after, &key, &value);
        after = text;
        changes.push(match old {
            Some(old) if old == value => continue,
            Some(old) => format!("{key}: {old} -> {value}"),
            None => format!("{key}: {value} (added)"),
        });
    }
    let mut files = vec![FileChange { path: file.clone(), before, after }];
    if new_item {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let mut text = manifest_text.clone();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!(
            "\n# {map}: its own {}, tuned in Studio (Environment tool, Save to map).\n[[item]]\nkind = \"{}\"\nsource = \"{name}\"\nmaps = [\"{map}\"]\n",
            spec.noun, spec.word
        ));
        Manifest::from_toml(&text).map_err(|e| format!("the manifest would not read: {e}"))?;
        files.push(FileChange { path: manifest_path, before: Some(on_disk), after: text });
    }
    Ok(SavePlan { map, file, changes, new_item, files })
}

/// Writes a plan's files. Refused, writing nothing, when a file changed
/// since the plan was made (or a new one appeared).
pub fn write(plan: &SavePlan) -> Result<(), String> {
    for f in &plan.files {
        let now = std::fs::read_to_string(&f.path).ok();
        if now != f.before {
            return Err(format!("{} changed since the save was planned: plan it again", f.path.display()));
        }
    }
    for f in &plan.files {
        std::fs::write(&f.path, &f.after).map_err(|e| format!("{}: {e}", f.path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::engine::{params_of, tests_stub};

    /// The lens lists every parameter the game lists, each in its group,
    /// and no other; a cloud field unset reads the layer in force.
    #[test]
    // Engine's private fields rule out a struct literal here.
    #[allow(clippy::field_reassign_with_default)]
    fn the_dials_are_exactly_the_games_parameters() {
        let mut list = tests_stub::params();
        list["params"].as_array_mut().unwrap().extend([
            json!({"name": "lightmap.scale", "value": 1.0, "default": 1.0, "about": "the page's multiplier", "set": false}),
            json!({"name": "lightmap.view", "value": 0.0, "default": 0.0, "about": "the term", "set": false}),
            json!({"name": "gi.bounce", "value": 1.0, "default": 1.0, "about": "the live bounce", "set": false}),
        ]);
        let mut e = Engine::default();
        e.params = Some(params_of(&list));
        e.cloud_layer = Some(tests_stub::clouds());
        let d = dials(&e);
        let names: Vec<&str> = d.iter().map(|d| d.name.as_str()).collect();
        let game: Vec<&str> = list["params"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, game);
        let groups: Vec<(&str, Group)> = d.iter().map(|d| (d.name.as_str(), d.group)).collect();
        assert_eq!(
            groups,
            [
                ("sun.yaw", Group::Sun),
                ("clouds.coverage", Group::Clouds),
                ("tint", Group::Other),
                ("clouds.wind.x", Group::Clouds),
                ("clouds.sun_tint.g", Group::Clouds),
                ("lightmap.scale", Group::Lightmaps),
                ("lightmap.view", Group::Lightmaps),
                ("gi.bounce", Group::Bounce),
            ]
        );
        let wind = &d[3];
        assert_eq!((wind.label.as_str(), wind.value, wind.set), ("Wind x", Some(4.0), false));
        assert_eq!(wind.control, Control::Slider { min: -20.0, max: 20.0 });
        assert_eq!(d[6].control, Control::Choice(LIGHTMAP_VIEWS));
        assert_eq!(d[7].control, Control::Switch);
        let v = json(&e, true, true);
        let in_groups: usize =
            v["groups"].as_array().unwrap().iter().map(|g| g["params"].as_array().unwrap().len()).sum();
        assert_eq!(in_groups, game.len());
        assert_eq!(v["clouds"]["map"], "05a_deltaapproach");
    }

    /// Bright Dynamic's dials (dynamic-live-gi.md, "Dials") land in the
    /// Live bounce group with their own controls.
    #[test]
    fn the_bright_dynamic_dials_have_their_controls() {
        let row = json!({"default": 1.0});
        assert_eq!(Group::of("gi.exposure.auto"), Group::Bounce);
        assert_eq!(control_of("gi.live", &row, Some(1.0)), Control::Switch);
        assert_eq!(control_of("gi.exposure.auto", &row, Some(1.0)), Control::Switch);
        assert_eq!(control_of("gi.view", &row, Some(0.0)), Control::Choice(GI_VIEWS));
        assert_eq!(control_of("gi.sky", &row, Some(1.0)), Control::Slider { min: 0.0, max: 4.0 });
        assert_eq!(control_of("gi.floor", &json!({"default": 0.03}), None), Control::Slider { min: 0.0, max: 0.2 });
        assert_eq!(control_of("gi.bounces", &json!({"default": 3.0}), None), Control::Slider { min: 0.0, max: 8.0 });
        assert_eq!(label_of("gi.bounce.gain", Group::Bounce), "Bounce gain");
    }

    /// The volumetrics dials (dynamic-live-gi.md, "Dials") land in their
    /// own group with their own controls; `gi.attached` stays in Live bounce.
    #[test]
    fn the_volume_dials_have_their_group_and_controls() {
        let row = json!({"default": 1.0});
        assert_eq!(Group::of("vol.density"), Group::Volumes);
        assert_eq!(Group::of("gi.attached"), Group::Bounce);
        assert!(Group::ALL.contains(&Group::Volumes));
        assert_eq!(control_of("vol.on", &row, Some(1.0)), Control::Switch);
        assert_eq!(control_of("vol.vr", &json!({"default": 0.0}), Some(0.0)), Control::Switch);
        assert_eq!(control_of("vol.g", &json!({"default": 0.7}), None), Control::Slider { min: -0.95, max: 0.95 });
        assert_eq!(control_of("vol.history", &json!({"default": 0.1}), None), Control::Slider { min: 0.0, max: 1.0 });
        assert_eq!(control_of("vol.lamps", &row, None), Control::Slider { min: 0.0, max: 256.0 });
        assert_eq!(control_of("vol.sky", &row, None), Control::Slider { min: 0.0, max: 2.0 });
        assert_eq!(control_of("gi.attached", &row, None), Control::Slider { min: 0.0, max: 4.0 });
        assert_eq!(label_of("vol.density", Group::Volumes), "Density");
    }

    #[test]
    fn a_range_widens_to_take_the_value_in_force() {
        let row = json!({"name": "clouds.altitude"});
        assert_eq!(control_of("clouds.altitude", &row, Some(9000.0)), Control::Slider { min: -1000.0, max: 9000.0 });
        let own = json!({"min": 2.0, "max": 3.0});
        assert_eq!(control_of("glow.scale", &own, None), Control::Slider { min: 2.0, max: 3.0 });
        let free = json!({"default": 1.0});
        assert_eq!(control_of("glow.scale", &free, None), Control::Slider { min: 0.0, max: 4.0 });
        // The veil and grade dials drag over the ranges the layer's check
        // takes.
        for (field, lo, hi) in [
            ("softness", 0.1, 1.0),
            ("contrast", 0.0, 1.0),
            ("opacity", 0.0, 0.95),
            ("paint", 0.0, 1.0),
            ("side", 0.0, 1.0),
            ("shadow_tone.r", 0.0, 1.0),
            ("mid_tone.g", 0.0, 1.0),
            ("lit_tone.b", 0.0, 1.0),
            ("blend_low_deg", 0.0, 60.0),
            ("blend_high_deg", 0.0, 60.0),
            ("paint_shape", 0.0, 1.0),
            ("paint_mean", 0.02, 0.95),
            ("paint_spread", 0.0, 1.0),
            ("paint_gain", 0.1, 4.0),
            ("paint_detail", 0.0, 2.0),
            ("paint_height", 0.0, 1.0),
            ("paint_slant", 0.0, 1.0),
            ("paint_clear_share", 0.0, 0.3),
            ("paint_opaque_share", 0.0, 0.3),
            ("paint_grain", 0.0, 2.0),
        ] {
            let name = format!("{CLOUDS_PREFIX}{field}");
            assert_eq!(control_of(&name, &json!({"name": name}), None), Control::Slider { min: lo, max: hi }, "{field}");
        }
    }

    #[test]
    fn a_key_is_set_in_place_keeping_comments_and_lists() {
        let text = "# head\nformat: 1\ncoverage: 0.2 # thin\nwind:\n  - 3.0\n  - 1.5\ncirrus_altitude: 4000.0\n";
        let (t, old) = set_key(text, "coverage", "0.35");
        assert_eq!(old.as_deref(), Some("0.2"));
        let (t, old) = set_key(&t, "wind", "[4.0, -2.0]");
        assert_eq!(old.as_deref(), Some("[3.0, 1.5]"));
        let (t, old) = set_key(&t, "altitude", "900.0");
        assert_eq!(old, None, "cirrus_altitude is not altitude");
        assert_eq!(
            t,
            "# head\nformat: 1\ncoverage: 0.35 # thin\nwind: [4.0, -2.0]\ncirrus_altitude: 4000.0\naltitude: 900.0\n"
        );
        assert_eq!((num(0.699999988079071), num(3000.0), num(-0.00001)), ("0.7".into(), "3000.0".into(), "0.0".into()));
    }

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A package like `content/sky`: a shared deck for two maps, then a
    /// file of Headlong's own.
    fn sky(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("h2e-look-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("package.toml"),
            "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n# shared\n[[item]]\nkind = \"sky-clouds\"\nsource = \"multiplayer.clouds.yaml\"\nmaps = [\"ascension\", \"headlong\"]\n\n[[item]]\nkind = \"sky-clouds\"\nsource = \"headlong.clouds.yaml\"\nmaps = [\"headlong\"]\n\n[[item]]\nkind = \"sky-light\"\nsource = \"multiplayer.light.yaml\"\nmaps = [\"ascension\", \"headlong\"]\n\n[[item]]\nkind = \"sky-light\"\nsource = \"headlong.light.yaml\"\nmaps = [\"headlong\"]\n",
        )
        .unwrap();
        std::fs::write(d.join("multiplayer.light.yaml"), "# the air\nformat: 1\nrayleigh: 1.0\n").unwrap();
        std::fs::write(d.join("headlong.light.yaml"), "# Headlong air\nformat: 1\nmie: 1.0 # thick\n").unwrap();
        std::fs::write(d.join("multiplayer.clouds.yaml"), "# the deck\nformat: 1\ncoverage: 0.2\naltitude: 3000.0\n")
            .unwrap();
        std::fs::write(
            d.join("headlong.clouds.yaml"),
            "# Headlong\nformat: 1\npainted_clouds:\n  - a\\b\ncoverage: 0.3 # sparse\nwind: [3.0, 1.0]\n",
        )
        .unwrap();
        Dir(d)
    }

    fn layer(dir: &Path, map: &str) -> Value {
        json!({
            "map": map,
            "source": "package",
            "package": dir,
            "in_force": {"coverage": 0.45, "altitude": 3000.0, "wind": [5.0, 1.0], "full_res": false},
            "overrides": {"coverage": 0.45, "wind.x": 5.0},
            "yaml": "format: 1\n",
        })
    }

    /// A map with its own item: that file, only the set fields, its
    /// comments and painted clouds kept; the manifest untouched.
    #[test]
    fn save_edits_the_maps_own_item() {
        let d = sky("own");
        let plan = plan_save(&layer(&d.0, "headlong"), None).unwrap();
        assert_eq!((plan.map.as_str(), plan.new_item, plan.files.len()), ("headlong", false, 1));
        assert_eq!(plan.file, d.0.join("headlong.clouds.yaml"));
        assert_eq!(plan.changes, ["coverage: 0.3 -> 0.45", "wind: [3.0, 1.0] -> [5.0, 1.0]"]);
        write(&plan).unwrap();
        let text = std::fs::read_to_string(d.0.join("headlong.clouds.yaml")).unwrap();
        assert_eq!(
            text,
            "# Headlong\nformat: 1\npainted_clouds:\n  - a\\b\ncoverage: 0.45 # sparse\nwind: [5.0, 1.0]\n"
        );
        assert!(write(&plan).is_err(), "a second write of the same plan finds the file changed");
    }

    /// A map that shares its item gets one of its own, last in the
    /// manifest, so the other maps keep the shared one.
    #[test]
    fn save_gives_a_map_sharing_an_item_its_own() {
        let d = sky("shared");
        let plan = plan_save(&layer(&d.0, "maps/Ascension.map"), None).unwrap();
        assert_eq!((plan.map.as_str(), plan.new_item), ("ascension", true));
        assert_eq!(plan.file, d.0.join("ascension.clouds.yaml"));
        write(&plan).unwrap();
        let own = std::fs::read_to_string(d.0.join("ascension.clouds.yaml")).unwrap();
        assert!(own.contains("# the deck\nformat: 1\ncoverage: 0.45\naltitude: 3000.0\nwind: [5.0, 1.0]\n"), "{own}");
        let shared = std::fs::read_to_string(d.0.join("multiplayer.clouds.yaml")).unwrap();
        assert!(shared.contains("coverage: 0.2"), "the shared item is untouched");
        let m =
            content::package::Manifest::from_toml(&std::fs::read_to_string(d.0.join("package.toml")).unwrap()).unwrap();
        let last = m.items.last().unwrap();
        assert_eq!(last.source.as_deref(), Some("ascension.clouds.yaml"));
        assert!(takes(&last.maps, "ascension") && !takes(&last.maps, "headlong"));
        // Saved again, the map's own item is the one edited.
        let again = plan_save(&layer(&d.0, "ascension"), None).unwrap();
        assert!(!again.new_item && again.changes.is_empty(), "{:?}", again.changes);
    }

    #[test]
    fn save_refuses_with_nothing_set_or_no_package() {
        let d = sky("refuse");
        let mut l = layer(&d.0, "headlong");
        l["overrides"] = json!({});
        assert!(plan_save(&l, None).unwrap_err().contains("nothing to save"));
        let mut l = layer(&d.0, "headlong");
        l["package"] = json!("/nowhere");
        assert!(plan_save(&l, None).unwrap_err().contains("content/sky"));
        assert!(plan_save(&l, Some(&d.0)).is_ok(), "the checkout's package stands in");
    }

    /// A game's `render.clouds` answer with its `sky_light` on `map`, the
    /// Mie and Rayleigh dials set.
    fn both(dir: &Path, map: &str) -> Value {
        let mut l = layer(dir, map);
        l["sky_light"] = json!({
            "map": map,
            "source": "package",
            "package": dir,
            "in_force": {"format": 1, "authored": 0.6, "rayleigh": 1.5, "mie": 2.0, "scale": 0.05},
            "overrides": {"atmo.mie": 2.0, "atmo.rayleigh": 1.5},
            "yaml": "format: 1\nauthored: 0.6\nrayleigh: 1.0\nmie: 1.0\nscale: 0.05\n",
        });
        l
    }

    /// The sky light's dials are their own group, with the ranges of
    /// `sky_light::SkyLight::check`.
    #[test]
    fn the_atmosphere_dials_are_a_group_with_their_ranges() {
        for (name, key) in ATMOSPHERE {
            assert_eq!(Group::of(name), Group::Atmosphere, "{name}");
            assert_eq!(atmosphere_key(name), Some(*key));
        }
        assert_eq!(Group::of("sun.yaw"), Group::Sun);
        assert_eq!(Group::of("gi.sky"), Group::Bounce);
        for (name, lo, hi) in [
            ("sky.authored", 0.0, 1.0),
            ("sky.cloud", 0.0, 1.0),
            ("sky.repaint", 0.0, 1.0),
            ("atmo.rayleigh", 0.0, 8.0),
            ("atmo.mie", 0.0, 8.0),
            ("atmo.albedo", 0.0, 1.0),
            ("atmo.scale", 0.001, 2.0),
            ("fog.aerial", 0.0, 1.0),
        ] {
            assert_eq!(control_of(name, &json!({"name": name}), None), Control::Slider { min: lo, max: hi }, "{name}");
        }
        assert_eq!(label_of("atmo.mie", Group::Atmosphere), "Atmo mie");
    }

    /// A map with its own sky-light item: that file, only the set dials,
    /// comments kept; the manifest untouched.
    #[test]
    fn save_light_edits_the_maps_own_item() {
        let d = sky("light-own");
        let plan = plan_save_light(&both(&d.0, "headlong"), None).unwrap();
        assert_eq!((plan.new_item, plan.files.len()), (false, 1));
        assert_eq!(plan.file, d.0.join("headlong.light.yaml"));
        assert_eq!(plan.changes, ["mie: 1.0 -> 2.0", "rayleigh: 1.5 (added)"]);
        write(&plan).unwrap();
        let text = std::fs::read_to_string(d.0.join("headlong.light.yaml")).unwrap();
        assert_eq!(text, "# Headlong air\nformat: 1\nmie: 2.0 # thick\nrayleigh: 1.5\n");
    }

    /// A map sharing the item, or with none, gets a file of its own and an
    /// item naming it alone, last; with none to copy it starts from the
    /// defaults in force.
    #[test]
    fn save_light_gives_a_map_its_own_item() {
        let d = sky("light-new");
        let plan = plan_save_light(&both(&d.0, "ascension"), None).unwrap();
        assert_eq!((plan.new_item, plan.file.clone()), (true, d.0.join("ascension.light.yaml")));
        write(&plan).unwrap();
        let own = std::fs::read_to_string(d.0.join("ascension.light.yaml")).unwrap();
        assert!(own.contains("# the air\nformat: 1\nrayleigh: 1.5\nmie: 2.0\n"), "{own}");
        let shared = std::fs::read_to_string(d.0.join("multiplayer.light.yaml")).unwrap();
        assert!(shared.contains("rayleigh: 1.0"), "the shared item is untouched");
        let m = content::package::Manifest::from_toml(&std::fs::read_to_string(d.0.join("package.toml")).unwrap()).unwrap();
        let last = m.items.last().unwrap();
        assert_eq!((last.kind, last.source.as_deref()), (content::package::Kind::SkyLight, Some("ascension.light.yaml")));
        // No item takes this map: the file is the item in force, written out.
        let plan = plan_save_light(&both(&d.0, "zanzibar"), None).unwrap();
        assert_eq!((plan.new_item, plan.file.clone()), (true, d.0.join("zanzibar.light.yaml")));
        let after = &plan.files[0].after;
        assert!(after.starts_with("# zanzibar's own sky light"), "{after}");
        assert!(after.contains("rayleigh: 1.5\nmie: 2.0\n"), "{after}");
    }

    #[test]
    fn save_light_refuses_with_nothing_set() {
        let d = sky("light-refuse");
        let mut l = both(&d.0, "headlong");
        l["sky_light"]["overrides"] = json!({});
        assert!(plan_save_light(&l, None).unwrap_err().contains("nothing to save"));
        let mut l = both(&d.0, "headlong");
        l["sky_light"]["overrides"] = json!({"clouds.coverage": 1.0});
        assert!(plan_save_light(&l, None).unwrap_err().contains("nothing to save"), "a cloud dial is not the sky light's");
    }

    /// The lens's save writes both items; two new items of one map are
    /// both added to the one manifest.
    #[test]
    fn save_all_writes_the_clouds_and_the_sky_light_together() {
        let d = sky("all");
        let plan = plan_save_all(&both(&d.0, "ascension"), None).unwrap();
        assert!(plan.new_item);
        let paths: Vec<&Path> = plan.files.iter().map(|f| f.path.as_path()).collect();
        assert_eq!(
            paths,
            [d.0.join("ascension.clouds.yaml"), d.0.join("package.toml"), d.0.join("ascension.light.yaml")]
                .iter()
                .map(PathBuf::as_path)
                .collect::<Vec<_>>()
        );
        assert!(plan.changes.iter().any(|c| c == "coverage: 0.2 -> 0.45"), "{:?}", plan.changes);
        assert!(plan.changes.iter().any(|c| c.starts_with("mie")), "{:?}", plan.changes);
        write(&plan).unwrap();
        let m = content::package::Manifest::from_toml(&std::fs::read_to_string(d.0.join("package.toml")).unwrap()).unwrap();
        let tail: Vec<(content::package::Kind, &str)> =
            m.items.iter().rev().take(2).map(|i| (i.kind, i.source.as_deref().unwrap())).collect();
        assert_eq!(
            tail,
            [(content::package::Kind::SkyLight, "ascension.light.yaml"), (content::package::Kind::SkyClouds, "ascension.clouds.yaml")]
        );
        // Only the sky light set: the clouds' file is not written.
        let d = sky("all-light");
        let mut l = both(&d.0, "ascension");
        l["overrides"] = json!({});
        let plan = plan_save_all(&l, None).unwrap();
        assert!(plan.files.iter().all(|f| !f.path.to_string_lossy().contains("clouds")), "{:?}", plan.files);
        assert_eq!(plan_save_all(&json!({"map": "x", "in_force": {}, "overrides": {}}), None).unwrap_err(), "no dial is set: nothing to save");
    }
}
