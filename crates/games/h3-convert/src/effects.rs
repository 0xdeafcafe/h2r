//! Halo 3 effects (`effe`) as Halo 2 effects: the parts Halo 2 can play
//! from Halo 3's own data, every other part named (docs/games/h3/weapons.md,
//! "Effects and sounds").
//!
//! | Halo 3 `effe` (`h3_map` `defs/effe.txt`) | Halo 2 `effe` (`tags::defs` `effe.txt`) |
//! |---|---|
//! | `loop_start_event_index` | `loop_start_event` |
//! | `locations` marker names | `locations` `marker` |
//! | event skip fraction, delay and duration bounds | the same |
//! | a part naming a `snd!` | a part of type `snd!` naming the stored sound ([`Part::Kept`]) |
//! | a part naming a `jpt!` | a part of type `jpt!` naming the converted damage effect |
//! | part environment, location, velocity, cone, angular velocity, radius modifier, scale bits | the same fields |
//! | a part naming a `ligh` | a part of type `ligh` naming the converted light ([`light`]) |
//! | a part naming a `decs` | a part of type `deca` naming the converted decal ([`decal`]) |
//! | a part naming a `proj` | a part of type `obje` naming the converted projectile (a firebomb's sibling projectiles) |
//!
//! A planned particle system ([`convert_with`], [`crate::particles`]) is
//! written as a Halo 2 particle system of the event.
//!
//! Left out, named: parts of other kinds (contrails,
//! particles' objects, light volumes, beams, screen effects, shield
//! impacts, water ripples, lens flares), particle systems when none are
//! planned (Halo 3's `prt3` is not Halo 2's), accelerations (they move particles only), the
//! looping sound, conical distribution and Halo 3's part flags. An effect
//! with no part Halo 2 plays is not written ([`Effect::parts`] is 0): the
//! slot that names it stays empty.

use h3_map::tag::Struct;
use h3_map::{FourCc, TagId as H3Id};
use h1_store::Refs;
use map::FourCC;
use map::build::Block;
use tags::defs::{self, Defs, Record, StructDef, Val};
use tags::repo::TagKey;

use crate::{Result, invalid, particles};

/// What became of one part's tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Kept: the Halo 2 group and the converted tag's key.
    Kept(FourCC, TagKey),
    /// Left out, and why.
    Lost(String),
}

/// A converted effect.
#[derive(Debug, Clone)]
pub struct Effect {
    pub root: Block,
    pub refs: Refs,
    /// The parts written, over every event.
    pub parts: usize,
    /// What the effect does not carry.
    pub losses: Vec<String>,
}

/// The Halo 3 groups a part may keep: a sound, a damage effect, a light, a
/// decal system (written as a part of type `deca`, [`decal`]) and a
/// projectile (a part of type `obje`, [`type_group`]). Every other kind is a
/// named loss ([`lost_kind`]).
pub const KEPT_GROUPS: [&str; 5] = ["snd!", "jpt!", "ligh", "decs", "proj"];

/// A Halo 2 part's `type_group` for the kept group `g`: an object (a
/// projectile) is `obje` with its own group in the reference; every other
/// part names its group (docs/formats/tags/effects.md, part `+8`).
pub fn type_group(g: FourCC) -> FourCC {
    if g.0 == *b"proj" { FourCC(*b"obje") } else { g }
}

/// Why a Halo 3 part of `group` is left out.
pub fn lost_kind(group: &str) -> String {
    let what = match group {
        "ligh" => "a light",
        "decs" => "a decal system",
        "cntl" => "a contrail system: Halo 3's is not Halo 2's cont",
        "ltvl" => "a light volume system",
        "beam" => "a beam system",
        "sefc" => "an area screen effect",
        "shit" => "a shield impact",
        "rwrd" => "a render water ripple",
        "lens" => "a lens flare",
        "char" => "a character",
        _ => "an object or a kind Halo 2's effect parts do not take",
    };
    format!("part {group} left out: {what}")
}

fn h2_def() -> &'static StructDef {
    Defs::builtin().group(FourCC(*b"effe")).expect("a Halo 2 effe definition")
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| invalid(format!("effe {path}: {e}")))
}

fn floats2(s: &Struct, name: &str) -> [f32; 2] {
    let f = s.floats(name).unwrap_or(&[]);
    [f.first().copied().unwrap_or(0.0), f.get(1).copied().unwrap_or(0.0)]
}

/// Converts the Halo 3 effect `s` (its typed root). `markers` are its
/// locations' marker names, in order (string ids resolved by the caller);
/// `part` converts the tag a part names, by group, or says why not.
pub fn convert(s: &Struct, markers: &[String], part: &mut dyn FnMut(FourCc, H3Id) -> Part) -> Result<Effect> {
    convert_with(s, markers, part, None)
}

/// [`convert`], with each event's particle systems planned
/// ([`particles::Planned`], per event, per system, in the effect's order):
/// a planned system is written as a Halo 2 particle system, one left out
/// is named. With `None` every particle system is left out, counted.
pub fn convert_with(
    s: &Struct,
    markers: &[String],
    part: &mut dyn FnMut(FourCc, H3Id) -> Part,
    planned: Option<&particles::Planned>,
) -> Result<Effect> {
    let d = h2_def();
    let mut r = defs::default_record(d);
    let mut losses = Vec::new();
    let mut refs = Refs::new();
    set(&mut r, "loop_start_event", Val::Int(s.int("loop_start_event_index").unwrap_or(-1)))?;
    let ld = d.child("locations").expect("effe locations");
    let mut locations = Vec::new();
    for m in markers {
        let mut x = defs::default_record(ld);
        set(&mut x, "marker", Val::text(m))?;
        locations.push(x);
    }
    set(&mut r, "locations", Val::Block(locations))?;
    let ed = d.child("events").expect("effe events");
    let pd = d.child("events.parts").expect("effe parts");
    let mut events = Vec::new();
    let mut kept = 0;
    let mut particles = 0;
    let mut made = 0;
    for (i, e) in s.block("events").unwrap_or_default().iter().enumerate() {
        let mut x = defs::default_record(ed);
        set(&mut x, "skip_fraction", Val::Float(e.float("skip_fraction").unwrap_or(0.0)))?;
        set(&mut x, "delay_bounds", Val::floats(&floats2(e, "delay_bounds")))?;
        set(&mut x, "duration_bounds", Val::floats(&floats2(e, "duration_bounds")))?;
        let mut parts = Vec::new();
        for p in e.block("parts").unwrap_or_default() {
            let Some(t) = p.tag_ref("type").filter(|t| !t.datum.is_none()) else { continue };
            let group = t.group.to_string();
            if !KEPT_GROUPS.contains(&group.as_str()) {
                losses.push(format!("event {i}: {}", lost_kind(&group)));
                continue;
            }
            let (g, key) = match part(t.group, t.datum) {
                Part::Kept(g, k) => (g, k),
                Part::Lost(why) => {
                    losses.push(format!("event {i}: part {group}: {why}"));
                    continue;
                }
            };
            let mut y = defs::default_record(pd);
            set(&mut y, "create_in", Val::Int(p.int("create_in").unwrap_or(0)))?;
            set(&mut y, "location", Val::Int(p.int("location_index").unwrap_or(0)))?;
            set(&mut y, "type_group", Val::Int(u32::from_be_bytes(type_group(g).0).into()))?;
            set(&mut y, "reference", Val::tag(g, refs.id(&key)))?;
            set(&mut y, "velocity_bounds", Val::floats(&floats2(p, "velocity_bounds")))?;
            set(&mut y, "velocity_cone_angle", Val::Float(p.float("velocity_cone_angle").unwrap_or(0.0)))?;
            set(&mut y, "angular_velocity_bounds", Val::floats(&floats2(p, "angular_velocity_bounds")))?;
            set(&mut y, "radius_modifier_bounds", Val::floats(&floats2(p, "radius_modifier_bounds")))?;
            // Bits 0 to 5 name the same scaled values in both games.
            set(&mut y, "a_scales", Val::Int(p.int("a_scales_values").unwrap_or(0) & 0x3f))?;
            set(&mut y, "b_scales", Val::Int(p.int("b_scales_values").unwrap_or(0) & 0x3f))?;
            parts.push(y);
        }
        kept += parts.len();
        let count = e.block("particle_systems").map_or(0, <[Struct]>::len);
        let mut systems = Vec::new();
        match planned.and_then(|p| p.get(i)) {
            None => particles += count,
            Some(plan) => {
                let duration = (floats2(e, "duration_bounds")[0] + floats2(e, "duration_bounds")[1]) * 0.5;
                for (j, one) in plan.iter().enumerate() {
                    match one {
                        Ok(spec) => {
                            let id = refs.id(&spec.prt3);
                            let movement = spec.movement.as_ref().map(|k| refs.id(k));
                            systems.push(particles::system_record(spec, id, movement, duration).map_err(|e| invalid(format!("effe particle system: {e}")))?);
                        }
                        Err(why) => losses.push(format!("event {i}: particle system {j} left out: {why}")),
                    }
                }
            }
        }
        if !systems.is_empty() {
            if floats2(e, "duration_bounds")[1] < h1_objects::particles::TICK {
                set(&mut x, "duration_bounds", Val::floats(&[h1_objects::particles::TICK; 2]))?;
            }
            kept += systems.len();
            made += systems.len();
            set(&mut x, "particle_systems", Val::Block(systems))?;
        }
        set(&mut x, "parts", Val::Block(parts))?;
        events.push(x);
    }
    if made > 0 {
        losses.push(particles::LOSSES.into());
    }
    if particles > 0 {
        losses.push(format!("{particles} particle systems left out: no Halo 2 particle stems were given to convert Halo 3's prt3 on (no smoke, sparks or flash sprites)"));
    }
    if s.tag_ref("looping_sound").is_some_and(|t| !t.datum.is_none()) {
        losses.push("looping sound left out".into());
    }
    if s.block("conical_distribution").is_some_and(|b| !b.is_empty()) {
        losses.push("conical distribution left out".into());
    }
    set(&mut r, "events", Val::Block(events))?;
    let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok(Effect { root, refs, parts: kept, losses })
}

/// A converted decal.
#[derive(Debug, Clone)]
pub struct Decal {
    pub root: Block,
    /// The stand-in of the bitmap's key.
    pub refs: Refs,
    pub losses: Vec<String>,
}

/// A decal a system with no lifespan lives for, seconds (Halo 2's usual).
pub const DECAL_LIFETIME: f32 = 30.0;
/// How many decals of one kind overlap when the system says none.
pub const DECAL_OVERLAP: i32 = 4;

fn middle(f: [f32; 2]) -> f32 {
    0.5 * (f[0] + f[1])
}

/// Converts the Halo 3 decal system `s` (its typed root) to a Halo 2 `deca`
/// drawing the bitmap `bitmap` (the stored `halo3\<path>.bitm`, the render
/// method's `base_map`, as [`crate::particles`] names it): the first
/// `decal_system` element's radius range, lifespan range and decay range
/// as the radius, lifetime and decay bounds, `maximum_overlapping` as the
/// overlap, white tint. Halo 2's `deca` draws the bitmap alone: the render
/// method (blend, shader parameters), the clamp and cull angles, the
/// distance fade and further elements are named losses.
pub fn decal(s: &Struct, bitmap: &TagKey) -> Result<Decal> {
    let d = Defs::builtin().group(FourCC(*b"deca")).expect("a Halo 2 deca definition");
    let mut r = defs::default_record(d);
    let mut refs = Refs::new();
    let systems = s.block("decal_system").unwrap_or_default();
    let first = systems.first().ok_or_else(|| invalid("decs: no decal_system element"))?;
    let mut losses = Vec::new();
    if systems.len() > 1 {
        losses.push(format!("{} more decal_system element(s): only the first is drawn", systems.len() - 1));
    }
    let radius = floats2(first, "radius");
    let lifespan = floats2(first, "lifespan");
    let decay = floats2(first, "decay_time");
    let lifespan = if lifespan[1] > 0.0 { lifespan } else { [DECAL_LIFETIME; 2] };
    let overlap = s.int("maximum_overlapping").unwrap_or(0);
    set(&mut r, "max_overlapping", Val::Int(if overlap > 0 { overlap } else { i64::from(DECAL_OVERLAP) }))?;
    set(&mut r, "radius", Val::floats(&radius))?;
    set(&mut r, "colour_lower", Val::floats(&[1.0; 3]))?;
    set(&mut r, "colour_upper", Val::floats(&[1.0; 3]))?;
    set(&mut r, "lifetime_bounds", Val::floats(&lifespan))?;
    set(&mut r, "decay_time_bounds", Val::floats(&decay))?;
    set(&mut r, "maximum_sprite_extent", Val::Float(16.0))?;
    set(&mut r, "bitmap", Val::tag(FourCC(*b"bitm"), refs.id(bitmap)))?;
    if middle(radius) <= 0.0 {
        losses.push("radius 0: the decal is not visible".into());
    }
    losses.push("decal render method (blend mode, tint and shader parameters), clamp and cull angles and distance fade: Halo 2's deca draws the bitmap with its own blend".into());
    let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok(Decal { root, refs, losses })
}

/// Halo 3 colour function bytes as a colour: the function's first colour
/// word (`+4`, alpha red green blue), or `None` when it is absent or black.
/// Not verified against a retail light (docs/games/h3/weapons.md, "Not verified").
pub fn function_colour(bytes: &[u8]) -> Option<[f32; 3]> {
    let w = bytes.get(4..8)?;
    let c = [w[1], w[2], w[3]];
    (c != [0, 0, 0]).then(|| c.map(|x| f32::from(x) / 255.0))
}

/// The colour a light with no readable colour function takes: a warm white.
pub const DEFAULT_LIGHT_COLOUR: [f32; 3] = [1.0, 0.85, 0.6];

/// A converted light.
#[derive(Debug, Clone)]
pub struct Light {
    pub root: Block,
    pub losses: Vec<String>,
}

/// Converts the Halo 3 light `s` (its typed root) to a Halo 2 `ligh`: its
/// shape (sphere, or a frustum as Halo 2's projected cone), reach as the
/// radius, the colour function's colour as both diffuse colours and the
/// specular ones, and the destroy-after time as the duration. The gel,
/// the lens flare and the intensity function are named losses.
pub fn light(s: &Struct) -> Result<Light> {
    let d = Defs::builtin().group(FourCC(*b"ligh")).expect("a Halo 2 ligh definition");
    let mut r = defs::default_record(d);
    let mut losses = Vec::new();
    let reach = s.float("maximum_distance").unwrap_or(0.0);
    let frustum = s.int("type").unwrap_or(0) == 1;
    let kind = if frustum { 2 } else { 0 };
    let kind = match r.at("kind") {
        Some(Val::Enum(_)) => Val::Enum(kind),
        _ => Val::Int(kind.into()),
    };
    set(&mut r, "kind", kind)?;
    set(&mut r, "radius", Val::Float(reach))?;
    set(&mut r, "specular_radius", Val::Float(reach))?;
    if frustum {
        set(&mut r, "near_width", Val::Float(s.float("frustum_near_width").unwrap_or(0.0)))?;
        set(&mut r, "height_stretch", Val::Float(s.float("frustum_height_scale").unwrap_or(0.0)))?;
        set(&mut r, "field_of_view", Val::Float(s.float("frustum_field_of_view").unwrap_or(0.0)))?;
        set(&mut r, "cutoff_distance", Val::Float(reach))?;
    }
    let colour = s.data("function").and_then(|f| function_colour(&f.data));
    if colour.is_none() {
        losses.push("light colour function not readable: a warm white".to_owned());
    }
    let c = colour.unwrap_or(DEFAULT_LIGHT_COLOUR);
    for name in ["diffuse_colour_lower", "diffuse_colour_upper", "specular_colour_lower", "specular_colour_upper"] {
        set(&mut r, name, Val::floats(&c))?;
    }
    set(&mut r, "brightness", Val::floats(&[1.0, 1.0]))?;
    set(&mut r, "duration", Val::Float(s.float("destroy_light_after").unwrap_or(0.0)))?;
    if s.tag_ref("gel_bitmap").is_some_and(|t| !t.datum.is_none()) {
        losses.push("gel bitmap left out".into());
    }
    if s.tag_ref("lens_flare").is_some_and(|t| !t.datum.is_none()) {
        losses.push("lens flare left out".into());
    }
    if s.data("intensity_function").is_some_and(|f| !f.data.is_empty()) {
        losses.push("intensity function left out: constant brightness 1".into());
    }
    let root = defs::to_built(d, &r, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
    Ok(Light { root, losses })
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;
