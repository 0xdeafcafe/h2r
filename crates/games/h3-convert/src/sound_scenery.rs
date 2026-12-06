//! Halo 3 sound scenery (`ssce`) as Halo 2 sound scenery
//! (docs/games/h3/sound.md, "Sound scenery").
//!
//! A Halo 3 `ssce` is an object header (the layout `scen` shares, `+0x00`
//! to `+0xf7`) with no model and one attachment, its looping sound, then
//! its own distance bounds (`+0xf8`) and cone angle bounds (`+0x100`)
//! (`h3_map` `defs/ssce.txt`). It becomes a Halo 2 `ssce` under the same
//! path:
//!
//! | Halo 2 `ssce` | From |
//! |---|---|
//! | `+0x00` object type | 10, sound scenery |
//! | `+0x04`, `+0x08` bounding radius and offset | the same |
//! | `+0x34` model | null, as Halo 3's |
//! | `+0x94` attachments | each `lsnd` attachment: the converted `lsnd`, its marker, change colour -1, no scales |
//! | `+0xbc` distance bounds, `+0xc4` cone angle bounds | the same ([`DISTANCE`], [`CONE`]) |
//!
//! The looping sound itself is converted by the sounds step
//! (`h3_assets::sounds::looping_to_store`): its samples, tracks, gains and
//! distances are Halo 3's.

use std::io::{Read, Seek};

use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId as H3Id};
use h1_objects::rebuild::{AttachmentSpec, object_effects};
use h1_store::Refs;
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Val};
use tags::repo::TagKey;

use crate::objects::{Out, h3_key};
use crate::structure::{block, int};
use crate::{Result, invalid};

/// Halo 2 object type 10, sound scenery (`obje.txt`).
pub const SOUND_SCENERY_TYPE: u32 = 10;
/// Halo 2 `ssce +0xbc`: distance bounds, min and max, world units.
pub const DISTANCE: usize = 0xbc;
/// Halo 2 `ssce +0xc4`: cone angle bounds, inner and outer, radians.
pub const CONE: usize = 0xc4;

/// One attachment of a Halo 3 sound scenery.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    /// The attached tag's group and path.
    pub group: String,
    pub path: String,
    pub marker: String,
    /// Primary and secondary scale function names (empty for none).
    pub scales: [String; 2],
}

/// A Halo 3 `ssce`, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// Its key under the prefix.
    pub key: TagKey,
    pub bounding_radius: f32,
    pub bounding_offset: [f32; 3],
    /// `distance_bounds` (`+0xf8`), world units.
    pub distance: [f32; 2],
    /// `cone_angle_bounds` (`+0x100`), radians.
    pub cone: [f32; 2],
    pub attachments: Vec<Attachment>,
    /// Whether it names a model (Halo 3's have none).
    pub model: bool,
}

impl Source {
    /// The looping sounds it attaches (paths, no prefix).
    pub fn looping_sounds(&self) -> impl Iterator<Item = &str> {
        self.attachments.iter().filter(|a| a.group == "lsnd").map(|a| a.path.as_str())
    }
}

fn floats<const N: usize>(s: &Struct, name: &str) -> Result<[f32; N]> {
    s.floats(name)
        .and_then(|f| f.get(..N))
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

/// Reads the `ssce` `id` of `m`.
pub fn read<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id, prefix: &str) -> Result<Source> {
    let key = h3_key(m, id, prefix)?;
    if m.tag_group(id)? != FourCc::new("ssce").expect("fourcc") {
        return Err(invalid(format!("{key}: not a sound scenery")));
    }
    let tag = m.read_typed(id)?;
    let r = &tag.root;
    let mut attachments = Vec::new();
    for a in block(r, "attachments")? {
        let Some(t) = a.tag_ref("type").filter(|t| !t.datum.is_none()) else {
            continue;
        };
        attachments.push(Attachment {
            group: m.tag_group(t.datum)?.to_string(),
            path: m
                .tag_name(t.datum)
                .ok_or_else(|| invalid(format!("{key}: an attachment with no name")))?
                .to_owned(),
            marker: sid(m, a, "marker")?,
            scales: [sid(m, a, "primary_scale")?, sid(m, a, "secondary_scale")?],
        });
    }
    Ok(Source {
        bounding_radius: r.float("bounding_radius").unwrap_or(0.0),
        bounding_offset: floats(r, "bounding_offset")?,
        distance: floats(r, "distance_bounds")?,
        cone: floats(r, "cone_angle_bounds")?,
        model: r.tag_ref("model").is_some_and(|t| !t.datum.is_none()),
        attachments,
        key,
    })
}

/// The looping sounds (paths) the scenario's sound scenery palette
/// attaches, each once, in palette order: what the sounds step converts
/// for them.
pub fn looping_sounds<R: Read + Seek>(m: &mut H3Map<R>) -> Result<Vec<String>> {
    let id = m.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scnr = m.read_typed(id)?;
    let mut out: Vec<String> = Vec::new();
    for e in scnr.root.block("sound_scenery_palette").unwrap_or_default() {
        let Some(r) = e.tag_ref("sound_scenery").filter(|r| !r.datum.is_none()) else {
            continue;
        };
        for p in read(m, r.datum, "")?.looping_sounds() {
            if !out.iter().any(|q| q == p) {
                out.push(p.to_owned());
            }
        }
    }
    Ok(out)
}

/// A converted sound scenery: its tag and what it lost, named.
#[derive(Clone, Debug)]
pub struct Converted {
    pub out: Out,
    pub losses: Vec<String>,
}

/// The Halo 2 `ssce` of `src` (module docs). `stored` says whether the
/// store holds a converted `lsnd` key; an attachment whose looping sound
/// did not convert is left out and named. A sound scenery with no looping
/// sound left is an error: it would play nothing.
pub fn convert(src: &Source, prefix: &str, stored: &dyn Fn(&TagKey) -> bool) -> Result<Converted> {
    let what = src.key.to_string();
    let mut losses = Vec::new();
    if src.model {
        losses.push("its model: Halo 2 sound scenery is placed without one".to_owned());
    }
    let mut refs = Refs::new();
    let mut specs = Vec::new();
    for a in &src.attachments {
        if a.group != "lsnd" {
            losses.push(format!("attachment {} {}: only looping sounds are attached", a.group, a.path));
            continue;
        }
        let k = TagKey::new(FourCC(*b"lsnd"), format!("{prefix}{}", a.path.to_ascii_lowercase()));
        if !stored(&k) {
            losses.push(format!("{k}: did not convert; its attachment is left out"));
            continue;
        }
        // An attachment scaled by a function the object does not have is at
        // 0, and a looping sound at 0 is off (`h1_objects::rebuild::AttachmentSpec`):
        // Halo 2's sound scenery has no functions, so the scales are left
        // empty (always on).
        if a.scales.iter().any(|s| !s.is_empty()) {
            losses.push(format!("{k}: scale functions {:?}: sound scenery has none; always on", a.scales));
        }
        specs.push(AttachmentSpec {
            group: *b"lsnd",
            tag: refs.id(&k),
            marker: a.marker.clone(),
            primary_scale: String::new(),
            secondary_scale: String::new(),
            change_colour: -1,
        });
    }
    if specs.is_empty() {
        return Err(invalid(format!("{what}: no looping sound converted; it would play nothing")));
    }
    let d = Defs::builtin().group(FourCC(*b"ssce")).expect("ssce definition");
    let mut r = defs::default_record(d);
    let set = |r: &mut defs::Record, p: &str, v: Val| r.set(p, v).map_err(|e| invalid(format!("{what}: {e}")));
    set(&mut r, "object.object_type", Val::Enum(SOUND_SCENERY_TYPE.into()))?;
    set(&mut r, "object.bounding_radius", Val::Float(src.bounding_radius))?;
    set(&mut r, "object.bounding_offset", Val::floats(&src.bounding_offset))?;
    set(&mut r, "object.model", Val::tag(FourCC(*b"hlmt"), TagId::NULL))?;
    object_effects(b"ssce", &mut r, "object", &specs, None).map_err(|e| invalid(format!("{what}: {e}")))?;
    let mut root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(format!("{what}: {e}")))?;
    for (at, v) in [(DISTANCE, src.distance), (CONE, src.cone)] {
        root.put_f32(at, v[0]).put_f32(at + 4, v[1]);
    }
    let key = TagKey::new(FourCC(*b"ssce"), src.key.path.clone());
    Ok(Converted { out: Out { key, root, raw: Vec::new(), refs }, losses })
}

#[cfg(test)]
#[path = "sound_scenery_tests.rs"]
mod tests;
