//! The `skybox` item (docs/apps/studio/design/skybox.md, "In a game"): a sky
//! document ([`sky_edit::Sky`]) in place of the sky a level has. Its pieces
//! and its paint are the model the level's own `sky ` tag draws.
//!
//! The tag's light is the document's, and the light baked for the level is
//! taken to its colour and strength ([`crate::baked_light`]), unless the
//! document says the level keeps its own. The tag's fog stays the level's.
//!
//! What falls from it is the level's own weather ([`crate::weather`]). A document
//! called `*.weather.json` gives that and nothing else.
//!
//! The pieces are cut from the maps of the tag tree the build has
//! ([`crate::assets::Assets::another`]), so the document holds the names of
//! them and no shape.

use std::collections::BTreeMap;

use map::build::{Block, Fixup, FixupKind};
use map::{FourCC, TagId};
use sky_edit::Sky;
use skybox::build::{HAS_TEMPLATE, PAST_ANY_LEVEL, prepare};
use skybox::files::{Files, Held, named};
use skybox::{Cutter, LevelLight, Picture, Prepared, open};
use tags::repo::TagKey;

use crate::baked_light::{Relit, relight};
use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::edits::parse_key;
use crate::level_item::elements;

/// Rows of the painted ball's picture, as a new map's; a test has less to paint.
const ROWS: usize = if cfg!(test) { 64 } else { 1024 };
/// `scnr`: the skies, a tag reference each.
const SKIES: (u32, u32) = (0x08, 8);

/// What a retail light's flags mostly are.
const LIGHT_FLAGS: u32 = 15;

/// Fields of a `sky ` tag.
mod at {
    pub const MODEL: u32 = 0x0;
    pub const FLAGS: usize = 0x10;
    pub const MODEL_SCALE: usize = 0x14;
    pub const FOLLOWS: usize = 0x18;
    pub const LIGHTS: u32 = 0x78;
    pub const LIGHT: usize = 0x34;
    pub const LIGHT_YAW: usize = 0xc;
    pub const LENS: u32 = 0x14;
    pub const PARAMETERS: u32 = 0x2c;
    pub const FALLBACK: usize = 0x34;
    pub const ROTATION: usize = 0x80;
    pub const CLEAR_COLOUR: usize = 0xa0;
    /// Of the flags: the view is cleared to the colour.
    pub const CLEARS: u32 = 1 << 5;
}

/// The document alone.
fn document(job: &Job<'_>) -> Result<Sky, Failure> {
    let sky: Sky = serde_json::from_slice(job.source).map_err(|e| Failure::at(e.line(), e.to_string()))?;
    sky.check().map_err(|e| e.to_string())?;
    Ok(sky)
}

/// The document and the files it names.
fn read(job: &Job<'_>) -> Result<(Sky, Files), Failure> {
    let sky = document(job)?;
    if let Some(tag) = &job.item.tag
        && parse_key(tag)?.group != FourCC(*b"sky ")
    {
        return Err(format!("a skybox item's `tag` is the sky it changes, and {tag:?} is none").into());
    }
    let mut files = Files::default();
    for (name, ending) in named(&sky) {
        let file = format!("{name}.{ending}");
        let of_it = |path: &&String| path.rsplit('/').next() == Some(&*file);
        let path = job
            .item
            .inputs
            .iter()
            .find(of_it)
            .ok_or_else(|| format!("the sky has {file}, which is not in the item's `inputs`"))?;
        let bytes = job.files.get(path).ok_or_else(|| format!("{path} is not in the package"))?;
        if ending == "png" {
            let p = content_kit::texture::decode(bytes).map_err(|e| format!("{path}: {e:#}"))?;
            files.pictures.insert(name, Picture { width: p.width, height: p.height, rgba: p.pixels });
        } else {
            let mesh = structure_import::sky::piece(bytes).map_err(|e| format!("{path}: {e}"))?;
            files.meshes.insert(name, mesh);
        }
    }
    Ok((sky, files))
}

/// Whether the item is a map's weather alone.
fn is_weather(job: &Job<'_>) -> bool {
    job.item.source.as_deref().is_some_and(|s| s.ends_with(crate::weather::ONLY))
}

/// Whether the document reads and has its files, with no map to build it on.
pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    if is_weather(job) {
        return document(job).map(drop);
    }
    read(job).map(drop)
}

/// The skies the scenario lists.
fn listed(scenario: &Block) -> Result<Vec<Option<TagId>>, String> {
    let one = |(bytes, fixups): (Vec<u8>, Vec<Fixup>)| {
        let kept = bytes.get(4..8).and_then(|b| b.try_into().ok()).map(|b| TagId(u32::from_le_bytes(b)));
        let id = fixups.iter().find_map(|f| if let FixupKind::TagRef(id) = f.kind { Some(id) } else { None }).or(kept);
        id.filter(|id| *id != TagId::NULL)
    };
    Ok(elements(scenario, SKIES.0, SKIES.1)?.into_iter().map(one).collect())
}

/// The sky to change: the one the item names, or the level's only one.
fn whose(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(TagKey, TagId), Failure> {
    if let Some(tag) = &job.item.tag {
        let key = parse_key(tag)?;
        return match cx.find(&key) {
            Some(id) => Ok((key, id)),
            None => Err(cx.refuse(format!("the sky is {key}, which the map does not have")).into()),
        };
    }
    let scenario = cx.read_block(cx.set.scenario)?;
    let mut skies: BTreeMap<TagKey, TagId> = BTreeMap::new();
    for id in listed(&scenario)?.into_iter().flatten() {
        let name = cx.set.slots.get(id.index()).and_then(|s| s.name.clone());
        if let Some(name) = name {
            skies.insert(TagKey::new(FourCC(*b"sky "), &name), id);
        }
    }
    if skies.len() > 1 {
        let names: Vec<String> = skies.keys().map(|k| k.path.clone()).collect();
        return Err(cx
            .refuse(format!(
                "the level has {} skies: name the one to change in `tag` ({})",
                names.len(),
                names.join(", ")
            ))
            .into());
    }
    match skies.pop_first() {
        Some(one) => Ok(one),
        None => Err(cx.refuse("the level has no sky to change").into()),
    }
}

/// Builds the document into the level's sky.
pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    if is_weather(job) {
        return Ok(crate::weather::lay(cx, &document(job)?)?);
    }
    let (sky, files) = read(job)?;
    let (key, id) = whose(cx, job)?;
    if let Some(by) = cx.state.skyboxes.get(&key).cloned() {
        return Err(cx.refuse(format!("package {by:?} already has a sky for {key}: a sky is one document")).into());
    }
    let Ready { mut prepared, reach, was, now } = match ready(cx, &sky, &files, &key) {
        Ok(ready) => ready,
        Err(why) => return Err(cx.refuse(why).into()),
    };
    for note in &prepared.notes {
        let why = format!("package {:?}: {note}", cx.package);
        cx.note_skipped(why);
    }
    if prepared.lacks_template(cx.set) {
        let brought = cx.another(HAS_TEMPLATE).and_then(|mut src| {
            prepared.bring_template(src.as_mut()).map_err(|e| e.to_string())
        });
        if let Err(why) = brought {
            let why = format!("package {:?}: the level's fog dims what is painted of its sky: {why}", cx.package);
            cx.note_skipped(why);
        }
    }
    cx.touch(id)?;
    let mut tag = cx.read_owned_block(id)?;
    cx.keep_base(id, &tag);
    let had = cx.set.slots.len();
    let installed = prepared.install(cx.set, reach).map_err(|e| e.to_string())?;
    for i in had..cx.set.slots.len() {
        let slot = &cx.set.slots[i];
        if let (Some(tag), Some(name)) = (&slot.tag, &slot.name) {
            let (key, id) = (TagKey::new(tag.group, name), tag.id);
            cx.note_added(&key, id);
        }
    }
    wear(&mut tag, installed.model, installed.scale, &prepared)?;
    // Light nobody could tell from the level's own is the level's own.
    let lights = !sky.light.keeps_level && was.is_none_or(|was| !now.is(&was));
    if lights {
        shine(&mut tag, &now);
        let stays = match was {
            Some(was) => take_light_over(cx, id, now.over(&was))?,
            None => Some("no map of the tag tree has the sky it was baked under"),
        };
        if let Some(why) = stays {
            let why = format!("package {:?}: the level's baked light stays as it is: {why}", cx.package);
            cx.note_skipped(why);
        }
    }
    cx.write_block(id, &key, tag)?;
    let package = cx.package.to_owned();
    cx.state.skyboxes.insert(key, package);
    Ok(crate::weather::lay(cx, &sky)?)
}

/// Takes the light baked under the sky `id` to another. Why it stays, when
/// it does.
fn take_light_over(cx: &mut Cx<'_>, id: TagId, by: [f32; 3]) -> Result<Option<&'static str>, String> {
    let scenario = cx.read_block(cx.set.scenario)?;
    let Some(sky) = listed(&scenario)?.iter().position(|s| *s == Some(id)) else {
        return Ok(Some("the scenario does not list the sky"));
    };
    let relit = relight(cx, &scenario, sky, by)?;
    Ok(match relit {
        Relit { made: 1.., .. } => Some("a bake of its own has it"),
        Relit { changed: 0, .. } => Some("nothing is baked under it"),
        _ => None,
    })
}

struct Ready {
    prepared: Prepared,
    /// How near its nearest surface may come: as near as the level's own had
    /// it, past all there is of the level.
    reach: f32,
    /// The light the level was baked under, when that can be read, and the
    /// document's.
    was: Option<LevelLight>,
    now: LevelLight,
}

fn ready(cx: &mut Cx<'_>, sky: &Sky, files: &Files, key: &TagKey) -> Result<Ready, String> {
    let level = cx.map.to_owned();
    let mut sources = Held::new(files, |map: &str| cx.another(map).map_err(skybox::Error));
    let mut cutter = Cutter::default();
    let hour = sky.day.hour(0.0);
    let painted = files.painted(sky, hour, ROWS).map_err(|e| e.to_string())?;
    let folder = format!(r"{}\skybox", key.path);
    let prepared = prepare(sky, hour, painted, &folder, &mut cutter, &mut sources).map_err(|e| e.to_string())?;
    // A sky that a package brought is in no map of the tree.
    let reach = open::nearest(&mut cutter, &mut sources, &level, &key.path).ok().flatten();
    let was = open::light(&mut sources, &level, &key.path).ok();
    let now = LevelLight::of(&files.light(sky, hour).map_err(|e| e.to_string())?);
    Ok(Ready { prepared, reach: reach.unwrap_or(PAST_ANY_LEVEL), was, now })
}

/// Gives the `sky ` tag one light: what the renderer has for the sun where it
/// works the light out itself, and what a bake would take. A flare is the
/// sun's and goes with it.
fn shine(tag: &mut Block, light: &LevelLight) {
    let mut lens = TagId::NULL;
    for f in &tag.fixups {
        if let FixupKind::Block { child, .. } = &f.kind
            && f.offset == at::LIGHTS
            && light.sun
        {
            lens = child.tag_at(at::LENS).unwrap_or(TagId::NULL);
        }
    }
    tag.fixups.retain(|f| f.offset != at::LIGHTS);
    tag.put_u32(at::LIGHTS as usize, 0).put_u32(at::LIGHTS as usize + 4, 0);
    for (i, v) in light.fill.into_iter().enumerate() {
        tag.put_f32(at::FALLBACK + 4 * i, v.clamp(0.0, 1.0));
    }
    if light.power <= 0.0 {
        return;
    }
    let mut parameters = Block::zeroed(0x28);
    parameters.put_u32(0, LIGHT_FLAGS).put_f32(0x10, light.power).put_f32(0x14, 50.0).put_f32(0x24, 0.035);
    for (i, v) in light.colour.into_iter().enumerate() {
        parameters.put_f32(4 + 4 * i, v);
    }
    let mut one = Block::zeroed(at::LIGHT);
    one.put_f32(at::LIGHT_YAW, light.azimuth.to_radians()).put_f32(at::LIGHT_YAW + 4, light.up.to_radians());
    one.tag_ref(at::LENS, lens).block(at::PARAMETERS, 1, parameters);
    tag.block(at::LIGHTS, 1, one);
}

/// Makes the `sky ` tag draw it.
fn wear(tag: &mut Block, model: TagId, scale: f32, sky: &Prepared) -> Result<(), String> {
    if tag.bytes.len() < at::CLEAR_COLOUR + 12 {
        return Err("the level's sky tag is cut short".into());
    }
    let float = |b: &[u8], at: usize| f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    tag.fixups.retain(|f| f.offset != at::MODEL && f.offset != at::MODEL + 4);
    tag.tag_ref(at::MODEL, model);
    tag.put_f32(at::MODEL_SCALE, scale).put_f32(at::FOLLOWS, sky.follows);
    // The document has the turn in its pieces, and the lights were turned
    // with the model.
    let turn = float(&tag.bytes, at::ROTATION);
    if turn != 0.0 {
        for f in tag.fixups.iter_mut().filter(|f| f.offset == at::LIGHTS) {
            let FixupKind::Block { child, .. } = &mut f.kind else { continue };
            child.share = None;
            for light in child.bytes.chunks_exact_mut(at::LIGHT) {
                let yaw = float(light, at::LIGHT_YAW) + turn;
                light[at::LIGHT_YAW..at::LIGHT_YAW + 4].copy_from_slice(&yaw.to_le_bytes());
            }
        }
        tag.put_f32(at::ROTATION, 0.0);
    }
    if let Some(colour) = sky.clear {
        let word = &tag.bytes[at::FLAGS..at::FLAGS + 4];
        let flags = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        tag.put_u32(at::FLAGS, flags | at::CLEARS);
        for (i, v) in colour.into_iter().enumerate() {
            tag.put_f32(at::CLEAR_COLOUR + 4 * i, v);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "skybox_item_tests.rs"]
mod tests;
