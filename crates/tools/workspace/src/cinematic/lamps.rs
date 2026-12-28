//! The lamps of a cinematic's lights: for each, a light tag and a scenery
//! without a model that it is attached to. An attached light shines from its
//! object's origin when the object has no marker, and for as long as the
//! object lives (docs/formats/tags/effects.md, "Where lights come from").
use map::build::Block;
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Record, StructDef, Val};
use tags::repo::TagKey;

use super::Compiled;
use crate::build::Cx;

const SCEN: FourCC = FourCC(*b"scen");
const LIGH: FourCC = FourCC(*b"ligh");
/// The object type of scenery.
pub(super) const SCENERY: u16 = 6;
/// The light casts no shadow, as most of the game's.
const NO_SHADOW: i64 = 1 << 3;
/// The object has nothing to see. Its light has a reach of its own.
const BOUNDING_RADIUS: f32 = 0.5;

/// A lamp ready to join the map.
pub(super) struct Made {
    pub object: String,
    pub tag: String,
    pub position: [f64; 3],
    light: Block,
}

/// The tags `made` adds.
pub(super) fn keys(compiled: &Compiled) -> impl Iterator<Item = TagKey> + '_ {
    let lamps = compiled.lamps.iter();
    lamps.flat_map(|l| [Cx::key(LIGH, &l.tag), Cx::key(SCEN, &l.tag)])
}

pub(super) fn made(compiled: &Compiled) -> Result<Vec<Made>, String> {
    let made = compiled.lamps.iter().map(|lamp| {
        let colour = lamp.look.colour.map(|v| v as f32);
        Ok(Made {
            object: lamp.object.clone(),
            tag: lamp.tag.clone(),
            position: lamp.position,
            light: light(colour, lamp.look.brightness as f32, lamp.look.reach as f32)
                .map_err(|why| format!("a light: {why}"))?,
        })
    });
    made.collect()
}

/// Adds a lamp's tags.
pub(super) fn install(cx: &mut Cx<'_>, made: Made) -> Result<(), String> {
    let light = cx.add_tag(&Cx::key(LIGH, &made.tag), made.light)?;
    let lamp = scenery(light).map_err(|why| format!("a light: {why}"))?;
    cx.add_tag(&Cx::key(SCEN, &made.tag), lamp)?;
    Ok(())
}

fn def(group: FourCC) -> Result<&'static StructDef, String> {
    let def = Defs::builtin().group(group);
    def.ok_or_else(|| format!("no definition of {group}"))
}

fn set(r: &mut Record, field: &str, v: Val) -> Result<(), String> {
    r.set(field, v).map_err(|e| format!("{field}: {e}"))
}

fn built(def: &StructDef, r: &Record) -> Result<Block, String> {
    defs::to_built(def, r, &mut |_| None).map_err(|e| e.to_string())
}

/// A light that shines the same every way and all the time.
fn light(colour: [f32; 3], brightness: f32, reach: f32) -> Result<Block, String> {
    let def = def(LIGH)?;
    let mut r = defs::default_record(def);
    set(&mut r, "flags", Val::Int(NO_SHADOW))?;
    set(&mut r, "intensity_bounds", Val::floats(&[1.0, 1.0]))?;
    set(&mut r, "brightness", Val::floats(&[brightness; 2]))?;
    for field in ["radius", "specular_radius"] {
        set(&mut r, field, Val::Float(reach))?;
    }
    for field in [
        "diffuse_colour_lower",
        "diffuse_colour_upper",
        "specular_colour_lower",
        "specular_colour_upper",
    ] {
        set(&mut r, field, Val::floats(&colour))?;
    }
    built(def, &r)
}

/// The object a light is attached to.
fn scenery(light: TagId) -> Result<Block, String> {
    let def = def(SCEN)?;
    let mut r = defs::default_record(def);
    set(&mut r, "object.object_type", Val::Enum(SCENERY.into()))?;
    set(
        &mut r,
        "object.bounding_radius",
        Val::Float(BOUNDING_RADIUS),
    )?;
    let row = def
        .child("object.attachments")
        .ok_or("scenery has no attachments")?;
    let mut attached = defs::default_record(row);
    set(&mut attached, "type", Val::tag(LIGH, light))?;
    // No slot of the object's colours.
    set(&mut attached, "change_colour", Val::Int(-1))?;
    set(&mut r, "object.attachments", Val::Block(vec![attached]))?;
    built(def, &r)
}
