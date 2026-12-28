//! The map's world as Studio edits it: its `wrld` tag
//! (docs/apps/studio/light-lens.md, "Clouds and the world as tags";
//! docs/engine/native-render/lighting/day-night.md).
//!
//! The same shape as `app::clouds`: [`find`] reads the open map's `wrld`
//! tag and the `content/sky` item whose source (`tags/<name>.wrld.yaml`)
//! gives it; [`set`] writes a whole world into the tag document's root (an
//! ordinary tag edit, live on a paired game at its next frame), or into
//! the draft (`EnvState::world_draft`) while the open map holds no `wrld`
//! tag; [`save`] rewrites the source's `fields` lines that changed; [`add`]
//! gives a map its own item. A value counts only with its `own_` bit set:
//! a `None` here is a clear bit, the kind's default or the sky tag's sun.
use std::path::PathBuf;

use map::TagId;
use serde_json::{Value, json};
use sky_light::world::tag::{BITS, KIND, KINDS, SIZE, VALUES};
use sky_light::world::{SkyWorld, WorldKind};

use crate::app::App;
use crate::app::environment as env;
use crate::app::sky_tags::{self, Item, WRLD};
use crate::play::look::SavePlan;

/// Where the map's world lives, as [`find`] last read it.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldTag {
    pub map: String,
    /// The open map's `wrld` tag, when the tag document is this map's.
    pub doc: Option<TagId>,
    /// The `content/sky` item that gives the map its tag.
    pub item: Option<Item>,
    /// The item's source's world, as saved.
    pub saved: Option<SkyWorld>,
    pub problem: Option<String>,
    key: (String, u64, Option<PathBuf>),
}

impl WorldTag {
    pub fn found(&self) -> bool {
        self.doc.is_some() || self.saved.is_some()
    }
}

fn none(t: &WorldTag) -> String {
    match &t.problem {
        Some(p) => format!("{}'s world cannot be read: {p}", t.map),
        None => format!("{} has no wrld tag (a planet whose noon sun is the sky tag's): {} gives it one", t.map, WRLD.add),
    }
}

/// The map's world tag, read again when the map, the open map or the
/// package changes.
pub fn find(app: &mut App) -> Result<WorldTag, String> {
    let map = env::ensure(app)?;
    app.sync_tags();
    let dir = sky_tags::sky_dir(app);
    let key = (map.clone(), app.session.world_rev(), dir.clone());
    if let Some(t) = &app.pairing.environment.world_tag
        && t.key == key
    {
        return Ok(t.clone());
    }
    Ok(read(app, map, dir, key))
}

fn read(app: &mut App, map: String, dir: Option<PathBuf>, key: (String, u64, Option<PathBuf>)) -> WorldTag {
    let doc = sky_tags::doc_tag(app, &map, WRLD);
    let mut problem = None;
    let item = match &dir {
        Some(d) => sky_tags::item_of(d, &map, WRLD).unwrap_or_else(|why| {
            problem = Some(why);
            None
        }),
        None => None,
    };
    let saved = item.as_ref().and_then(|i| {
        let file = i.file();
        match std::fs::read_to_string(&file)
            .map_err(|e| format!("{}: {e}", file.display()))
            .and_then(|t| sky_light::world::tag::read_source(&t).map_err(|e| format!("{}: {e}", i.source)))
        {
            Ok(w) => Some(w),
            Err(why) => {
                problem = Some(why);
                None
            }
        }
    });
    let t = WorldTag { map, doc, item, saved, problem, key };
    app.pairing.environment.world_tag = Some(t.clone());
    t
}

/// The map's world from `content/sky` alone, with no session: its item's
/// source, else `None` (`environment::world_of_map`).
pub fn of_package(map: &str) -> Option<SkyWorld> {
    let dir = crate::play::look::sky_dir_here()?;
    let item = sky_tags::item_of(&dir, map, WRLD).ok()??;
    sky_light::world::tag::read_source(&std::fs::read_to_string(item.file()).ok()?).ok()
}

/// Forgets what [`find`] read, and the world the preview drew from it.
pub fn forget(app: &mut App) {
    app.pairing.environment.world_tag = None;
    app.pairing.environment.world = None;
}

/// After a save's plan is written: the draft over the source goes and the
/// package is read again.
pub fn wrote(app: &mut App) {
    app.pairing.environment.world_draft = None;
    forget(app);
}

/// Drops the draft over the source (`EnvState::world_source_draft`): the
/// source's world is in force again, as an undoable step. The
/// unsaved-edits list's Discard and the Environment header's Revert run
/// it. Nothing to do with no draft or with the tag in the open map.
pub fn discard_draft(app: &mut App) -> Result<(), String> {
    if app.pairing.environment.world_draft.is_none() {
        return Ok(());
    }
    if crate::app::light_sets::map_of(app).is_none() {
        // The level was closed: there is nothing to put the source's on.
        app.pairing.environment.world_draft = None;
        app.pairing.environment.world = None;
        return Ok(());
    }
    let t = find(app)?;
    let (None, Some(saved)) = (t.doc, t.saved) else { return Ok(()) };
    if set(app, saved, true).is_err() {
        // A source that fails the check still drops the draft over it.
        app.pairing.environment.world_draft = None;
        app.pairing.environment.world = None;
        env::sync_world(app);
    }
    Ok(())
}

/// What a save would write, without reading the source again: the source
/// and the fields changed since it.
pub fn pending(app: &mut App) -> Result<(PathBuf, Vec<&'static str>), String> {
    let t = find(app)?;
    let Some(item) = &t.item else { return Err(none(&t)) };
    let saved = t.saved.ok_or_else(|| none(&t))?;
    let w = now(app, &t).ok_or_else(|| none(&t))?;
    let fields = changed(&saved, &w);
    if fields.is_empty() {
        return Err("Nothing changed since the last save".into());
    }
    Ok((item.file(), fields))
}

/// The world a `wrld` root holds, unchecked: the kind (planet when out of
/// range), each value whose `own_` bit is set.
pub fn world_of_root(root: &[u8]) -> SkyWorld {
    let word = |at: usize| root.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().expect("four bytes")));
    let kind = KINDS.get(word(KIND) as usize).copied().unwrap_or(WorldKind::Planet);
    let flags = word(sky_light::world::tag::FLAGS);
    let mut w = SkyWorld::of(kind);
    w.ring_shadow = flags & 1 != 0;
    for (i, &(name, at)) in VALUES.iter().enumerate() {
        if flags & (1 << (i + 1)) != 0 {
            set_value(&mut w, name, Some(f32::from_bits(word(at))));
        }
    }
    w
}

/// A value of the world by its field name (`latitude`, `day_length_hours`).
pub fn value(w: &SkyWorld, name: &str) -> Option<f32> {
    match name {
        "latitude" => w.latitude,
        "tilt" => w.tilt,
        "day" => w.day,
        "day_length_hours" => w.day_length_hours,
        "axis" => w.axis,
        "ring_width" => w.ring_width,
        _ => None,
    }
}

/// Sets a value by its field name; `false` for a name no value has.
pub fn set_value(w: &mut SkyWorld, name: &str, v: Option<f32>) -> bool {
    let slot = match name {
        "latitude" => &mut w.latitude,
        "tilt" => &mut w.tilt,
        "day" => &mut w.day,
        "day_length_hours" => &mut w.day_length_hours,
        "axis" => &mut w.axis,
        "ring_width" => &mut w.ring_width,
        _ => return false,
    };
    *slot = v;
    true
}

/// Whether the value `name` means anything on a world of `kind`
/// (`SkyWorld::check`'s rule).
pub fn fits(kind: WorldKind, name: &str) -> bool {
    match name {
        "latitude" | "day" => kind == WorldKind::Planet,
        "ring_width" | "ring_shadow" => kind == WorldKind::Ring,
        _ => true,
    }
}

/// `w` as a world of `kind`, the values that mean nothing on it dropped.
pub fn with_kind(w: &SkyWorld, kind: WorldKind) -> SkyWorld {
    let mut out = SkyWorld { kind, ..*w };
    for (name, _) in VALUES {
        if !fits(kind, name) {
            set_value(&mut out, name, None);
        }
    }
    if !fits(kind, "ring_shadow") {
        out.ring_shadow = false;
    }
    out
}

/// The world now: the tag document's, else the source's (the draft's when
/// set), else `None` with no `wrld` tag.
pub fn now(app: &App, t: &WorldTag) -> Option<SkyWorld> {
    if let Some(id) = t.doc {
        return sky_tags::root(&app.tags, id, SIZE).map(|r| world_of_root(&r));
    }
    app.pairing.environment.world_draft.filter(|_| t.saved.is_some()).or(t.saved)
}

/// The world in force for the map in Studio: [`now`], else the default
/// planet (`environment::world`).
pub fn world_now(app: &mut App) -> Option<SkyWorld> {
    let t = find(app).ok()?;
    now(app, &t)
}

/// Puts `world` in the map's `wrld` tag (the tag document's root), else in the draft over the source. `begin` starts an
/// undo step. Refused for a world that fails `SkyWorld::check`, or a map
/// with no `wrld` tag.
pub fn set(app: &mut App, world: SkyWorld, begin: bool) -> Result<(), String> {
    world.check().map_err(|e| format!("world: {e}"))?;
    let t = find(app)?;
    if !t.found() {
        return Err(none(&t));
    }
    let draft_before = app.pairing.environment.world_draft;
    match t.doc {
        Some(id) => sky_tags::write_root(app, id, WRLD, sky_light::world::tag::write_root(&world), "world", begin)?,
        None => app.pairing.environment.world_draft = (Some(world) != t.saved).then_some(world),
    }
    // An edit of the tag is the tag document's step.
    if begin && t.doc.is_none() {
        super::environment_undo::note_world(app, draft_before);
    }
    app.pairing.environment.world = None;
    // The sky turns on the new world at its next frame.
    env::sync_world(app);
    Ok(())
}

/// The fields that differ between two worlds, as the source names them.
pub fn changed(a: &SkyWorld, b: &SkyWorld) -> Vec<&'static str> {
    let mut out = Vec::new();
    if a.kind != b.kind {
        out.push("kind");
    }
    if a.ring_shadow != b.ring_shadow || VALUES.iter().any(|(n, _)| value(a, n).is_some() != value(b, n).is_some()) {
        out.push("flags");
    }
    out.extend(VALUES.iter().map(|(n, _)| *n).filter(|n| value(a, n) != value(b, n)));
    out
}

/// The source's value of `key` in `w` (`None`: the line goes).
fn yaml_value(w: &SkyWorld, key: &str) -> Option<String> {
    match key {
        "kind" => Some(w.kind_word().to_owned()),
        "flags" => {
            let bits: Vec<&str> = BITS
                .iter()
                .enumerate()
                .filter(|(i, _)| if *i == 0 { w.ring_shadow } else { value(w, VALUES[i - 1].0).is_some() })
                .map(|(_, b)| *b)
                .collect();
            (!bits.is_empty()).then(|| format!("[{}]", bits.join(", ")))
        }
        _ => value(w, key).map(sky_tags::yaml_num),
    }
}

/// `text` (a `wrld` source) with every field `now` changes from `saved`
/// rewritten, a line a field; refused when it would not read back as
/// `now`.
pub fn edit_source(text: &str, saved: &SkyWorld, now: &SkyWorld) -> Result<(String, Vec<String>), String> {
    let mut out = text.to_owned();
    let mut lines = Vec::new();
    for k in changed(saved, now) {
        let v = yaml_value(now, k);
        let (t, old) = sky_tags::set_field(&out, k, v.as_deref());
        lines.push(format!("{k}: {} -> {}", old.unwrap_or_else(|| "default".into()), v.unwrap_or_else(|| "default".into())));
        out = t;
    }
    let read = sky_light::world::tag::read_source(&out).map_err(|e| format!("the saved source would not read: {e}"))?;
    if !changed(&read, now).is_empty() {
        return Err("the saved source would not read back as the world".into());
    }
    Ok((out, lines))
}

/// The save of the world now into the map's source. Refused with no item
/// (offer [`plan_add`]) or nothing changed.
pub fn plan_save(app: &mut App) -> Result<SavePlan, String> {
    let t = find(app)?;
    let Some(item) = t.item.clone() else {
        return Err(match t.doc {
            Some(_) => format!("no content/sky item gives {} its wrld tag: {} makes one from the tag", t.map, WRLD.add),
            None => none(&t),
        });
    };
    let saved = t.saved.ok_or_else(|| none(&t))?;
    let w = now(app, &t).ok_or_else(|| none(&t))?;
    let file = item.file();
    let before = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (after, changes) = edit_source(&before, &saved, &w)?;
    if changes.is_empty() {
        return Err("Nothing changed since the last save".into());
    }
    Ok(sky_tags::plan_edit(&t.map, &item, before, after, changes))
}

/// Writes [`plan_save`]'s plan; answers where.
pub fn save(app: &mut App) -> Result<String, String> {
    let plan = plan_save(app)?;
    sky_tags::write(&plan)?;
    let shared = find(app).ok().and_then(|t| t.item.and_then(|i| i.shared(&t.map)));
    wrote(app);
    Ok(match shared {
        Some(others) => format!("Saved to {} (shared with {others})", plan.file.display()),
        None => format!("Saved to {}", plan.file.display()),
    })
}

fn source_text(map: &str, w: &SkyWorld) -> String {
    let mut text = format!(
        "# {map}'s world: the `wrld` tag (docs/engine/native-render/lighting/day-night.md),\n# added in ick. A value counts only with its `own_` bit in flags.\nfields:\n"
    );
    for k in ["kind", "flags"].into_iter().chain(VALUES.iter().map(|(n, _)| *n)) {
        if let Some(v) = yaml_value(w, k) {
            text.push_str(&format!("  {k}: {v}\n"));
        }
    }
    text
}

/// The plan that gives the map its own `wrld` tag: the world the open map
/// holds (else the planet whose noon sun is the sky tag's) and an item
/// naming the map alone. Refused when an item already gives it one.
pub fn plan_add(app: &mut App) -> Result<SavePlan, String> {
    let t = find(app)?;
    if let Some(i) = &t.item {
        return Err(format!("{} already takes its wrld tag from {}", t.map, i.source));
    }
    let dir = sky_tags::sky_dir(app).ok_or("no content/sky package: the game named none and ick runs outside a checkout")?;
    let w = now(app, &t).unwrap_or_else(|| SkyWorld::of(WorldKind::Planet));
    let changes = vec![format!("a {} for {}", WRLD.noun, t.map)];
    sky_tags::plan_add(&dir, &t.map, WRLD, source_text(&t.map, &w), changes)
}

/// Writes [`plan_add`]'s plan; answers where.
pub fn add(app: &mut App) -> Result<String, String> {
    let plan = plan_add(app)?;
    sky_tags::write(&plan)?;
    forget(app);
    Ok(format!("Added {}: {} takes it from its next build", plan.file.display(), plan.map))
}

/// The plan that takes the map's `wrld` tag away (`sky_tags::plan_remove`).
/// Refused when no item gives the map one.
pub fn plan_remove(app: &mut App) -> Result<SavePlan, String> {
    let t = find(app)?;
    let item = t.item.ok_or_else(|| format!("no content/sky item gives {} a wrld tag: there is nothing to remove", t.map))?;
    sky_tags::plan_remove(&t.map, &item, WRLD)
}

/// Writes [`plan_remove`]'s plan: from its next build the map is a planet
/// whose noon sun is the sky tag's.
pub fn remove(app: &mut App) -> Result<String, String> {
    let plan = plan_remove(app)?;
    sky_tags::write(&plan)?;
    forget(app);
    app.pairing.environment.world_draft = None;
    Ok(format!("Removed: {} is a planet whose noon sun is the sky's from its next build", plan.map))
}

/// The world for `env.get`: the map, the tag, the source, the world now
/// and the fields changed since the source.
pub fn json(app: &mut App) -> Value {
    let Ok(t) = find(app) else { return Value::Null };
    let w = now(app, &t);
    let tag = t.doc.and_then(|id| app.tags.tag(id)).map(|e| format!("wrld:{}", e.name));
    let changed: Vec<&str> = match (t.saved, w) {
        (Some(s), Some(n)) => changed(&s, &n),
        _ => Vec::new(),
    };
    json!({
        "map": t.map,
        "tag": tag,
        "source": t.item.as_ref().map(|i| i.file()),
        "shared_with": t.item.as_ref().and_then(|i| i.shared(&t.map)),
        "world": w.map(|w| serde_json::to_value(w).unwrap_or(Value::Null)),
        "changed": changed,
        "problem": t.problem,
        "can_add": t.item.is_none(),
    })
}

/// `env.set`'s `world`: `kind` first (dropping the values that mean
/// nothing on it), then each value (`null` clears its `own_` bit) and
/// `ring_shadow`, over `w`.
pub fn apply_json(w: &SkyWorld, v: &Value) -> Result<SkyWorld, String> {
    let Some(obj) = v.as_object() else { return Err("world is {kind?, latitude?, tilt?, day?, day_length_hours?, axis?, ring_width?, ring_shadow?}".into()) };
    let mut out = *w;
    if let Some(k) = obj.get("kind") {
        let kind = match k.as_str() {
            Some("planet") => WorldKind::Planet,
            Some("ring") => WorldKind::Ring,
            Some("fixed") => WorldKind::Fixed,
            _ => return Err(format!("world.kind is planet, ring or fixed, not {k}")),
        };
        out = with_kind(&out, kind);
    }
    for (key, x) in obj {
        match key.as_str() {
            "kind" => {}
            "ring_shadow" => out.ring_shadow = x.as_bool().ok_or("world.ring_shadow is true or false")?,
            name => {
                let n = match x {
                    Value::Null => None,
                    x => Some(x.as_f64().ok_or_else(|| format!("world.{name} is a number or null"))? as f32),
                };
                if !set_value(&mut out, name, n) {
                    return Err(format!("no world field {name:?}"));
                }
            }
        }
    }
    out.check().map_err(|e| format!("world: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELTA: &str = "# Delta Halo\nfields:\n  kind: ring\n  flags: [own_day_length] # a spin\n  day_length_hours: 1.25\n";

    #[test]
    fn a_save_rewrites_the_kind_flags_and_values_and_reads_back() {
        let saved = sky_light::world::tag::read_source(DELTA).unwrap();
        let mut now = saved;
        now.day_length_hours = Some(2.0);
        now.tilt = Some(-10.0);
        now.ring_shadow = true;
        let (text, lines) = edit_source(DELTA, &saved, &now).unwrap();
        assert_eq!(
            text,
            "# Delta Halo\nfields:\n  kind: ring\n  flags: [ring_shadow, own_tilt, own_day_length] # a spin\n  day_length_hours: 2.0\n  tilt: -10.0\n"
        );
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(sky_light::world::tag::read_source(&text).unwrap(), now);

        let planet = with_kind(&now, WorldKind::Planet);
        assert_eq!((planet.ring_shadow, planet.tilt, planet.day_length_hours), (false, Some(-10.0), Some(2.0)));
        let (text, _) = edit_source(DELTA, &saved, &SkyWorld { tilt: Some(10.0), latitude: Some(40.0), ..planet }).unwrap();
        assert!(text.contains("kind: planet") && text.contains("latitude: 40.0"), "{text}");
    }

    #[test]
    fn a_root_reads_back_and_env_set_takes_a_world() {
        let w = SkyWorld { day_length_hours: Some(1.25), axis: Some(30.0), ..SkyWorld::of(WorldKind::Ring) };
        assert_eq!(world_of_root(&sky_light::world::tag::write_root(&w)), w);
        let p = apply_json(&w, &json!({"kind": "planet", "latitude": 52.0, "axis": null})).unwrap();
        assert_eq!((p.kind, p.latitude, p.axis, p.day_length_hours), (WorldKind::Planet, Some(52.0), None, Some(1.25)));
        assert!(apply_json(&w, &json!({"latitude": 10.0})).is_err(), "a latitude means nothing on a ring");
        assert!(apply_json(&w, &json!({"kind": "disc"})).is_err());
        let text = source_text("zanzibar", &p);
        assert_eq!(sky_light::world::tag::read_source(&text).unwrap(), p, "{text}");
    }
}
