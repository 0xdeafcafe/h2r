//! The numbers Halo 3's weapon kinds read, from a retail map's tags.
//!
//! Three readers over the typed tags of [`crate::def`]: [`Weapon`] from a
//! `weap` (its triggers and barrels with the Halo 3 fields Halo 2's lack),
//! [`Projectile`] from a `proj` (the spike grenade, firebomb and conical
//! spread blocks) and [`Grenades`] from the `matg` (the four grenade slots).
//! Each field is read under its definition's name and keeps the unit the tag
//! stores (angles in radians, times in seconds). `docs/games/h3/weapon-sim.md`
//! says what writes each one into the converted tag's extension and what reads
//! it.

use std::io::{Read, Seek};

use crate::biped::{Fields, check_group};
use crate::tag::Tag;
use crate::{FourCc, H3Map, Result, TagId};

/// One trigger of a `new_triggers` block (`0x90` bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Trigger {
    /// `behavior` (`+0x6`): 0 spew, 1 latch, 2 latch autofire, 3 charge,
    /// 4 latch zoom, 5 latch rocket launcher, 6 spew charge, 7 sword charge.
    pub behavior: u32,
    /// `charging_time` (`+0x1c`), seconds.
    pub charging_time: f32,
    /// `charged_time` (`+0x20`), seconds.
    pub charged_time: f32,
    /// `overcharged_action` (`+0x24`): 0 none, 1 explode, 2 discharge.
    pub overcharged_action: u32,
    /// `cancelled_trigger_throw` (`+0x26`).
    pub cancelled_trigger_throw: i64,
    /// `spew_time` (`+0x2c`), seconds.
    pub spew_time: f32,
    /// `charging_continuous_damage_response` (`+0x50`), a damage response (`drdf`).
    pub charging_continuous_damage_response: TagId,
    /// `charged_drain_rate` (`+0x60`), per second.
    pub charged_drain_rate: f32,
    /// `discharge_effect` (`+0x64`), an `effe`.
    pub discharge_effect: TagId,
    /// `discharge_damage_effect` (`+0x74`), a `jpt!`.
    pub discharge_damage_effect: TagId,
    /// `lock_on_hold_time` (`+0x84`), seconds.
    pub lock_on_hold_time: f32,
    /// `lock_on_acquire_time` (`+0x88`), seconds.
    pub lock_on_acquire_time: f32,
    /// `lock_on_grace_time` (`+0x8c`), seconds.
    pub lock_on_grace_time: f32,
}

/// One barrel of a `barrels` block (`0x134` bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Barrel {
    /// `flags` (`+0x0`): Halo 3's bits above 13 are `can_fire_at_maximum_age`,
    /// `use_1_firing_effect_per_burst`, `ignore_tracked_object` and
    /// `beam_follows_child_marker`.
    pub flags: u32,
    /// `minimum_error_look_pitch_rate` (`+0x48`), radians a second.
    pub minimum_error_look_pitch_rate: f32,
    /// `full_error_look_pitch_rate` (`+0x4c`), radians a second.
    pub full_error_look_pitch_rate: f32,
    /// `look_pitch_error_power` (`+0x50`).
    pub look_pitch_error_power: f32,
    /// `damage_effect_reporting_type` (`+0x94`).
    pub damage_effect_reporting_type: u32,
    /// `projectile` (`+0x98`), a `proj`.
    pub projectile: TagId,
    /// `heat_generated_per_round` (`+0xe4`).
    pub heat_generated_per_round: f32,
    /// `age_generated_per_round` (`+0xe8`).
    pub age_generated_per_round: f32,
}

/// What Halo 3's weapon update reads of a `weap`.
#[derive(Debug, Clone, PartialEq)]
pub struct Weapon {
    /// `weapon_flags` (`+0x1ac`).
    pub weapon_flags: u32,
    /// `weapon_secondary_flags` (`+0x1b0`).
    pub weapon_secondary_flags: u32,
    /// `weapon_type` (`+0x406`): 7 is the Spartan laser.
    pub weapon_type: u32,
    /// `tracking_type` (`+0x408`).
    pub tracking_type: u32,
    /// `melee_damage_reporting_type` (`+0x33c`).
    pub melee_damage_reporting_type: u32,
    /// The three combo hits' damage and response (`+0x26c..+0x2bc`): the
    /// `jpt!` pairs, in order.
    pub combo_melee: [(TagId, TagId); 3],
    /// `lunge_melee_damage` and `_response` (`+0x2cc`, `+0x2dc`).
    pub lunge_melee: (TagId, TagId),
    /// `empty_melee_damage` and `_response` (`+0x2ec`, `+0x2fc`).
    pub empty_melee: (TagId, TagId),
    /// `clang_melee_damage` and `_response` (`+0x30c`, `+0x31c`).
    pub clang_melee: (TagId, TagId),
    /// `clang_effect` (`+0x32c`), an `effe`.
    pub clang_effect: TagId,
    /// `new_triggers`, in order.
    pub triggers: Vec<Trigger>,
    /// `barrels`, in order.
    pub barrels: Vec<Barrel>,
}

impl Weapon {
    /// Reads the fields of a typed `weap` tag.
    pub fn from_tag(tag: &Tag) -> Result<Self> {
        check_group(tag, "weap", "weapon")?;
        let f = Fields { s: &tag.root, what: "weap" };
        let pair = |damage: &str, response: &str| -> Result<(TagId, TagId)> { Ok((f.datum(damage)?, f.datum(response)?)) };
        let mut triggers = Vec::new();
        for s in f.block("new_triggers")? {
            let t = Fields { s, what: "weap new_triggers" };
            triggers.push(Trigger {
                behavior: t.u32("behavior")?,
                charging_time: t.f32("charging_time")?,
                charged_time: t.f32("charged_time")?,
                overcharged_action: t.u32("overcharged_action")?,
                cancelled_trigger_throw: t.int("cancelled_trigger_throw")?,
                spew_time: t.f32("spew_time")?,
                charging_continuous_damage_response: t.datum("charging_continuous_damage_response")?,
                charged_drain_rate: t.f32("charged_drain_rate")?,
                discharge_effect: t.datum("discharge_effect")?,
                discharge_damage_effect: t.datum("discharge_damage_effect")?,
                lock_on_hold_time: t.f32("lock_on_hold_time")?,
                lock_on_acquire_time: t.f32("lock_on_acquire_time")?,
                lock_on_grace_time: t.f32("lock_on_grace_time")?,
            });
        }
        let mut barrels = Vec::new();
        for s in f.block("barrels")? {
            let b = Fields { s, what: "weap barrels" };
            barrels.push(Barrel {
                flags: b.u32("flags")?,
                minimum_error_look_pitch_rate: b.f32("minimum_error_look_pitch_rate")?,
                full_error_look_pitch_rate: b.f32("full_error_look_pitch_rate")?,
                look_pitch_error_power: b.f32("look_pitch_error_power")?,
                damage_effect_reporting_type: b.u32("damage_effect_reporting_type")?,
                projectile: b.datum("projectile")?,
                heat_generated_per_round: b.f32("heat_generated_per_round")?,
                age_generated_per_round: b.f32("age_generated_per_round")?,
            });
        }
        Ok(Self {
            weapon_flags: f.u32("weapon_flags")?,
            weapon_secondary_flags: f.u32("weapon_secondary_flags")?,
            weapon_type: f.u32("weapon_type")?,
            tracking_type: f.u32("tracking_type")?,
            melee_damage_reporting_type: f.u32("melee_damage_reporting_type")?,
            combo_melee: [
                pair("n1st_hit_melee_damage", "n1st_hit_melee_response")?,
                pair("n2nd_hit_melee_damage", "n2nd_hit_melee_response")?,
                pair("n3rd_hit_melee_damage", "n3rd_hit_melee_response")?,
            ],
            lunge_melee: pair("lunge_melee_damage", "lunge_melee_response")?,
            empty_melee: pair("empty_melee_damage", "empty_melee_response")?,
            clang_melee: pair("clang_melee_damage", "clang_melee_response")?,
            clang_effect: f.datum("clang_effect")?,
            triggers,
            barrels,
        })
    }
}

/// A `proj` `brute_grenade` block (`+0x27c`, `0x30` bytes): the spike grenade's
/// spin, drag and attach numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct BruteGrenade {
    /// `minimum_angular_velocity`, radians a second.
    pub minimum_angular_velocity: f32,
    /// `maximum_angular_velocity`, radians a second.
    pub maximum_angular_velocity: f32,
    /// `spin_angular_velocity`, radians a second.
    pub spin_angular_velocity: f32,
    /// `angular_damping`.
    pub angular_damping: f32,
    /// `drag_angle_k`.
    pub drag_angle_k: f32,
    /// `drag_speed_k`.
    pub drag_speed_k: f32,
    /// `drag_exponent`.
    pub drag_exponent: f32,
    /// `attach_sample_radius`.
    pub attach_sample_radius: f32,
    /// `attach_acceleration_k`.
    pub attach_acceleration_k: f32,
    /// `attach_acceleration_s`.
    pub attach_acceleration_s: f32,
    /// `attach_acceleration_e`.
    pub attach_acceleration_e: f32,
    /// `attach_acceleration_damping`.
    pub attach_acceleration_damping: f32,
}

/// A `proj` `conical_spread` block (`+0x294`, `0xc` bytes): the pellet fan.
#[derive(Debug, Clone, PartialEq)]
pub struct ConicalSpread {
    /// `yaw_count`.
    pub yaw_count: i64,
    /// `pitch_count`.
    pub pitch_count: i64,
    /// `distribution_exponent`.
    pub distribution_exponent: f32,
    /// `spread`, radians.
    pub spread: f32,
}

/// What Halo 3's projectile step reads of a `proj` beyond Halo 2's fields.
#[derive(Debug, Clone, PartialEq)]
pub struct Projectile {
    /// `projectile_flags` (`+0xf8`): bit 5 is `travels_instantaneously`.
    pub projectile_flags: u32,
    /// `detonation_damage` (`+0x158`), a `jpt!`.
    pub detonation_damage: TagId,
    /// The spike grenade's block, when the tag has one.
    pub brute_grenade: Option<BruteGrenade>,
    /// `fire_bomb_grenade`'s `projection_offset` (`+0x288`), when the tag has
    /// the block.
    pub fire_bomb_projection_offset: Option<f32>,
    /// The shotgun's and mauler's pellet fan, when the tag has one.
    pub conical_spread: Option<ConicalSpread>,
}

impl Projectile {
    /// Reads the fields of a typed `proj` tag.
    pub fn from_tag(tag: &Tag) -> Result<Self> {
        check_group(tag, "proj", "projectile")?;
        let f = Fields { s: &tag.root, what: "proj" };
        let brute_grenade = match f.block("brute_grenade")?.first() {
            Some(s) => {
                let b = Fields { s, what: "proj brute_grenade" };
                Some(BruteGrenade {
                    minimum_angular_velocity: b.f32("minimum_angular_velocity")?,
                    maximum_angular_velocity: b.f32("maximum_angular_velocity")?,
                    spin_angular_velocity: b.f32("spin_angular_velocity")?,
                    angular_damping: b.f32("angular_damping")?,
                    drag_angle_k: b.f32("drag_angle_k")?,
                    drag_speed_k: b.f32("drag_speed_k")?,
                    drag_exponent: b.f32("drag_exponent")?,
                    attach_sample_radius: b.f32("attach_sample_radius")?,
                    attach_acceleration_k: b.f32("attach_acceleration_k")?,
                    attach_acceleration_s: b.f32("attach_acceleration_s")?,
                    attach_acceleration_e: b.f32("attach_acceleration_e")?,
                    attach_acceleration_damping: b.f32("attach_acceleration_damping")?,
                })
            }
            None => None,
        };
        let fire_bomb_projection_offset = match f.block("fire_bomb_grenade")?.first() {
            Some(s) => Some(Fields { s, what: "proj fire_bomb_grenade" }.f32("projection_offset")?),
            None => None,
        };
        let conical_spread = match f.block("conical_spread")?.first() {
            Some(s) => {
                let c = Fields { s, what: "proj conical_spread" };
                Some(ConicalSpread {
                    yaw_count: c.int("yaw_count")?,
                    pitch_count: c.int("pitch_count")?,
                    distribution_exponent: c.f32("distribution_exponent")?,
                    spread: c.f32("spread")?,
                })
            }
            None => None,
        };
        Ok(Self {
            projectile_flags: f.u32("projectile_flags")?,
            detonation_damage: f.datum("detonation_damage")?,
            brute_grenade,
            fire_bomb_projection_offset,
            conical_spread,
        })
    }
}

/// One element of the `matg` `grenades` block (`+0x11c`, `0x44` bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct GrenadeSlot {
    /// `maximum_count`: the most a unit carries.
    pub maximum_count: i64,
    /// `throwing_effect`, an `effe`.
    pub throwing_effect: TagId,
    /// `equipment`, an `eqip`: the pickup.
    pub equipment: TagId,
    /// `projectile`, a `proj`.
    pub projectile: TagId,
}

/// The four grenade slots of a `matg`, in order: human fragmentation, Covenant
/// plasma, brute spike, firebomb.
#[derive(Debug, Clone, PartialEq)]
pub struct Grenades {
    /// One entry per `grenades` element.
    pub slots: Vec<GrenadeSlot>,
}

impl Grenades {
    /// Reads the grenade slots of a typed `matg` tag.
    pub fn from_tag(tag: &Tag) -> Result<Self> {
        check_group(tag, "matg", "globals")?;
        let root = Fields { s: &tag.root, what: "matg" };
        let mut slots = Vec::new();
        for s in root.block("grenades")? {
            let g = Fields { s, what: "matg grenades" };
            slots.push(GrenadeSlot {
                maximum_count: g.int("maximum_count")?,
                throwing_effect: g.datum("throwing_effect")?,
                equipment: g.datum("equipment")?,
                projectile: g.datum("projectile")?,
            });
        }
        Ok(Self { slots })
    }
}

/// Reads a `weap` of the map by its tag id.
pub fn read_weapon<R: Read + Seek>(map: &mut H3Map<R>, id: TagId) -> Result<Weapon> {
    Weapon::from_tag(&map.read_typed(id)?)
}

/// Reads a `proj` of the map by its tag id.
pub fn read_projectile<R: Read + Seek>(map: &mut H3Map<R>, id: TagId) -> Result<Projectile> {
    Projectile::from_tag(&map.read_typed(id)?)
}

/// Reads the map's `matg` grenade slots.
pub fn read_grenades<R: Read + Seek>(map: &mut H3Map<R>) -> Result<Grenades> {
    let id = map.singleton(FourCc::new("matg").expect("fourcc"))?;
    Grenades::from_tag(&map.read_typed(id)?)
}
