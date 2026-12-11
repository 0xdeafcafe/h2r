//! Halo 3 effect scenery (`efsc`) as Halo 2 scenery
//! (docs/games/h3/objects.md, "Effect scenery").
//!
//! A Halo 3 `efsc` is an object header (the layout `scen` shares, `+0x00` to
//! `+0xf7`, object type 13) whose model is a null object and whose one
//! attachment is an `effe` at the marker `marker` (`h3_map` `defs/efsc.txt`,
//! proved on Guardian's `mancannon` and `holy_light_lift`). Halo 2 has no
//! object that plays an effect from a placement, but an object attaches
//! effects (`obje +0x94`) and an effect that has a loop start event plays
//! its events again from it for as long as the object lives. The `efsc`
//! becomes a Halo 2 `scen` under the same path:
//!
//! | Halo 2 `scen` | From |
//! |---|---|
//! | `+0x00` object type | 6, scenery |
//! | `+0x04`, `+0x08` bounding radius and offset | the same |
//! | `+0x34` model | null: Halo 3's is a null object, which draws nothing |
//! | `+0x94` attachments | each `effe` attachment: the converted effect ([`crate::arsenal::convert_refs`], with its sounds and particles), marker none (the object's origin), change colour -1, no scales |
//!
//! The effect scenery's other attachments (a light, a light volume, a sound),
//! its functions and the model's markers are named losses.

use std::io::{Read, Seek};

use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId as H3Id};
use h1_objects::rebuild::{AttachmentSpec, object_effects};
use h1_store::Refs;
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Val};
use tags::repo::TagKey;

use crate::objects::{Out, SCENERY_TYPE, h3_key};
use crate::structure::{block, int};
use crate::{Result, invalid};

/// One attachment of a Halo 3 effect scenery.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    /// The attached tag's group and path.
    pub group: String,
    pub path: String,
    pub marker: String,
}

/// A Halo 3 `efsc`, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// Its key under the prefix.
    pub key: TagKey,
    pub bounding_radius: f32,
    pub bounding_offset: [f32; 3],
    /// Its `effe` attachments, with the tag each names, in order.
    pub effects: Vec<(Attachment, H3Id)>,
    /// What it holds that Halo 2's scenery does not carry, named.
    pub losses: Vec<String>,
}

fn floats3(s: &Struct, name: &str) -> Result<[f32; 3]> {
    s.floats(name)
        .and_then(|f| f.get(..3))
        .and_then(|f| f.try_into().ok())
        .ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

fn sid<R: Read + Seek>(m: &H3Map<R>, s: &Struct, name: &str) -> Result<String> {
    let id = int(s, name)? as u32;
    if id == 0 {
        return Ok(String::new());
    }
    Ok(m.string_id(id).unwrap_or_default().to_owned())
}

/// Reads the `efsc` `id` of `m`.
pub fn read<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id, prefix: &str) -> Result<Source> {
    let key = h3_key(m, id, prefix)?;
    if m.tag_group(id)? != FourCc::new("efsc").expect("fourcc") {
        return Err(invalid(format!("{key}: not an effect scenery")));
    }
    let tag = m.read_typed(id)?;
    let r = &tag.root;
    let mut effects = Vec::new();
    let mut losses = Vec::new();
    for a in block(r, "attachments")? {
        let Some(t) = a.tag_ref("type").filter(|t| !t.datum.is_none()) else {
            continue;
        };
        let at = Attachment {
            group: m.tag_group(t.datum)?.to_string(),
            path: m
                .tag_name(t.datum)
                .ok_or_else(|| invalid(format!("{key}: an attachment with no name")))?
                .to_owned(),
            marker: sid(m, a, "marker")?,
        };
        if at.group == "effe" {
            effects.push((at, t.datum));
        } else {
            losses.push(format!("attachment {} {}: only effects are attached", at.group, at.path));
        }
    }
    for (name, what) in [("functions", "its functions"), ("widgets", "its widgets"), ("change_colors", "its change colours")] {
        if !block(r, name)?.is_empty() {
            losses.push(format!("{what}: Halo 2's scenery without a model has nothing to drive"));
        }
    }
    Ok(Source {
        bounding_radius: r.float("bounding_radius").unwrap_or(0.0),
        bounding_offset: floats3(r, "bounding_offset")?,
        effects,
        losses,
        key,
    })
}

/// A converted effect scenery: its tag and what it lost, named.
#[derive(Clone, Debug)]
pub struct Converted {
    pub out: Out,
    pub losses: Vec<String>,
}

/// The Halo 2 `scen` of `src` (module docs). `converted` is the converted
/// effect of each of `src.effects`, in order (`None`: it has no part Halo 2
/// plays, named by whoever converted it). A scenery with no effect left is an
/// error: it would play nothing.
pub fn convert(src: &Source, converted: &[Option<TagKey>]) -> Result<Converted> {
    let what = src.key.to_string();
    let mut losses = src.losses.clone();
    let mut refs = Refs::new();
    let mut specs = Vec::new();
    for ((a, _), k) in src.effects.iter().zip(converted) {
        let Some(k) = k else {
            losses.push(format!("effect {}: has no part Halo 2 plays; its attachment is left out", a.path));
            continue;
        };
        if !a.marker.is_empty() {
            losses.push(format!(
                "effect {}: marker {:?}: Halo 2's scenery has no model to hold it; the effect plays at the object's origin (by design: Halo 3's effect scenery is a null object with no marker of that name either, so its effect plays at the origin there too)",
                a.path, a.marker
            ));
        }
        specs.push(AttachmentSpec {
            group: *b"effe",
            tag: refs.id(k),
            marker: String::new(),
            primary_scale: String::new(),
            secondary_scale: String::new(),
            change_colour: -1,
        });
    }
    if specs.is_empty() {
        return Err(invalid(format!("{what}: no effect Halo 2 plays; it would play nothing")));
    }
    let d = Defs::builtin().group(FourCC(*b"scen")).expect("scen definition");
    let mut r = defs::default_record(d);
    let set = |r: &mut defs::Record, p: &str, v: Val| r.set(p, v).map_err(|e| invalid(format!("{what}: {e}")));
    set(&mut r, "object.object_type", Val::Enum(SCENERY_TYPE))?;
    set(&mut r, "object.bounding_radius", Val::Float(src.bounding_radius))?;
    set(&mut r, "object.bounding_offset", Val::floats(&src.bounding_offset))?;
    set(&mut r, "object.model", Val::tag(FourCC(*b"hlmt"), TagId::NULL))?;
    object_effects(b"scen", &mut r, "object", &specs, None).map_err(|e| invalid(format!("{what}: {e}")))?;
    // The store's format: the scenery root runs to its water extension's end.
    let root = defs::to_built_as(d, &r, tags::repo::TagFormat::Halo3, &mut |_| None).map_err(|e| invalid(format!("{what}: {e}")))?;
    let key = TagKey::new(FourCC(*b"scen"), src.key.path.clone());
    Ok(Converted { out: Out { key, root, raw: Vec::new(), refs }, losses })
}

#[cfg(test)]
#[path = "effect_scenery_tests.rs"]
mod tests;
