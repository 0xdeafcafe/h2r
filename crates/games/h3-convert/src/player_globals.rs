//! Halo 3's player globals as a Halo 2 `matg` sheet
//! (docs/games/h3/bipeds.md, "Data read from Halo 3", choice 2).
//!
//! The `matg` of a Halo 3 map holds numbers the Halo 3 biped step reads: the
//! player information (stun penalties, stun times, speeds), the player
//! control (the full-speed ramp), the falling damage and the damage table.
//! A sheet is a loose `matg` in Halo 2's layout holding only those fields,
//! like Halo 1's globals sheet (`h1_objects::globals_sheet`); a sandbox that
//! names it has them read from it. It is never in a level's closure.
//!
//! | Halo 3 | Halo 2 `matg` | Where |
//! |---|---|---|
//! | `player_control`: `seconds_to_start`, `seconds_to_full_speed`, `decay_rate`, `full_speed_multiplier` | `player_control` (`+0xf0`) | the retail fields of the same names |
//! | `falling_damage`: harmful distance, maximum distance | `+0x140`: `harmful_falling_distance`, `maximum_falling_distance` | retail |
//! | `falling_damage`: maximum velocity, damage velocity bounds | `+0x140` `+0x5c` (maximum, harmful low, harmful high) | `maximum_falling_velocity`, `harmful_falling_velocity` |
//! | `damage_table`: damage groups and their armour modifiers | `damage_table` (`+0xd0`) | retail: the table, group name, armour name and multiplier |
//! | `player_information` idle timing | `player_information` | the two idle-time bounds and skip fraction |
//! | `player_information` movement | none | the `h3` extension (`h3_walking_speed` to `h3_maximum_stun_time`) |
//! | `falling_damage`: the six damage effects | none | the extension (`h3_falling_damage` to `h3_distance_damage`), the `jpt!` converted as an item's |
//! | the Spartan's `bipd` movement numbers (jump velocity, landing times and velocities, stun duration, crouch transition velocity, slope scales and angles, adhesion, airborne reaction time, gravity scale) | none | the `h3_biped_movement` block, one element ([`MOVEMENT`]): what a biped without Halo 3's data moves by under the Halo 3 movement model (docs/games/h3/bipeds.md, "Which objects") |
//! | `grenades`: four slots (fragmentation, plasma, spike, firebomb), each a maximum count, throwing effect, pickup `eqip` and projectile | `grenades` (`+0x100`, two slots) | slots 0 and 1 in Halo 2's block (count, throwing effect, pickup, projectile); slots 2 and 3 in the `h3_grenades` extension block (docs/games/h3/weapon-sim.md, choice 4); each reference converted as a dependency ([`arsenal::convert_grenades`]) |

use std::io::{Read, Seek};

use h1_store::Refs;
use h3_map::biped::{Biped, Globals};
use h3_map::resource::MapSet;
use h3_map::{FourCc, TagId as H3Id};
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Record, Val};
use tags::repo::TagKey;

use crate::objects::{Object, Out, h3_key};
use crate::{Result, arsenal, invalid};


/// The six damage effects of Halo 3's falling damage, in the order the
/// extension names them: (Halo 2 extension field, Halo 3 field).
pub const FALLING_EFFECTS: [(&str, &str); 6] = [
    ("h3_falling_damage", "falling_damage"),
    ("h3_jumping_damage", "jumping_damage"),
    ("h3_soft_landing_damage", "soft_landing_damage"),
    ("h3_hard_landing_damage", "hard_landing_damage"),
    ("h3_script_damage", "script_damage"),
    ("h3_distance_damage", "distance_damage"),
];

/// The floats of the `h3_biped_movement` element, in the block's order
/// (`sim_objects::steps::MovementTable::NAMES`): the field names, which are
/// the `bipd`'s, and the Spartan's value of each.
pub fn movement(b: &Biped) -> [(&'static str, f32); 16] {
    [
        ("jump_velocity", b.jump_velocity),
        ("maximum_soft_landing_time", b.maximum_soft_landing_time),
        ("maximum_hard_landing_time", b.maximum_hard_landing_time),
        ("minimum_soft_landing_velocity", b.minimum_soft_landing_velocity),
        ("minimum_hard_landing_velocity", b.minimum_hard_landing_velocity),
        ("maximum_hard_landing_velocity", b.maximum_hard_landing_velocity),
        ("stun_duration", b.stun_duration),
        ("crouch_transition_velocity", b.crouch_transition_velocity),
        ("downhill_velocity_scale", b.downhill_velocity_scale),
        ("uphill_velocity_scale", b.uphill_velocity_scale),
        ("negative_sine_downhill_falloff_angle", b.negative_sine_downhill_falloff_angle),
        ("sine_uphill_falloff_angle", b.sine_uphill_falloff_angle),
        ("sine_uphill_cutoff_angle", b.sine_uphill_cutoff_angle),
        ("ground_adhesion_velocity_scale", b.ground_adhesion_velocity_scale),
        ("airborne_reaction_time_scale", b.airborne_reaction_time_scale),
        ("gravity_scale", b.gravity_scale),
    ]
}

/// One grenade slot of the globals as the sheet writes it: the Halo 3
/// maximum count and the keys of the converted tags the slot names.
#[derive(Debug, Clone, Default)]
pub struct GrenadeSheet {
    /// `maximum_count`.
    pub maximum_count: i64,
    /// The converted throwing effect, the pickup equipment and the projectile.
    pub keys: arsenal::GrenadeKeys,
}

/// The converted globals layout shared by the sheet writer and movement reader.
pub fn matg() -> &'static tags::defs::StructDef {
    Defs::builtin().group(FourCC(*b"matg")).expect("a Halo 2 definition")
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| invalid(format!("matg {path}: {e}")))
}

/// The `matg` sheet record of `g`: `effects` are the converted `jpt!` of
/// the six falling damage references (`None` for a null reference or one
/// that did not convert), `grenades` the grenade table's slots in order
/// (slots 0 and 1 also fill Halo 2's `grenades` block), and `name` resolves
/// a string id.
pub fn sheet_record(
    g: &Globals,
    effects: &[Option<TagKey>; 6],
    grenades: &[GrenadeSheet],
    spartan: Option<&Biped>,
    refs: &mut Refs,
    name: &dyn Fn(u32) -> String,
) -> Result<Record> {
    let d = matg();
    let mut r = defs::default_record(d);

    let c = &g.player_control;
    let mut e = defs::default_record(d.child("player_control").expect("matg player control"));
    set(&mut e, "seconds_to_start", Val::Float(c.seconds_to_start))?;
    set(&mut e, "seconds_to_full_speed", Val::Float(c.seconds_to_full_speed))?;
    set(&mut e, "decay_rate", Val::Float(c.decay_rate))?;
    set(&mut e, "full_speed_multiplier", Val::Float(c.full_speed_multiplier))?;
    set(&mut r, "player_control", Val::Block(vec![e]))?;

    let f = &g.falling_damage;
    let mut e = defs::default_record(d.child("falling_damage").expect("matg falling damage"));
    set(&mut e, "harmful_falling_distance", Val::floats(&[f.harmful_falling_distance.0, f.harmful_falling_distance.1]))?;
    set(&mut e, "maximum_falling_distance", Val::Float(f.maximum_falling_distance))?;
    set(&mut e, "maximum_falling_velocity", Val::Float(f.maximum_falling_velocity))?;
    set(&mut e, "harmful_falling_velocity", Val::floats(&[f.damage_velocity_bounds.0, f.damage_velocity_bounds.1]))?;
    set(&mut r, "falling_damage", Val::Block(vec![e]))?;

    let td = d.child("damage_table").expect("matg damage table");
    let gd = d.child("damage_table.damage_groups").expect("matg damage groups");
    let md = d.child("damage_table.damage_groups.armor_modifiers").expect("matg armour modifiers");
    let mut tables = Vec::new();
    for table in &g.damage_tables {
        let mut groups = Vec::new();
        for group in table {
            let mut modifiers = Vec::new();
            for (armor, multiplier) in &group.armor_modifiers {
                let mut m = defs::default_record(md);
                set(&mut m, "name", Val::text(&name(*armor)))?;
                set(&mut m, "damage_multiplier", Val::Float(*multiplier))?;
                modifiers.push(m);
            }
            let mut x = defs::default_record(gd);
            set(&mut x, "name", Val::text(&name(group.name)))?;
            set(&mut x, "armor_modifiers", Val::Block(modifiers))?;
            groups.push(x);
        }
        let mut t = defs::default_record(td);
        set(&mut t, "damage_groups", Val::Block(groups))?;
        tables.push(t);
    }
    set(&mut r, "damage_table", Val::Block(tables))?;

    let p = &g.player_information;
    // The Xbox idle-to-posing transition reads the level's player row
    // directly (0x1674cb..0x167566), even with a separate movement tag.
    let mut info = defs::default_record(d.child("player_information").expect("matg player information"));
    let (min, max) = p.first_person_idle_time;
    set(&mut info, "first_person_idle_time", Val::floats(&[min, max]))?;
    set(&mut info, "first_person_skip_fraction", Val::Float(p.first_person_skip_fraction))?;
    set(&mut r, "player_information", Val::Block(vec![info]))?;

    for (path, v) in [
        ("h3_walking_speed", p.walking_speed),
        ("h3_run_forward", p.run_forward),
        ("h3_run_backward", p.run_backward),
        ("h3_run_sideways", p.run_sideways),
        ("h3_run_acceleration", p.run_acceleration),
        ("h3_sneak_forward", p.sneak_forward),
        ("h3_sneak_backward", p.sneak_backward),
        ("h3_sneak_sideways", p.sneak_sideways),
        ("h3_sneak_acceleration", p.sneak_acceleration),
        ("h3_airborne_acceleration", p.airborne_acceleration),
        ("h3_stun_movement_penalty", p.stun_movement_penalty),
        ("h3_stun_turning_penalty", p.stun_turning_penalty),
        ("h3_stun_jumping_penalty", p.stun_jumping_penalty),
        ("h3_minimum_stun_time", p.minimum_stun_time),
        ("h3_maximum_stun_time", p.maximum_stun_time),
    ] {
        set(&mut r, path, Val::Float(v))?;
    }
    for ((path, _), key) in FALLING_EFFECTS.iter().zip(effects) {
        let id = key.as_ref().map_or(TagId::NULL, |k| refs.id(k));
        set(&mut r, path, Val::tag(FourCC(*b"jpt!"), id))?;
    }

    // The grenade table: Halo 2's block holds slots 0 and 1 (count, throwing effect, pickup and
    // projectile, as Halo 2's throw reads them); the extension holds only the slots past it, 2
    // and 3.
    let id_of = |k: &Option<TagKey>, refs: &mut Refs| k.as_ref().map_or(TagId::NULL, |k| refs.id(k));
    let hd = d.child("h3_grenades").expect("matg h3 grenades");
    let rd = d.child("grenades").expect("matg grenades");
    let mut all = Vec::new();
    let mut retail = Vec::new();
    for (k, slot) in grenades.iter().take(4).enumerate() {
        let mut x = defs::default_record(if k < 2 { rd } else { hd });
        set(&mut x, "maximum_count", Val::Int(slot.maximum_count))?;
        let id = id_of(&slot.keys.throwing_effect, refs);
        set(&mut x, "throwing_effect", Val::tag(FourCC(*b"effe"), id))?;
        let id = id_of(&slot.keys.equipment, refs);
        set(&mut x, "equipment", Val::tag(FourCC(*b"eqip"), id))?;
        let id = id_of(&slot.keys.projectile, refs);
        set(&mut x, "projectile", Val::tag(FourCC(*b"proj"), id))?;
        if k < 2 { retail.push(x) } else { all.push(x) }
    }
    if let Some(b) = spartan {
        let mut e = defs::default_record(d.child("h3_biped_movement").expect("matg h3 biped movement"));
        for (path, v) in movement(b) {
            set(&mut e, path, Val::Float(v))?;
        }
        set(&mut r, "h3_biped_movement", Val::Block(vec![e]))?;
    }
    set(&mut r, "grenades", Val::Block(retail))?;
    set(&mut r, "h3_grenades", Val::Block(all))?;
    Ok(r)
}

/// The sheet of `set`'s `matg`: the `jpt!` of its falling damage as an
/// item's damage effects are converted, and the `matg` itself under
/// `<prefix><path>` (Halo 3's own path, `globals\globals`). The sheet is the
/// last tag. An error when the map has no `matg` or its player blocks do
/// not read.
pub fn convert_globals<R: Read + Seek>(set: &mut MapSet<R>, prefix: &str, halo2: &[String]) -> Result<Object> {
    convert_globals_with_particles(set, prefix, halo2, None)
}

/// [`convert_globals`], converting the particle systems of the effects it
/// reaches on Halo 2's compiled particle stems `particles`
/// (`h1_objects::particles::particle_shaders`): with `None` they are left
/// out, named.
pub fn convert_globals_with_particles<R: Read + Seek>(
    set: &mut MapSet<R>,
    prefix: &str,
    halo2: &[String],
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) -> Result<Object> {
    convert_globals_with(set, prefix, halo2, None, particles)
}

/// [`convert_globals_with_particles`], storing the sounds the throwing
/// effects and damage effects name through `sounds`
/// ([`arsenal::Sounds`]): with `None` those parts are left out, named.
pub fn convert_globals_with<R: Read + Seek>(
    set: &mut MapSet<R>,
    prefix: &str,
    halo2: &[String],
    mut sounds: Option<&mut arsenal::Sounds<'_, R>>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) -> Result<Object> {
    let id = set.main.singleton(FourCc::new("matg").expect("fourcc"))?;
    let key = h3_key(&set.main, id, prefix)?;
    let g = h3_map::biped::read_globals(&mut set.main)?;

    let f = &g.falling_damage;
    let named: [H3Id; 6] =
        [f.falling_damage, f.jumping_damage, f.soft_landing_damage, f.hard_landing_damage, f.script_damage, f.distance_damage];
    let grenades = h3_map::weapon::read_grenades(&mut set.main)?;
    let jpt = FourCc::new("jpt!").expect("fourcc");
    let wanted: Vec<(FourCc, H3Id)> = named.iter().filter(|id| !id.is_none()).map(|id| (jpt, *id)).collect();
    let converted = arsenal::convert_refs(set, prefix, halo2, sounds.as_deref_mut(), &key, &wanted, particles);
    let mut keys: [Option<TagKey>; 6] = Default::default();
    let mut next = converted.keys.iter();
    for (slot, id) in keys.iter_mut().zip(&named) {
        if !id.is_none() {
            *slot = next.next().cloned().flatten();
        }
    }

    let dependencies = arsenal::convert_grenades(set, prefix, halo2, sounds, &key, &grenades.slots, particles);
    let table: Vec<GrenadeSheet> = grenades
        .slots
        .iter()
        .zip(&dependencies.slots)
        .map(|(slot, keys)| GrenadeSheet { maximum_count: slot.maximum_count, keys: keys.clone() })
        .collect();

    let mut movement_loss: Option<String> = None;
    let mut refs = Refs::new();
    // The Spartan's movement numbers: the match's table for a biped without
    // Halo 3's data. A map without the Spartan has none, and says so.
    let spartan = match crate::characters::spartan_numbers(set) {
        Ok(b) => Some(b),
        Err(e) => {
            movement_loss = Some(format!("no movement table: the Spartan's bipd did not read ({e}); a biped without Halo 3's data is a named gap under the Halo 3 model"));
            None
        }
    };
    let m = &set.main;
    let name = |sid: u32| if sid == 0 { String::new() } else { m.string_id(sid).unwrap_or("").to_owned() };
    let r = sheet_record(&g, &keys, &table, spartan.as_ref(), &mut refs, &name)?;
    let root = defs::to_built_as(matg(), &r, tags::repo::TagFormat::Halo3, &mut |_| None).map_err(|e| invalid(e.to_string()))?;

    let mut tags = converted.tags;
    tags.extend(dependencies.tags);
    tags.push(Out { key: key.clone(), root, raw: Vec::new(), refs });
    let mut losses = converted.losses;
    losses.extend(dependencies.losses);
    if let Some(why) = movement_loss {
        losses.push((key.clone(), why));
    }
    losses.push((
        key.clone(),
        "a sheet: only the player information, player control, falling damage, damage table, grenade table and the Spartan's movement table are in it; every other field is zero"
            .to_owned(),
    ));
    let mut materials = converted.materials;
    materials.extend(dependencies.materials);
    Ok(Object { key, tags, materials, losses })
}

#[cfg(test)]
#[path = "player_globals_tests.rs"]
mod tests;
