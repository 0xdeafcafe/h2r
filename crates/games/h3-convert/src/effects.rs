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
//!
//! A planned particle system ([`convert_with`], [`crate::particles`]) is
//! written as a Halo 2 particle system of the event.
//!
//! Left out, named: parts of other kinds (lights, decals, contrails,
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

/// The Halo 2 groups a Halo 3 part may keep: a sound and a damage effect.
/// Every other kind is a named loss ([`lost_kind`]).
pub const KEPT_GROUPS: [&str; 2] = ["snd!", "jpt!"];

/// Why a Halo 3 part of `group` is left out.
pub fn lost_kind(group: &str) -> String {
    let what = match group {
        "ligh" => "a light: Halo 3's light layout is not Halo 2's",
        "decs" => "a decal system: Halo 2 decals are deca",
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
    let mut lights = 0;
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
                if group == "ligh" {
                    lights += 1;
                } else {
                    losses.push(format!("event {i}: {}", lost_kind(&group)));
                }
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
            set(&mut y, "type_group", Val::Int(u32::from_be_bytes(g.0).into()))?;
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
                            systems.push(particles::system_record(spec, id, duration).map_err(|e| invalid(format!("effe particle system: {e}")))?);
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
    if lights > 0 {
        losses.push(format!("{lights} light parts left out: Halo 3's light layout is not Halo 2's (no muzzle flash light)"));
    }
    if made > 0 {
        losses.push(particles::LOSSES.into());
    }
    if particles > 0 {
        losses.push(format!("{particles} particle systems left out: Halo 3's prt3 is not Halo 2's (no smoke, sparks or flash sprites)"));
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

#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;
