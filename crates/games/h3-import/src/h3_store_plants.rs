//! The plant sets of a level (docs/games/h3/plants.md, "The set"): each
//! `dctr` stored as a Halo 2 `DECR` with its shader, and the list of them
//! the level's plants name by place.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use h1_store::key::Game;
use h1_store::{Source, Store};
use h3_convert::plants::{self, field, tags as sets};
use h3_map::bitmap::Bitmap;
use h3_map::resource::MapSet;
use map::build::Block;
use map::{FourCC, TagId};
use tags::repo::{LooseTag, TagKey, TagSource};

use crate::h3_store_import::CONVERTER;
use crate::h3_store_level::{LevelStep, note_variant};

/// The level's list of sets (`scnr`), 8 bytes a set.
const PALETTE: u32 = 0x378;

/// Stores the map's sets and lists them in the level `c`. A set that does
/// not convert leaves its place empty, as the places are what the
/// structures' caches hold.
pub(crate) fn palette<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    c: &mut h3_convert::scenario::Converted,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Vec<(TagKey, String)> {
    let mut ids = plants::all(&set.main);
    ids.truncate(field::MOST_SETS);
    let mut losses = Vec::new();
    if ids.is_empty() {
        return losses;
    }
    let prefix = Game::Halo3.prefix();
    let key = TagKey::new(FourCC(*b"shad"), sets::TEMPLATE);
    let template = match TagSource::read(store.repo(), &key) {
        Ok(Some(tag)) => tag,
        Ok(None) => {
            step.unmapped.push((key, "the store lacks it, so no plant set is stored: run h2 tags extract".into()));
            return losses;
        }
        Err(e) => {
            step.unmapped.push((key, e.to_string()));
            return losses;
        }
    };
    let mut list = Block::zeroed(ids.len() * 8);
    for (i, &id) in ids.iter().enumerate() {
        let at = i as u32 * 8;
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let key = sets::set_key(prefix, &name);
        match put(store, source, set, id, &template, variants, step) {
            Ok(()) => {
                list.tag_ref(at, c.refs.id(&key));
            }
            Err(why) => {
                list.tag_ref(at, TagId::NULL);
                losses.push((key, why));
            }
        }
    }
    c.root.block(PALETTE, ids.len() as u32, list);
    losses
}

/// Stores the set `id` and its shader.
fn put<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    maps: &mut MapSet<R>,
    id: h3_map::TagId,
    template: &LooseTag,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<(), String> {
    let prefix = Game::Halo3.prefix();
    let read = plants::set(&mut maps.main, id).and_then(|s| Ok((plants::source(maps, s.model)?.shapes()?, s)));
    let (shapes, set) = match read {
        Ok(read) => read,
        Err(e) if field::is_blank(&e) => return Err("its model is blank on the disc (by design: Halo 3 draws none of it)".into()),
        Err(e) => return Err(e.to_string()),
    };
    let texture = set.texture.ok_or("names no texture")?;
    let path = maps.main.tag_name(texture).ok_or("its texture has no name")?.to_owned();
    let size = maps
        .main
        .read_typed(texture)
        .and_then(|t| Bitmap::read(&t))
        .map_err(|e| format!("{path}: {e}"))?
        .images
        .first()
        .map(|i| [i.width as u16, i.height as u16])
        .ok_or_else(|| format!("{path}: has no image"))?;
    let picture = h3_convert::shader::bitmap_key(prefix, &path);
    if TagSource::read(store.repo(), &picture).map_err(|e| e.to_string())?.is_none() {
        return Err(format!("{picture} is not stored"));
    }
    let shader = sets::shader(prefix, &set.path, template, &picture, size).map_err(|e| e.to_string())?;
    let decr = sets::set(prefix, &set, &shapes).and_then(|out| out.to_store()).map_err(|e| e.to_string())?;
    for built in [shader, decr] {
        let out = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", built.tag.key))?;
        step.objects.add(&out);
        note_variant(variants, &built.tag.key, &out);
    }
    Ok(())
}
