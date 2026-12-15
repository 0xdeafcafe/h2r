//! The 3D sky's preset library (docs/apps/studio/sky-library.md): every
//! preset Studio can wear, read from the shipped `content/sky` package and
//! the local `sky-*` packages under `<data>/packages/`, with the working
//! copies (drafts) an agent edits through `sky.*` (`api::sky`).
//!
//! A shipped preset is never written. Its first save copies it into a local
//! package of its own, `sky-<name>` (`_` written `-`), made by the
//! local-package rules every Studio write follows (`app::package_doc`), the
//! label gaining " (edited)"; a local preset of the same name wins over the
//! shipped one. A draft is what Studio reads for its preset while it is held
//! ([`read`]), so a draft of the preset the open level wears is drawn at once
//! (`sky3d::rewear`). Wearing a preset is `env.sky {preset}`
//! (`sky3d::choose_preset`).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use content::package::{Kind, Maps, SkyRoute};
use level_light::sky_preset_package::{self as package, At, Listed, Presets};
use serde_json::{Value, json};
use sky_light::preset::{Family, SkyPreset};
use sky_light::sky3d::{self, Body, BodyKind};

use super::App;
use super::package_doc::{self, Refusal as DocRefusal};

/// One working copy: the preset as edited, the file it was taken from and
/// that file's text then (a save refuses a file changed since).
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub preset: SkyPreset,
    pub source: PathBuf,
    pub base: String,
}

/// What the library holds between calls.
#[derive(Clone, Debug, Default)]
pub struct SkyLibrary {
    /// The drafts by preset name.
    pub drafts: BTreeMap<String, Draft>,
    /// The data root the local packages live under (`<root>/packages/`);
    /// `None`: Studio's own (`App::data_root`). Tests point it at a folder
    /// of their own ([`set_root`]).
    pub root: Option<PathBuf>,
}

/// Sets the data root the library reads and writes local packages under.
pub fn set_root(app: &mut App, root: Option<PathBuf>) {
    app.sky_library.root = root;
}

/// The data root the local packages live under.
pub fn root(app: &App) -> PathBuf {
    app.sky_library.root.clone().unwrap_or_else(|| app.data_root())
}

/// Why a call was refused: the request (`Invalid`), the state of the
/// package or the level (`Refused`), or a file that did not write
/// (`Failed`).
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    Invalid(String),
    Refused(String),
    Failed(String),
}

use Refusal::{Failed, Invalid, Refused};

impl From<DocRefusal> for Refusal {
    fn from(r: DocRefusal) -> Self {
        match r {
            DocRefusal::Params(m) => Invalid(m),
            DocRefusal::Refused(m) => Refused(m),
            DocRefusal::Failed(m) => Failed(m),
        }
    }
}

/// Where a preset comes from: the local package that holds it, and whether
/// it stands over a shipped preset of the same name.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    /// The local package's id; `None` for the shipped package.
    pub package: Option<String>,
    pub dir: PathBuf,
    pub overrides: bool,
}

/// One read of the library: the shipped package's folder, every preset
/// (a local one over the shipped one of its name, a draft over either) and
/// where each comes from.
#[derive(Clone, Debug)]
pub struct Library {
    pub dir: PathBuf,
    pub presets: Presets,
    pub origin: BTreeMap<String, Origin>,
}

/// The local package id a preset's copy lives in: `sky-delta-halo` for
/// `delta_halo` (a package id is lower case letters, digits and `-`).
pub fn package_id(name: &str) -> String {
    format!("sky-{}", name.replace('_', "-"))
}

/// The local `sky-*` packages under `root`, by id.
fn local_packages(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(root.join(::workspace::PACKAGES_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            (id.starts_with("sky-") && e.path().join(content::package::MANIFEST_FILE).is_file()).then(|| (id, e.path()))
        })
        .collect();
    out.sort();
    out
}

/// Reads the library: the shipped package, then every local `sky-*`
/// package (a preset of a shipped name stands in its place), then the
/// drafts held for this package. `Err` when there is no shipped package.
pub fn read(app: &App) -> Result<Library, String> {
    let dir = super::sky_tags::sky_dir(app).ok_or("no content/sky package: the game named none and Studio runs outside a checkout")?;
    let mut presets = package::load_dir(&dir);
    let mut origin: BTreeMap<String, Origin> =
        presets.items.iter().map(|l| (l.name.clone(), Origin { package: None, dir: dir.clone(), overrides: false })).collect();
    for (id, local) in local_packages(&root(app)) {
        let found = package::load_dir(&local);
        presets.problems.extend(found.problems);
        for item in found.items {
            let held = origin.get(&item.name).map(|o| o.package.clone());
            match held {
                Some(Some(other)) => {
                    presets.problems.push(format!("{}: {:?} is already a preset of {other}: a name is one preset", item.source.display(), item.name));
                }
                Some(_) => {
                    if let Some(at) = presets.items.iter().position(|l| l.name == item.name) {
                        origin.insert(item.name.clone(), Origin { package: Some(id.clone()), dir: local.clone(), overrides: true });
                        presets.items[at] = item;
                    }
                }
                None => {
                    origin.insert(item.name.clone(), Origin { package: Some(id.clone()), dir: local.clone(), overrides: false });
                    presets.items.push(item);
                }
            }
        }
    }
    for l in &mut presets.items {
        if let Some(d) = app.sky_library.drafts.get(&l.name).filter(|d| d.source == l.source) {
            l.preset = d.preset.clone();
        }
    }
    Ok(Library { dir, presets, origin })
}

/// The held draft of `listed`, when it was taken from the same file.
fn draft_of<'a>(app: &'a App, listed: &Listed) -> Option<&'a Draft> {
    app.sky_library.drafts.get(&listed.name).filter(|d| d.source == listed.source)
}

fn no_preset(lib: &Library, name: &str) -> Refusal {
    let names: Vec<&str> = lib.presets.items.iter().map(|l| l.name.as_str()).collect();
    Refused(format!("no sky preset {name:?} (the library has {})", names.join(", ")))
}

/// The preset the open level's sky wears: the 3D sky on a preset (the one
/// picked, else the level's own).
pub fn worn(app: &App) -> Option<String> {
    let d = &app.pairing.environment.draft;
    (d.sky == sky_light::environment::SkyChoice::Threed && d.resolved).then(|| super::sky3d::current_preset(app)).flatten()
}

/// A preset's `maps` as JSON: the names, or the scope's word.
fn maps_json(maps: &Maps) -> Value {
    match maps {
        Maps::Names(n) => json!(n),
        Maps::Scope(s) => json!(s.word()),
    }
}

/// Whether `listed` can be worn on the open level, and whether wearing it
/// needs no map load (its bodies' art is in the level's sky now), as
/// `env.sky {preset}` would judge it: drawable, its sources found, and with
/// the art held every part it requires in the level's sky.
fn fits(app: &App, found: &Presets, listed: &Listed, map: Option<&str>, parts: &mut Option<Result<Vec<sky3d::SurveyPart>, String>>) -> (Value, bool) {
    use super::patch_store::sky_acquire::{Art, art_of};
    let refused = |why: String| (json!({"refused": why}), false);
    let Some(map) = map else { return refused("no level open".to_owned()) };
    if let Err(why) = listed.preset.support() {
        return refused(why);
    }
    let own = listed.takes_at(map, At::default());
    let have = super::sky3d::held_parts(app);
    if let Some(why) = app.acquire_refusal(&listed.preset, own, have.as_deref()) {
        return refused(why);
    }
    if !matches!(art_of(&listed.preset, have.as_deref(), own), Art::Held) {
        return (json!(true), false);
    }
    let plan = match level_light::sky_selection::plan(found, map, Some(&listed.name), &[]) {
        Ok(Some(plan)) => plan,
        Ok(None) => return refused(format!("no sky preset {:?}", listed.name)),
        Err(why) => return refused(why),
    };
    let parts = parts.get_or_insert_with(|| super::sky3d::survey_parts(app));
    match parts {
        Ok(parts) => {
            let r = plan.resolve(parts.as_slice());
            if r.complete() { (json!(true), true) } else { refused(format!("it needs parts this level's sky does not hold: {}", r.failures.join("; "))) }
        }
        Err(why) => refused(why.clone()),
    }
}

/// `sky.list`: every preset, narrowed by `query` (the picker's search,
/// `app::sky_presets::matches`) and `family`.
pub fn list(app: &App, query: Option<&str>, family: Option<&str>) -> Result<Value, Refusal> {
    let family = match family {
        None => None,
        Some(f) => Some(Family::parse(f).ok_or_else(|| Invalid(format!("family is halo1, halo2, halo3, earth, space or other, not {f:?}")))?),
    };
    let lib = read(app).map_err(Refused)?;
    let map = super::sky3d::open_map(app).ok();
    let worn = worn(app);
    let entries = super::sky_presets::entries_of(&lib.presets, map.as_deref().unwrap_or(""));
    let mut parts = None;
    let mut skies = Vec::new();
    for (e, l) in entries.iter().zip(&lib.presets.items) {
        if family.is_some_and(|f| f != e.family) || !query.is_none_or(|q| super::sky_presets::matches(e, q)) {
            continue;
        }
        let (fit, live) = fits(app, &lib.presets, l, map.as_deref(), &mut parts);
        let o = lib.origin.get(&l.name);
        let bodies: Vec<Value> =
            l.preset.bodies.iter().map(|b| json!({"kind": b.kind, "colour": b.colour, "yaw": b.yaw, "pitch": b.pitch, "size": b.size})).collect();
        skies.push(json!({
            "name": l.name, "family": e.family.label(), "label": l.preset.label, "about": l.preset.about,
            "bodies": bodies, "layers": e.layers, "far": l.preset.far.len(), "maps": maps_json(&l.maps), "seed": l.preset.seed,
            "worn": worn.as_deref() == Some(l.name.as_str()), "fits": fit, "live": live, "draft": draft_of(app, l).is_some(),
            "local": o.is_some_and(|o| o.package.is_some()), "package": o.and_then(|o| o.package.clone()), "overrides": o.is_some_and(|o| o.overrides),
        }));
    }
    Ok(json!({"skies": skies, "worn": worn, "dir": lib.dir, "local_root": root(app).join(::workspace::PACKAGES_DIR), "problems": lib.presets.problems}))
}

/// The dials' ranges for each body of `preset`, as Studio's bars run them
/// (`Body::ranges`, a sphere's distance by its pair, `sky3d::distance_range`).
/// A survey-placed body's numbers left out are the kind's usual ones here.
pub fn ranges(preset: &SkyPreset) -> Vec<Value> {
    let bodies: Vec<Option<Body>> = preset
        .bodies
        .iter()
        .map(|b| {
            let mut body = Body::of(BodyKind::parse(&b.kind)?);
            let mut f = serde_json::Map::new();
            for (k, v) in [("yaw", b.yaw), ("pitch", b.pitch), ("size", b.size), ("tilt", b.tilt), ("radius_km", b.radius_km), ("distance_km", b.distance_km)] {
                if let Some(v) = v {
                    f.insert(k.into(), json!(v));
                }
            }
            if let Some(c) = b.colour {
                f.insert("colour".into(), json!(c));
            }
            body.edit(&Value::Object(f)).ok()?;
            Some(body)
        })
        .collect();
    let placed: Vec<Body> = bodies.iter().flatten().cloned().collect();
    let mut at = 0;
    bodies
        .iter()
        .enumerate()
        .map(|(index, b)| match b {
            Some(b) => {
                let (size, dist, tilt) = b.ranges();
                let dist = if b.kind.sphere() { sky3d::distance_range(&placed, at) } else { dist };
                at += 1;
                json!({"index": index, "kind": b.kind.name(), "yaw": [-360.0, 360.0], "pitch": [-90.0, 90.0], "size": size, "distance_km": dist, "radius_km": b.radius_range(), "tilt": tilt, "colour": [0.0, 1.0]})
            }
            None => json!({"index": index, "error": "this body does not read"}),
        })
        .collect()
}

/// `sky.get`: one preset whole, as Studio reads it now (its draft when one
/// is held).
pub fn get(app: &App, name: &str) -> Result<Value, Refusal> {
    let lib = read(app).map_err(Refused)?;
    let l = lib.presets.named(name).ok_or_else(|| no_preset(&lib, name))?;
    let o = lib.origin.get(name);
    Ok(json!({
        "name": name,
        "sky": serde_json::to_value(&l.preset).map_err(|e| Failed(e.to_string()))?,
        "yaml": l.preset.to_yaml(),
        "path": l.source,
        "draft": draft_of(app, l).is_some(),
        "local": o.is_some_and(|o| o.package.is_some()),
        "package": o.and_then(|o| o.package.clone()),
        "overrides": o.is_some_and(|o| o.overrides),
        "worn": worn(app).as_deref() == Some(name),
        "ranges": ranges(&l.preset),
    }))
}

/// `key` of the object `v` set to `x`, or taken out with `null`.
fn put_key(v: &mut Value, key: &str, x: &Value) {
    if let Some(o) = v.as_object_mut() {
        if x.is_null() {
            o.remove(key);
        } else {
            o.insert(key.to_owned(), x.clone());
        }
    }
}

/// The table `key` of `v` with `edit`'s keys over it (`null` takes a key
/// out; `edit` null takes the table out, back to its defaults).
fn merge(v: &mut Value, key: &str, edit: &Value) -> Result<(), String> {
    if edit.is_null() {
        put_key(v, key, edit);
        return Ok(());
    }
    let e = edit.as_object().ok_or_else(|| format!("{key} is an object of the keys to change, or null"))?;
    let o = v.as_object_mut().ok_or("the preset is an object")?;
    let table = o.entry(key.to_owned()).or_insert_with(|| json!({}));
    if !table.is_object() {
        *table = json!({});
    }
    for (k, x) in e {
        put_key(table, k, x);
    }
    Ok(())
}

fn index_of(v: &Value, what: &str) -> Result<usize, String> {
    v.as_u64().map(|i| i as usize).ok_or_else(|| format!("{what} is a body's place in the preset's bodies, from 0"))
}

/// `preset` with `edit` (`sky.set`'s params, `name` aside) made, checked:
/// `label`, `about` and `world` set (`null` takes `about` or `world` out);
/// `atmosphere` and `layers` merged key by key; `body` (`{index, ...}`)
/// merged into that body (`art` whole); then `remove_body`, then
/// `add_body`. The result is read as a preset (unknown keys refused), turned
/// to YAML and parsed back (`SkyPreset::parse`, with the body checks of
/// `sky3d::check`: at most `MAX_BODIES`, one of each kind, each dial in its
/// range), and must read back the same.
pub fn edited(preset: &SkyPreset, edit: &Value) -> Result<SkyPreset, String> {
    let mut v = serde_json::to_value(preset).map_err(|e| e.to_string())?;
    let o = edit.as_object().ok_or("sky.set's params are an object")?;
    for key in ["label", "about", "world"] {
        if let Some(x) = o.get(key) {
            if key == "label" && !x.is_string() {
                return Err("label is the name the picker shows, a string".to_owned());
            }
            put_key(&mut v, key, x);
        }
    }
    for key in ["atmosphere", "layers"] {
        if let Some(x) = o.get(key) {
            merge(&mut v, key, x)?;
        }
    }
    if !v["bodies"].is_array() {
        v["bodies"] = json!([]);
    }
    let count = v["bodies"].as_array().map_or(0, Vec::len);
    if let Some(b) = o.get("body") {
        let fields = b.as_object().ok_or("body is {index, and the keys to change}")?;
        let index = index_of(fields.get("index").unwrap_or(&Value::Null), "body.index")?;
        let target = v["bodies"].get_mut(index).ok_or_else(|| format!("no body {index}: this preset has {count}"))?;
        for (k, x) in fields.iter().filter(|(k, _)| *k != "index") {
            put_key(target, k, x);
        }
    }
    if let Some(r) = o.get("remove_body") {
        let index = index_of(r, "remove_body")?;
        let list = v["bodies"].as_array_mut().ok_or("the preset's bodies are a list")?;
        if index >= list.len() {
            return Err(format!("no body {index} to remove: this preset has {}", list.len()));
        }
        list.remove(index);
    }
    if let Some(a) = o.get("add_body") {
        if !a.get("kind").is_some_and(Value::is_string) {
            return Err("add_body is a body with its kind: ring, planet or moon".to_owned());
        }
        let list = v["bodies"].as_array_mut().ok_or("the preset's bodies are a list")?;
        if list.len() >= sky3d::MAX_BODIES {
            return Err(format!("a sky holds at most {} bodies (the ring, a planet, a moon): remove one first", sky3d::MAX_BODIES));
        }
        list.push(a.clone());
    }
    let out: SkyPreset = serde_json::from_value(v).map_err(|e| format!("the preset does not read: {e}"))?;
    let back = SkyPreset::parse(&out.to_yaml()).map_err(|e| format!("the preset is refused: {e}"))?;
    if back != out {
        return Err("the preset does not read back the same from its YAML: nothing changed".to_owned());
    }
    Ok(back)
}

/// After a preset's source or draft changed: the picker reads again, and
/// the sky the level wears is put in force again when it is this preset
/// (`sky3d::rewear`). What was done, or null when the level does not wear
/// it.
fn changed(app: &mut App, name: &str) -> Value {
    app.pairing.environment.sky_picker.rows = None;
    match super::sky3d::rewear(app, name) {
        Some(r) => json!({"bodies": r.bodies, "said": r.said}),
        None => Value::Null,
    }
}

/// `sky.set`: the edit made to the preset's draft (one is taken from the
/// file the first time), live at once when the level wears it.
pub fn set(app: &mut App, name: &str, edit: &Value) -> Result<Value, Refusal> {
    let lib = read(app).map_err(Refused)?;
    let l = lib.presets.named(name).ok_or_else(|| no_preset(&lib, name))?;
    let next = edited(&l.preset, edit).map_err(Invalid)?;
    let base = match draft_of(app, l) {
        Some(d) => d.base.clone(),
        None => std::fs::read_to_string(&l.source).map_err(|e| Failed(format!("{}: {e}", l.source.display())))?,
    };
    app.sky_library.drafts.insert(name.to_owned(), Draft { preset: next, source: l.source.clone(), base });
    let live = changed(app, name);
    let mut v = get(app, name)?;
    v["live"] = live;
    Ok(v)
}

/// `sky.revert`: the draft dropped, the file's preset back in force when
/// the level wears it. Nothing to drop is not a refusal.
pub fn revert(app: &mut App, name: &str) -> Result<Value, Refusal> {
    let lib = read(app).map_err(Refused)?;
    lib.presets.named(name).ok_or_else(|| no_preset(&lib, name))?;
    let dropped = app.sky_library.drafts.remove(name).is_some();
    let live = if dropped { changed(app, name) } else { Value::Null };
    let mut v = get(app, name)?;
    v["reverted"] = json!(dropped);
    v["live"] = live;
    Ok(v)
}

/// The leading comment lines of a source (and the blank lines among
/// them): what a save keeps over the YAML it writes.
pub fn header(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let t = line.trim();
        if !(t.is_empty() || t.starts_with('#')) {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// A preset's source text: `head` then its YAML, checked to read back as
/// the same preset.
fn source_text(head: &str, preset: &SkyPreset) -> Result<String, Refusal> {
    let text = format!("{head}{}", preset.to_yaml());
    match SkyPreset::parse(&text) {
        Ok(back) if &back == preset => Ok(text),
        Ok(_) => Err(Refused("the preset does not read back the same from its YAML: nothing written".to_owned())),
        Err(why) => Err(Refused(format!("the preset does not read back ({why}): nothing written"))),
    }
}

/// The label a shipped preset's local copy takes.
fn edited_label(label: &str) -> String {
    if label.ends_with(" (edited)") { label.to_owned() } else { format!("{label} (edited)") }
}

/// The source path of a preset in a local package: `tags/<name>.skyp.yaml`.
fn local_source(name: &str) -> String {
    format!("tags/{name}{}", sky_light::preset::SUFFIX)
}

/// `sky.save`: the draft written and dropped. A local preset's file is
/// written in its package; a shipped preset is never written: its first
/// save copies it into a local package of its own (`sky-<name>`, made when
/// missing), under the same name and `maps`, its label gaining
/// " (edited)". The source's leading comment lines are kept. Refused with
/// no draft, and when the file changed on disk since the draft began.
pub fn save(app: &mut App, name: &str) -> Result<Value, Refusal> {
    let lib = read(app).map_err(Refused)?;
    let l = lib.presets.named(name).ok_or_else(|| no_preset(&lib, name))?.clone();
    let draft = draft_of(app, &l).cloned().ok_or_else(|| Refused(format!("{name} has no draft to save: sky.set makes one")))?;
    let now = std::fs::read_to_string(&draft.source).map_err(|e| Failed(format!("{}: {e}", draft.source.display())))?;
    if now != draft.base {
        return Err(Refused(format!("{} changed on disk since the draft began: sky.revert takes the file as it is", draft.source.display())));
    }
    let o = lib.origin.get(name).cloned().ok_or_else(|| no_preset(&lib, name))?;
    let data = root(app);
    let (id, rel, preset) = match &o.package {
        Some(id) => {
            let rel = l.source.strip_prefix(&o.dir).map_err(|_| Refused(format!("{} is not in package {id}", l.source.display())))?;
            (id.clone(), rel.to_string_lossy().replace('\\', "/"), draft.preset.clone())
        }
        None => {
            let id = package_id(name);
            if !local_packages(&data).iter().any(|(have, _)| *have == id) {
                package_doc::new(&data, &id, &format!("Sky: {}", draft.preset.label))?;
            }
            let preset = SkyPreset { label: edited_label(&draft.preset.label), ..draft.preset.clone() };
            (id, local_source(name), preset)
        }
    };
    let text = source_text(&header(&now), &preset)?;
    package_doc::put_item_file(&data, &id, Kind::SkyPreset, &rel, l.maps.clone(), &text)?;
    app.sky_library.drafts.remove(name);
    let live = changed(app, name);
    let mut v = get(app, name)?;
    v["saved_to"] = json!(root(app).join(::workspace::PACKAGES_DIR).join(&id).join(&rel));
    v["live"] = live;
    Ok(v)
}

/// `sky.new`: a copy of preset `from` (its draft when one is held) under
/// the new `name` and `label`, in a new local package of its own
/// (`sky-<name>`) with its item; `maps` the open level when not given.
/// Create-only: a name the library has, or a package that exists, is
/// refused.
pub fn new(app: &mut App, from: &str, name: &str, label: &str, maps: Option<Vec<String>>) -> Result<Value, Refusal> {
    if !sky_light::environment::valid_preset_name(name) {
        return Err(Invalid(format!("a preset's name is lower case letters, digits and _, not {name:?}")));
    }
    if label.trim().is_empty() {
        return Err(Invalid("a preset has a label: label is not empty".to_owned()));
    }
    let lib = read(app).map_err(Refused)?;
    let source = lib.presets.named(from).ok_or_else(|| no_preset(&lib, from))?;
    if lib.presets.named(name).is_some() {
        return Err(Refused(format!("{name:?} is already a preset: sky.new makes a new one, sky.set edits it")));
    }
    let maps = match maps {
        Some(m) => m,
        None => vec![super::sky3d::open_map(app).map_err(|_| Refused("no level open: give maps (an empty list gives it none)".to_owned()))?],
    };
    if let Some(bad) = maps.iter().find(|m| SkyRoute::parse(m).is_none()) {
        return Err(Invalid(format!("{bad:?} is not a map: [game:]map[#slot,...], as coagulation, h1:beavercreek or 07a_highcharity#10")));
    }
    let mut preset = SkyPreset { label: label.to_owned(), ..source.preset.clone() };
    // The copy stays in the picker's family its source is in by its name.
    if preset.family.is_none() {
        let f = source.preset.family(from);
        if f != Family::Other {
            preset.family = Some(f.label().replace(' ', "").to_ascii_lowercase());
        }
    }
    let text = source_text(&format!("# {label}: a copy of {from}, made in Studio (sky.new).\n"), &preset)?;
    let id = package_id(name);
    let data = root(app);
    package_doc::new(&data, &id, &format!("Sky: {label}"))?;
    let rel = local_source(name);
    package_doc::put_item_file(&data, &id, Kind::SkyPreset, &rel, Maps::Names(maps), &text)?;
    let live = changed(app, name);
    let mut v = get(app, name)?;
    v["written"] = json!(data.join(::workspace::PACKAGES_DIR).join(&id).join(&rel));
    v["live"] = live;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta() -> SkyPreset {
        SkyPreset::parse("format: 1\nlabel: Delta\nbodies:\n  - {kind: ring, art: {shader: 'a\\ring'}}\n  - {kind: planet, art: {shader: 'a\\planet'}}\natmosphere: {rayleigh: 1.5}\n").unwrap()
    }

    #[test]
    fn an_edit_merges_and_checks() {
        let p = edited(&delta(), &json!({"body": {"index": 1, "size": 9.0}, "atmosphere": {"mie": 2.0}, "about": "a ring"})).unwrap();
        assert_eq!((p.bodies[1].size, p.atmosphere.rayleigh, p.atmosphere.mie), (Some(9.0), Some(1.5), Some(2.0)));
        assert_eq!(p.about.as_deref(), Some("a ring"));
        let p = edited(&p, &json!({"body": {"index": 1, "size": null}, "atmosphere": {"rayleigh": null}, "about": null})).unwrap();
        assert_eq!((p.bodies[1].size, p.atmosphere.rayleigh, p.about.as_deref()), (None, None, None));
        let p = edited(&p, &json!({"remove_body": 0, "add_body": {"kind": "moon", "size": 2.0}})).unwrap();
        assert_eq!(p.bodies.iter().map(|b| b.kind.as_str()).collect::<Vec<_>>(), ["planet", "moon"]);
        for bad in [
            json!({"body": {"index": 1, "size": 99.0}}),
            json!({"body": {"index": 1, "glow": 1}}),
            json!({"body": {"index": 5, "yaw": 1}}),
            json!({"atmosphere": {"rayleigh": 9.0}}),
            json!({"atmosphere": {"haze": 1}}),
            json!({"add_body": {"kind": "ring"}}),
            json!({"remove_body": 4}),
            json!({"label": 3}),
        ] {
            assert!(edited(&delta(), &bad).is_err(), "{bad}");
        }
        let full = edited(&delta(), &json!({"add_body": {"kind": "moon"}})).unwrap();
        assert!(edited(&full, &json!({"add_body": {"kind": "moon"}})).unwrap_err().contains("at most"));
    }

    #[test]
    fn the_header_is_the_leading_comments() {
        assert_eq!(header("# one\n\n# two\nformat: 1\n# not this\n"), "# one\n\n# two\n");
        assert_eq!(header("format: 1\n"), "");
        assert_eq!(package_id("delta_halo"), "sky-delta-halo");
        assert_eq!(edited_label("Delta (edited)"), "Delta (edited)");
    }
}
