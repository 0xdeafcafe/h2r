//! Contact marks on the temporary grid. The effect clock places decals
//! on the collision surface. Each stays where it landed and fades there.

use anyhow::{Context, Result};
use content_kit::stage::kit::BITM;
use content_kit::stage::texture::Image;
use map::FourCC;
use tags::defs::{self, Defs, Str, Target, Val};
use tags::repo::{Region, TagKey};

use super::{Layer, Pulse};
use crate::app::pose_background::Background;

#[cfg(test)]
mod tests;

const EFFE: FourCC = FourCC(*b"effe");
const DECA: FourCC = FourCC(*b"deca");
const TICK: f32 = 1.0 / 30.0;
const RINGS: usize = 10;
const SIDE: u32 = 64;
const ROOT: &str = r"ick_range\contacts";

pub(super) fn key(kind: Pulse) -> TagKey {
    let name = match kind {
        Pulse::Touch => "touch",
        Pulse::Roll => "roll",
        Pulse::Skid => "skid",
        Pulse::Land => "land",
    };
    TagKey::new(EFFE, format!(r"{ROOT}\{name}"))
}

/// Straight alpha for decal layer 1. Keep the ink colour right through
/// the clear margin so filtering the mip chain leaves no dark fringe.
fn picture(peak: f32, width: f32, opacity: f32) -> Image {
    let [r, g, b] = Background::grid_colours().floor.map(|c| (c * 255.0).round() as u8);
    let mut image = Image::new(SIDE, SIDE, [r, g, b, 0]);
    let axis = |i: u32| (2 * i + 1) as f32 / SIDE as f32 - 1.0;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let distance = axis(x).hypot(axis(y));
            let t = (1.0 - (distance - peak).abs() / width).max(0.0);
            let alpha = opacity * t * t * (3.0 - 2.0 * t);
            image.set(x, y, [r, g, b, (alpha * 255.0).round() as u8]);
        }
    }
    image
}

fn reference(key: TagKey) -> Val {
    Val::Ref { group: key.group.as_u32(), target: Target::Key(key) }
}

fn decal(layer: &mut Layer<'_>, path: String, bitmap: TagKey, radius: f32, life: f32) -> Result<TagKey> {
    let def = Defs::builtin().group(DECA).context("Missing decal definition")?;
    let mut mark = defs::default_record(def);
    mark.set("kind", Val::Int(3))?; // Flat, so the ring stops at a wall.
    mark.set("layer", Val::Int(1))?;
    // The overlap history is per tag. Limit build-up at stationary
    // contacts without rejecting the next radius of the same pulse.
    mark.set("max_overlapping", Val::Int(1))?;
    mark.set("radius_overlapping_rejection", Val::Float(0.25))?;
    mark.set("radius", Val::floats(&[radius; 2]))?;
    mark.set("colour_lower", Val::floats(&[1.0; 3]))?;
    mark.set("colour_upper", Val::floats(&[1.0; 3]))?;
    mark.set("lifetime_bounds", Val::floats(&[life; 2]))?;
    mark.set("decay_time_bounds", Val::floats(&[life; 2]))?;
    mark.set("bitmap", reference(bitmap))?;
    mark.set("maximum_sprite_extent", Val::Float(16.0))?;
    let key = TagKey::new(DECA, path);
    layer.put(defs::encode(def, key.clone(), &mark, Region::Metadata)?);
    Ok(key)
}

// The single location in sim_havok::halo::activity_hold::update_in and
// sim_bridge::sim_vehicle::contact_start. The stage keeps the base string
// table. An impact made with 0x1763a0 instead supplies the incident ray
// as "forward", the location used by bullet decals.
const CONTACT: u32 = 0x0600_022b;

fn effect(layer: &mut Layer<'_>, key: TagKey, held: bool, marks: Vec<TagKey>) -> Result<()> {
    let def = Defs::builtin().group(EFFE).context("Missing effect definition")?;
    let location = def.child("locations").context("Missing effect locations")?;
    let event = def.child("events").context("Missing effect events")?;
    let part = def.child("events.parts").context("Missing effect parts")?;
    let mut root = defs::default_record(def);
    root.set("loop_start_event", Val::Int(if held { 0 } else { -1 }))?;
    root.set("location_index", Val::Int(-1))?; // No looping sound.
    let mut point = defs::default_record(location);
    point.set("marker", Val::String(Str::Index(CONTACT)))?;
    let mut locations = vec![point];
    if !held {
        let mut ray = defs::default_record(location);
        ray.set("marker", Val::text("forward"))?;
        locations.push(ray);
    }

    let mut events = Vec::new();
    for mark in marks {
        let mut parts = Vec::new();
        // 0x17a380 skips a part when its creator supplied no such point.
        for index in 0..locations.len() {
            let mut p = defs::default_record(part);
            p.set("location", Val::Int(index as i64))?;
            p.set("flags", Val::Int(0x10))?; // Skip the random distance gate in the decal arm.
            p.set("type_group", Val::Int(DECA.as_u32().into()))?;
            p.set("reference", reference(mark.clone()))?;
            p.set("radius_modifier_bounds", Val::floats(&[1.0; 2]))?;
            parts.push(p);
        }
        let mut e = defs::default_record(event);
        let duration = if held { TICK } else { 2.0 * TICK };
        e.set("duration_bounds", Val::floats(&[duration; 2]))?;
        e.set("parts", Val::Block(parts))?;
        events.push(e);
    }
    root.set("locations", Val::Block(locations))?;
    root.set("events", Val::Block(events))?;
    layer.put(defs::encode(def, key, &root, Region::Metadata)?);
    Ok(())
}

pub(super) fn install(layer: &mut Layer<'_>, reduced: bool) -> Result<()> {
    // A placed decal has a fixed radius. Share the soft annuli across
    // both sizes, easing out towards the rim. Ten two-tick intervals
    // after the initial glow, the last ring has ten ticks left to fade.
    let mut rings = Vec::new();
    if !reduced {
        for i in 0..RINGS {
            let t = i as f32 / (RINGS - 1) as f32;
            let peak = 0.20 + 0.62 * t * (1.4 - 0.4 * t);
            let extent = peak + 0.18;
            let bitmap = TagKey::new(BITM, format!(r"{ROOT}\ring_{i}"));
            layer.bitmap(bitmap.clone(), &picture(peak / extent, 0.14 / extent, 0.17 - 0.11 * t))?;
            rings.push((bitmap, extent));
        }
    }
    for kind in [Pulse::Touch, Pulse::Roll, Pulse::Skid, Pulse::Land] {
        let key = key(kind);
        let held = matches!(kind, Pulse::Roll | Pulse::Skid);
        // A held effect follows its wheel. Its successive patches leave
        // a short trail, even on a bend. Sizes are in world units.
        let (radius, ticks, opacity) = match kind {
            _ if reduced && held => (0.18, 2.0, 0.08),
            _ if reduced => (0.18, 5.0, 0.08),
            Pulse::Touch => (0.22, 12.0, 0.30),
            Pulse::Roll => (0.17, 7.0, 0.19),
            Pulse::Skid => (0.22, 10.0, 0.38),
            Pulse::Land => (0.38, 15.0, 0.36),
        };
        let glow = TagKey::new(BITM, key.path.clone());
        layer.bitmap(glow.clone(), &picture(0.0, 0.94, opacity))?;
        let mut marks = vec![decal(layer, key.path.clone(), glow, radius, ticks * TICK)?];
        // Give a new wheel contact a short run of marks even on its
        // first play. Only a looping instance repeats this sequence
        // (sim_effects::event::next_event).
        if held && !reduced {
            marks.resize(6, marks[0].clone());
        }
        if !held {
            let reach = if kind == Pulse::Land { 0.85 } else { 0.42 };
            for (i, (bitmap, extent)) in rings.iter().enumerate() {
                let path = format!(r"{}\ring_{i}", key.path);
                marks.push(decal(layer, path, bitmap.clone(), reach * extent, 10.0 * TICK)?);
            }
        }
        effect(layer, key, held, marks)?;
    }
    Ok(())
}
