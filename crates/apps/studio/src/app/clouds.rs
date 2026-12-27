//! The map's cloud layer as Studio edits it: its `clds` tag
//! (docs/apps/studio/light-lens.md, "Clouds and the world as tags";
//! docs/engine/native-render/post/clouds.md, "The cloud tag").
//!
//! The layer is tag data. [`find`] reads where it lives: the open map's
//! `clds` tag in the tag document, and the `content/sky` item whose source
//! (`tags/<name>.clds.yaml`) gives the map that tag ([`CloudTag`]). An edit
//! ([`set_field`], [`set_cover`]) writes the tag's root in the tag
//! document, which is an ordinary tag edit: undone with any other, and on
//! a paired game an `edit.batch` the game puts in force at its next frame
//! (`game_core::sky_tag_store::written`). A drag merges into one undo
//! step. With no tag in the open map (a map not built with its item yet)
//! the edit is kept in the environment's draft (`EnvState::draft.clouds`)
//! over the source's layer. [`save`] writes the fields that differ from
//! the source into the source's `fields` lines, in place; [`add`] gives a
//! map with no `clds` tag its own item and source from the defaults.
//!
//! The game's `clouds.<field>` `render.param` overrides (`clouds.set`) are
//! a private tuning layer over the tag and are not written here.
use std::path::PathBuf;
use std::time::Duration;

use map::TagId;
use serde_json::{Value, json};
use sky_clouds::SkyClouds;
use sky_clouds::tag::{FLAG_NAMES, FLAGS, LAYOUT, OFFSET, PAINTED_BLOCK, SIZE};
use timeline::host_clock::Instant;

use crate::app::{App, clouds_style};
use crate::app::environment as env;
use crate::app::sky_tags::{self, CLDS, Item};
use crate::play::look::SavePlan;

mod weather;

pub use weather::{Weather, weather};

/// The layer in force is one for the process ([`publish`]), so the tests that
/// edit the clouds take turns.
#[cfg(test)]
pub(crate) static CLOUD_STATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The clouds with depth of a level.
pub type Layer = SkyClouds;

/// The cloud field that is the cover: the share of the sky that is cloud,
/// 0 clear to 1 overcast.
pub const COVERAGE: &str = sky_light::environment::COVERAGE;

/// Why a level cannot have them: the page's build has a reason.
pub const OFF: Option<&str> = None;

/// The `clds` group's tag word.
pub const GROUP: map::FourCC = map::FourCC(sky_clouds::tag::GROUP);

/// The game's parameter of a cloud field.
pub fn param_of(field: &str) -> String {
    format!("clouds.{field}")
}

/// Where the map's cloud layer lives, as [`find`] last read it.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudTag {
    /// The map, by its bare name.
    pub map: String,
    /// The open map's `clds` tag, when the tag document is this map's and
    /// holds one: edits write it.
    pub doc: Option<TagId>,
    /// The `content/sky` item that gives the map its tag; `None` when no
    /// item takes the map.
    pub item: Option<Item>,
    /// The item's source's layer, as saved.
    pub saved: Option<SkyClouds>,
    /// The open map's tag as the map was built (the tag document's source
    /// bytes, no edit applied): the layer the map's lighting was baked
    /// under.
    pub built: Option<SkyClouds>,
    /// Why the package or the source could not be read.
    pub problem: Option<String>,
    key: (String, u64, Option<PathBuf>),
    /// When the item's source was last written, as read: a change on disk
    /// (a yaml edited by hand) is read again by the next [`find`].
    stamp: Option<std::time::SystemTime>,
}

/// When `item`'s source file was last written.
fn stamp_of(item: Option<&Item>) -> Option<std::time::SystemTime> {
    std::fs::metadata(item?.file()).and_then(|m| m.modified()).ok()
}

impl CloudTag {
    /// Whether the map has a cloud layer to edit.
    pub fn found(&self) -> bool {
        self.doc.is_some() || self.saved.is_some()
    }
}

/// Why there is nothing to edit: the map has no `clds` tag.
fn none(t: &CloudTag) -> String {
    match &t.problem {
        Some(p) => format!("{}'s cloud layer cannot be read: {p}", t.map),
        None => format!("{} has no clds tag, so it draws no clouds: {} gives it one", t.map, CLDS.add),
    }
}

/// The map's cloud tag (the paired game's map, else the level Here), read
/// again when the map, the open map or the package changes.
pub fn find(app: &mut App) -> Result<CloudTag, String> {
    let map = env::ensure(app)?;
    app.sync_tags();
    let dir = sky_tags::sky_dir(app);
    let key = (map.clone(), app.session.world_rev(), dir.clone());
    if let Some(t) = &app.pairing.environment.clouds_tag
        && t.key == key
        && t.stamp == stamp_of(t.item.as_ref())
    {
        return Ok(t.clone());
    }
    let mut doc = sky_tags::doc_tag(app, &map, CLDS);
    let mut problem = None;
    // A tag built before the root's last field (`offset`) is not read: the
    // map is built again.
    if let Some(id) = doc
        && app.tags.tag(id).is_some_and(|e| (e.size as usize) < SIZE)
    {
        problem = Some(format!("{map}'s clds tag predates the root's last field (offset): build the map again"));
        doc = None;
    }
    let built = doc.and_then(|id| {
        let e = app.tags.tag(id)?;
        app.tags.read_source(id, e.address, SIZE as u32).map(layer_of)
    });
    let item = match &dir {
        Some(d) => sky_tags::item_of(d, &map, CLDS).unwrap_or_else(|why| {
            problem = Some(why);
            None
        }),
        None => None,
    };
    let saved = item.as_ref().and_then(|i| {
        let file = i.file();
        match std::fs::read_to_string(&file)
            .map_err(|e| format!("{}: {e}", file.display()))
            .and_then(|t| sky_clouds::tag::read_source(&t).map_err(|e| format!("{}: {e}", i.source)))
        {
            Ok((layer, _)) => Some(layer),
            Err(why) => {
                problem = Some(why);
                None
            }
        }
    });
    let stamp = stamp_of(item.as_ref());
    let t = CloudTag { map, doc, item, saved, built, problem, key, stamp };
    app.pairing.environment.clouds_tag = Some(t.clone());
    Ok(t)
}

/// Opens the clouds' pane in the World with them picked: a double-click on the
/// clouds in the viewport, and the Clouds tab of their tag.
pub fn open_editor(app: &mut App) -> Result<(), String> {
    app.open_world()?;
    app.sky_pick_volume()
}

/// Forgets what [`find`] read, so the next call reads the package again.
pub fn forget(app: &mut App) {
    app.pairing.environment.clouds_tag = None;
}

/// After a save's plan is written: the source is the layer now, so the
/// draft over it goes and the package is read again.
pub fn wrote(app: &mut App) {
    forget(app);
    app.pairing.environment.draft.clouds.clear();
}

/// Drops the draft over the source (`EnvState::cloud_draft`): the
/// source's layer is in force again, the `clouds.*` overrides the draft
/// sent are reset, and the step undoes like any cloud edit. The
/// unsaved-edits list's Discard and the Environment header's Revert run
/// it. Nothing to do with no draft, or with the tag in the open map (its
/// edits are the tag document's).
pub fn discard_draft(app: &mut App) -> Result<(), String> {
    let t = find(app)?;
    let (None, Some(saved)) = (t.doc, t.saved) else { return Ok(()) };
    if app.pairing.environment.draft.clouds.is_empty() {
        return Ok(());
    }
    let before = now(app, &t).unwrap_or(saved);
    app.pairing.environment.cloud_undo.push(before);
    super::environment_undo::note_clouds(app);
    put(app, &t, saved, How::Step("revert clouds", true)).map(|_| ())
}

/// The layer a `clds` root holds, unchecked (a root mid-edit may be out of
/// range; `sky_clouds::tag::read_root` checks).
pub fn layer_of(root: &[u8]) -> SkyClouds {
    let mut c = SkyClouds::default();
    let word = |at: usize| root.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")));
    for &(name, at) in LAYOUT {
        if let Some(bits) = word(at) {
            c.set_field(name, f32::from_bits(bits));
        }
    }
    sky_clouds::tag::set_flags(&mut c, word(FLAGS).unwrap_or(0));
    c
}

/// The layer now: the tag document's when the open map holds the tag,
/// else the source's with the draft's fields over it.
pub fn now(app: &App, t: &CloudTag) -> Option<SkyClouds> {
    if let Some(id) = t.doc {
        return sky_tags::root_upto(&app.tags, id, SIZE).filter(|r| r.len() == SIZE).map(|r| layer_of(&r));
    }
    let mut c = t.saved?;
    for (k, v) in &app.pairing.environment.draft.clouds {
        c.set_field(k, *v);
    }
    Some(c)
}

/// The fields whose values differ between two layers, in
/// `sky_clouds::FIELDS` order.
pub fn changed(a: &SkyClouds, b: &SkyClouds) -> Vec<&'static str> {
    sky_clouds::FIELDS.iter().map(|f| f.0).filter(|f| a.field(f) != b.field(f)).collect()
}

/// Where an edit went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    /// The tag document's `clds` tag (on a paired game at its next tick).
    Tag,
    /// The draft over the source: the open map holds no `clds` tag yet.
    Draft,
}

/// Sets cloud field `field` (a `sky_clouds::FIELDS` name) to `value`, or
/// back to the source's value with `None`. `begin` starts an undo step: a
/// drag passes it on its first frame only, so the drag undoes whole.
/// Refused for a field no layer has, a value the layer cannot run on
/// (`SkyClouds::check`), or a map with no `clds` tag.
pub fn set_field(app: &mut App, field: &str, value: Option<f32>, begin: bool) -> Result<Wrote, String> {
    set_fields(app, &[(field, value)], &format!("clouds {field}"), begin)
}

/// [`set_field`] of several fields at once, as one edit (`label` names
/// its undo step): a style, or a handle that moves two fields.
pub fn set_fields(app: &mut App, fields: &[(&str, Option<f32>)], label: &str, begin: bool) -> Result<Wrote, String> {
    for (field, value) in fields {
        if let Some(v) = value {
            if !v.is_finite() {
                return Err(format!("clouds.{field} is a number"));
            }
            if *field == COVERAGE && !(0.0..=1.0).contains(v) {
                return Err("clouds.coverage is 0 (clear) to 1 (overcast)".into());
            }
        }
    }
    let t = find(app)?;
    let before = now(app, &t).ok_or_else(|| none(&t))?;
    let mut after = before;
    for (field, value) in fields {
        let target = match value {
            Some(v) => *v,
            None => t.saved.or(t.built).unwrap_or_default().field(field).ok_or_else(|| format!("no cloud field {field:?}"))?,
        };
        if !after.set_field(field, target) {
            return Err(format!("no cloud field {field:?} (sky_clouds::FIELDS names them)"));
        }
    }
    let named: Vec<&str> = fields.iter().map(|f| f.0).collect();
    after.check().map_err(|e| format!("clouds {}: {e}", named.join(", ")))?;
    if begin {
        app.pairing.environment.cloud_undo.push(before);
        super::environment_undo::note_clouds(app);
    }
    put(app, &t, after, How::Step(label, begin))
}

/// Puts a whole layer in force as one edit (a style, `clouds.style`),
/// checked first.
pub fn set_layer(app: &mut App, layer: SkyClouds, label: &str) -> Result<Wrote, String> {
    layer.check().map_err(|e| format!("{label}: {e}"))?;
    let t = find(app)?;
    let before = now(app, &t).ok_or_else(|| none(&t))?;
    app.pairing.environment.cloud_undo.push(before);
    super::environment_undo::note_clouds(app);
    put(app, &t, layer, How::Step(label, true))
}

/// The map's clouds with the shape of style `name`; `None` where the map has
/// none, or has had them taken away.
pub(super) fn in_style(app: &mut App, name: &str) -> Option<Layer> {
    if app.pairing.environment.cloud_removed {
        return None;
    }
    let t = find(app).ok().filter(CloudTag::found)?;
    let now = now(app, &t)?;
    Some(clouds_style::styled(&now, clouds_style::style(name)?))
}

/// Puts a whole layer in force with no step of its own: the caller has it in
/// one with what else it changes (`app::environment_undo`). Answers the layer
/// before, `None` when that was the same.
pub(super) fn put_unlisted(app: &mut App, layer: Layer) -> Result<Option<Layer>, String> {
    layer.check().map_err(|e| format!("the clouds: {e}"))?;
    let t = find(app)?;
    let before = now(app, &t).ok_or_else(|| none(&t))?;
    if before == layer {
        return Ok(None);
    }
    put(app, &t, layer, How::Unlisted)?;
    Ok(Some(before))
}

/// Shows the map's clouds in style `name` for a moment, or its own again.
pub(super) fn try_on(app: &mut App, name: Option<&str>) {
    match name.map(|name| in_style(app, name)) {
        Some(Some(layer)) => show_now(app, layer),
        Some(None) => {}
        None => show_over(app),
    }
}

/// The `clds` light fields the cover's weather moves.
pub const WEATHER_FIELDS: [&str; 7] =
    ["sun_strength", "sun_tint.r", "sun_tint.g", "sun_tint.b", "ambient.r", "ambient.g", "ambient.b"];

/// The cloud cover, 0 clear to 1 overcast: `coverage` and, with it, the
/// layer's light fields by the cover's [`weather`] ([`WEATHER_FIELDS`]),
/// as one edit. The weather is taken from an anchor so a drag back to
/// where it started gives the same light: the source's layer, else the
/// layer when the drag began. `None` puts the source's coverage and light
/// back.
pub fn set_cover(app: &mut App, cover: Option<f32>, begin: bool) -> Result<Wrote, String> {
    let Some(c) = cover else {
        let mut fields: Vec<(&str, Option<f32>)> = vec![(COVERAGE, None)];
        fields.extend(WEATHER_FIELDS.iter().map(|f| (*f, None)));
        return set_fields(app, &fields, "cloud cover", begin);
    };
    let t = find(app)?;
    let now_layer = now(app, &t).ok_or_else(|| none(&t))?;
    let anchor = match t.saved {
        Some(s) => s,
        None if begin => now_layer,
        None => app.pairing.environment.cloud_undo.last().copied().unwrap_or(now_layer),
    };
    let w = Weather::change(anchor.coverage, c);
    let lit = |x: f32, k: f32| Some(x * k);
    let fields: [(&str, Option<f32>); 8] = [
        (COVERAGE, Some(c)),
        ("sun_strength", lit(anchor.sun_strength, w.sun)),
        ("sun_tint.r", lit(anchor.sun_tint[0], w.tint[0])),
        ("sun_tint.g", lit(anchor.sun_tint[1], w.tint[1])),
        ("sun_tint.b", lit(anchor.sun_tint[2], w.tint[2])),
        ("ambient.r", lit(anchor.ambient[0], w.ambient[0])),
        ("ambient.g", lit(anchor.ambient[1], w.ambient[1])),
        ("ambient.b", lit(anchor.ambient[2], w.ambient[2])),
    ];
    set_fields(app, &fields, "cloud cover", begin)
}

/// The cover now and the cover the map's lighting was baked under (the
/// open map's tag as built, else the source's); `None` with no cloud
/// layer or nothing to compare with.
pub fn cover_over_built(app: &mut App) -> Option<(f32, f32)> {
    let t = find(app).ok()?;
    let c = now(app, &t)?;
    let base = t.built.or(t.saved)?;
    Some((c.coverage, base.coverage))
}

/// How an edit is kept for Undo.
enum How<'a> {
    /// As the tag document's step of this name, and whether it begins one.
    Step(&'a str, bool),
    /// By another history.
    Unlisted,
}

/// Puts `layer` in the tag (or the draft), keeping the draft as the
/// fields that differ from the source.
fn put(app: &mut App, t: &CloudTag, layer: SkyClouds, how: How<'_>) -> Result<Wrote, String> {
    let before = now(app, t);
    let wrote = match t.doc {
        Some(id) => {
            // Every field but the painted block's count and address.
            let root = sky_clouds::tag::write_root(&layer);
            let spans = [(0, root[..PAINTED_BLOCK].to_vec()), (OFFSET, root[OFFSET..SIZE].to_vec())];
            match how {
                How::Step(label, begin) => sky_tags::write_root_at(app, id, CLDS, &spans, label, begin)?,
                How::Unlisted => sky_tags::write_root_unlisted(app, id, &spans, "clouds")?,
            }
            Wrote::Tag
        }
        None => Wrote::Draft,
    };
    let saved = t.saved.unwrap_or_default();
    app.pairing.environment.draft.clouds =
        changed(&saved, &layer).into_iter().filter_map(|f| Some((f.to_owned(), layer.field(f)?))).collect();
    let moved = before.map_or_else(|| sky_clouds::FIELDS.iter().map(|f| f.0).collect(), |b| changed(&b, &layer));
    mirror(app, &moved, &layer, &saved, wrote);
    publish(Some(layer));
    Ok(wrote)
}

/// Puts `layer` in the process-global cloud state the renderer reads
/// (`sky_clouds::set`; the game's frame graph, the pictures of the clouds' pane
/// and the World viewport's clouds all take it from `sky_clouds::get`), so
/// an edit shows the same frame with no engine process
/// (docs/apps/studio/clouds-editor.md, "In the viewport"). Every edit
/// ([`put`]) does it.
pub fn publish(layer: Option<SkyClouds>) {
    sky_clouds::set(layer);
    crate::perf::keep_drawing("clouds edit");
}

/// How long a layer that is shown for a moment stays after it was last asked
/// for: a few frames, so a pane that closes leaves none behind.
const LOOK_STAYS: Duration = Duration::from_millis(250);

/// Shows `layer` in place of the map's in every picture: a ready-made sky
/// under the pointer, or the clouds as they were saved. Asked for each frame,
/// and gone soon after the last. It changes nothing that is kept.
pub fn show_now(app: &mut App, layer: SkyClouds) {
    app.pairing.environment.cloud_look = Some((layer, Instant::now()));
    crate::perf::keep_drawing("clouds shown for a moment");
}

/// The map's clouds are shown again at once.
pub fn show_over(app: &mut App) {
    app.pairing.environment.cloud_look = None;
    sync(app);
}

/// The layer [`show_now`] was given, while it is shown.
fn look(app: &App) -> Option<SkyClouds> {
    let (layer, at) = app.pairing.environment.cloud_look?;
    (Instant::now().duration_since(at) <= LOOK_STAYS).then_some(layer)
}

/// Hides the clouds or shows them again, until ick closes or another map
/// opens. The level keeps them.
pub fn set_hidden(app: &mut App, hidden: bool) {
    app.pairing.environment.cloud_hidden = hidden;
    sync(app);
}

pub fn hidden(app: &App) -> bool {
    app.pairing.environment.cloud_hidden
}

/// The layer the viewport must draw, the one the Clouds panels describe:
/// the open map's tag (or its source with the draft over it), and none
/// when the map has none, when no level is open, after a Remove, or while they
/// are hidden. A layer shown for a moment ([`show_now`]) comes first.
/// The only source of what the picture draws ([`sync`] puts it in force).
pub fn drawn(app: &mut App) -> Option<SkyClouds> {
    if app.pairing.environment.cloud_removed {
        return None;
    }
    if let Some(layer) = look(app) {
        return Some(layer);
    }
    if hidden(app) {
        return None;
    }
    find(app).ok().filter(CloudTag::found).and_then(|t| now(app, &t))
}

/// Whether Studio's own game has [`drawn`]'s layer from its map: the open
/// map holds the `clds` tag, so the play copy does. A disc map holds none,
/// and the play copy is served as it is, without the `content/sky` items
/// (`workspace::serve::mark_preview_map`), so its layer is sent
/// (`play::env_sync`).
pub fn in_the_map(app: &mut App) -> bool {
    find(app).is_ok_and(|t| t.doc.is_some())
}

/// Makes the state the renderer reads exactly [`drawn`]: the open map's
/// layer, or no clouds. Called every frame the viewport draws, so a layer
/// a map load, an earlier map or another route left in the process-global
/// state never outlives what the panels say. Writes only when it differs.
pub fn sync(app: &mut App) {
    // What is shown for a moment is shown whole, with nothing set over it.
    let alone = look(app).is_some();
    if !alone {
        app.pairing.environment.cloud_look = None;
    }
    sky_clouds::set_alone(alone);
    let layer = drawn(app);
    if sky_clouds::loaded() != layer {
        publish(layer);
    }
}

/// Puts the fields an edit `moved` in force on a paired game
/// (docs/apps/studio/light-lens.md, "Clouds and the world as tags", "On
/// the game"). A tag edit reaches the game by `edit.batch` only when the
/// open map holds the tag; with none (the game's map has its `clds` tag
/// from a `content/sky` item Studio's open map was not built with) the
/// edit is kept in the draft and nothing else would carry it. So:
///
/// - **Draft**: each moved field goes to the game as its
///   `clouds.<field>` `render.param`, over the game's own tag, and is
///   noted in `EnvState::cloud_live`; a field back at the source's value
///   is reset instead.
/// - **Tag**: a `clouds.<field>` override on the game would hide the tag
///   edit, so each moved field's override (one Studio sent, or one
///   `clouds.set` set) is reset.
///
/// The overrides Studio sent are reset when the environment moves to
/// another map (`environment::ensure`), as the game keeps them across
/// map loads. They are the renderer's own state in this process, so a
/// game is not needed.
fn mirror(app: &mut App, moved: &[&'static str], layer: &SkyClouds, saved: &SkyClouds, wrote: Wrote) {
    for field in moved {
        let name = param_of(field);
        let value = match wrote {
            Wrote::Draft => layer.field(field).filter(|v| saved.field(field) != Some(*v)),
            Wrote::Tag => None,
        };
        let ours = app.pairing.environment.cloud_live.contains(&name);
        let set_on_game = app.pairing.engine.param(&name).is_some_and(|row| row["set"].as_bool() == Some(true));
        match value {
            Some(v) => {
                app.pairing.engine.set_param(&name, Some(f64::from(v)));
                if !ours {
                    app.pairing.environment.cloud_live.push(name);
                }
            }
            None if ours || set_on_game => {
                app.pairing.engine.set_param(&name, None);
                app.pairing.environment.cloud_live.retain(|n| *n != name);
            }
            None => {}
        }
    }
}

/// Resets the `clouds.*` overrides Studio sent for the draft
/// ([`mirror`]): the environment moved to another map.
pub fn reset_live(app: &mut App) {
    for name in std::mem::take(&mut app.pairing.environment.cloud_live) {
        app.pairing.engine.set_param(&name, None);
    }
}

/// Takes back the last cloud edit (a whole drag), in the tag too.
/// `false` when there is nothing to undo.
pub fn undo(app: &mut App) -> bool {
    let Some(before) = app.pairing.environment.cloud_undo.pop() else { return false };
    let Ok(t) = find(app) else { return false };
    put(app, &t, before, How::Step("undo clouds", true)).is_ok()
}

/// The cloud cover now and whether it differs from the source's (the
/// open map's tag as built, with no source); `None`
/// when the map has no cloud layer.
pub fn cover(app: &mut App) -> Option<(f32, bool)> {
    let t = find(app).ok()?;
    let c = now(app, &t)?;
    let saved = t.saved.or(t.built).map(|s| s.coverage);
    Some((c.coverage, saved.is_some_and(|s| s != c.coverage)))
}

/// Whether the map has a cloud layer (a `clds` tag in the open map or a
/// source that gives it one).
pub fn has_layer(app: &mut App) -> bool {
    find(app).is_ok_and(|t| t.found())
}

/// The source's key of a field: a vector's (`wind` for `wind.x`), `flags`
/// for a flag.
fn yaml_key(field: &str) -> &str {
    if FLAG_NAMES.contains(&field) { "flags" } else { field.split('.').next().unwrap_or(field) }
}

/// The source's value of `key` in `layer`: a number, a vector, or `flags`
/// as `[full_res]` (`None`: the line goes, every flag clear).
fn yaml_value(layer: &SkyClouds, key: &str) -> Option<String> {
    if key == "flags" {
        let on: Vec<&str> = FLAG_NAMES.into_iter().filter(|name| layer.field(name) == Some(1.0)).collect();
        return (!on.is_empty()).then(|| format!("[{}]", on.join(", ")));
    }
    let parts: Vec<String> = LAYOUT
        .iter()
        .filter(|(n, _)| *n == key || n.strip_prefix(key).is_some_and(|r| r.starts_with('.')))
        .filter_map(|(n, _)| layer.field(n).map(sky_tags::yaml_num))
        .collect();
    match parts.len() {
        0 => None,
        1 => parts.into_iter().next(),
        _ => Some(format!("[{}]", parts.join(", "))),
    }
}

/// `text` (a `clds` source) with every field `now` changes from `saved`
/// rewritten, and a line a field. Refused when the result would not read
/// back as `now`.
pub fn edit_source(text: &str, saved: &SkyClouds, now: &SkyClouds) -> Result<(String, Vec<String>), String> {
    let mut keys: Vec<&str> = Vec::new();
    for f in changed(saved, now) {
        let k = yaml_key(f);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let mut out = text.to_owned();
    let mut lines = Vec::new();
    for k in keys {
        let value = yaml_value(now, k);
        let (t, old) = sky_tags::set_field(&out, k, value.as_deref());
        lines.push(format!(
            "{k}: {} -> {}",
            old.unwrap_or_else(|| "default".into()),
            value.unwrap_or_else(|| "clear".into())
        ));
        out = t;
    }
    let (read, _) = sky_clouds::tag::read_source(&out).map_err(|e| format!("the saved source would not read: {e}"))?;
    let off: Vec<&str> = sky_clouds::FIELDS
        .iter()
        .map(|f| f.0)
        .filter(|f| match (read.field(f), now.field(f)) {
            (Some(a), Some(b)) => (a - b).abs() > 1e-6 * b.abs().max(1.0),
            _ => true,
        })
        .collect();
    if !off.is_empty() {
        return Err(format!("the saved source would not read back as the layer ({})", off.join(", ")));
    }
    Ok((out, lines))
}

/// The save of the layer now into the map's source: the fields that differ
/// from the source's, each line rewritten in place. Refused with no item
/// for the map (offer [`plan_add`]), a source that does not read, or
/// nothing changed.
pub fn plan_save(app: &mut App) -> Result<SavePlan, String> {
    let t = find(app)?;
    let Some(item) = t.item.clone() else {
        return Err(match t.doc {
            Some(_) => format!("no content/sky item gives {} its clds tag: {} makes one from the tag", t.map, CLDS.add),
            None => none(&t),
        });
    };
    let saved = t.saved.ok_or_else(|| none(&t))?;
    let layer = now(app, &t).ok_or_else(|| none(&t))?;
    let file = item.file();
    let before = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (after, changes) = edit_source(&before, &saved, &layer)?;
    if changes.is_empty() {
        return Err("Nothing changed since the last save".into());
    }
    Ok(sky_tags::plan_edit(&t.map, &item, before, after, changes))
}

/// What a save would write, without reading the source again: the
/// source and the fields changed since it. Refused as [`plan_save`] is,
/// and with nothing changed.
pub fn pending(app: &mut App) -> Result<(PathBuf, Vec<&'static str>), String> {
    let t = find(app)?;
    let Some(item) = &t.item else { return Err(none(&t)) };
    let saved = t.saved.ok_or_else(|| none(&t))?;
    let layer = now(app, &t).ok_or_else(|| none(&t))?;
    let fields = changed(&saved, &layer);
    if fields.is_empty() {
        return Err("Nothing changed since the last save".into());
    }
    Ok((item.file(), fields))
}

/// Writes [`plan_save`]'s plan; answers where, and the maps that share it.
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

/// A new source's text: every field of `layer` off its default, coverage
/// always.
fn source_text(map: &str, layer: &SkyClouds) -> String {
    let mut text = format!(
        "# {map}'s cloud layer: the `clds` tag (docs/engine/native-render/post/clouds.md,\n# \"The cloud tag\"), added in ick. Every field by its definition name, a\n# field left out at its default.\nfields:\n"
    );
    let mut keys: Vec<&str> = vec![yaml_key(COVERAGE)];
    for f in changed(&SkyClouds::default(), layer) {
        let k = yaml_key(f);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    for k in keys {
        if let Some(v) = yaml_value(layer, k) {
            text.push_str(&format!("  {k}: {v}\n"));
        }
    }
    text
}

/// The plan that gives the map its own `clds` tag: a source of the layer
/// the open map holds (the defaults when it holds none) and an item naming
/// the map alone, last in `content/sky`'s manifest. Refused when an item
/// already gives the map one, or with no package.
pub fn plan_add(app: &mut App) -> Result<SavePlan, String> {
    let t = find(app)?;
    if let Some(i) = &t.item {
        return Err(format!("{} already takes its clds tag from {}", t.map, i.source));
    }
    let dir = sky_tags::sky_dir(app).ok_or("no content/sky package: the game named none and ick runs outside a checkout")?;
    let layer = now(app, &t).unwrap_or_default();
    let changes = vec![format!("a {} for {}", CLDS.noun, t.map)];
    sky_tags::plan_add(&dir, &t.map, CLDS, source_text(&t.map, &layer), changes)
}

/// Writes [`plan_add`]'s plan; answers where. The map draws the layer from
/// its next build; on a paired game the cover a Remove hid comes back now.
pub fn add(app: &mut App) -> Result<String, String> {
    let plan = plan_add(app)?;
    sky_tags::write(&plan)?;
    forget(app);
    unhide(app);
    Ok(format!("Added {}: {} draws it from its next build", plan.file.display(), plan.map))
}

/// The plan that takes the map's `clds` tag away (`sky_tags::plan_remove`):
/// the item that gives it names the map no more. Refused when no item
/// gives the map one.
pub fn plan_remove(app: &mut App) -> Result<SavePlan, String> {
    let t = find(app)?;
    let item = t.item.ok_or_else(|| format!("no content/sky item gives {} a clds tag: there is nothing to remove", t.map))?;
    sky_tags::plan_remove(&t.map, &item, CLDS)
}

/// Writes [`plan_remove`]'s plan. The viewport draws no clouds from now:
/// the layer is taken out of the renderer's state at once, every
/// `clouds.*` render override over it goes (they would be the layer's
/// edit once Add brings it back), the draft goes, and the open map's tag,
/// which stays in the map until its next build, is not drawn
/// (`EnvState::cloud_removed`). The built map follows from its next build.
pub fn remove(app: &mut App) -> Result<String, String> {
    let plan = plan_remove(app)?;
    sky_tags::write(&plan)?;
    forget(app);
    app.pairing.environment.draft.clouds.clear();
    app.pairing.environment.cloud_removed = true;
    clear_overrides(app);
    reset_live(app);
    publish(None);
    Ok(format!("Removed: {} draws no clouds now, and none in the built map from its next build", plan.map))
}

/// Takes back a [`remove`]: the layer draws again.
fn unhide(app: &mut App) {
    app.pairing.environment.cloud_removed = false;
}

/// The `clouds.*` render overrides over the layer: those set on the
/// renderer's parameters (`clouds.set`, Studio's draft) and the cloud
/// fields the process-global state holds (`sky_clouds::overrides`, which a
/// saved environment file sets at a map load); they stay over the tag's
/// values until reset. Each by its `clouds.<field>` name, once.
pub fn overrides(app: &App) -> Vec<String> {
    let mut names: Vec<String> = crate::play::look::dials(&app.pairing.engine)
        .into_iter()
        .filter(|d| d.group == crate::play::look::Group::Clouds && d.set)
        .map(|d| d.name)
        .collect();
    for (field, _) in sky_clouds::overrides() {
        let name = param_of(field);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Resets every `clouds.*` render override ([`overrides`]).
pub fn clear_overrides(app: &mut App) {
    for name in overrides(app) {
        app.pairing.engine.set_param(&name, None);
        if let Some(field) = name.strip_prefix("clouds.") {
            let _ = sky_clouds::set_override(field, None);
        }
    }
    app.pairing.environment.cloud_live.clear();
}

/// One row of the Clouds panels (docs/apps/studio/light-lens.md, "Clouds
/// and the world as tags"): a cloud field by its `sky_clouds::FIELDS` name,
/// its value, the control and its range.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub field: String,
    pub label: String,
    pub value: Option<f32>,
    /// Differs from the source's value: Reset puts the source's back.
    pub set: bool,
    pub about: String,
    pub control: crate::play::look::Control,
}

/// Every cloud field, coverage first, valued from the layer now; empty
/// when the map has no cloud layer.
pub fn fields(app: &mut App) -> Vec<Field> {
    use crate::play::look::{self, Group};
    let Ok(t) = find(app) else { return Vec::new() };
    let Some(layer) = now(app, &t) else { return Vec::new() };
    let saved = t.saved;
    let mut rows: Vec<Field> = sky_clouds::FIELDS
        .iter()
        .map(|(field, about)| {
            let value = layer.field(field);
            let param = param_of(field);
            Field {
                field: (*field).to_owned(),
                label: look::label_of(&param, Group::Clouds),
                value,
                set: saved.is_some_and(|s| s.field(field) != value),
                about: (*about).to_owned(),
                control: look::control_of(&param, &Value::Null, value.map(f64::from)),
            }
        })
        .collect();
    rows.sort_by_key(|r| r.field != COVERAGE);
    rows
}

/// The cloud tag for `env.get` and `clouds.save`: the map, the tag in the
/// open map, the source and the maps sharing it, the layer now and the
/// fields changed since the source.
pub fn json(app: &mut App) -> Value {
    let Ok(t) = find(app) else { return Value::Null };
    let layer = now(app, &t);
    let tag = t.doc.and_then(|id| app.tags.tag(id)).map(|e| format!("clds:{}", e.name));
    let changed: Vec<&str> = match (t.saved, layer) {
        (Some(s), Some(l)) => changed(&s, &l),
        _ => Vec::new(),
    };
    json!({
        "map": t.map,
        "tag": tag,
        "source": t.item.as_ref().map(|i| i.file()),
        "shared_with": t.item.as_ref().and_then(|i| i.shared(&t.map)),
        "layer": layer.map(|l| serde_json::to_value(l).unwrap_or(Value::Null)),
        "changed": changed,
        "problem": t.problem,
        "can_add": t.item.is_none(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELTA: &str = "# Delta\nfields:\n  coverage: 0.4 # the share\n  wind: [4.0, -2.4]\n  flags: [full_res]\n  altitude: 700.0\n";

    #[test]
    fn a_save_rewrites_only_the_changed_fields_and_reads_back() {
        let (saved, _) = sky_clouds::tag::read_source(DELTA).unwrap();
        let mut now = saved;
        now.coverage = 0.55;
        now.wind[1] = 1.25;
        now.full_res = false;
        now.cirrus = 0.3;
        let (text, lines) = edit_source(DELTA, &saved, &now).unwrap();
        assert_eq!(
            text,
            "# Delta\nfields:\n  coverage: 0.55 # the share\n  wind: [4.0, 1.25]\n  altitude: 700.0\n  cirrus: 0.3\n"
        );
        assert_eq!(lines, ["coverage: 0.4 -> 0.55", "wind: [4.0, -2.4] -> [4.0, 1.25]", "flags: [full_res] -> clear", "cirrus: default -> 0.3"]);
        assert_eq!(sky_clouds::tag::read_source(&text).unwrap().0, now);
        let (same, none) = edit_source(DELTA, &saved, &saved).unwrap();
        assert_eq!((same.as_str(), none.len()), (DELTA, 0), "nothing changed, nothing written");
    }

    #[test]
    fn a_root_reads_back_unchecked() {
        let mut c = SkyClouds { coverage: 0.7, full_res: true, ..SkyClouds::default() };
        c.wind = [5.0, -1.0];
        assert_eq!(layer_of(&sky_clouds::tag::write_root(&c)), c);
        c.coverage = 3.0;
        assert_eq!(layer_of(&sky_clouds::tag::write_root(&c)).coverage, 3.0, "out of range, still read");
    }

    #[test]
    fn a_new_source_reads_as_its_layer() {
        let mut layer = SkyClouds::default();
        layer.thickness = 900.0;
        layer.sun_tint = [1.0, 0.5, 0.25];
        let text = source_text("ascension", &layer);
        assert!(text.contains("fields:\n  coverage: 0.35\n  thickness: 900.0\n  sun_tint: [1.0, 0.5, 0.25]\n"), "{text}");
        assert_eq!(sky_clouds::tag::read_source(&text).unwrap().0, layer);
    }

    #[test]
    fn with_no_cloud_tag_the_panel_is_empty_and_an_edit_is_refused() {
        let mut app = App::new();
        assert!(fields(&mut app).is_empty());
        assert!(set_cover(&mut app, Some(0.5), true).is_err());
    }
}
