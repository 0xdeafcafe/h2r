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
//! over the source's layer, and is a step of the Sky tool's list
//! (`app::environment_undo`). [`save`] writes the fields that differ from
//! the source into the source's `fields` lines, in place; [`add`] gives a
//! map with no `clds` tag its own item and source from the defaults.
//!
//! The game's `clouds.<field>` `render.param` overrides (`clouds.set`) are
//! a private tuning layer over the tag and are not written here.
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use map::TagId;
use serde_json::{Value, json};
use sky_clouds::SkyClouds;
use sky_clouds::tag::{FLAGS, LAYOUT, OFFSET, PAINTED_BLOCK, SIZE};

use self::source::{yaml_key, yaml_value};
use crate::app::App;
use crate::app::environment as env;
use crate::app::environment_undo;
use crate::app::sky_tags::{self, CLDS, Item};
use crate::play::look::SavePlan;

mod edits;
/// The page's, whose tests are here: it has none of its own.
#[cfg(test)]
mod shipped;
mod source;
#[cfg(test)]
mod undo_tests;
mod weather;

pub use edits::*;
pub(in crate::app) use source::{fields_text, source_text};
pub use source::yaml_num;
pub use weather::{Weather, weather};

/// The layer in force is one for the process ([`publish`]), so the tests that
/// edit the clouds take turns.
#[cfg(test)]
pub(crate) static CLOUD_STATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The clouds with depth of a level.
pub type Layer = SkyClouds;

/// What Put back goes to, in words, and one of its numbers.
pub const WAS: &str = "As it is saved";
pub const WAS_ONE: &str = "what is saved";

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
    /// The sky's painted clouds they stand in for, by the datums of their
    /// shaders in the open map: the tag's list, else the source's. None: every
    /// one the sky has.
    pub painted: Vec<u32>,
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

    /// The other levels that have the same clouds, in words.
    pub fn shared_with(&self) -> Option<String> {
        self.item.as_ref()?.shared(&self.map)
    }

    /// They are given to the level, and not in the map that is open.
    pub fn waits_for_a_build(&self) -> bool {
        self.item.is_some()
    }

    /// Whether they stand in for clouds the level's sky paints. A layer that
    /// lists none stands in for whichever the sky has, which the last picture
    /// drawn says.
    pub fn over_painted(&self) -> bool {
        !self.painted.is_empty() || sky_clouds::over_painted()
    }

    /// Whether those say where `layer`'s are: it does not place its own
    /// (`SkyClouds::own_place`).
    pub fn painting_places(&self, layer: &SkyClouds) -> bool {
        !layer.own_place && self.over_painted()
    }

    /// Why they cannot be changed: nothing stops it here.
    pub fn stays(&self) -> Option<&'static str> {
        None
    }
}

/// Whether [`find`] last found clouds, for what asks in each frame.
pub fn known(app: &App) -> bool {
    app.pairing.environment.clouds_tag.as_ref().is_some_and(CloudTag::found)
}

/// An edit of `before` begins. One of the tag is a step of the tag document's
/// when it is written; one of the draft is the Sky tool's.
fn note(app: &mut App, t: &CloudTag, before: SkyClouds) {
    let made = app.tags.step_clock().load(Ordering::Relaxed);
    app.pairing.environment.cloud_began = Some((before, made));
    if t.doc.is_none() {
        environment_undo::note_clouds(app, before);
    }
}

/// The layer the last edit began on.
fn before_drag(app: &App) -> Option<SkyClouds> {
    app.pairing.environment.cloud_began.map(|(before, _)| before)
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
    let mut listed = Vec::new();
    let saved = item.as_ref().and_then(|i| {
        let file = i.file();
        match std::fs::read_to_string(&file)
            .map_err(|e| format!("{}: {e}", file.display()))
            .and_then(|t| sky_clouds::tag::read_source(&t).map_err(|e| format!("{}: {e}", i.source)))
        {
            Ok((layer, names)) => {
                listed = names;
                Some(layer)
            }
            Err(why) => {
                problem = Some(why);
                None
            }
        }
    });
    let stamp = stamp_of(item.as_ref());
    let painted = match doc {
        Some(id) => painted_in(app, id),
        None => app.tags.tags().iter().filter(|t| t.group.0 == *b"shad" && listed.contains(&t.name)).map(|t| t.id.0).collect(),
    };
    let t = CloudTag { map, doc, item, saved, painted, built, problem, key, stamp };
    app.pairing.environment.clouds_tag = Some(t.clone());
    Ok(t)
}

/// The shaders the open map's `clds` tag `id` lists, by their datums: each
/// element is a `shad` reference, its group word and then its datum.
fn painted_in(app: &App, id: TagId) -> Vec<u32> {
    use sky_clouds::tag::{PAINTED_ELEMENT, painted_block};
    let block = sky_tags::root_upto(&app.tags, id, SIZE).and_then(|root| painted_block(&root));
    let (count, address) = block.unwrap_or_default();
    let bytes = app.tags.read(id, address, count.min(64) * PAINTED_ELEMENT as u32).unwrap_or_default();
    let datum = |e: &[u8]| u32::from_le_bytes([e[4], e[5], e[6], e[7]]);
    bytes.chunks_exact(PAINTED_ELEMENT).map(datum).filter(|d| *d != u32::MAX).collect()
}

/// The painted clouds the map's clouds stand in for ([`CloudTag::painted`]).
fn listed(app: &mut App) -> Vec<u32> {
    find(app).map(|t| t.painted).unwrap_or_default()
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
    note(app, &t, before);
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

/// Where an edit went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    /// The tag document's `clds` tag (on a paired game at its next tick).
    Tag,
    /// The draft over the source: the open map holds no `clds` tag yet.
    Draft,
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
    keep_draft(app, &saved, &layer);
    let moved = before.map_or_else(|| sky_clouds::FIELDS.iter().map(|f| f.0).collect(), |b| changed(&b, &layer));
    mirror(app, &moved, &layer, &saved, wrote);
    publish(Some(layer));
    Ok(wrote)
}

/// Keeps the draft as the fields `layer` differs from the source in.
fn keep_draft(app: &mut App, saved: &SkyClouds, layer: &SkyClouds) {
    app.pairing.environment.draft.clouds =
        changed(saved, layer).into_iter().filter_map(|f| Some((f.to_owned(), layer.field(f)?))).collect();
}

/// Keeps the draft with the open map's tag once that was edited: the map's
/// Undo and Redo change the tag and know of no draft.
fn follow(app: &mut App) {
    let Ok(t) = find(app) else { return };
    let (Some(_), Some(saved)) = (t.doc, t.saved) else { return };
    if edited(app)
        && let Some(layer) = now(app, &t)
    {
        keep_draft(app, &saved, &layer);
    }
}

/// The open map's tag has steps of Undo or Redo.
fn edited(app: &App) -> bool {
    [true, false].into_iter().any(|undo| app.tags.group_steps(undo, 0, |group| group == CLDS.word).next().is_some())
}

/// The clouds of the open map's own tag, once they were edited in it. None of
/// a tag that a `content/sky` item gives: those are saved there.
pub(in crate::app) fn edited_in_the_map(app: &mut App) -> Option<SkyClouds> {
    let t = find(app).ok()?;
    let own = t.doc.is_some() && t.item.is_none() && edited(app);
    own.then(|| now(app, &t)).flatten()
}

/// Whether Studio's own game has [`drawn`]'s layer from its map: the open
/// map holds the `clds` tag, so the play copy does. A disc map holds none,
/// and the play copy is served as it is, without the `content/sky` items
/// (`workspace::serve::mark_preview_map`), so its layer is sent
/// (`play::env_sync`).
pub fn in_the_map(app: &mut App) -> bool {
    find(app).is_ok_and(|t| t.doc.is_some())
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

/// Takes the edit that was begun last (a whole drag) back and forgets it, so
/// that no Undo or Redo has it. One that changed nothing in the tag made no
/// step, and the step before it stays.
pub(in crate::app) fn take_back(app: &mut App) -> Result<(), String> {
    let t = find(app)?;
    let Some((before, began)) = app.pairing.environment.cloud_began.take() else { return Ok(()) };
    if t.doc.is_none() {
        return match environment_undo::take_clouds(app) {
            Some(_) => put(app, &t, before, How::Unlisted).map(drop),
            None => Ok(()),
        };
    }
    if app.tags.step_clock().load(Ordering::Relaxed) > began && sky_tags::take_back(app, CLDS) {
        keep_draft(app, &t.saved.unwrap_or_default(), &before);
        publish(Some(before));
    }
    Ok(())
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

/// The plan that gives the map its own `clds` tag: a source of the layer
/// the open map holds (the defaults when it holds none) and an item naming
/// the map alone, last in `content/sky`'s manifest. Refused when an item
/// already gives the map one, or with no package.
pub fn plan_add(app: &mut App) -> Result<SavePlan, String> {
    let t = find(app)?;
    if let Some(i) = &t.item {
        return Err(format!("{} already takes its clds tag from {}", t.map, i.source));
    }
    if of_its_sky(app).is_some() {
        return Err(format!("{} has clouds with depth in its sky: a build puts them in the map", t.map));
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
