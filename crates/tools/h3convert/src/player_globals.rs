//! Halo 3's player globals as a Halo 2 `matg` sheet
//! (docs/rewrites/h3-bipeds.md, "Data read from Halo 3", choice 2).
//!
//! The `matg` of a Halo 3 map holds numbers the Halo 3 biped step reads: the
//! player information (stun penalties, stun times, speeds), the player
//! control (the full-speed ramp), the falling damage and the damage table.
//! A sheet is a loose `matg` in Halo 2's layout holding only those fields,
//! like Halo 1's globals sheet (`h1objects::globals_sheet`); a sandbox that
//! names it has them read from it. It is never in a level's closure.
//!
//! | Halo 3 | Halo 2 `matg` | Where |
//! |---|---|---|
//! | `player_control`: `seconds_to_start`, `seconds_to_full_speed`, `decay_rate`, `full_speed_multiplier` | `player_control` (`+0xf0`) | the retail fields of the same names |
//! | `falling_damage`: harmful distance, maximum distance | `+0x140`: `harmful_falling_distance`, `maximum_falling_distance` | retail |
//! | `falling_damage`: maximum velocity, damage velocity bounds | `+0x140` `+0x5c` (maximum, harmful low, harmful high) | retail, the floats of `@0x4c` |
//! | `damage_table`: damage groups and their armour modifiers | `damage_table` (`+0xd0`) | retail: the table, group name, armour name and multiplier |
//! | `player_information` | none | the `h3` extension (`h3_walking_speed` to `h3_maximum_stun_time`) |
//! | `falling_damage`: the six damage effects | none | the extension (`h3_falling_damage` to `h3_distance_damage`), the `jpt!` converted as an item's |

use std::io::{Read, Seek};

use h1store::Refs;
use h3map::biped::Globals;
use h3map::resource::MapSet;
use h3map::{FourCc, TagId as H3Id};
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Record, Val};
use tags::repo::TagKey;

use crate::objects::{Object, Out, h3_key};
use crate::{Result, arsenal, invalid};

/// The offset of the three fall speeds in the `+0x140` block's `@0x4c`
/// bytes: `+0x5c`, `0x10` into the unnamed `0x1c` bytes at `+0x4c`.
pub const FALL_SPEEDS: usize = 0x10;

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

fn matg() -> &'static tags::defs::StructDef {
    Defs::builtin().group(FourCC(*b"matg")).expect("a Halo 2 definition")
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| invalid(format!("matg {path}: {e}")))
}

/// The `matg` sheet record of `g`: `effects` are the converted `jpt!` of
/// the six falling damage references (`None` for a null reference or one
/// that did not convert), and `name` resolves a string id.
pub fn sheet_record(
    g: &Globals,
    effects: &[Option<TagKey>; 6],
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
    let mut e = defs::default_record(d.child("block_140").expect("matg falling damage"));
    set(&mut e, "harmful_falling_distance", Val::floats(&[f.harmful_falling_distance.0, f.harmful_falling_distance.1]))?;
    set(&mut e, "maximum_falling_distance", Val::Float(f.maximum_falling_distance))?;
    let mut speeds = vec![0u8; 0x1c];
    for (k, v) in [f.maximum_falling_velocity, f.damage_velocity_bounds.0, f.damage_velocity_bounds.1].into_iter().enumerate() {
        speeds[FALL_SPEEDS + 4 * k..FALL_SPEEDS + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
    }
    set(&mut e, "@0x4c", Val::Bytes(speeds))?;
    set(&mut r, "block_140", Val::Block(vec![e]))?;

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
    Ok(r)
}

/// The sheet of `set`'s `matg`: the `jpt!` of its falling damage as an
/// item's damage effects are converted, and the `matg` itself under
/// `<prefix><path>` (Halo 3's own path, `globals\globals`). The sheet is the
/// last tag. An error when the map has no `matg` or its player blocks do
/// not read.
pub fn convert_globals<R: Read + Seek>(set: &mut MapSet<R>, prefix: &str, halo2: &[String]) -> Result<Object> {
    let id = set.main.singleton(FourCc::new("matg").expect("fourcc"))?;
    let key = h3_key(&set.main, id, prefix)?;
    let g = h3map::biped::read_globals(&mut set.main)?;

    let f = &g.falling_damage;
    let named: [H3Id; 6] =
        [f.falling_damage, f.jumping_damage, f.soft_landing_damage, f.hard_landing_damage, f.script_damage, f.distance_damage];
    let jpt = FourCc::new("jpt!").expect("fourcc");
    let wanted: Vec<(FourCc, H3Id)> = named.iter().filter(|id| !id.is_none()).map(|id| (jpt, *id)).collect();
    let converted = arsenal::convert_refs(set, prefix, halo2, None, &key, &wanted);
    let mut keys: [Option<TagKey>; 6] = Default::default();
    let mut next = converted.keys.iter();
    for (slot, id) in keys.iter_mut().zip(&named) {
        if !id.is_none() {
            *slot = next.next().cloned().flatten();
        }
    }

    let m = &set.main;
    let name = |sid: u32| if sid == 0 { String::new() } else { m.string_id(sid).unwrap_or("").to_owned() };
    let mut refs = Refs::new();
    let r = sheet_record(&g, &keys, &mut refs, &name)?;
    let root = defs::to_built_as(matg(), &r, tags::repo::TagFormat::Halo3, &mut |_| None).map_err(|e| invalid(e.to_string()))?;

    let mut tags = converted.tags;
    tags.push(Out { key: key.clone(), root, raw: Vec::new(), refs });
    let mut losses = converted.losses;
    losses.push((
        key.clone(),
        "a sheet: only the player information, player control, falling damage and damage table are in it; every other field is zero"
            .to_owned(),
    ));
    Ok(Object { key, tags, materials: Default::default(), losses })
}

#[cfg(test)]
#[path = "player_globals_tests.rs"]
mod tests;
