//! Halo 3 weapons, equipment, projectiles and damage effects as Halo 2 tags
//! for the store (docs/games/h3/weapons.md).
//!
//! An item the sandbox rows name (`weap`, `eqip`) becomes a chain of Halo 2
//! tags, each under `<prefix><Halo 3 path>`, written from the Halo 3 tag's
//! typed definition (`h3_map` `defs/weap.txt`, `eqip.txt`, `proj.txt`,
//! `jpt!.txt`) into Halo 2's (`tags::defs`, `item.txt`, `proj.txt`,
//! `jpt_.txt`), every field not named below at the definition default:
//!
//! | Halo 3 | Halo 2 | Written |
//! |---|---|---|
//! | `weap` | `weap` | object type 2, bounding sphere, `hlmt`; the item layer; the weapon's tuning ([`WEAPON_FIELDS`]), class and name, flags Halo 2 shares, melee damage; magazines, triggers, barrels ([`BARREL_FIELDS`]) with their projectile and damage |
//! | `eqip` | `eqip` | object type 3, the same header and item layer; a grenade (powerup type 6 and its grenade type, 0 to 3; the spike and firebomb pickups also get a one-entry collection) or a red or blue powerup (over shield 2, active camouflage 3) |
//! | `proj` | `proj` | object type 5, its model when it has one; flight ([`PROJECTILE_FIELDS`]), every damage slot, material responses |
//! | `jpt!` | `jpt!` | radius, damage bounds, category, flags Halo 2 shares, stun, camera impulse and shake, player responses' scalars ([`DAMAGE_FIELDS`]); in Halo 3's format with the `jpt!` extension: flag bits 11 and 16 to 22, custom response label, area spike ([`h3_damage_flags`]) |
//! | `hlmt`, `mode`, `coll`, `jmad` | the same | the world model ([`crate::objects`], [`crate::model`]); the collision with a BSP physics slot per BSP, as an object with no `phmo`, built from the `phmo`'s solid shapes when the model has no `coll` ([`crate::physics_shapes`]); the world model's graph ([`crate::animation`]) |
//!
//! Nothing is dropped quietly: what a chain does not carry is in
//! [`objects::Object::losses`] under the Halo 3 tag's key: effects and
//! sounds (no Halo 3 `effe` or item sound is converted yet), a
//! first-person weapon model that does not read as rigid, flag bits and
//! enum values Halo 2 has no counterpart for, and a field that is set but
//! has no home. The first-person graphs and the HUD are named by the keys
//! the biped and HUD steps store them under ([`FIRST_PERSON_GRAPHS`],
//! [`hud_key`]).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1_store::Refs;
use h3_map::resource::MapSet;
use h3_map::tag::{Struct, Value};
use h3_map::{FourCc, TagId as H3Id};
use map::build::Block;
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Record, StructDef, Target, Val};
use tags::repo::TagKey;

use h1_objects::particles::ParticleShader;

use crate::objects::{self, ModelRefs, Object, Out, h3_key};
use crate::vehicle_functions::{self, FunctionSource};
use crate::{Error, Result, decals, effects, invalid, particles, shader};

/// Halo 2 object types (`obje +0`; docs/formats/tags/objects.md).
pub const WEAPON_TYPE: u32 = 2;
pub const EQUIPMENT_TYPE: u32 = 3;
pub const PROJECTILE_TYPE: u32 = 5;

/// What an `eqip` becomes in Halo 2: the sandbox role decides a grenade's
/// type (a Halo 3 `eqip` has no grenade field: Halo 3's globals list the
/// grenades), the tag's `multiplayer_powerup` block a powerup's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquipmentKind {
    /// Halo 2 grenade type 0 (fragmentation) or 1 (plasma).
    Grenade(i16),
    /// A red or blue powerup, read from the tag.
    Powerup,
    /// A library object without charges, such as the body spawned
    /// by a deployable. It grants no powerup or equipment slot.
    Uncharged,
    /// Halo 3 equipment Halo 2 has no type for, by the sandbox role: the
    /// deployables and the custom powerup ([`Deployable`]).
    Deployable(Deployable),
}

/// The Halo 3 equipment kinds with no Halo 2 type, which `h3_sim::equipment`
/// runs (docs/games/h3/equipment.md). The code is the `h3_equipment_kind`
/// the converter writes into the `eqip`'s extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deployable {
    BubbleShield,
    PowerDrain,
    Regenerator,
    TripMine,
    GravLift,
    Flare,
    Jammer,
    InstantCover,
    /// The variant's custom powerup: picked up, not deployed.
    CustomPowerup,
}

impl Deployable {
    /// The kind of sandbox role `role` (`equipment.trip.mine`), if it is one.
    pub fn of_role(role: &str) -> Option<Deployable> {
        Some(match role {
            "equipment.bubble.shield" => Deployable::BubbleShield,
            "equipment.power.drain" => Deployable::PowerDrain,
            "equipment.regenerator" => Deployable::Regenerator,
            "equipment.trip.mine" => Deployable::TripMine,
            "equipment.grav.lift" => Deployable::GravLift,
            "equipment.flare" => Deployable::Flare,
            "equipment.jammer" => Deployable::Jammer,
            "equipment.instant.cover" => Deployable::InstantCover,
            "equipment.custom.powerup" => Deployable::CustomPowerup,
            _ => return None,
        })
    }

    /// The code in `h3_equipment_kind` (`h3_sim::equipment::Kind`).
    pub fn code(self) -> i64 {
        match self {
            Deployable::BubbleShield => 1,
            Deployable::PowerDrain => 2,
            Deployable::Regenerator => 3,
            Deployable::TripMine => 4,
            Deployable::GravLift => 5,
            Deployable::Flare => 6,
            Deployable::Jammer => 7,
            Deployable::InstantCover => 8,
            Deployable::CustomPowerup => 9,
        }
    }

    /// Whether a unit deploys it (the custom powerup is picked up).
    pub fn deployed(self) -> bool {
        self != Deployable::CustomPowerup
    }
}

/// What the custom powerup grants in Halo 2: the over shield (type 2,
/// [`powerup`]'s red) for the red powerup's time. Halo 3 keeps the powerup's
/// traits in the game variant, which the converter does not read.
pub const CUSTOM_POWERUP: (i16, f32) = (2, 60.0);

/// The one-entry collection (`itmc`) a deployable's placements name, where
/// Halo 2 has no collection to name: `<prefix>multiplayer\equipment\<leaf>`.
pub fn collection_key(prefix: &str, item: &TagKey) -> TagKey {
    let leaf = item.path.rsplit('\\').next().unwrap_or(&item.path);
    TagKey::new(FourCC(*b"itmc"), format!("{prefix}multiplayer\\equipment\\{leaf}"))
}

/// The one-entry collection (`vehc`) that holds the Halo 2 vehicle `item`
/// alone, where Halo 2's multiplayer collections hold none (the Covenant
/// turret `c_turret_ap`): `<prefix>multiplayer\vehicles\<leaf>`. A vehicle
/// placement names a collection, never a bare vehicle.
pub fn vehicle_collection(prefix: &str, item: &TagKey) -> Result<Out> {
    let leaf = item.path.rsplit('\\').next().unwrap_or(&item.path);
    let key = TagKey::new(FourCC(*b"vehc"), format!("{prefix}multiplayer\\vehicles\\{leaf}"));
    single_entry(key, item)
}

/// A multiplayer placement that needs the original weapon's role until
/// sandbox selection. Keep it separate from Halo 2's shared collections.
pub fn weapon_collection(prefix: &str, item: &TagKey) -> Result<Out> {
    let leaf = item.path.rsplit('\\').next().unwrap_or(&item.path);
    let key = TagKey::new(FourCC(*b"itmc"), format!("{prefix}multiplayer\\single_weapons\\{leaf}"));
    single_entry(key, item)
}

fn single_entry(key: TagKey, item: &TagKey) -> Result<Out> {
    let d = def(&key.group.0);
    let mut r = defs::default_record(d);
    let mut refs = Refs::new();
    let mut e = defs::default_record(child(d, "entries"));
    set(&mut e, "weight", Val::Float(1.0))?;
    set(&mut e, "object", Val::tag(item.group, refs.id(item)))?;
    set(&mut r, "entries", Val::Block(vec![e]))?;
    let root = built(d, &r)?;
    Ok(Out { key, root, raw: Vec::new(), refs })
}

/// The first element of block `name` of `s`, `None` for an empty block.
fn first<'a>(s: &'a Struct, name: &str) -> Result<Option<&'a Struct>> {
    Ok(elements(s, name)?.first())
}

/// Halo 3 float `name` of the element `e`, 0 for no element.
fn element_float(e: Option<&Struct>, name: &str) -> Result<f32> {
    e.map_or(Ok(0.0), |e| float(e, name))
}

/// Writes the equipment extension of a deployable's `eqip` (the `h3_*`
/// fields past the retail root): the kind, and the tag's numbers the step
/// reads (`h3_sim::equipment::params`).
pub fn deployable_extension(r: &mut Record, s: &Struct, kind: Deployable) -> Result<()> {
    put(r, "h3_equipment_kind", Num::Int(kind.code()))?;
    put(r, "h3_charges", num(s, "charges")?)?;
    for (h2, h3) in [
        ("h3_duration", "duration"),
        ("h3_danger_radius", "danger_radius"),
        ("h3_minimum_deployment_distance", "minimum_deployment_distance"),
        ("h3_awareness_time", "awareness_time"),
    ] {
        put(r, h2, num(s, h3)?)?;
    }
    put(r, "h3_equipment_flags", num(s, "equipment_flags")?)?;
    let mine = first(s, "proximity_mine")?;
    for (h2, h3) in [
        ("h3_arm_time", "arm_time"),
        ("h3_self_destruct_time", "self_destruct_time"),
        ("h3_trigger_time", "trigger_time"),
        ("h3_trigger_velocity", "trigger_velocity"),
    ] {
        put(r, h2, Num::Float(element_float(mine, h3)?))?;
    }
    let noise = first(s, "motion_tracker_noise")?;
    put(r, "h3_noise_radius", Num::Float(element_float(noise, "noise_radius")?))?;
    put(r, "h3_flash_radius", Num::Float(element_float(noise, "flash_radius")?))?;
    let shield = first(s, "super_shield")?;
    for (h2, h3) in [
        ("h3_shield_recharge_delay_scale", "shield_recharge_delay_scale"),
        ("h3_shield_recharge_rate_scale", "shield_recharge_rate_scale"),
        ("h3_shield_ceiling_scale", "shield_ceiling_scale"),
    ] {
        put(r, h2, Num::Float(element_float(shield, h3)?))?;
    }
    let spawner = first(s, "spawner")?;
    put(r, "h3_spawn_radius", Num::Float(element_float(spawner, "spawn_radius")?))?;
    put(r, "h3_spawn_velocity", Num::Float(element_float(spawner, "spawn_velocity")?))
}

/// The object a deployable's `spawner` block spawns (the instant cover's
/// crate), of any group; `None` for no block or a null reference.
pub fn spawned_object(s: &Struct) -> Result<Option<H3Id>> {
    let Some(spawner) = first(s, "spawner")? else { return Ok(None) };
    Ok(spawner.tag_ref("spawned_object").filter(|r| !r.datum.is_none()).map(|r| r.datum))
}

/// Halo 2 `eqip +0x12c` powerup type of a grenade (V: retail Halo 2's
/// `frag_grenade` holds 6 and grenade type 0).
pub const POWERUP_GRENADE: i16 = 6;

/// A deployable's Halo 2 powerup type, grenade type and time: Halo 2's
/// grenade pickup (`ccba0`) is what reaches it, and the host's equipment
/// slot takes it there by the extension's kind (docs/games/h3/equipment.md,
/// "The host").
pub const DEPLOYABLE_PICKUP: (i16, i16, f32) = (POWERUP_GRENADE, 0, 0.0);

/// A Halo 3 powerup's Halo 2 powerup type and time, by the flavour of its
/// `multiplayer_powerup` block (0 red, 1 blue). Halo 3 keeps a powerup's
/// time in the game variant, not the tag, so the time is retail Halo 2's
/// (V: `over_shield` holds type 2 and 60 seconds, `active_camouflage` 3
/// and 45). Yellow (2), the variant's custom powerup, has no Halo 2 type.
pub fn powerup(flavor: i64) -> Option<(i16, f32)> {
    match flavor {
        0 => Some((2, 60.0)),
        1 => Some((3, 45.0)),
        _ => None,
    }
}

/// The retail Halo 2 tags an equipment pickup takes where Halo 2 has the
/// same thing: its pickup sound (`eqip +0x134`) and its detonation effect
/// (`item +0x11c`), as store keys of Halo 2's own (no import prefix).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Halo2Stand {
    pub pickup_sound: Option<&'static str>,
    pub detonation_effect: Option<&'static str>,
}

/// Halo 2's own pickup sound and detonation effect for the pickup `kind`
/// (the powerup's `flavor`: 0 red, 1 blue), by what Halo 2's own `eqip` of
/// the same thing holds (V: retail `frag_grenade`, `plasma_grenade` and
/// `active_camouflage` read from the extracted store). Halo 2's
/// `over_shield` has no pickup sound, and the spike, firebomb and
/// custom-powerup pickups have no Halo 2 counterpart: those, and a slot a
/// Halo 2 tag leaves empty, keep Halo 3's own (converted when it converts).
pub fn halo2_stand(kind: EquipmentKind, flavor: Option<i64>) -> Halo2Stand {
    match (kind, flavor) {
        (EquipmentKind::Grenade(0), _) => Halo2Stand {
            pickup_sound: Some("sound\\weapons\\frag_grenade\\frag_ammo"),
            detonation_effect: Some("effects\\impact\\explosion_small\\frag_grenade\\airborne_detonation"),
        },
        (EquipmentKind::Grenade(1), _) => Halo2Stand {
            pickup_sound: Some("sound\\weapons\\plasma_grenade\\grenade_plas_ammo"),
            detonation_effect: Some("effects\\impact\\explosion_small\\plasma_grenade\\equipment_detonation"),
        },
        (EquipmentKind::Powerup, Some(1)) => {
            Halo2Stand { pickup_sound: Some("sound\\game_sfx\\multiplayer\\pickup_invis"), detonation_effect: None }
        }
        _ => Halo2Stand::default(),
    }
}

/// The store path of Halo 2's own model (its `hlmt` and `mode` share it)
/// for a powerup of `flavor` (0 red: the over shield, 1 blue: the active
/// camouflage); `None` for any other pickup, which draws its Halo 3 model.
pub fn halo2_model(flavor: Option<i64>) -> Option<&'static str> {
    match flavor {
        Some(0) => Some("objects\\powerups\\over_shield\\over_shield"),
        Some(1) => Some("objects\\powerups\\active_camouflage\\active_camouflage"),
        _ => None,
    }
}

/// An equipment's item-layer effect and sound slots Halo 2's `eqip` plays
/// and Halo 3's names: (Halo 2 path, Halo 3 name).
pub const EQUIPMENT_EFFECTS: &[(&str, &str)] = &[
    ("item.collision_sound", "collision_sound"),
    ("item.detonating_effect", "detonating_effect"),
];

/// `weap` root fields copied value for value: (Halo 2 path, Halo 3 name).
/// Same meaning and unit in both games by the retail plugin names; the
/// angles are radians in both tags.
pub const WEAPON_FIELDS: &[(&str, &str)] = &[
    ("item.old_message_index", "old_message_index"),
    ("item.sort_order", "sort_order"),
    ("maximum_alternate_shots_loaded", "maximum_alternate_shots_loaded"),
    ("turn_on_time", "turn_on_time"),
    ("ready_time", "ready_time"),
    ("heat_recovery_threshold", "heat_recovery_threshold"),
    ("overheated_threshold", "overheated_threshold"),
    ("heat_detonation_threshold", "heat_detonation_threshold"),
    ("heat_detonation_fraction", "heat_detonation_fraction"),
    ("heat_loss_per_second", "heat_loss_per_second"),
    ("heat_illumination", "heat_illumination"),
    ("overheated_heat_loss_per_second", "overheated_heat_loss_per_second"),
    ("damage_pyramid_angles", "damage_pyramid_angles"),
    ("damage_pyramid_depth", "damage_pyramid_depth"),
    ("magnification_levels", "magnification_levels"),
    ("magnification_range", "magnification_range"),
    ("autoaim_angle", "autoaim_angle"),
    ("autoaim_range", "autoaim_range"),
    // Halo 3's magnetism is the aim assist's pull (`magnitizes_only_when_zoomed`
    // is its flag), Halo 2's `aim_magnetism_*` at `+0x210`. Halo 2's
    // `magnetism_*` at `+0x19c` is the melee lunge's, which Halo 3's tag has
    // no field for: it stays at the default. The two falloff ranges have no
    // Halo 2 field.
    ("aim_magnetism_angle", "magnetism_angle"),
    ("aim_magnetism_range", "magnetism_range"),
    ("deviation_angle", "deviation_angle"),
    ("movement_penalized", "movement_penalized"),
    ("forward_movement_penalty", "forward_movement_penalty"),
    ("sideways_movement_penalty", "sideways_movement_penalty"),
    ("ai_scariness", "ai_scariness"),
    ("weapon_power_on_time", "weapon_power_on_time"),
    ("weapon_power_off_time", "weapon_power_off_time"),
    ("age_heat_recovery_penalty", "age_heat_recovery_penalty"),
    ("age_rate_of_fire_penalty", "age_rate_of_fire_penalty"),
    ("age_misfire_start", "age_misfire_start"),
    ("age_misfire_chance", "age_misfire_chance"),
    ("active_camo_ding", "active_camo_ding"),
    ("active_camo_regrowth_rate", "active_camo_regrowth_rate"),
    ("tracking_type", "tracking_type"),
    ("weapon_power_on_velocity", "weapon_power_on_velocity"),
    ("weapon_power_off_velocity", "weapon_power_off_velocity"),
    ("maximum_movement_acceleration", "maximum_movement_acceleration"),
    ("maximum_movement_velocity", "maximum_movement_velocity"),
    ("maximum_turning_acceleration", "maximum_turning_acceleration"),
    ("maximum_turning_velocity", "maximum_turning_velocity"),
    ("first_person_weapon_offset", "first_person_weapon_offset"),
    ("first_person_scope_size", "first_person_scope_size"),
];

/// The weapon flag bits whose names agree in both games' plugins (`weap
/// +0x12c` and Halo 3 `+0x1ac`): 0 to 12, 14 to 17, 19, 22 to 27 (dual
/// wield is 22 and 23, which Halo 2 reads to permit the off hand), 29. A
/// set bit outside it is a named loss ([`flag_losses`]).
pub const WEAPON_FLAGS_KEPT: u32 = 0x1fff | 0xf << 14 | 1 << 19 | 0x3f << 22 | 1 << 29;

/// Halo 3's weapon flag names, for the losses (`defs/weap.txt`).
const WEAPON_FLAG_FIELD: &str = "weapon_flags";

/// Magazine fields copied: (Halo 2, Halo 3).
pub const MAGAZINE_FIELDS: &[(&str, &str)] = &[
    ("rounds_recharged", "rounds_recharged"),
    ("rounds_total_initial", "rounds_total_initial"),
    ("rounds_total_maximum", "rounds_total_maximum"),
    ("rounds_loaded_maximum", "rounds_loaded_maximum"),
    ("rounds_inventory_maximum", "rounds_inventory_maximum"),
    ("reload_time", "reload_time"),
    ("rounds_reloaded", "rounds_reloaded"),
    ("chamber_time", "chamber_time"),
];

/// Trigger fields copied: (Halo 2, Halo 3). The behaviour is mapped
/// ([`trigger_behavior`]).
pub const TRIGGER_FIELDS: &[(&str, &str)] = &[
    ("primary_barrel_index", "primary_barrel_index"),
    ("secondary_barrel_index", "secondary_barrel_index"),
    ("prediction", "prediction"),
    ("autofire_time", "autofire_time"),
    ("autofire_throw", "autofire_throw"),
    ("secondary_action", "secondary_action"),
    ("primary_action", "primary_action"),
    ("charging_time", "charging_time"),
    ("charged_time", "charged_time"),
    ("overcharged_action", "overcharged_action"),
    ("charged_illumination", "charged_illumination"),
    ("spew_time", "spew_time"),
];

/// Barrel fields copied: (Halo 2, Halo 3). Halo 2's barrel is Halo 3's
/// less the look-pitch error (`+0x48..+0x54`), the campaign age and the
/// secondary and crate projectiles: the first error profile is Halo 2's
/// `+0x38`, `+0x3c`; the second (dual wield) `+0x48`, `+0x4c`; the second
/// minimum error and error angle `+0x70..+0x7c` (the slots the Halo 1
/// conversion writes the same way, `h1_objects::arsenal::BARREL_WORDS`).
pub const BARREL_FIELDS: &[(&str, &str)] = &[
    ("rounds_per_second", "rounds_per_second"),
    ("acceleration_time", "acceleration_time"),
    ("deceleration_time", "deceleration_time"),
    ("barrel_spin_scale", "barrel_spin_scale"),
    ("blurred_rate_of_fire", "blurred_rate_of_fire"),
    ("shots_per_fire", "shots_per_fire"),
    ("fire_recovery_time", "fire_recovery_time"),
    ("soft_recovery_fraction", "soft_recovery_fraction"),
    ("magazine_index", "magazine_index"),
    ("rounds_per_shot", "rounds_per_shot"),
    ("minimum_rounds_loaded", "minimum_rounds_loaded"),
    ("rounds_between_tracers", "rounds_between_tracers"),
    ("prediction_type", "prediction_type"),
    ("firing_noise", "firing_noise"),
    ("error_acceleration_time", "acceleration_time_38"),
    ("error_deceleration_time", "deceleration_time_3c"),
    ("damage_error", "damage_error"),
    ("dual_error_acceleration_time", "acceleration_time_54"),
    ("dual_error_deceleration_time", "deceleration_time_58"),
    ("minimum_error", "minimum_error"),
    ("error_angle", "error_angle"),
    ("dual_wield_damage_scale", "dual_wield_damage_scale"),
    ("distribution_function", "distribution_function"),
    ("projectiles_per_shot", "projectiles_per_shot"),
    ("distribution_angle", "distribution_angle"),
    ("dual_minimum_error", "minimum_error_7c"),
    ("ejection_port_recovery_time", "ejection_port_recovery_time"),
    ("illumination_recovery_time", "illumination_recovery_time"),
    ("heat_generated_per_round", "heat_generated_per_round"),
    ("age_generated_per_round", "age_generated_per_round"),
    ("overload_time", "overload_time"),
    ("angle_change_per_shot", "angle_change_per_shot"),
    ("angle_change_acceleration_time", "angle_change_acceleration_time"),
    ("angle_change_deceleration_time", "angle_change_deceleration_time"),
    ("angle_change_function", "angle_change_function"),
];

/// Halo 2's barrel rates (the inverse of a time, cached by Halo 2's tag
/// postprocess) from Halo 3's times: (Halo 2 rate, Halo 3 time). A zero
/// time is 1000 per second, as the Halo 1 conversion writes it.
pub const BARREL_RATES: &[(&str, &str)] = &[
    ("runtime_dual_error_acceleration_rate", "acceleration_time_54"),
    ("runtime_dual_error_deceleration_rate", "deceleration_time_58"),
    ("angle_change_acceleration_rate", "angle_change_acceleration_time"),
    ("angle_change_deceleration_rate", "angle_change_deceleration_time"),
    ("illumination_recovery_rate", "illumination_recovery_time"),
    ("ejection_port_recovery_rate", "ejection_port_recovery_time"),
    ("rate_of_fire_acceleration_rate", "acceleration_time"),
    ("rate_of_fire_deceleration_rate", "deceleration_time"),
    ("error_acceleration_rate", "acceleration_time_38"),
    ("error_deceleration_rate", "deceleration_time_3c"),
];

/// Barrel flag bits both games share (0 to 13, by the plugins' names).
pub const BARREL_FLAGS_KEPT: u32 = 0x3fff;

/// `proj` fields copied: (Halo 2, Halo 3). Speeds are world units per
/// second and gravity a scale of the world's in both games.
pub const PROJECTILE_FIELDS: &[(&str, &str)] = &[
    ("detonation_timer_starts", "detonation_timer_starts"),
    ("impact_noise", "impact_noise"),
    ("collision_radius", "collision_radius"),
    ("arming_time", "arming_time"),
    ("danger_radius", "danger_radius"),
    ("timer", "timer"),
    ("minimum_velocity", "minimum_velocity"),
    ("maximum_range", "maximum_range"),
    ("detonation_noise", "detonation_noise"),
    ("super_detonation_projectile_count", "super_detonation_projectile_count"),
    ("material_effect_radius", "material_effect_radius"),
    ("boarding_detonation_time", "boarding_detonation_time"),
    ("air_gravity_scale", "air_gravity_scale"),
    ("air_damage_range", "air_damage_range"),
    ("water_gravity_scale", "water_gravity_scale"),
    ("water_damage_range", "water_damage_range"),
    ("initial_velocity", "initial_velocity"),
    ("final_velocity", "final_velocity"),
    ("guided_angular_velocity_lower", "guided_angular_velocity_lower"),
    ("guided_angular_velocity_upper", "guided_angular_velocity_upper"),
    ("targeted_leading_fraction", "targeted_leading_fraction"),
];

/// Projectile flag bits both games share (0 to 9).
pub const PROJECTILE_FLAGS_KEPT: u32 = 0x3ff;

/// The damage slots of a projectile: (Halo 2 path, Halo 3 name).
pub const PROJECTILE_DAMAGE: &[(&str, &str)] = &[
    ("detonation_damage", "detonation_damage"),
    ("attached_detonation_damage", "attached_detonation_damage"),
    ("super_detonation_damage", "super_detonation_damage"),
    ("attached_super_detonation_damage", "attached_super_detonation_damage"),
    ("impact_damage", "impact_damage"),
    ("boarding_detonation_damage", "boarding_detonation_damage"),
    ("boarding_attached_detonation_damage", "boarding_attached_detonation_damage"),
];

/// A projectile's effect and sound slots: (Halo 2 path, Halo 3 name), by
/// both plugins' names; Halo 3's object impact effect is Halo 2's impact
/// effect (`proj +0x140`). Each converts by the group it names
/// ([`effects`] for an `effe`, the import's sound store for a `snd!`).
pub const PROJECTILE_EFFECTS: &[(&str, &str)] = &[
    ("object.creation_effect", "creation_effect"),
    ("detonation_started", "detonation_started"),
    ("airborne_detonation_effect", "airborne_detonation_effect"),
    ("ground_detonation_effect", "ground_detonation_effect"),
    ("super_detonation", "super_detonation"),
    ("detonation_sound", "detonation_sound"),
    ("flyby_sound", "flyby_sound"),
    ("impact_effect", "object_impact_effect"),
];

/// A weapon's effect and sound slots outside its magazines, triggers and
/// barrels: (Halo 2 path, Halo 3 name). Halo 3's `overheated` and
/// `detonation` are Halo 2's overheated and detonation effects (`weap
/// +0x16c`, `+0x17c`), the item layer's the item's detonation pair
/// (`item +0x11c`, `+0x124`).
pub const WEAPON_EFFECTS: &[(&str, &str)] = &[
    ("item.obje.creation_effect", "creation_effect"),
    ("item.collision_sound", "collision_sound"),
    ("item.detonating_effect", "detonating_effect"),
    ("item.detonation_effect", "detonation_effect"),
    ("ready_effect", "ready_effect"),
    ("overheated_effect", "overheated"),
    ("detonation_effect", "detonation"),
    ("pickup_sound", "pickup_sound"),
    ("zoom_in_sound", "zoom_in_sound"),
    ("zoom_out_sound", "zoom_out_sound"),
];

/// The damage effects beside a weapon's effects: (Halo 2 path, Halo 3
/// name).
pub const WEAPON_EFFECT_DAMAGE: &[(&str, &str)] = &[
    ("item.detonation_damage_effect", "detonation_damage_effect"),
    ("ready_damage_effect", "ready_damage_effect"),
    ("overheated_damage_effect", "overheated_damage_effect"),
    ("detonation_damage_effect", "detonation_damage_effect_230"),
];

/// A magazine's effect slots (Halo 2, Halo 3).
pub const MAGAZINE_EFFECTS: &[(&str, &str)] = &[("reloading_effect", "reloading_effect"), ("chambering_effect", "chambering_effect")];

/// A trigger's effect slot (Halo 2, Halo 3).
pub const TRIGGER_EFFECTS: &[(&str, &str)] = &[("charging_effect", "charging_effect")];

/// A barrel firing effect's slots (Halo 2, Halo 3); Halo 3's optional
/// secondary firing effect has no Halo 2 slot.
pub const FIRING_EFFECTS: &[(&str, &str)] =
    &[("firing_effect", "firing_effect"), ("misfire_effect", "misfire_effect"), ("empty_effect", "empty_effect")];

/// A weapon's melee damage slots: (Halo 2 path, Halo 3 name). Halo 2's
/// `+0x1bc..+0x1f4` are the first, second and third hit and the lunge, as
/// Halo 3's (the plugins' names); Halo 3's empty and clang melee have no
/// Halo 2 slot.
pub const MELEE_DAMAGE: &[(&str, &str)] = &[
    ("player_melee_damage", "player_melee_damage"),
    ("player_melee_response", "player_melee_response"),
    ("n1st_hit_melee_damage", "n1st_hit_melee_damage"),
    ("n1st_hit_melee_response", "n1st_hit_melee_response"),
    ("n2nd_hit_melee_damage", "n2nd_hit_melee_damage"),
    ("n2nd_hit_melee_response", "n2nd_hit_melee_response"),
    ("n3rd_hit_melee_damage", "n3rd_hit_melee_damage"),
    ("n3rd_hit_melee_response", "n3rd_hit_melee_response"),
    ("lunge_melee_damage", "lunge_melee_damage"),
    ("lunge_melee_response", "lunge_melee_response"),
];

/// `jpt!` fields copied: (Halo 2, Halo 3). Halo 2's `+0x8c`
/// (`shake_duration`) is Halo 3's shake duration (between the jitter and
/// the falloff function in both). `forward_velocity` to `outward_exponent`
/// and `stun`, `maximum_stun` are Halo 2's own fields under Halo 3's
/// names.
pub const DAMAGE_FIELDS: &[(&str, &str)] = &[
    ("radius", "radius"),
    ("cutoff_scale", "cutoff_scale"),
    ("side_effect", "side_effect"),
    ("category", "category"),
    ("area_of_effect_core_radius", "area_of_effect_core_radius"),
    ("damage_lower_bound", "damage_lower_bound"),
    ("damage_upper_bound", "damage_upper_bound"),
    ("damage_inner_cone_angle", "damage_inner_cone_angle"),
    ("damage_outer_cone_angle", "damage_outer_cone_angle"),
    ("active_camouflage_damage", "active_camouflage_damage"),
    ("stun", "stun"),
    ("maximum_stun", "maximum_stun"),
    ("stun_time", "stun_time"),
    ("instantaneous_acceleration", "instantaneous_acceleration"),
    ("rider_direct_damage_scale", "rider_direct_damage_scale"),
    ("rider_maximum_transfer_damage_scale", "rider_maximum_transfer_damage_scale"),
    ("rider_minimum_transfer_damage_scale", "rider_minimum_transfer_damage_scale"),
    ("ai_stun_radius", "ai_stun_radius"),
    ("ai_stun_bounds", "ai_stun_bounds"),
    ("shake_radius", "shake_radius"),
    ("emp_radius", "emp_radius"),
    ("duration", "impulse_duration"),
    ("fade_function", "fade_function"),
    ("rotation", "rotation"),
    ("pushback", "pushback"),
    ("jitter", "jitter"),
    ("shake_duration", "shake_duration"),
    ("falloff_function", "falloff_function"),
    ("random_translation", "random_translation"),
    ("random_rotation", "random_rotation"),
    ("wobble_function", "wobble_function"),
    ("wobble_function_period", "wobble_function_period"),
    ("wobble_weight", "wobble_weight"),
    ("forward_velocity", "forward_velocity"),
    ("forward_radius", "forward_radius"),
    ("forward_exponent", "forward_exponent"),
    ("outward_velocity", "outward_velocity"),
    ("outward_radius", "outward_radius"),
    ("outward_exponent", "outward_exponent"),
];

/// Player response scalars copied: (Halo 2, Halo 3).
pub const RESPONSE_FIELDS: &[(&str, &str)] = &[
    ("response_type", "response_type"),
    ("type", "type"),
    ("priority", "priority"),
    ("duration", "duration"),
    ("fade_function", "fade_function"),
    ("maximum_intensity", "maximum_intensity"),
    ("color", "color"),
    ("low_frequency_vibration_duration", "low_frequency_vibration_duration"),
    ("high_frequency_vibration_duration", "high_frequency_vibration_duration"),
];

/// What an effect none of whose parts Halo 2 plays is told as: not written,
/// the slots that name it stay empty.
pub const NO_PART: &str = "no part Halo 2 plays: not written; the slots that name it stay empty";

/// Why an effect authored with no part and no particle system loses
/// nothing.
pub const EMPTY_BY_DESIGN: &str = "(by design: the Halo 3 effect is authored empty, with no part and no particle system, so it plays nothing there either)";

/// The player response's mapping functions, named alike in both games.
pub const RESPONSE_FUNCTIONS: [&str; 3] =
    ["low_frequency_vibration_function", "high_frequency_vibration_function", "effect_scale_function"];

/// A damage response's screen flash blend modes (`drdf` `screen_flash_type`)
/// by Halo 3's value.
pub const FLASH_TYPES: [&str; 7] =
    ["add", "multiply", "alpha_blend", "double_multiply", "max", "multiply_add", "inv_alpha_blend"];

/// Halo 2's screen flash type (none, lighten, darken, max, min, invert,
/// tint) for the blend mode `h3` of a damage response, and whether it is
/// the same blend: add lightens, multiply darkens, alpha blend tints, max
/// is max; double multiply, multiply add and inverse alpha blend have no
/// Halo 2 twin and take the nearest (darken, lighten, invert).
pub fn flash_type(h3: i64) -> (i64, bool) {
    match h3 {
        0 => (1, true),
        1 => (2, true),
        2 => (6, true),
        3 => (2, false),
        4 => (3, true),
        5 => (1, false),
        6 => (5, false),
        _ => (0, false),
    }
}

/// The camera impulse and shake pairs of a damage response class (Halo 2's
/// `jpt!` field, the `drdf` class field).
pub const RESPONSE_CAMERA: &[(&str, &str)] = &[
    ("duration", "camera_impulse_duration"),
    ("fade_function", "camera_impulse_fade_function"),
    ("rotation", "rotation"),
    ("pushback", "pushback"),
    ("jitter", "jitter"),
    ("shake_duration", "shake_duration"),
    ("falloff_function", "falloff_function"),
    ("random_translation", "random_translation"),
    ("random_rotation", "random_rotation"),
    ("wobble_function", "wobble_function"),
    ("wobble_function_period", "wobble_function_period"),
    ("wobble_weight", "wobble_weight"),
];

/// A damage response's (`drdf`) classes as the damage effect's: each class
/// with a screen flash or a rumble becomes a Halo 2 player response (the
/// class's shielded, unshielded or all type, flash blend mode, priority,
/// duration, fade, intensity and colour, and the two vibration durations
/// and functions); the camera impulse and shake of one class land in the
/// effect's own fields when the effect has none (`own_camera`: it has),
/// the `All` class before `Unshielded` before `Shielded`; the directional
/// flash lands in the effect's Halo 3 extension ([`directional_flash`]).
/// What Halo 2 has no field for is returned named: the motion blur,
/// the `ignore_on_no_damage` flag, a flash blend mode taken at its nearest
/// and the camera numbers of a second class.
pub fn damage_response_classes(
    r: &mut Record,
    rd: &StructDef,
    classes: &[Struct],
    own_camera: bool,
) -> Result<(Vec<Record>, Vec<String>)> {
    let mut out = Vec::new();
    let mut lost: Vec<String> = Vec::new();
    let note = |lost: &mut Vec<String>, why: String| {
        if !lost.contains(&why) {
            lost.push(why);
        }
    };
    for e in classes {
        let nonzero = |names: &[&str]| -> Result<bool> {
            for n in names {
                if float(e, n)? != 0.0 {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        if nonzero(&["motion_blur_duration", "motion_blur_effect_scale", "motion_blur_cap_scale", "motion_blur_center_falloff_scale"])? {
            note(&mut lost, "damage response: motion blur: Halo 2 has none (by design: Halo 2's damage has no screen blur to set)".into());
        }
        if int(e, "flags")? & 1 != 0 {
            note(&mut lost, "damage response: ignore_on_no_damage: Halo 2's player response has no such flag (by design: Halo 2's response has no per-class flags)".into());
        }
        let mut has = nonzero(&[
            "duration",
            "maximum_intensity",
            "low_frequency_vibration_duration",
            "high_frequency_vibration_duration",
        ])?;
        let mut x = defs::default_record(rd);
        let (flash, same) = flash_type(int(e, "screen_flash_type")?);
        if !same {
            let n = FLASH_TYPES.get(int(e, "screen_flash_type")? as usize).copied().unwrap_or("unknown");
            note(&mut lost, format!("damage response: screen flash {n}: written as Halo 2's nearest blend"));
        }
        put(&mut x, "response_type", Num::Int(int(e, "type")?))?;
        put(&mut x, "type", Num::Int(flash))?;
        for (h2, h3) in [
            ("priority", "priority"),
            ("duration", "duration"),
            ("fade_function", "fade_function"),
            ("maximum_intensity", "maximum_intensity"),
            ("color", "flash_color"),
            ("low_frequency_vibration_duration", "low_frequency_vibration_duration"),
            ("high_frequency_vibration_duration", "high_frequency_vibration_duration"),
        ] {
            put(&mut x, h2, num(e, h3)?)?;
        }
        for name in ["low_frequency_vibration_function", "high_frequency_vibration_function"] {
            let bytes = e.data(name).map(|d| d.data.clone()).unwrap_or_default();
            if bytes.is_empty() {
                continue;
            }
            has = true;
            match crate::vehicle_functions::blob(&bytes) {
                Some(blob) => set(&mut x, name, Val::Data(blob))?,
                None => note(&mut lost, format!("damage response: {name} is not a mapping function of a known length: left empty")),
            }
        }
        if has {
            out.push(x);
        }
    }
    // The camera: one class's numbers, the All class first.
    let mut camera = Vec::new();
    for ty in [2, 1, 0] {
        for e in classes.iter().filter(|e| e.int("type") == Some(ty)) {
            if float(e, "camera_impulse_duration")? != 0.0 || float(e, "shake_duration")? != 0.0 {
                camera.push((ty, e));
            }
        }
    }
    let names = ["shielded", "unshielded", "all"];
    for (k, (ty, e)) in camera.iter().enumerate() {
        if k == 0 && !own_camera {
            for (h2, h3) in RESPONSE_CAMERA {
                put(r, h2, num(e, h3)?)?;
            }
        } else if k == 0 {
            note(&mut lost, "damage response: camera impulse and shake: the damage effect's own are kept (by design: Halo 2 holds the camera impulse and shake on the damage effect)".into());
        } else {
            note(&mut lost, format!("damage response: camera impulse and shake of the {} class: Halo 2 has one set (by design: Halo 2's damage effect has one camera impulse and shake)", names[*ty as usize]));
        }
    }
    for why in directional_flash(r, classes)? {
        note(&mut lost, why);
    }
    Ok((out, lost))
}

/// A damage response's directional flash (`drdf` class `+0x38..+0x5c`) in
/// the `jpt!`'s Halo 3 extension, which the HUD's damage glow reads
/// (docs/games/h3/hud.md, "Damage glow"). Each flashing class (a duration
/// above 0) fills its slot, shielded or unshielded, with its duration,
/// fade and colour; an `all` class fills both, and a class of the slot's
/// own type wins over it. The size, inner and outer scale are the first
/// flashing class's; a later class whose three differ is returned named.
/// With no flashing class every field is 0, which draws no glow.
pub fn directional_flash(r: &mut Record, classes: &[Struct]) -> Result<Vec<String>> {
    let mut lost = Vec::new();
    let mut duration = [0.0f32; 2];
    let mut fade = [0i64; 2];
    let mut colour = [vec![0.0f32; 4], vec![0.0f32; 4]];
    let mut own = [false; 2];
    let mut shape: Option<[f32; 3]> = None;
    for e in classes {
        let seconds = float(e, "directional_flash_duration")?;
        if seconds <= 0.0 {
            continue;
        }
        let ty = int(e, "type")?;
        let c = match num(e, "directional_flash_flash_color")? {
            Num::Floats(v) if v.len() == 4 => v,
            other => return Err(invalid(format!("drdf directional_flash_flash_color: {other:?} is not four floats"))),
        };
        let slots: &[usize] = match ty {
            0 => &[0],
            1 => &[1],
            _ => &[0, 1],
        };
        for &k in slots {
            if ty == 2 && own[k] {
                continue;
            }
            own[k] |= ty != 2;
            duration[k] = seconds;
            fade[k] = int(e, "directional_flash_fade_function")?;
            colour[k] = c.clone();
        }
        let s = [float(e, "size")?, float(e, "inner_scale")?, float(e, "outer_scale")?];
        match shape {
            None => shape = Some(s),
            Some(first) if first != s => {
                let why = "damage response: directional flash: a second class's size, inner and outer scale differ from the first's: the first's are kept (by design: the extension carries one shape)".to_owned();
                if !lost.contains(&why) {
                    lost.push(why);
                }
            }
            Some(_) => {}
        }
    }
    let [size, inner, outer] = shape.unwrap_or([0.0; 3]);
    put(r, "h3_directional_flash_duration", Num::Floats(duration.to_vec()))?;
    put(r, "h3_directional_flash_fade_shielded", Num::Int(fade[0]))?;
    put(r, "h3_directional_flash_fade_unshielded", Num::Int(fade[1]))?;
    put(r, "h3_directional_flash_size", Num::Float(size))?;
    put(r, "h3_directional_flash_inner_scale", Num::Float(inner))?;
    put(r, "h3_directional_flash_outer_scale", Num::Float(outer))?;
    let [shielded, unshielded] = colour;
    put(r, "h3_directional_flash_shielded_color", Num::Floats(shielded))?;
    put(r, "h3_directional_flash_unshielded_color", Num::Floats(unshielded))?;
    Ok(lost)
}

/// A damage response's (`drdf`) classes as a whole Halo 2 damage effect of no
/// damage: its radius and damage are zero, its player responses and camera
/// are the classes' ([`damage_response_classes`]); what Halo 2 has no field
/// for is returned named. A weapon's firing, misfire and empty damage name a
/// `drdf` in Halo 3 (the shake, rumble and flash of the shot).
pub fn damage_response_effect(classes: &[Struct]) -> Result<(Record, Vec<String>)> {
    let d = def(b"jpt!");
    let mut r = defs::default_record(d);
    let (responses, lines) = damage_response_classes(&mut r, child(d, "player_responses"), classes, false)?;
    set(&mut r, "player_responses", Val::Block(responses))?;
    Ok((r, lines))
}

/// What a damage effect that names a damage response tells of its own
/// player responses' screen flash ([`responses_with_classes`]).
pub const OWN_FLASH_SUPERSEDED: &str = "player responses: the effect's own screen flash is left out (by design: the damage response it names is its hit feedback; its classes' flash, whose intensity is 0 on the retail maps, is the one written)";

/// A damage effect's own player responses (`own`) with the classes of the
/// damage response it names (`classes`, [`damage_response_classes`]): the
/// classes first, so Halo 2's pick of the first response of a hit's class
/// (`0x00153dc3`, docs/engine/sim-objects/damage-flash.md) takes the
/// damage response's, then the effect's own with their screen flash
/// cleared (type none, duration and intensity 0; the vibration kept).
/// Answers whether one of the effect's own had a flash to clear.
pub fn responses_with_classes(own: &mut Vec<Record>, classes: Vec<Record>) -> Result<bool> {
    let mut flashed = false;
    for x in own.iter_mut() {
        let lit = |n: &str| matches!(x.at(n), Some(Val::Float(v)) if *v != 0.0);
        flashed |= lit("duration") && lit("maximum_intensity");
        put(x, "type", Num::Int(0))?;
        put(x, "duration", Num::Float(0.0))?;
        put(x, "maximum_intensity", Num::Float(0.0))?;
    }
    let rest = std::mem::replace(own, classes);
    own.extend(rest);
    Ok(flashed)
}

/// The damage flag bits (`jpt! +0x14`) both games share: 0 to 15 but 11
/// (Halo 2's obsolete multiplayer headshot bit, Halo 3's transfer damage).
pub const DAMAGE_FLAGS_KEPT: u32 = 0xffff & !(1 << 11);

/// The damage flag bits (`jpt! +0x14`) the `jpt!` Halo 3 extension carries
/// as `h3_flags` (docs/games/h3/bipeds.md, "The extension bytes"): bit
/// 11 (transfer damage always uses minimum) as bit 0 and bits 16 to 22 as
/// bits 1 to 7.
pub const DAMAGE_FLAGS_EXTENDED: u32 = 1 << 11 | 0x7f << 16;

/// Halo 3's damage flags as the extension's `h3_flags` word
/// ([`DAMAGE_FLAGS_EXTENDED`]).
pub fn h3_damage_flags(flags: u32) -> u32 {
    (flags >> 11 & 1) | (flags >> 16 & 0x7f) << 1
}

/// Material response fields copied: (Halo 2, Halo 3).
pub const RESPONSE_ELEMENT_FIELDS: &[(&str, &str)] = &[
    ("potential_response", "potential_response"),
    ("chance", "chance_fraction"),
    ("angle_bounds", "between_angle"),
    ("velocity_bounds", "and_velocity"),
    ("scale_effects_by", "scale_effects_by"),
    ("angular_noise", "angular_noise"),
    ("velocity_noise", "velocity_noise"),
    ("initial_friction", "initial_friction"),
    ("maximum_distance", "maximum_distance"),
    ("parallel_friction", "parallel_friction"),
    ("perpendicular_friction", "perpendicular_friction"),
];

/// Halo 2's `foot` kind of a projectile's response word 0: the impact
/// effect set (`0xfd7d0`) a projectile hit asks for is kind `15 + word`
/// (`projectile_hit::impact::arms`, ids `0x0f` to `0x14`: words 0 to 5), one
/// element per global material. Retail weapons' feet hold their impacts there.
pub const FOOT_FIRST_RESPONSE_KIND: usize = 15;
/// Kinds of a retail weapon `foot` (the smg's has 21).
pub const FOOT_KINDS: usize = 21;

/// One effect a projectile plays on impact with a material: the global
/// material (name and index), the response words (first, potential) its
/// response row answers a hit with, and the converted effect.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactEffect {
    pub material: String,
    pub index: i16,
    pub words: [i64; 2],
    pub effect: TagKey,
}

/// The projectile's material effects `foot` (`obje +0x54`): each impact
/// effect under the kind its response word asks for (both words, when the
/// potential response differs), as an element of that material. `None` when
/// no effect lands on a kind Halo 2 asks for. Halo 2 answers no impact effect
/// while the projectile has no `foot` (`docs/games/h1/objects/rebuild-effects.md`,
/// "Projectile impact effects").
pub fn impact_foot(effects: &[ImpactEffect]) -> Result<Option<(Block, Refs)>> {
    let d = def(b"foot");
    let (kd, ed) = (child(d, "effects"), child(d, "effects.effects"));
    let mut refs = Refs::new();
    let mut kinds: Vec<Vec<Record>> = (0..FOOT_KINDS).map(|_| Vec::new()).collect();
    let mut placed: BTreeSet<(usize, i16)> = BTreeSet::new();
    for e in effects {
        for word in e.words {
            let Some(kind) = usize::try_from(word).ok().filter(|w| *w <= 5).map(|w| FOOT_FIRST_RESPONSE_KIND + w).filter(|k| *k < FOOT_KINDS) else {
                continue;
            };
            if !placed.insert((kind, e.index)) {
                continue;
            }
            let mut x = defs::default_record(ed);
            set(&mut x, "effect", Val::tag(FourCC(*b"effe"), refs.id(&e.effect)))?;
            set(&mut x, "material", Val::text(&e.material))?;
            put(&mut x, "material_index", Num::Int(i64::from(e.index)))?;
            // 1 on every retail effect element seen.
            set(&mut x, "sweetener_mode", Val::Enum(1))?;
            kinds[kind].push(x);
        }
    }
    if placed.is_empty() {
        return Ok(None);
    }
    let mut out = Vec::new();
    for effects in kinds {
        let mut k = defs::default_record(kd);
        set(&mut k, "effects", Val::Block(effects))?;
        out.push(k);
    }
    let mut r = defs::default_record(d);
    set(&mut r, "effects", Val::Block(out))?;
    Ok(Some((built(d, &r)?, refs)))
}

/// A trigger's Halo 2 behaviour for Halo 3's, the value Halo 2's trigger
/// loop runs (docs/games/h3/weapons.md, "Triggers"): spew, latch,
/// latch-autofire, charge, latch-zoom and latch-rocketlauncher (0 to 5) are
/// both games'. Halo 3's spew-charge (6, the Spartan laser) and sword-charge
/// (7) charge as Halo 2's charge (3) does: `charging_time`, `charged_time`
/// and `overcharged_action` are Halo 2's fields of the same meaning, the
/// first barrel fires on an early release and the second on the discharge.
/// What spew-charge adds (a fresh press per charge, the first barrel while
/// charging) is the registered step's `ChargeRule`, read from the sidecar's
/// `behavior_h3`. Sword-charge's strike at the discharge has no Halo 2
/// counterpart and is named (no multiplayer weapon uses 7).
pub fn trigger_behavior(h3: i64) -> (i64, Option<&'static str>) {
    match h3 {
        0..=5 => (h3, None),
        6 => (3, None),
        7 => (3, Some("sword charge: the melee strike at the discharge has no Halo 2 counterpart; it charges as charge")),
        _ => (0, Some("an unnamed trigger behaviour: spew")),
    }
}

/// A Halo 3 weapon type (`+0x406`) in Halo 2 (`+0x292`): undefined,
/// shotgun, needler, plasma pistol, plasma rifle and rocket launcher (0 to
/// 5) are both games'; the energy blade, Spartan laser, shield and Scarab
/// gun (6 to 9) are undefined in Halo 2: the retail field holds 0 and the
/// weapon extension carries the Halo 3 value (`h3_weapon_type`). A value
/// beyond 9 is named.
pub fn weapon_type(h3: i64) -> (i64, Option<String>) {
    match h3 {
        0..=5 => (h3, None),
        6..=9 => (0, None),
        _ => (0, Some(format!("weapon type {h3} has no Halo 2 value: undefined"))),
    }
}

/// A Halo 3 multiplayer weapon type (`+0x404`) in Halo 2 (`+0x290`):
/// none, flag, ball and juggernaut keep their values; the headhunter head
/// (3) has none, named.
pub fn multiplayer_weapon_type(h3: i64) -> (i64, Option<String>) {
    match h3 {
        0 | 1 | 2 | 4 => (h3, None),
        _ => (0, Some(format!("multiplayer weapon type {h3} has no Halo 2 value: none"))),
    }
}

/// A Halo 3 material response (`default_response`, `potential_response`):
/// 0 to 6 are both games'; turn physical (7) is not Halo 2's.
pub fn response(h3: i64) -> Option<i64> {
    (0..=6).contains(&h3).then_some(h3)
}

/// Halo 2's rate for a time: its inverse, 1000 for none.
pub fn rate(seconds: f32) -> f32 {
    if seconds > 0.0 { seconds.recip() } else { 1000.0 }
}

/// Halo 2's velocity change distance and its inverse for a projectile:
/// none and 1 when the speed does not change, else Halo 3's acceleration
/// range and one over its length (Halo 2 scales the travelled distance
/// past the lower bound by it, E `0x000f9527..0x000f954e`), none and 0
/// for an empty range (the Halo 1 conversion's rule,
/// `h1_objects::arsenal`).
pub fn velocity_change(initial: f32, final_: f32, range: [f32; 2]) -> ([f32; 2], f32) {
    let length = range[1] - range[0];
    if initial == final_ {
        ([0.0, 0.0], 1.0)
    } else if length.is_finite() && length > 0.0 {
        (range, length.recip())
    } else {
        ([0.0, 0.0], 0.0)
    }
}

// ---- reading the Halo 3 tag -------------------------------------------------

/// A numeric value of either game's field.
#[derive(Clone, Debug, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f32),
    Floats(Vec<f32>),
    Ints(Vec<i64>),
}

/// The numeric value of Halo 3 field `name` of `s`.
pub fn num(s: &Struct, name: &str) -> Result<Num> {
    Ok(match s.get(name) {
        Some(Value::Int(v)) => Num::Int(*v),
        Some(Value::Enum(v) | Value::Flags(v) | Value::StringId(v) | Value::Datum(v)) => Num::Int(i64::from(*v)),
        Some(Value::Float(v)) => Num::Float(*v),
        Some(Value::Floats(v)) => Num::Floats(v.clone()),
        Some(Value::Ints(v)) => Num::Ints(v.iter().map(|x| i64::from(*x)).collect()),
        Some(other) => return Err(invalid(format!("{} {name}: {other:?} is not a number", s.def.name))),
        None => return Err(invalid(format!("{} has no field {name}", s.def.name))),
    })
}

fn int(s: &Struct, name: &str) -> Result<i64> {
    match num(s, name)? {
        Num::Int(v) => Ok(v),
        other => Err(invalid(format!("{} {name}: {other:?} is not an integer", s.def.name))),
    }
}

fn float(s: &Struct, name: &str) -> Result<f32> {
    match num(s, name)? {
        Num::Float(v) => Ok(v),
        other => Err(invalid(format!("{} {name}: {other:?} is not a float", s.def.name))),
    }
}

fn floats(s: &Struct, name: &str) -> Result<Vec<f32>> {
    match num(s, name)? {
        Num::Floats(v) => Ok(v),
        other => Err(invalid(format!("{} {name}: {other:?} is not several floats", s.def.name))),
    }
}

fn elements<'a>(s: &'a Struct, name: &str) -> Result<&'a [Struct]> {
    s.block(name).ok_or_else(|| invalid(format!("{} has no block {name}", s.def.name)))
}

/// The tag a reference field names, `None` for none; an error when it
/// names a group other than `group`.
pub fn reference(s: &Struct, name: &str, group: &str) -> Result<Option<H3Id>> {
    let r = s.tag_ref(name).ok_or_else(|| invalid(format!("{} has no reference {name}", s.def.name)))?;
    if r.datum.is_none() {
        return Ok(None);
    }
    let want = FourCc::new(group).ok_or_else(|| invalid("a group is four characters"))?;
    if r.group != want {
        return Err(invalid(format!("{} {name}: names group {}, not {group}", s.def.name, r.group)));
    }
    Ok(Some(r.datum))
}

/// Whether reference field `name` names a tag (of any group).
pub(crate) fn names_tag(s: &Struct, name: &str) -> bool {
    s.tag_ref(name).is_some_and(|r| !r.datum.is_none())
}

// ---- writing the Halo 2 tag ---------------------------------------------------

fn def(group: &[u8; 4]) -> &'static StructDef {
    Defs::builtin().group(FourCC(*group)).expect("a Halo 2 definition")
}

fn child<'a>(d: &'a StructDef, path: &str) -> &'a StructDef {
    d.child(path).unwrap_or_else(|| panic!("Halo 2 {} has no block {path}", d.name))
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| invalid(e.to_string()))
}

/// The tag's root in Halo 3's format, the store's: a group with an engine
/// extension (`weap`, `proj`) has its whole root and the `h2ex` signature
/// (the `·h3` marker's area, docs/games/h3/weapon-sim.md), the extension at
/// its defaults where the record sets none.
fn built(d: &StructDef, r: &Record) -> Result<Block> {
    defs::to_built_as(d, r, tags::repo::TagFormat::Halo3, &mut |_| None).map_err(|e| invalid(e.to_string()))
}

fn le(v: &Num, width: usize) -> Option<Vec<u8>> {
    let out: Vec<u8> = match v {
        Num::Int(x) if width == 4 => (*x as u32).to_le_bytes().to_vec(),
        Num::Int(x) if width == 2 => (*x as u16).to_le_bytes().to_vec(),
        Num::Int(x) if width == 1 => vec![*x as u8],
        Num::Float(x) if width == 4 => x.to_le_bytes().to_vec(),
        Num::Floats(xs) if width == 4 * xs.len() => xs.iter().flat_map(|x| x.to_le_bytes()).collect(),
        Num::Ints(xs) if width == 2 * xs.len() => xs.iter().flat_map(|x| (*x as u16).to_le_bytes()).collect(),
        _ => return None,
    };
    Some(out)
}

/// Writes `v` to Halo 2 field `path` of `r` in the form the field has: an
/// integer, enum, flag word, float, list, or the bytes of a field the
/// definition does not name (little-endian).
pub fn put(r: &mut Record, path: &str, v: Num) -> Result<()> {
    let cur = r.at(path).ok_or_else(|| invalid(format!("Halo 2 has no field {path}")))?;
    let val = match (cur, &v) {
        (Val::Int(_), Num::Int(x)) => Val::Int(*x),
        (Val::Enum(_), Num::Int(x)) => Val::Enum(*x as u32),
        (Val::Flags(_), Num::Int(x)) => Val::Flags(*x as u32),
        (Val::Word(_), Num::Int(x)) => Val::Word(*x as u32),
        (Val::Float(_), Num::Float(x)) => Val::Float(*x),
        (Val::List(l), Num::Floats(xs)) if l.len() == xs.len() => Val::floats(xs),
        (Val::List(l), Num::Ints(xs)) if l.len() == xs.len() => Val::List(xs.iter().map(|x| Val::Int(*x)).collect()),
        (Val::Bytes(b), _) => Val::Bytes(
            le(&v, b.len()).ok_or_else(|| invalid(format!("{path}: {v:?} does not fill its {} bytes", b.len())))?,
        ),
        (cur, v) => return Err(invalid(format!("{path}: {v:?} where the field holds {cur:?}"))),
    };
    set(r, path, val)
}

/// Copies each (Halo 2, Halo 3) pair of `fields` from `s` into `r`.
pub fn copy(r: &mut Record, s: &Struct, fields: &[(&str, &str)]) -> Result<()> {
    for (h2, h3) in fields {
        put(r, h2, num(s, h3)?)?;
    }
    Ok(())
}

/// Writes the object header under `obje` (`item.obje`, `object`): the
/// type, the Halo 3 tag's bounding sphere, the model and, when it has one,
/// the render model as its one predicted resource (kind 2, index -1, as
/// [`objects::object_root`] writes it).
fn header(r: &mut Record, d: &StructDef, obje: &str, ty: u32, s: &Struct, model: Option<(TagId, TagId)>) -> Result<()> {
    set(r, &format!("{obje}.object_type"), Val::Enum(ty))?;
    put(r, &format!("{obje}.bounding_radius"), Num::Float(float(s, "bounding_radius")?))?;
    put(r, &format!("{obje}.bounding_offset"), Num::Floats(floats(s, "bounding_offset")?))?;
    let (hlmt, mode) = model.unwrap_or((TagId::NULL, TagId::NULL));
    set(r, &format!("{obje}.model"), Val::tag(FourCC(*b"hlmt"), hlmt))?;
    if mode != TagId::NULL {
        let pd = child(d, &format!("{obje}.predicted_resources"));
        let mut p = defs::default_record(pd);
        set(&mut p, "type", Val::Enum(2))?;
        set(&mut p, "resource_index", Val::Int(-1))?;
        set(&mut p, "tag", Val::Datum(Target::Id(mode)))?;
        set(r, &format!("{obje}.predicted_resources"), Val::Block(vec![p]))?;
    }
    Ok(())
}

/// The item layer under `item` from a Halo 3 item: its flags Halo 2 has
/// (bits 0 to 2), message index, sort order and ground scales (Halo 3's
/// 0 is 1).
fn item_layer(r: &mut Record, s: &Struct) -> Result<()> {
    put(r, "item.flags", Num::Int(int(s, "item_flags")? & 0x7))?;
    copy(r, s, &[("item.old_message_index", "old_message_index"), ("item.sort_order", "sort_order")])?;
    for (h2, h3) in [
        ("item.multiplayer_on_ground_scale", "multiplayer_ground_scale"),
        ("item.campaign_on_ground_scale", "campaign_ground_scale"),
    ] {
        let v = float(s, h3)?;
        put(r, h2, Num::Float(if v == 0.0 { 1.0 } else { v }))?;
    }
    Ok(())
}

/// The names of the bits of flag field `name` of `s` set outside `kept`.
pub fn flag_losses(s: &Struct, name: &str, kept: u32) -> Result<Vec<String>> {
    let v = int(s, name)? as u32 & !kept;
    if v == 0 {
        return Ok(Vec::new());
    }
    let i = s.def.index(name).ok_or_else(|| invalid(format!("{} has no field {name}", s.def.name)))?;
    let bits: &[(u32, String)] = match &s.def.fields[i].kind {
        h3_map::def::Kind::Flags(_, bits) => bits,
        _ => &[],
    };
    let out = (0..32)
        .filter(|bit| v & (1 << bit) != 0)
        .map(|bit| bits.iter().find(|(b, _)| *b == bit).map_or_else(|| format!("bit {bit}"), |(_, n)| n.clone()))
        .collect();
    Ok(out)
}

/// The folder of the Spartan's first-person weapon graphs, which the biped
/// step stores under their Halo 3 paths (`characters::FIRST_PERSON_GRAPHS`).
pub const FIRST_PERSON_GRAPHS: &str = "objects\\characters\\masterchief\\fp\\weapons\\";

/// The suffix of the HUD step's `nhdt` for a Halo 3 `chdt`
/// (`hud::NHDT_SUFFIX`): a weapon's HUD is `<chdt path>_h3_hud`.
pub const HUD_SUFFIX: &str = "_h3_hud";

/// The key of the Halo 2 HUD the HUD step stores for the `chdt` `id`.
pub fn hud_key<R: Read + Seek>(m: &h3_map::H3Map<R>, id: H3Id, prefix: &str) -> Result<TagKey> {
    let path = m.tag_name(id).ok_or_else(|| invalid(format!("tag {id:?} has no name")))?;
    Ok(crate::structure::key(prefix, FourCC(*b"nhdt"), &format!("{path}{HUD_SUFFIX}")))
}

// ---- the conversion -----------------------------------------------------------

/// The losses of a chain, by key.
type Losses = Vec<(TagKey, String)>;

/// Stores a Halo 3 sound (`snd!`) an item or one of its effects names, as
/// the import stores its ambient sounds (`h3_assets::sounds::sound_to_store`),
/// and gives its key; or says why it is not stored. A chain names a sound
/// only once it is stored, so a build never reaches a missing one.
pub type Sounds<'s, R> = dyn FnMut(&mut MapSet<R>, H3Id) -> std::result::Result<TagKey, String> + 's;

/// The contrail constructor (0x17bb50) keeps the attachment's primary
/// function. Both creation and update (0x17bba0, 0x17bce6) test it. Only
/// carry direct exports the projectile handler (0xfbe70) can drive, with
/// no identity substitution or lost dependencies.
fn check_trail_scale(all: &[FunctionSource], name: &str) -> Result<()> {
    if name.is_empty() {
        return Ok(());
    }
    let mut matching = all.iter().filter(|f| f.export == name);
    let Some(f) = matching.next() else {
        return Err(invalid(format!("no projectile function exports {name}")));
    };
    if matching.next().is_some() {
        return Err(invalid(format!("multiple projectile functions export {name}")));
    }
    if !matches!(f.import.as_str(), "projectile_attach" | "acceleration_range")
        || !f.turn_off_with.is_empty()
        || !f.scale_by.is_empty()
        || f.flags & !vehicle_functions::FLAGS_H2 != 0
        || !f.minimum.is_finite()
        || vehicle_functions::blob(&f.data).is_none()
    {
        return Err(invalid(format!("cannot carry the projectile function {name} from {}", f.import)));
    }
    Ok(())
}

struct Cx<'a, 's, R> {
    set: &'a mut MapSet<R>,
    prefix: &'a str,
    halo2: &'a [String],
    sounds: Option<&'a mut Sounds<'s, R>>,
    tags: Vec<Out>,
    done: BTreeSet<TagKey>,
    debris_keys: BTreeMap<H3Id, TagKey>,
    /// The projectiles being converted: a projectile whose effect spawns it
    /// again names the tag the outer call writes.
    projecting: BTreeSet<TagKey>,
    /// Each sound tried: its key, or why it is not stored.
    sound_keys: BTreeMap<TagKey, std::result::Result<TagKey, String>>,
    /// Each effect tried: its key when written, `None` when it has no part
    /// Halo 2 plays.
    effect_keys: BTreeMap<TagKey, Option<TagKey>>,
    /// Halo 2's compiled particle stems, when the caller read a Halo 2 map:
    /// without them every effect's particle systems are left out, named.
    particles: Option<&'a [ParticleShader]>,
    /// Each `prt3` tried: its blend code and palette tint, or why it did
    /// not convert.
    particle_keys: BTreeMap<TagKey, std::result::Result<(u16, [f32; 3], bool), String>>,
    materials: BTreeSet<TagKey>,
    losses: Losses,
}

impl<R: Read + Seek> Cx<'_, '_, R> {
    fn key(&self, id: H3Id) -> Result<TagKey> {
        h3_key(&self.set.main, id, self.prefix)
    }

    fn loss(&mut self, key: &TagKey, why: impl Into<String>) {
        self.losses.push((key.clone(), why.into()));
    }

    /// Names each reference of `s` in `slots` that names a tag as left out:
    /// `what` says why.
    fn left_out(&mut self, key: &TagKey, s: &Struct, slots: &[&str], what: &str) {
        let set: Vec<&str> = slots.iter().copied().filter(|n| names_tag(s, n)).collect();
        if !set.is_empty() {
            self.loss(key, format!("{what}: {}", set.join(", ")));
        }
    }

    fn push(&mut self, out: Out) {
        if self.done.insert(out.key.clone()) {
            self.tags.push(out);
        }
    }

    /// The sound `id`, stored once through the import's sink
    /// ([`Sounds`]): its key, or why it is not stored.
    fn sound(&mut self, id: H3Id) -> std::result::Result<TagKey, String> {
        let key = self.key(id).map_err(|e| e.to_string())?;
        if let Some(r) = self.sound_keys.get(&key) {
            return r.clone();
        }
        let r = match self.sounds.as_mut() {
            Some(store) => store(self.set, id),
            None => Err("no sound store given: Halo 3 item sounds convert in the import".to_owned()),
        };
        self.sound_keys.insert(key, r.clone());
        r
    }

    /// Each event's particle systems of effect `s` as specs
    /// ([`particles::Planned`]), their `prt3` converted and held; `None`
    /// when no Halo 2 stems were given.
    fn plan_particles(&mut self, s: &Struct) -> Option<particles::Planned> {
        self.particles?;
        let mut planned = Vec::new();
        for e in s.block("events").unwrap_or_default() {
            let d = e.floats("duration_bounds").unwrap_or(&[]);
            let duration = (d.first().copied().unwrap_or(0.0) + d.get(1).copied().unwrap_or(0.0)) * 0.5;
            let mut event = Vec::new();
            for sys in e.block("particle_systems").unwrap_or_default() {
                event.push(self.particle_system(sys, duration));
            }
            planned.push(event);
        }
        Some(planned)
    }

    /// One particle system of an effect as a spec: its `prt3` converted
    /// once, its first emitter read ([`particles::read_emitter`]).
    fn particle_system(&mut self, sys: &Struct, duration: f32) -> std::result::Result<particles::SystemSpec, String> {
        let r = sys.tag_ref("particle").filter(|r| !r.datum.is_none()).copied().ok_or("it names no prt3")?;
        let (key, blend, tint, palette) = self.particle(r.datum)?;
        let emitter = sys.block("emitters").and_then(<[Struct]>::first).ok_or("it has no emitter")?;
        let location = sys.int("location_index").unwrap_or(0);
        let read = particles::read_emitter(emitter);
        let key = self.particle_curves(&key, &read);
        let mut spec = particles::spec(&read, &key, blend, duration, location)?.tinted(tint);
        spec.lost = particles::not_carried(emitter);
        if palette {
            spec.lost.insert(0, particles::PALETTE_LOSS.into());
        }
        if let Some(m) = read.movement {
            let (mk, root) = particles::movement_tag_of(self.prefix, &m)?;
            self.push(Out { key: mk.clone(), root, raw: Vec::new(), refs: Refs::new() });
            spec.movement = Some(mk);
        }
        Ok(spec)
    }

    /// The `prt3` `base` as the system `read` plays it: `base`, or when the
    /// emitter's size or alpha is a curve, or its particle rotates, a copy of
    /// it carrying them ([`particles::with_look`]), written once under its
    /// own key ([`particles::look_key`]).
    fn particle_curves(&mut self, base: &TagKey, read: &particles::Emitter) -> TagKey {
        let look = particles::Look::of(read);
        if look.is_plain() {
            return base.clone();
        }
        let key = particles::look_key(base, &look);
        if self.tags.iter().any(|o| o.key == key) {
            return key;
        }
        let Some(from) = self.tags.iter().find(|o| o.key == *base).map(|o| (o.root.clone(), o.refs.clone())) else {
            return base.clone();
        };
        match particles::with_look(&from.0, &look) {
            Ok(root) => {
                self.push(Out { key: key.clone(), root, raw: Vec::new(), refs: from.1 });
                key
            }
            Err(why) => {
                self.loss(base, format!("its size, alpha and rotation did not carry: {why}"));
                base.clone()
            }
        }
    }

    /// The `prt3` `id` as a Halo 2 `prt3`, written once: its key, blend
    /// code and palette tint (white without a palette), or why it did not
    /// convert.
    fn particle(&mut self, id: H3Id) -> std::result::Result<(TagKey, u16, [f32; 3], bool), String> {
        let key = self.key(id).map_err(|e| e.to_string())?;
        if let Some(r) = self.particle_keys.get(&key) {
            return r.clone().map(|(b, t, p)| (key, b, t, p));
        }
        let shaders = self.particles.ok_or_else(|| "no Halo 2 particle stems were given".to_owned())?;
        let made = particles::convert_prt3(&mut self.set.main, id, key.clone(), self.prefix, shaders);
        let r = made.map(|mut p| {
            let blend = p.blend;
            // The gradient's colour over the particle's age is the `prt3`'s
            // colour (the emitter tint then stays white); a gradient that does
            // not read stays a tint, and its colour over the age a loss.
            let stops = p.palette.as_deref().and_then(|path| particles::palette_stops(&mut *self.set, path));
            let carried = stops.and_then(|s| particles::with_colour(&p.root, s).ok());
            let (tint, palette) = match carried {
                Some(root) => {
                    p.root = root;
                    ([1.0; 3], false)
                }
                None => (p.palette.as_deref().and_then(|path| particles::palette_tint(&mut *self.set, path)).unwrap_or([1.0; 3]), p.palette.is_some()),
            };
            self.push(Out { key: p.key, root: p.root, raw: Vec::new(), refs: p.refs });
            (blend, tint, palette)
        });
        if let Err(why) = &r {
            self.loss(&key, format!("its particle did not convert: {why}"));
        }
        self.particle_keys.insert(key.clone(), r.clone());
        r.map(|(b, t, p)| (key, b, t, p))
    }

    /// The effect `id` as a Halo 2 `effe` ([`effects::convert`]), written
    /// once: its key, or `None` when no part of it is one Halo 2 plays
    /// (named under the effect's key).
    fn effect(&mut self, id: H3Id) -> Result<Option<TagKey>> {
        let key = self.key(id)?;
        if let Some(k) = self.effect_keys.get(&key) {
            return Ok(k.clone());
        }
        let tag = self.set.main.read_typed(id)?;
        let s = &tag.root;
        let markers: Vec<String> = s
            .block("locations")
            .unwrap_or_default()
            .iter()
            .map(|l| {
                let sid = l.int("marker_name").unwrap_or(0) as u32;
                if sid == 0 { String::new() } else { self.set.main.string_id(sid).unwrap_or("").to_owned() }
            })
            .collect();
        let planned = self.plan_particles(s);
        let e = effects::convert_in(s, &markers, &mut |group, datum, cx| match group.to_string().as_str() {
            "snd!" => match self.sound(datum) {
                Ok(k) => effects::Part::Kept(FourCC(*b"snd!"), k),
                Err(why) => effects::Part::Lost(format!("its sound is not stored: {why}")),
            },
            "jpt!" => match self.damage(datum) {
                Ok(k) => effects::Part::Kept(FourCC(*b"jpt!"), k),
                Err(why) => effects::Part::Lost(format!("its damage effect did not convert: {why}")),
            },
            "ligh" => match self.light(datum) {
                Ok(k) => effects::Part::Kept(FourCC(*b"ligh"), k),
                Err(e) => effects::Part::Lost(format!("its light did not convert: {e}")),
            },
            "lens" => match self.lens(datum) {
                Ok(k) => effects::Part::Kept(FourCC(*b"lens"), k),
                Err(e) => effects::Part::Lost(format!("its lens flare did not convert: {e}")),
            },
            "decs" => match self.decal(datum) {
                Ok(k) => effects::Part::Kept(FourCC(*b"deca"), k),
                Err(why) => effects::Part::Lost(format!("its decal did not convert: {why}")),
            },
            "proj" => match self.projectile(datum) {
                Ok(k) => effects::Part::Kept(FourCC(*b"proj"), k),
                Err(e) => effects::Part::Lost(format!("its projectile did not convert: {e}")),
            },
            "bloc" => match self.spawned_object(datum, true) {
                Ok(k) => effects::Part::Kept(k.group, k),
                Err(e) => effects::Part::Lost(format!("its crate did not convert: {e}")),
            },
            "beam" => self.beam(datum, cx.lifetime),
            // The effect's looping sound (`effe` `looping_sound`) goes through the same sound store.
            "lsnd" => match self.sound(datum) {
                Ok(k) => effects::Part::Kept(FourCC(*b"lsnd"), k),
                Err(why) => effects::Part::Lost(format!("its looping sound is not stored: {why}")),
            },
            "rwrd" => effects::Part::Kept(FourCC(*b"deca"), TagKey::new(FourCC(*b"deca"), effects::RIPPLE_DECAL)),
            other => effects::Part::Lost(effects::lost_kind(other)),
        }, planned.as_ref(), true)?;
        for l in e.losses {
            self.loss(&key, l);
        }
        let out = if e.parts == 0 {
            // An effect authored with no part and no particle system (the
            // submerged impacts of the material effects, the shotgun's
            // misfire) plays nothing in Halo 3 either.
            let authored_empty = s
                .block("events")
                .unwrap_or_default()
                .iter()
                .all(|ev| ev.block("parts").unwrap_or_default().is_empty() && ev.block("particle_systems").unwrap_or_default().is_empty());
            if authored_empty {
                self.loss(&key, format!("{NO_PART}: {EMPTY_BY_DESIGN}"));
            } else {
                self.loss(&key, NO_PART);
            }
            None
        } else {
            self.push(Out { key: key.clone(), root: e.root, raw: Vec::new(), refs: e.refs });
            Some(key.clone())
        };
        self.effect_keys.insert(key, out.clone());
        Ok(out)
    }

    /// The light `id` as a Halo 2 `ligh` ([`effects::light`]), written once.
    fn light(&mut self, id: H3Id) -> Result<TagKey> {
        let key = self.key(id)?;
        if self.done.contains(&key) {
            return Ok(key);
        }
        let tag = self.set.main.read_typed(id)?;
        // The light's lens flare is the same converted `lens` a lens part
        // names, written once.
        let lens = match tag.root.tag_ref("lens_flare").filter(|t| !t.datum.is_none()) {
            Some(t) => match self.lens(t.datum) {
                Ok(k) => Some(k),
                Err(e) => {
                    self.loss(&key, format!("its lens flare did not convert: {e}"));
                    None
                }
            },
            None => None,
        };
        let l = effects::light(&tag.root, lens.as_ref())?;
        for why in l.losses {
            self.loss(&key, why);
        }
        self.push(Out { key: key.clone(), root: l.root, raw: Vec::new(), refs: l.refs });
        Ok(key)
    }

    /// The lens flare `id` as a Halo 2 `lens` ([`effects::lens`]), written
    /// once, its bitmap the stored `bitm` of the flare's bitmap reference.
    fn lens(&mut self, id: H3Id) -> Result<TagKey> {
        let key = self.key(id)?;
        if self.done.contains(&key) {
            return Ok(key);
        }
        let tag = self.set.main.read_typed(id)?;
        let bitmap = match tag.root.tag_ref("bitmap").filter(|t| !t.datum.is_none()) {
            Some(t) => Some(self.key(t.datum)?),
            None => None,
        };
        let l = effects::lens(&tag.root, bitmap.as_ref())?;
        for why in l.losses {
            self.loss(&key, why);
        }
        self.push(Out { key: key.clone(), root: l.root, raw: Vec::new(), refs: l.refs });
        Ok(key)
    }

    /// The decal system `id` as a chain of Halo 2 `deca`s ([`effects::decal`]),
    /// one per element, the first written at its Halo 3 path and the rest at
    /// `<path>_<n>`: the first's key, or why not. Each element's bitmap is its
    /// render method's `base_map` (else `alpha_map`), the one the bitmap step
    /// stored.
    fn decal(&mut self, id: H3Id) -> std::result::Result<TagKey, String> {
        let h3 = self.key(id).map_err(|e| e.to_string())?;
        let key = TagKey::new(FourCC(*b"deca"), h3.path.clone());
        if self.done.contains(&key) {
            return Ok(key);
        }
        let systems = decals::elements(&mut self.set.main, id).map_err(|e| e.to_string())?;
        let prefix = self.prefix;
        let looks: Vec<Option<effects::DecalLook>> = systems
            .iter()
            .map(|sys| {
                let path = ["base_map", "alpha_map"]
                    .iter()
                    .find_map(|n| sys.method.params.textures.iter().find(|t| t.0 == *n).and_then(|t| t.1.clone()))?;
                let pick = |c: &str| sys.method.picks.iter().find(|(pc, _)| pc == c).map(|(_, o)| o.as_str());
                let tint = if pick("tinting") == Some("fully_modulated") { "tint_color" } else { "albedo_color" };
                Some(effects::DecalLook {
                    bitmap: shader::bitmap_key(prefix, &path),
                    picks: sys.method.picks.clone(),
                    tint: sys.method.params.float(tint).map(|c| [c[0], c[1], c[2]]),
                    clamp: sys.shape.clamp,
                    cull: sys.shape.cull,
                    fade: sys.fade,
                })
            })
            .collect();
        let tag = self.set.main.read_typed(id).map_err(|e| e.to_string())?;
        let base = h3.path.clone();
        let key_of = |n: usize| TagKey::new(FourCC(*b"deca"), if n == 0 { base.clone() } else { format!("{base}_{n}") });
        let chain = effects::decal(&tag.root, &looks, &key_of).map_err(|e| e.to_string())?;
        if chain.is_empty() {
            return Err("its render method names no base_map or alpha_map bitmap".into());
        }
        for (n, d) in chain.into_iter().enumerate() {
            let at = key_of(n);
            for why in d.losses {
                self.loss(&at, why);
            }
            self.push(Out { key: at, root: d.root, raw: Vec::new(), refs: d.refs });
        }
        Ok(key)
    }

    /// The beam `id` of an event that lives `lifetime` seconds, as the
    /// projectile that carries its contrails ([`Self::beam_tag`]).
    fn beam(&mut self, id: H3Id, lifetime: f32) -> effects::Part {
        match self.beam_tag(id, lifetime) {
            Ok(k) => effects::Part::Kept(FourCC(*b"proj"), k),
            Err(e) => effects::Part::Lost(format!("its beam did not convert: {e}")),
        }
    }

    /// What the render method of the beam or contrail system element `el`
    /// (number `n` of `owner`'s) decides of a Halo 2 contrail: its bitmap
    /// (`base_map`, else `alpha_map`), its colour (the palette gradient's
    /// tint when the albedo is palettized, else `colour`, else white) and its
    /// blend mode. What does not read or convert is named under `owner`.
    fn contrail_picture(&mut self, owner: &TagKey, group: FourCc, n: usize, el: &Struct, colour: Option<[f32; 3]>) -> (Option<TagKey>, [f32; 3], u16) {
        let mut bitmap = None;
        let mut palette = None;
        let mut palettized = false;
        let mut option = None;
        match shader::read_method(&mut self.set.main, group, el) {
            Ok(m) => {
                let texture = |name: &str| m.params.textures.iter().find(|t| t.0 == name).and_then(|t| t.1.clone());
                bitmap = texture("base_map").or_else(|| texture("alpha_map"));
                palette = texture("palette");
                let pick = |category: &str| m.picks.iter().find(|(c, _)| c == category).map(|(_, o)| o.clone());
                palettized = pick("albedo").is_some_and(|o| o != "diffuse_only");
                option = pick("blend_mode");
            }
            Err(e) => self.loss(owner, format!("{group} {n}: its render method did not read: {e}")),
        }
        let tint = match (palettized, palette) {
            (true, Some(path)) => particles::palette_tint(&mut *self.set, &path),
            _ => None,
        };
        let colour = tint.or(colour).unwrap_or([1.0; 3]);
        let (blend, why) = effects::contrail_blend(option.as_deref().unwrap_or("additive"));
        if let Some(why) = why {
            self.loss(owner, format!("{group} {n}: {why}"));
        }
        let bitmap = bitmap.map(|p| shader::bitmap_key(self.prefix, &p));
        if bitmap.is_none() {
            self.loss(owner, format!("{group} {n}: its render method names no bitmap: the contrail draws without a texture"));
        }
        (bitmap, colour, blend)
    }

    /// The `pphy` every contrail point names, written once.
    fn point_physics(&mut self) -> Result<TagKey> {
        let physics = crate::structure::key(self.prefix, FourCC(*b"pphy"), effects::POINT_PHYSICS_PATH);
        if !self.done.contains(&physics) {
            let root = effects::point_physics()?;
            self.push(Out { key: physics.clone(), root, raw: Vec::new(), refs: Refs::new() });
        }
        Ok(physics)
    }

    /// The Halo 3 contrail system `id` as one Halo 2 `cont` per element
    /// ([`effects::contrail`]), written once at the system's path (`_<n>`
    /// after it from the second element): the keys, in order.
    fn contrail_system(&mut self, id: H3Id) -> Result<Vec<TagKey>> {
        let h3 = self.key(id)?;
        let tag = self.set.main.read_typed(id)?;
        let systems = tag.root.block("contrail_system").unwrap_or_default();
        if systems.is_empty() {
            return Err(invalid(format!("{h3}: no contrail_system element")));
        }
        let physics = self.point_physics()?;
        let group = h3_map::FourCc::new("cntl").expect("fourcc");
        let mut keys = Vec::new();
        let mut fresh = false;
        for (n, el) in systems.iter().enumerate() {
            let key = TagKey::new(FourCC(*b"cont"), if n == 0 { h3.path.clone() } else { format!("{}_{n}", h3.path) });
            keys.push(key.clone());
            if self.done.contains(&key) {
                continue;
            }
            fresh = true;
            let sys = effects::read_contrail_system(el);
            let (bitmap, colour, blend) = self.contrail_picture(&h3, group, n, el, sys.look.colour);
            let c = effects::contrail(
                &sys.look,
                &effects::ContrailPicture { bitmap: bitmap.as_ref(), physics: &physics, colour, blend, lifetime: sys.lifespan, rate: sys.rate },
            )?;
            for why in c.losses {
                self.loss(&h3, format!("contrail {n}: {why}"));
            }
            self.push(Out { key, root: c.root, raw: Vec::new(), refs: c.refs });
        }
        if fresh {
            self.loss(&h3, effects::CONTRAIL_LOSS);
        }
        Ok(keys)
    }

    /// The contrails the effects a projectile attaches (`s`'s `attachments`
    /// of group `effe`) play as `cntl` parts: each converted
    /// ([`Self::contrail_system`]) with the marker its part's location names.
    /// Halo 2's effect parts play no contrail, so the projectile carries it.
    fn projectile_contrails(&mut self, owner: &TagKey, s: &Struct, functions: &[FunctionSource]) -> Vec<(TagKey, String, String)> {
        let mut out = Vec::new();
        for a in s.block("attachments").unwrap_or_default() {
            let Some(r) = a.tag_ref("type").filter(|r| !r.datum.is_none()).copied() else { continue };
            if r.group.to_string() != "effe" {
                continue;
            }
            let tag = match self.set.main.read_typed(r.datum) {
                Ok(tag) => tag,
                Err(why) => {
                    self.loss(owner, format!("cannot read attached effect {:?} for its contrails: {why}", r.datum));
                    continue;
                }
            };
            let markers = tag.root.block("locations").unwrap_or_default();
            for e in tag.root.block("events").unwrap_or_default() {
                for p in e.block("parts").unwrap_or_default() {
                    let Some(t) = p.tag_ref("type").filter(|t| !t.datum.is_none()).copied() else { continue };
                    if t.group.to_string() != "cntl" {
                        continue;
                    }
                    let location = p.int("location_index").unwrap_or(-1);
                    let Some(marker) = usize::try_from(location).ok().and_then(|i| markers.get(i)) else {
                        self.loss(owner, format!("contrail {:?} left out: no effect location {location}", t.datum));
                        continue;
                    };
                    let text = |s: &Struct, field: &str| match s.int(field)? as u32 {
                        0 => Some(String::new()),
                        id => self.set.main.string_id(id).filter(|s| !s.is_empty()).map(str::to_owned),
                    };
                    let Some(marker) = text(marker, "marker_name") else {
                        self.loss(owner, format!("contrail {:?} left out: unresolved marker at location {location}", t.datum));
                        continue;
                    };
                    let Some(scale) = text(a, "primary_scale") else {
                        self.loss(owner, format!("contrail {:?} left out: unresolved primary scale", t.datum));
                        continue;
                    };
                    if a.int("secondary_scale") != Some(0) {
                        self.loss(owner, format!("contrail {:?} left out: Halo 2 reads no secondary scale for a trail", t.datum));
                        continue;
                    }
                    if let Err(why) = check_trail_scale(functions, &scale) {
                        self.loss(owner, format!("contrail {:?} left out: {why}", t.datum));
                        continue;
                    }
                    match self.contrail_system(t.datum) {
                        Ok(keys) => {
                            for k in keys {
                                let trail = (k, marker.clone(), scale.clone());
                                if !out.contains(&trail) {
                                    out.push(trail);
                                }
                            }
                        }
                        Err(e) => self.loss(owner, format!("a contrail of an attached effect did not convert: {e}")),
                    }
                }
            }
        }
        out
    }

    /// The Halo 3 beam `id` as one Halo 2 `cont` per beam system
    /// ([`effects::contrail`]) and the `proj` carrying them
    /// ([`effects::beam_projectile`]), written once per lifetime at the
    /// beam's path: the carrier's key. Each system's picture is its render
    /// method's: the bitmap (`base_map`, else `alpha_map`), the colour (the
    /// palette gradient's tint when the albedo is palettized, else the colour
    /// function's first colour, else white) and the blend mode.
    fn beam_tag(&mut self, id: H3Id, lifetime: f32) -> Result<TagKey> {
        let h3 = self.key(id)?;
        let ms = (lifetime * 1000.0).round() as i64;
        let carrier = TagKey::new(FourCC(*b"proj"), format!("{}_carrier_{ms}ms", h3.path));
        if self.done.contains(&carrier) {
            return Ok(carrier);
        }
        let tag = self.set.main.read_typed(id)?;
        let systems = tag.root.block("beam_system").unwrap_or_default();
        if systems.is_empty() {
            return Err(invalid(format!("{h3}: no beam_system element")));
        }
        let physics = self.point_physics()?;
        let group = h3_map::FourCc::new("beam").expect("fourcc");
        let mut conts = Vec::new();
        let mut length = 0f32;
        for (n, el) in systems.iter().enumerate() {
            let beam = effects::read_beam(el);
            length = length.max(beam.length);
            let (bitmap, colour, blend) = self.contrail_picture(&h3, group, n, el, beam.colour);
            let key = TagKey::new(
                FourCC(*b"cont"),
                if n == 0 { format!("{}_{ms}ms", h3.path) } else { format!("{}_{n}_{ms}ms", h3.path) },
            );
            let c = effects::contrail(
                &beam,
                &effects::ContrailPicture { bitmap: bitmap.as_ref(), physics: &physics, colour, blend, lifetime, rate: effects::BEAM_POINT_RATE },
            )?;
            for why in c.losses {
                self.loss(&h3, format!("beam {n}: {why}"));
            }
            self.push(Out { key: key.clone(), root: c.root, raw: Vec::new(), refs: c.refs });
            conts.push(key);
        }
        let (root, refs) = effects::beam_projectile(&conts, length)?;
        self.push(Out { key: carrier.clone(), root, raw: Vec::new(), refs });
        self.loss(&h3, effects::BEAM_LOSS);
        Ok(carrier)
    }

    /// The effects of Halo 3's `foot` a projectile names, by Halo 2 global
    /// material (name, index) and converted effect: the first element's
    /// `effects` block (one per material). A material with no Halo 2 name
    /// or an effect with no part Halo 2 plays is named under `owner`.
    fn material_effects(&mut self, owner: &TagKey, s: &Struct) -> Result<Vec<(String, i16, TagKey)>> {
        let id = match reference(s, "material_effects", "foot") {
            Ok(Some(id)) => id,
            Ok(None) => return Ok(Vec::new()),
            Err(e) => {
                self.loss(owner, format!("material_effects: not a foot tag, left out: {e}"));
                return Ok(Vec::new());
            }
        };
        let tag = self.set.main.read_typed(id)?;
        let Some(first) = tag.root.block("effects").and_then(<[Struct]>::first) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut dropped = Vec::new();
        for e in first.block("effects").unwrap_or_default() {
            let sid = int(e, "global_material_name")? as u32;
            let name = if sid == 0 { "" } else { self.set.main.string_id(sid).unwrap_or("") }.to_owned();
            let label = if name.is_empty() { "default".to_owned() } else { name.clone() };
            let Some(index) = crate::materials::index(&name, self.halo2) else {
                dropped.push(format!("{label} (no Halo 2 global material)"));
                continue;
            };
            let Some(r) = e.tag_ref("tag").filter(|r| !r.datum.is_none()).copied() else { continue };
            if r.group.to_string() != "effe" {
                dropped.push(format!("{label} (names a {}, not an effect)", r.group));
                continue;
            }
            match self.effect(r.datum) {
                Ok(Some(k)) => out.push((self.halo2[index as usize].clone(), index, k)),
                Ok(None) => dropped.push(format!("{label} (no part Halo 2 plays)")),
                Err(err) => dropped.push(format!("{label} (did not convert: {err})")),
            }
        }
        if !dropped.is_empty() {
            self.loss(owner, format!("material effects left out: {}", dropped.join(", ")));
        }
        Ok(out)
    }

    /// The Halo 3 `foot` `id` as a Halo 2 `foot`, written once at its Halo
    /// 3 path: its key, or `None` when it names nothing Halo 2 plays
    /// (named under `owner`). Each kind (element of `effects`: the
    /// footstep, landing and so on, in Halo 3's order) is the Halo 2 kind of
    /// the same index; its `sounds` and `effects` entries are by Halo 2
    /// global material, a `snd!` a sound entry (stored through the import's
    /// sink) and an `effe` an effect entry with its secondary. A material
    /// with no Halo 2 name, a tag of another group and a sound or effect
    /// that does not convert are named losses; `old_materials` (a
    /// predecessor layout) is not read.
    fn foot(&mut self, owner: &TagKey, id: H3Id) -> Result<Option<TagKey>> {
        let h3 = self.key(id)?;
        let key = TagKey::new(FourCC(*b"foot"), h3.path.clone());
        if self.done.contains(&key) {
            return Ok(Some(key));
        }
        let tag = self.set.main.read_typed(id)?;
        let d = def(b"foot");
        let kd = child(d, "effects");
        let (sd, ed) = (child(kd, "sounds"), child(kd, "effects"));
        let mut refs = Refs::new();
        let mut kinds = Vec::new();
        let mut kept = 0usize;
        let mut dropped = Vec::new();
        for (kind, k3) in tag.root.block("effects").unwrap_or_default().iter().enumerate() {
            let mut sounds = Vec::new();
            let mut effects = Vec::new();
            for list in ["sounds", "effects"] {
                for e in k3.block(list).unwrap_or_default() {
                    let sid = int(e, "global_material_name")? as u32;
                    let name = if sid == 0 { "" } else { self.set.main.string_id(sid).unwrap_or("") }.to_owned();
                    let label = format!("kind {kind} {}", if name.is_empty() { "default" } else { &name });
                    let Some(index) = crate::materials::index(&name, self.halo2) else {
                        dropped.push(format!("{label} (no Halo 2 global material)"));
                        continue;
                    };
                    let material = self.halo2[index as usize].clone();
                    let Some(r) = e.tag_ref("tag").filter(|r| !r.datum.is_none()).copied() else { continue };
                    match r.group.to_string().as_str() {
                        "snd!" => match self.sound(r.datum) {
                            Ok(sk) => {
                                let mut x = defs::default_record(sd);
                                set(&mut x, "sound", Val::tag(FourCC(*b"snd!"), refs.id(&sk)))?;
                                set(&mut x, "material", Val::text(&material))?;
                                put(&mut x, "material_index", Num::Int(i64::from(index)))?;
                                sounds.push(x);
                            }
                            Err(why) => dropped.push(format!("{label} (its sound is not stored: {why})")),
                        },
                        "effe" => match self.effect(r.datum) {
                            Ok(Some(ek)) => {
                                let mut x = defs::default_record(ed);
                                set(&mut x, "effect", Val::tag(FourCC(*b"effe"), refs.id(&ek)))?;
                                let second = e.tag_ref("secondary_tag").filter(|r| !r.datum.is_none() && r.group.to_string() == "effe").copied();
                                if let Some(r2) = second
                                    && let Ok(Some(k2)) = self.effect(r2.datum)
                                {
                                    set(&mut x, "secondary_effect", Val::tag(FourCC(*b"effe"), refs.id(&k2)))?;
                                }
                                set(&mut x, "material", Val::text(&material))?;
                                put(&mut x, "material_index", Num::Int(i64::from(index)))?;
                                effects.push(x);
                            }
                            Ok(None) => dropped.push(format!("{label} (no part Halo 2 plays)")),
                            Err(err) => dropped.push(format!("{label} (did not convert: {err})")),
                        },
                        g => dropped.push(format!("{label} (names a {g})")),
                    }
                }
            }
            kept += sounds.len() + effects.len();
            let mut k = defs::default_record(kd);
            set(&mut k, "sounds", Val::Block(sounds))?;
            set(&mut k, "effects", Val::Block(effects))?;
            kinds.push(k);
        }
        if !dropped.is_empty() {
            self.loss(owner, format!("material effects left out of {}: {}", h3.path, dropped.join(", ")));
        }
        if kept == 0 {
            self.loss(owner, format!("{}: no sound or effect Halo 2 plays: not written; Halo 2's stand", h3.path));
            return Ok(None);
        }
        let mut r = defs::default_record(d);
        set(&mut r, "effects", Val::Block(kinds))?;
        let root = built(d, &r)?;
        self.push(Out { key: key.clone(), root, raw: Vec::new(), refs });
        Ok(Some(key))
    }

    /// The Halo 2 value of a slot that names an effect or a sound: Halo 3
    /// slot `name` of `s`, an `effe` converted ([`Cx::effect`]) or a `snd!`
    /// stored ([`Cx::sound`]); `None` (the slot keeps its empty default)
    /// when it names nothing, or names something that does not convert,
    /// named under `owner`.
    fn effect_slot(&mut self, refs: &mut Refs, owner: &TagKey, s: &Struct, name: &str) -> Result<Option<Val>> {
        let null = None;
        let Some(r) = s.tag_ref(name).filter(|r| !r.datum.is_none()).copied() else {
            return Ok(null);
        };
        match r.group.to_string().as_str() {
            "effe" => match self.effect(r.datum) {
                Ok(Some(k)) => Ok(Some(Val::tag(FourCC(*b"effe"), refs.id(&k)))),
                Ok(None) => Ok(null),
                Err(e) => {
                    self.loss(owner, format!("{name}: its effect did not convert, left empty: {e}"));
                    Ok(null)
                }
            },
            "snd!" => match self.sound(r.datum) {
                Ok(k) => Ok(Some(Val::tag(FourCC(*b"snd!"), refs.id(&k)))),
                Err(why) => {
                    self.loss(owner, format!("{name}: its sound is not stored, left empty: {why}"));
                    Ok(null)
                }
            },
            g => {
                self.loss(owner, format!("{name}: names a {g}, which Halo 2's slot does not play; left empty"));
                Ok(null)
            }
        }
    }

    /// Writes each (Halo 2 path, Halo 3 name) effect or sound slot of
    /// `pairs` from `s` into `r` ([`Cx::effect_slot`]).
    fn effect_slots(&mut self, r: &mut Record, refs: &mut Refs, owner: &TagKey, s: &Struct, pairs: &[(&str, &str)]) -> Result<()> {
        for (h2, h3) in pairs {
            if let Some(v) = self.effect_slot(refs, owner, s, h3)? {
                set(r, h2, v)?;
            }
        }
        Ok(())
    }

    /// The model chain of `hlmt` (`hlmt`, `mode`, `coll`, `jmad`): its
    /// keys, or `None` when the object has no model. `solid`: a model with
    /// no collision model takes one from its physics model's shapes (a
    /// weapon or equipment; a projectile flies as a point and takes none).
    fn model(&mut self, hlmt: Option<H3Id>, what: &str, solid: bool) -> Result<Option<(TagKey, TagKey)>> {
        let Some(hlmt_id) = hlmt else { return Ok(None) };
        let hlmt_key = self.key(hlmt_id)?;
        let refs3 = ModelRefs::read(&self.set.main.read_tag(hlmt_id)?, &hlmt_key.to_string())?;
        // An item's shape is its collision model, which converts; its
        // Halo 3 physics model is no loss (Halo 2 items have none). A
        // projectile's is named, by design ([`crate::h3_store_losses`]).
        match (refs3.collision, refs3.physics) {
            (None, Some(p)) if !solid => {
                let k = self.key(p)?;
                self.loss(&k, format!("{what}: its physics model is not converted: a Halo 2 projectile flies as a point and has none"));
            }
            _ => {}
        }
        // The world model's graph, as a vehicle's
        // ([`crate::characters::graph_out`]); one that does not convert
        // leaves the world model unanimated, named.
        let graph = match refs3.animation {
            Some(a) if self.done.contains(&self.key(a)?) => Some(self.key(a)?),
            Some(a) => match crate::characters::graph_out(self.set, a, self.prefix, self.sounds.as_deref_mut()) {
                Ok((out, lost)) => {
                    let k = out.key.clone();
                    for l in lost {
                        self.loss(&k, l);
                    }
                    self.push(out);
                    Some(k)
                }
                Err(e) => {
                    let k = self.key(a)?;
                    self.loss(&k, format!("{what}: its animation graph is not converted, the world model does not animate: {e}"));
                    None
                }
            },
            None => None,
        };
        let render = refs3.render.ok_or_else(|| invalid(format!("{hlmt_key}: no render model")))?;
        let mut losses = Vec::new();
        let (mode_key, m) = objects::render_model(self.set, render, self.prefix, &mut losses)?;
        let (h1, extra) = crate::model::to_halo1_skinned(&m, false)?;
        let mode = objects::mode_out(&m, mode_key.clone(), &h1, &extra, false)?;
        // The collision model; with none, the physics model's solid shapes
        // ([`crate::physics_shapes`]), so the item is still shot and lands.
        let coll = match (refs3.collision, refs3.physics) {
            (None, Some(p)) if solid => crate::physics_shapes::collision_from_physics(
                self.set,
                p,
                self.prefix,
                self.halo2,
                &m.nodes,
                what,
                &mut losses,
            )?,
            (c, _) => objects::collision_of(self.set, Some(hlmt_id), c, self.prefix, self.halo2, what, &mut losses)?,
        };
        if solid && refs3.collision.is_none() && refs3.physics.is_none() {
            losses.push((
                hlmt_key.clone(),
                format!("{what}: no collision: its model names neither a collision model nor a physics model"),
            ));
        }
        self.losses.extend(losses);
        let mut hlmt_refs = Refs::new();
        let mode_id = hlmt_refs.id(&mode_key);
        let coll_id = coll.as_ref().map(|c| hlmt_refs.id(&c.0));
        let graph_id = graph.as_ref().map(|k| hlmt_refs.id(k));
        let hlmt_root = objects::hlmt_root_animated(
            &h1,
            mode_id,
            coll.as_ref().zip(coll_id).map(|(c, id)| (id, &c.1, c.2.as_slice())),
            None,
            graph_id,
        )?;
        self.push(Out { key: hlmt_key.clone(), root: hlmt_root, raw: Vec::new(), refs: hlmt_refs });
        if let Some((coll_key, col, _)) = &coll {
            // An item has no `phmo`: its collision keeps a BSP physics slot
            // per BSP, as the Halo 1 conversion's weapons
            // (`h1_objects::coll::convert_collision`).
            self.push(Out { key: coll_key.clone(), root: objects::coll_root(col, true), raw: Vec::new(), refs: Refs::new() });
        }
        self.materials.extend(m.materials.iter().map(|x| x.key.clone()));
        self.push(mode);
        Ok(Some((hlmt_key, mode_key)))
    }

    /// The model chain as the object's two references ([`Cx::model`]).
    fn model_ids(&mut self, refs: &mut Refs, s: &Struct, what: &str, solid: bool) -> Result<Option<(TagId, TagId)>> {
        let hlmt = reference(s, "model", "hlmt")?;
        Ok(self.model(hlmt, what, solid)?.map(|(h, m)| (refs.id(&h), refs.id(&m))))
    }

    /// The damage effect `id`, converted once.
    fn damage(&mut self, id: H3Id) -> Result<TagKey> {
        let key = self.key(id)?;
        if self.done.contains(&key) {
            return Ok(key);
        }
        let tag = self.set.main.read_typed(id)?;
        let s = &tag.root;
        let what = key.to_string();
        let d = def(b"jpt!");
        let mut r = defs::default_record(d);
        copy(&mut r, s, DAMAGE_FIELDS)?;
        put(&mut r, "flags", Num::Int(int(s, "effect_flags")? & 0x3))?;
        put(&mut r, "damage_flags", Num::Int(int(s, "flags")? & i64::from(DAMAGE_FLAGS_KEPT)))?;
        // Halo 3's own: the flag bits Halo 2 has none for, the custom response label and the area
        // spike (the extension, read for a `jpt!` in Halo 3's format).
        put(&mut r, "h3_flags", Num::Int(i64::from(h3_damage_flags(int(s, "flags")? as u32))))?;
        copy(
            &mut r,
            s,
            &[
                ("h3_area_of_effect_spike_radius", "area_of_effect_spike_radius"),
                ("h3_area_of_effect_spike_damage_bump", "area_of_effect_spike_damage_bump"),
            ],
        )?;
        let label = int(s, "custom_response_label")? as u32;
        let label = if label == 0 { "" } else { self.set.main.string_id(label).unwrap_or("") };
        set(&mut r, "h3_custom_response_label", Val::text(label))?;
        let lost = flag_losses(s, "flags", DAMAGE_FLAGS_KEPT | DAMAGE_FLAGS_EXTENDED)?;
        if !lost.is_empty() {
            self.loss(&key, format!("damage flags Halo 2 has no bit for: {}", lost.join(", ")));
        }
        for (h2, h3) in [("general_damage", "general_damage"), ("specific_damage", "specific_damage")] {
            let sid = int(s, h3)? as u32;
            let text = if sid == 0 { "" } else { self.set.main.string_id(sid).unwrap_or("") };
            set(&mut r, h2, Val::text(text))?;
        }
        let rd = child(d, "player_responses");
        let mut responses = Vec::new();
        for e in elements(s, "player_responses")? {
            let mut x = defs::default_record(rd);
            copy(&mut x, e, RESPONSE_FIELDS)?;
            // The vibration and effect-scale functions are mapping function
            // blobs, Halo 3's big-endian ones as Halo 2's
            // ([`crate::vehicle_functions::blob`]).
            for name in RESPONSE_FUNCTIONS {
                let bytes = e.data(name).map(|d| d.data.clone()).unwrap_or_default();
                if bytes.is_empty() {
                    continue;
                }
                match crate::vehicle_functions::blob(&bytes) {
                    Some(blob) => set(&mut x, name, Val::Data(blob))?,
                    None => self.loss(&key, format!("player responses: {name} is a Halo 3 mapping function of a kind or length this does not convert (identity, constant, transition, periodic or one linear piece are): left empty")),
                }
            }
            if e.int("effect_name").unwrap_or(0) != 0 {
                let sid = e.int("effect_name").unwrap_or(0) as u32;
                let name = self.set.main.string_id(sid).unwrap_or("").to_owned();
                self.loss(&key, format!("player responses: the effect name {name:?} has no Halo 2 field"));
            }
            responses.push(x);
        }
        // The damage response (`drdf`) the effect names: its classes are more player responses
        // and, when the effect has no camera impulse or shake of its own, its camera. They go
        // first and the effect's own lose their screen flash ([`responses_with_classes`]).
        match reference(s, "damage_response", "drdf") {
            Ok(None) => {}
            Ok(Some(id)) => match self.set.main.read_typed(id) {
                Ok(t) => {
                    let own = float(s, "impulse_duration")? != 0.0 || float(s, "shake_duration")? != 0.0;
                    let classes = t.root.block("classes").unwrap_or_default();
                    let (more, lines) = damage_response_classes(&mut r, rd, classes, own)?;
                    let flashed = responses_with_classes(&mut responses, more)?;
                    for why in lines {
                        self.loss(&key, why);
                    }
                    if flashed {
                        self.loss(&key, OWN_FLASH_SUPERSEDED.to_owned());
                    }
                }
                Err(e) => self.loss(&key, format!("damage_response: did not read, left out: {e}")),
            },
            Err(e) => self.loss(&key, format!("damage_response: not a damage response, left out: {e}")),
        }
        set(&mut r, "player_responses", Val::Block(responses))?;
        let mut refs = Refs::new();
        if let Some(r3) = s.tag_ref("sound").filter(|t| !t.datum.is_none()).copied() {
            match (r3.group.to_string().as_str(), self.sound(r3.datum)) {
                ("snd!", Ok(k)) => set(&mut r, "sound", Val::tag(FourCC(*b"snd!"), refs.id(&k)))?,
                ("snd!", Err(why)) => self.loss(&key, format!("sound: not stored, left empty: {why}")),
                (g, _) => self.loss(&key, format!("sound: names a {g}, left empty")),
            }
        }
        // In Halo 3's format: the tag carries the extension and its marker.
        let root = defs::to_built_as(d, &r, tags::repo::TagFormat::Halo3, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
        self.push(Out { key: key.clone(), root, raw: Vec::new(), refs });
        let _ = what;
        Ok(key)
    }

    /// The damage response `id` (`drdf`) as a Halo 2 `jpt!` of the same path, converted once: no
    /// damage of its own (zero radius and damage), its classes as the player responses (shake,
    /// rumble, flash) and its camera impulse and shake in the effect's camera fields
    /// ([`damage_response_classes`]).
    fn response_damage(&mut self, id: H3Id) -> Result<TagKey> {
        let drdf = self.key(id)?;
        let key = TagKey::new(FourCC(*b"jpt!"), drdf.path.clone());
        if self.done.contains(&key) {
            return Ok(key);
        }
        let tag = self.set.main.read_typed(id)?;
        let (r, lines) = damage_response_effect(tag.root.block("classes").unwrap_or_default())?;
        for why in lines {
            self.loss(&key, why);
        }
        let d = def(b"jpt!");
        let root = defs::to_built_as(d, &r, tags::repo::TagFormat::Halo3, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
        self.push(Out { key: key.clone(), root, raw: Vec::new(), refs: Refs::new() });
        Ok(key)
    }

    /// The damage effect a reference names, converted; a slot whose damage
    /// does not convert is left null, named.
    fn damage_slot(&mut self, refs: &mut Refs, owner: &TagKey, s: &Struct, name: &str) -> Result<Val> {
        // A slot that names a damage response (`drdf`: what a player feels; a weapon's firing,
        // misfire and empty damage) takes a `jpt!` carrying its player responses and camera.
        if let Some(r3) = s.tag_ref(name).filter(|t| !t.datum.is_none() && t.group.to_string() == "drdf").copied() {
            return match self.response_damage(r3.datum) {
                Ok(k) => Ok(Val::tag(FourCC(*b"jpt!"), refs.id(&k))),
                Err(e) => {
                    self.loss(owner, format!("{name}: its damage response did not convert, left null: {e}"));
                    Ok(Val::tag(FourCC(*b"jpt!"), TagId::NULL))
                }
            };
        }
        let id = match reference(s, name, "jpt!") {
            Ok(Some(id)) => id,
            Ok(None) => return Ok(Val::tag(FourCC(*b"jpt!"), TagId::NULL)),
            Err(e) => {
                self.loss(owner, format!("{name}: not a damage effect, left null: {e}"));
                return Ok(Val::tag(FourCC(*b"jpt!"), TagId::NULL));
            }
        };
        match self.damage(id) {
            Ok(k) => Ok(Val::tag(FourCC(*b"jpt!"), refs.id(&k))),
            Err(e) => {
                self.loss(owner, format!("{name}: its damage effect did not convert, left null: {e}"));
                Ok(Val::tag(FourCC(*b"jpt!"), TagId::NULL))
            }
        }
    }

    /// The projectile `id`, converted once. Its effects convert with it, and
    /// the projectiles those effects spawn (a firebomb's siblings).
    fn projectile(&mut self, id: H3Id) -> Result<TagKey> {
        let key = self.key(id)?;
        if self.done.contains(&key) || !self.projecting.insert(key.clone()) {
            return Ok(key);
        }
        let r = self.projectile_tag(id, key.clone());
        self.projecting.remove(&key);
        r
    }

    fn projectile_tag(&mut self, id: H3Id, key: TagKey) -> Result<TagKey> {
        let tag = self.set.main.read_typed(id)?;
        let s = &tag.root;
        let what = key.to_string();
        let d = def(b"proj");
        let mut r = defs::default_record(d);
        let mut refs = Refs::new();
        let model = match self.model_ids(&mut refs, s, &what, false) {
            Ok(m) => m,
            Err(e) => {
                self.loss(&key, format!("its model did not convert: drawn as nothing: {e}"));
                None
            }
        };
        header(&mut r, d, "object", PROJECTILE_TYPE, s, model)?;
        put(&mut r, "flags", Num::Int(int(s, "projectile_flags")? & i64::from(PROJECTILE_FLAGS_KEPT)))?;
        let lost = flag_losses(s, "projectile_flags", PROJECTILE_FLAGS_KEPT)?;
        if !lost.is_empty() {
            self.loss(&key, format!("projectile flags Halo 2 has no bit for: {}", lost.join(", ")));
        }
        copy(&mut r, s, PROJECTILE_FIELDS)?;
        let range = floats(s, "acceleration_range")?;
        let (distance, inverse) = velocity_change(
            float(s, "initial_velocity")?,
            float(s, "final_velocity")?,
            [range.first().copied().unwrap_or(0.0), range.get(1).copied().unwrap_or(0.0)],
        );
        put(&mut r, "velocity_change_distance", Num::Floats(distance.to_vec()))?;
        put(&mut r, "inverse_velocity_change_distance", Num::Float(inverse))?;
        for (h2, h3) in PROJECTILE_DAMAGE {
            let v = self.damage_slot(&mut refs, &key, s, h3)?;
            set(&mut r, h2, v)?;
        }
        self.effect_slots(&mut r, &mut refs, &key, s, PROJECTILE_EFFECTS)?;
        self.left_out(&key, s, &["flyby_damage_response"], "Halo 3 damage response (drdf) has no Halo 2 home");
        let mut responses = Vec::new();
        let ed = child(d, "material_responses");
        let mut dropped = Vec::new();
        let mut indices: Vec<i16> = Vec::new();
        // Each material's response words (first, potential), by global material index.
        let mut words: Vec<[i64; 2]> = Vec::new();
        for e in elements(s, "material_responses")? {
            let sid = int(e, "global_material_name")? as u32;
            let name = if sid == 0 { "" } else { self.set.main.string_id(sid).unwrap_or("") }.to_owned();
            let at = crate::materials::index(&name, self.halo2).map(|i| (self.halo2[i as usize].clone(), i));
            let (Some((to, index)), Some(resp)) = (at, response(int(e, "default_response")?)) else {
                dropped.push(if name.is_empty() { "default".to_owned() } else { name });
                continue;
            };
            let mut x = defs::default_record(ed);
            put(&mut x, "flags", Num::Int(int(e, "flags")? & 0x1))?;
            put(&mut x, "response", Num::Int(resp))?;
            set(&mut x, "material_name", Val::text(&to))?;
            put(&mut x, "material", Num::Int(index as i64))?;
            indices.push(index);
            copy(&mut x, e, RESPONSE_ELEMENT_FIELDS)?;
            let potential = response(int(e, "potential_response")?).unwrap_or(resp);
            words.push([resp, potential]);
            put(&mut x, "potential_response", Num::Int(potential))?;
            put(&mut x, "potential_flags", Num::Int(int(e, "response_flags")? & 0x3))?;
            responses.push(x);
        }
        if !dropped.is_empty() {
            self.loss(
                &key,
                format!("material responses with no Halo 2 global material or response, left out: {}", dropped.join(", ")),
            );
        }
        // The `foot`'s effect for a material is the response's `effect` and
        // goes in the projectile's `foot` ([`impact_foot`]); a material
        // Halo 3 only has an effect for gets an impact response.
        let mut impacts: Vec<ImpactEffect> = Vec::new();
        for (material, index, effect) in self.material_effects(&key, s)? {
            let val = Val::tag(FourCC(*b"effe"), refs.id(&effect));
            if let Some(at) = indices.iter().position(|&i| i == index) {
                impacts.push(ImpactEffect { material: material.clone(), index, words: words[at], effect: effect.clone() });
                set(&mut responses[at], "effect", val)?;
            } else {
                impacts.push(ImpactEffect { material: material.clone(), index, words: [0, 0], effect: effect.clone() });
                let mut x = defs::default_record(ed);
                put(&mut x, "response", Num::Int(0))?;
                put(&mut x, "chance", Num::Float(1.0))?;
                put(&mut x, "angle_bounds", Num::Floats(vec![0.0, std::f32::consts::PI]))?;
                put(&mut x, "velocity_bounds", Num::Floats(vec![0.0, 1000.0]))?;
                set(&mut x, "material_name", Val::text(&material))?;
                put(&mut x, "material", Num::Int(index as i64))?;
                set(&mut x, "effect", val)?;
                indices.push(index);
                words.push([0, 0]);
                responses.push(x);
            }
        }
        set(&mut r, "material_responses", Val::Block(responses))?;
        // Halo 2 plays a projectile's impact effect only from the `foot` at `obje +0x54`
        // ([`impact_foot`]); the response's own `effect` is not read on an impact.
        if let Some((root, foot_refs)) = impact_foot(&impacts)? {
            let foot = TagKey::new(FourCC(*b"foot"), format!("{}_impact", key.path));
            self.push(Out { key: foot.clone(), root, raw: Vec::new(), refs: foot_refs });
            set(&mut r, "object.material_effects", Val::tag(FourCC(*b"foot"), refs.id(&foot)))?;
        }
        projectile_extension(&mut r, s)?;
        let functions = vehicle_functions::read(s, &|id| self.set.main.string_id(id).map(str::to_owned));
        let contrails = self.projectile_contrails(&key, s, &functions);
        if !contrails.is_empty() {
            let ad = child(d, "object.attachments");
            let mut out = Vec::new();
            let mut scales = Vec::new();
            for (cont, marker, scale) in contrails {
                let mut x = defs::default_record(ad);
                set(&mut x, "type", Val::tag(FourCC(*b"cont"), refs.id(&cont)))?;
                set(&mut x, "marker", Val::text(&marker))?;
                set(&mut x, "change_colour", Val::Int(-1))?;
                if !scale.is_empty() {
                    set(&mut x, "primary_scale", Val::text(&scale))?;
                    scales.push(scale);
                }
                out.push(x);
            }
            if !scales.is_empty() {
                let path = "object.functions";
                let mut losses = Vec::new();
                vehicle_functions::records(&mut r, child(d, path), path, &functions, &scales, &mut losses)?;
                if !losses.is_empty() {
                    return Err(invalid(format!("{key}: incomplete contrail functions: {}", losses.join(", "))));
                }
            }
            set(&mut r, "object.attachments", Val::Block(out))?;
        }
        let root = built(d, &r)?;
        self.push(Out { key: key.clone(), root, raw: Vec::new(), refs });
        Ok(key)
    }

    /// Halo 2's `first_person` elements from Halo 3's: each element whose
    /// graph is a player character's, in order, naming
    /// the graph at the key the biped step stores it under (the Halo 3
    /// path, `characters::first_person_graph`), and the first-person weapon
    /// model converted here when it reads as a rigid model. Halo 3's order
    /// is Halo 2's: the Spartan's element, then the Elite's (its graphs in
    /// the Arbiter's folder, `characters::ELITE_FIRST_PERSON_GRAPHS`). A
    /// graph outside both folders and a model that does not convert are
    /// named losses. Halo 2 picks the element by the player representation
    /// (`weapon_model_index`: 0 the Spartan, 1 the Elite) and ends the first
    /// person when it is past the block, so each of the two slots is filled
    /// ([`character_slots`]): Halo 3's rifles, magnum and others name one
    /// element, the Spartan's graph, which the Elite's arms bind too (their
    /// nodes are among the graph's).
    fn first_person(&mut self, refs: &mut Refs, key: &TagKey, s: &Struct) -> Result<Vec<Record>> {
        let ed = child(def(b"weap"), "first_person");
        let mut out: Vec<Option<Record>> = Vec::new();
        for (i, e) in elements(s, "first_person")?.iter().enumerate() {
            out.push(None);
            let Some(graph) = reference(e, "first_person_animations", "jmad")? else {
                self.loss(key, format!("first person {i}: no graph, left out (by design: Halo 3's own element names no first-person animation graph either, so it has no first-person arms to carry)"));
                continue;
            };
            let gkey = self.key(graph)?;
            let stored = self.set.main.tag_name(graph).is_some_and(|n| {
                let n = n.to_ascii_lowercase();
                n.starts_with(FIRST_PERSON_GRAPHS) || n.starts_with(crate::characters::ELITE_FIRST_PERSON_GRAPHS)
            });
            if !stored {
                self.loss(key, format!("first person {i}: {gkey} is not a Spartan or Elite graph the biped step stores; left out"));
                continue;
            }
            let mut x = defs::default_record(ed);
            set(&mut x, "animations", Val::tag(FourCC(*b"jmad"), refs.id(&gkey)))?;
            if let Some(m) = reference(e, "first_person_model", "mode")? {
                match self.render(m) {
                    Ok(mk) => set(&mut x, "model", Val::tag(FourCC(*b"mode"), refs.id(&mk)))?,
                    Err(err) => self.loss(
                        key,
                        format!("first person {i}: the first-person weapon model did not convert ({err}): the hands animate with no weapon drawn"),
                    ),
                }
            }
            out[i] = Some(x);
        }
        let slots = character_slots(out);
        if slots.len() == 2 && elements(s, "first_person")?.len() == 1 {
            self.loss(key, "first person 1: Halo 3 names one element; the Elite's slot takes the Spartan's graph and model".to_owned());
        }
        Ok(slots)
    }

    /// The render model `id` alone as a Halo 2 `mode`, converted once.
    fn render(&mut self, id: H3Id) -> Result<TagKey> {
        let k = self.key(id)?;
        if self.done.contains(&k) {
            return Ok(k);
        }
        let mut losses = Vec::new();
        let (mode_key, m) = objects::render_model(self.set, id, self.prefix, &mut losses)?;
        let (h1, extra) = crate::model::to_halo1_skinned(&m, false)?;
        let mode = objects::mode_out(&m, mode_key.clone(), &h1, &extra, false)?;
        self.losses.extend(losses);
        self.materials.extend(m.materials.iter().map(|x| x.key.clone()));
        self.push(mode);
        Ok(mode_key)
    }

    /// What the item `id` floats on (`crate::object_water`): the class of
    /// its header, its model's physics body or the cube of its bounding
    /// sphere, written into the water area of its `weap` or `eqip` record
    /// `r`. An item with no model has none.
    fn item_water(&mut self, r: &mut Record, key: &TagKey, id: H3Id, s: &Struct, what: &str) -> Result<()> {
        let Some(hlmt) = reference(s, "model", "hlmt")? else { return Ok(()) };
        let hlmt_key = self.key(hlmt)?;
        let physics = ModelRefs::read(&self.set.main.read_tag(hlmt)?, &hlmt_key.to_string())?.physics;
        let class = crate::object_water::class_of(&self.set.main.read_tag(id)?);
        let offset = floats(s, "bounding_offset")?;
        let offset = [0, 1, 2].map(|i| offset.get(i).copied().unwrap_or(0.0));
        let (water, why) = crate::object_water::water(self.set, class, false, physics, float(s, "bounding_radius")?, offset);
        for w in why {
            self.loss(key, format!("{what}: no buoyancy or a fallback: {w}"));
        }
        if let Some(w) = &water {
            crate::object_water::write_area(r, w)?;
            self.loss(key, format!("{what}: {}", crate::object_water::written(w)));
        }
        Ok(())
    }

    /// A unit-held weapon can have no world model. A pickup requires one.
    fn weapon(&mut self, id: H3Id, unit: bool) -> Result<TagKey> {
        let key = self.key(id)?;
        let tag = self.set.main.read_typed(id)?;
        let s = &tag.root;
        let what = key.to_string();
        let d = def(b"weap");
        let mut r = defs::default_record(d);
        let mut refs = Refs::new();
        let model = self.model_ids(&mut refs, s, &what, true)?;
        if model.is_none() && !unit {
            return Err(invalid(format!("{what}: no model (hlmt): nothing to draw or pick up")));
        }
        header(&mut r, d, "item.obje", WEAPON_TYPE, s, model)?;
        item_layer(&mut r, s)?;
        copy(&mut r, s, WEAPON_FIELDS)?;
        put(&mut r, "weapon_flags", Num::Int(int(s, "weapon_flags")? & i64::from(WEAPON_FLAGS_KEPT)))?;
        // Halo 2 has no bit for the rest, or means another thing by it: the whole word goes in the
        // weapon extension, so no flag is lost.
        weapon_extension(&mut r, s)?;
        put(&mut r, "secondary_trigger_mode", num(s, "secondary_trigger_mode")?)?;
        for (h2, h3) in [("weapon_class", "weapon_class"), ("weapon_name", "weapon_name")] {
            let sid = int(s, h3)? as u32;
            let text = if sid == 0 { "" } else { self.set.main.string_id(sid).unwrap_or("") };
            set(&mut r, h2, Val::text(text))?;
        }
        let (t, why) = weapon_type(int(s, "weapon_type")?);
        put(&mut r, "weapon_type", Num::Int(t))?;
        if let Some(why) = why {
            self.loss(&key, why);
        }
        let (t, why) = multiplayer_weapon_type(int(s, "multiplayer_weapon_type")?);
        put(&mut r, "multiplayer_weapon_type", Num::Int(t))?;
        if let Some(why) = why {
            self.loss(&key, why);
        }
        for (h2, h3) in MELEE_DAMAGE {
            let v = self.damage_slot(&mut refs, &key, s, h3)?;
            set(&mut r, h2, v)?;
        }
        // The empty and clang melee blows and the clang effect: the weapon extension's.
        for name in ["empty_melee_damage", "empty_melee_response", "clang_melee_damage", "clang_melee_response"] {
            let v = self.damage_slot(&mut refs, &key, s, name)?;
            set(&mut r, name, v)?;
        }
        self.effect_slots(&mut r, &mut refs, &key, s, WEAPON_EFFECTS)?;
        self.effect_slots(&mut r, &mut refs, &key, s, &[("clang_effect", "clang_effect")])?;
        self.left_out(
            &key,
            s,
            &["weapon_power_on_effect", "weapon_power_off_effect", "age_effect"],
            "effects with no Halo 2 slot of the same meaning",
        );
        self.left_out(&key, s, &["melee_sound"], "sounds with no Halo 2 slot");
        for (h2, h3) in WEAPON_EFFECT_DAMAGE {
            let v = self.damage_slot(&mut refs, &key, s, h3)?;
            set(&mut r, h2, v)?;
        }
        self.left_out(&key, s, &["deployed_vehicle", "tossed_weapon", "aged_weapon", "aged_material_effects"], "not converted");
        // The weapon's own material effects (`foot`): the impacts it makes as an object (dropped,
        // thrown, struck), Halo 3's in place of Halo 2's default.
        match reference(s, "material_effects", "foot") {
            Ok(Some(f)) => {
                if let Some(foot) = self.foot(&key, f)? {
                    set(&mut r, "item.obje.material_effects", Val::tag(FourCC(*b"foot"), refs.id(&foot)))?;
                }
            }
            Ok(None) => {}
            Err(e) => self.loss(&key, format!("material_effects: not a foot tag, left out: {e}")),
        }
        let fp = self.first_person(&mut refs, &key, s)?;
        set(&mut r, "first_person", Val::Block(fp))?;
        let hud = match reference(s, "hud_interface", "chdt") {
            Ok(Some(chdt)) => {
                let k = hud_key(&self.set.main, chdt, self.prefix)?;
                Val::tag(FourCC(*b"nhdt"), refs.id(&k))
            }
            Ok(None) => Val::tag(FourCC(*b"nhdt"), TagId::NULL),
            Err(e) => {
                self.loss(&key, format!("hud_interface: left null: {e}"));
                Val::tag(FourCC(*b"nhdt"), TagId::NULL)
            }
        };
        set(&mut r, "hud", hud)?;
        // Magazines.
        let md = child(d, "magazines");
        let mut mags = Vec::new();
        for (i, m) in elements(s, "magazines")?.iter().enumerate() {
            let mut e = defs::default_record(md);
            put(&mut e, "flags", Num::Int(int(m, "flags")? & 0x3))?;
            copy(&mut e, m, MAGAZINE_FIELDS)?;
            self.effect_slots(&mut e, &mut refs, &key, m, MAGAZINE_EFFECTS)?;
            self.left_out(
                &key,
                m,
                &["reloading_damage_effect", "chambering_damage_effect"],
                &format!("magazine {i}: damage effects Halo 2's magazine has no named slot for"),
            );
            if !elements(m, "magazines")?.is_empty() {
                self.loss(&key, format!("magazine {i}: its ammunition equipment is not converted"));
            }
            mags.push(e);
        }
        set(&mut r, "magazines", Val::Block(mags))?;
        // Triggers.
        let td = child(d, "triggers");
        let htd = child(d, "h3_triggers");
        let mut triggers = Vec::new();
        let mut h3_triggers = Vec::new();
        for (i, t) in elements(s, "new_triggers")?.iter().enumerate() {
            let mut e = defs::default_record(td);
            put(&mut e, "flags", Num::Int(int(t, "flags")? & 0x1))?;
            put(&mut e, "input", num(t, "input")?)?;
            let (b, why) = trigger_behavior(int(t, "behavior")?);
            put(&mut e, "behavior", Num::Int(b))?;
            if let Some(why) = why {
                self.loss(&key, format!("trigger {i}: {why}"));
            }
            copy(&mut e, t, TRIGGER_FIELDS)?;
            self.effect_slots(&mut e, &mut refs, &key, t, TRIGGER_EFFECTS)?;
            let v = self.damage_slot(&mut refs, &key, t, "charging_damage_effect")?;
            set(&mut e, "charging_damage_effect", v)?;
            // The Halo 3 fields Halo 2's trigger lacks: its sidecar element, one per trigger.
            let mut x = defs::default_record(htd);
            trigger_extension(&mut x, t)?;
            for n in ["charging_continuous_damage_response", "discharge_damage_effect"] {
                let v = self.damage_slot(&mut refs, &key, t, n)?;
                set(&mut x, n, v)?;
            }
            self.effect_slots(&mut x, &mut refs, &key, t, &[("discharge_effect", "discharge_effect")])?;
            h3_triggers.push(x);
            triggers.push(e);
        }
        set(&mut r, "triggers", Val::Block(triggers))?;
        set(&mut r, "h3_triggers", Val::Block(h3_triggers))?;
        // Barrels.
        let bd = child(d, "barrels");
        let fd = child(d, "barrels.firing_effects");
        let hbd = child(d, "h3_barrels");
        let mut barrels = Vec::new();
        let mut h3_barrels = Vec::new();
        for (i, b) in elements(s, "barrels")?.iter().enumerate() {
            let mut e = defs::default_record(bd);
            put(&mut e, "flags", Num::Int(int(b, "flags")? & i64::from(BARREL_FLAGS_KEPT)))?;
            // The Halo 3 barrel fields (the whole flag word, the look-pitch error, the reporting
            // type): the sidecar element, one per barrel. No bit is lost.
            let mut x = defs::default_record(hbd);
            barrel_extension(&mut x, b)?;
            h3_barrels.push(x);
            copy(&mut e, b, BARREL_FIELDS)?;
            let second = floats(b, "error_angle_80")?;
            put(&mut e, "dual_error_angle_min", Num::Float(second.first().copied().unwrap_or(0.0)))?;
            put(&mut e, "dual_error_angle_max", Num::Float(second.get(1).copied().unwrap_or(0.0)))?;
            for (h2, h3) in BARREL_RATES {
                put(&mut e, h2, Num::Float(rate(float(b, h3)?)))?;
            }
            let sid = int(b, "optional_barrel_marker_name")? as u32;
            let marker = if sid == 0 { "" } else { self.set.main.string_id(sid).unwrap_or("") };
            set(&mut e, "optional_barrel_marker_name", Val::text(marker))?;
            if let Some(first) = elements(b, "first_person_offset")?.first() {
                put(&mut e, "first_person_offset", Num::Floats(floats(first, "first_person_offset")?))?;
            }
            if let Some(p) = reference(b, "projectile", "proj")? {
                let pk = self.projectile(p).map_err(|e| invalid(format!("{what}: barrel {i}'s projectile: {e}")))?;
                set(&mut e, "projectile", Val::tag(FourCC(*b"proj"), refs.id(&pk)))?;
            }
            let v = self.damage_slot(&mut refs, &key, b, "damage_effect")?;
            set(&mut e, "damage_effect", v)?;
            self.left_out(
                &key,
                b,
                &["optional_secondary_projectile", "crate_projectile"],
                &format!("barrel {i}: projectiles Halo 2's barrel has no slot for"),
            );
            let mut list = Vec::new();
            for f in elements(b, "firing_effects")? {
                let mut x = defs::default_record(fd);
                put(&mut x, "shot_count_lower_bound", num(f, "shot_count_lower_bound")?)?;
                put(&mut x, "shot_count_upper_bound", num(f, "shot_count_upper_bound")?)?;
                self.effect_slots(&mut x, &mut refs, &key, f, FIRING_EFFECTS)?;
                for n in ["firing_damage", "misfire_damage", "empty_damage"] {
                    let v = self.damage_slot(&mut refs, &key, f, n)?;
                    set(&mut x, n, v)?;
                }
                self.left_out(&key, f, &["optional_secondary_firing_effect"], &format!("barrel {i}: no Halo 2 slot"));
                list.push(x);
            }
            set(&mut e, "firing_effects", Val::Block(list))?;
            barrels.push(e);
        }
        set(&mut r, "barrels", Val::Block(barrels))?;
        set(&mut r, "h3_barrels", Val::Block(h3_barrels))?;
        self.item_water(&mut r, &key, id, s, &what)?;
        let root = built(d, &r)?;
        self.push(Out { key: key.clone(), root, raw: Vec::new(), refs });
        Ok(key)
    }

    /// Both deployables and effect parts spawn ordinary level objects.
    /// Only a validated moving crate may satisfy a second debris part.
    fn spawned_object(&mut self, id: H3Id, debris: bool) -> Result<TagKey> {
        let object = if debris {
            if let Some(key) = self.debris_keys.get(&id) {
                return Ok(key.clone());
            }
            let o = objects::convert_debris(self.set, id, self.prefix, self.halo2)?;
            self.debris_keys.insert(id, o.key.clone());
            o
        } else {
            objects::convert_object_with(self.set, id, self.prefix, self.halo2, None, self.particles)?
        };
        let key = object.key;
        self.losses.extend(object.losses);
        for t in object.tags {
            self.push(t);
        }
        self.materials.extend(object.materials);
        Ok(key)
    }

    /// The equipment `id` as `kind`.
    fn equipment(&mut self, id: H3Id, kind: EquipmentKind) -> Result<TagKey> {
        let key = self.key(id)?;
        let tag = self.set.main.read_typed(id)?;
        let s = &tag.root;
        let what = key.to_string();
        let mut flavor_of = None;
        let (powerup_type, grenade_type, time) = match kind {
            // The globals' four slots: fragmentation, plasma, spike (2) and firebomb (3); Halo 2's
            // retail values are 0 and 1, the Halo 3 grenade sim reads the other two.
            EquipmentKind::Grenade(g @ 0..=3) => (POWERUP_GRENADE, g, 0.0),
            EquipmentKind::Grenade(g) => {
                return Err(Error::Unsupported(format!("{what}: grenade type {g}: the globals have four slots (0 to 3)")));
            }
            EquipmentKind::Uncharged => {
                if int(s, "charges")? != 0 || !elements(s, "multiplayer_powerup")?.is_empty() {
                    return Err(Error::EquipmentRoleRequired(what));
                }
                // The placed body and its activator are separate eqip
                // tags. Only the latter can enter the player's inventory.
                (0, 0, 0.0)
            }
            EquipmentKind::Powerup => {
                let flavor = elements(s, "multiplayer_powerup")?
                    .first()
                    .map(|p| int(p, "flavor"))
                    .transpose()?
                    .ok_or_else(|| Error::Unsupported(format!("{what}: no multiplayer powerup block: not a powerup")))?;
                let (t, secs) = powerup(flavor)
                    .ok_or_else(|| Error::Unsupported(format!("{what}: powerup flavour {flavor} has no Halo 2 powerup type")))?;
                flavor_of = Some(flavor);
                (t, 0, secs)
            }
            EquipmentKind::Deployable(Deployable::CustomPowerup) => (CUSTOM_POWERUP.0, 0, CUSTOM_POWERUP.1),
            // Picked up by Halo 2's grenade pickup, which the host's equipment slot
            // takes over (docs/games/h3/equipment.md, "The host"); the extension's kind
            // says what it is.
            EquipmentKind::Deployable(_) => DEPLOYABLE_PICKUP,
        };
        let d = def(b"eqip");
        let mut r = defs::default_record(d);
        let mut refs = Refs::new();
        // The red and blue powerups are Halo 2's over shield and active camouflage: they draw
        // with Halo 2's own model (its plasma shaders have no Halo 3 counterpart to convert).
        let model = match halo2_model(flavor_of) {
            Some(path) => Some((
                refs.id(&TagKey::new(FourCC(*b"hlmt"), path.to_owned())),
                refs.id(&TagKey::new(FourCC(*b"mode"), path.to_owned())),
            )),
            None => self.model_ids(&mut refs, s, &what, true)?,
        };
        if model.is_none() {
            return Err(invalid(format!("{what}: no model (hlmt): nothing to draw or pick up")));
        }
        header(&mut r, d, "item.obje", EQUIPMENT_TYPE, s, model)?;
        item_layer(&mut r, s)?;
        put(&mut r, "powerup_type", Num::Int(i64::from(powerup_type)))?;
        put(&mut r, "grenade_type", Num::Int(i64::from(grenade_type)))?;
        put(&mut r, "powerup_time", Num::Float(time))?;
        // The pickup sound and detonation effect are Halo 2's own where Halo 2 has the same
        // pickup ([`halo2_stand`]), else Halo 3's, converted when it converts.
        let stand = halo2_stand(kind, flavor_of);
        for (path, group, own, h3_name) in [
            ("pickup_sound", b"snd!", stand.pickup_sound, "pickup_sound"),
            ("item.detonation_effect", b"effe", stand.detonation_effect, "detonation_effect"),
        ] {
            let v = match own {
                Some(p) => Some(Val::tag(FourCC(*group), refs.id(&TagKey::new(FourCC(*group), p.to_owned())))),
                None => self.effect_slot(&mut refs, &key, s, h3_name)?,
            };
            if let Some(v) = v {
                set(&mut r, path, v)?;
            }
        }
        self.effect_slots(&mut r, &mut refs, &key, s, EQUIPMENT_EFFECTS)?;
        self.left_out(
            &key,
            s,
            &["activation_effect", "active_effect", "deactivation_effect"],
            "effects Halo 2's eqip has no slot for (a Halo 2 pickup is not activated; a deployable's are the equipment step's)",
        );
        self.item_water(&mut r, &key, id, s, &what)?;
        if kind == EquipmentKind::Uncharged {
            let v = self.damage_slot(&mut refs, &key, s, "detonation_damage_effect")?;
            set(&mut r, "item.detonation_damage_effect", v)?;
            for block in ["proximity_mine", "motion_tracker_noise", "tree_of_life"] {
                if !elements(s, block)?.is_empty() {
                    self.loss(&key, format!("{block}: the exported body carries no activation logic of its own"));
                }
            }
        }
        let mut collection = None;
        // The spike and firebomb pickups have a Halo 2 stand-in (the plasma grenade) under a
        // `halo2` build, so a level places them through their own collection as a deployable is.
        if matches!(kind, EquipmentKind::Grenade(2 | 3)) {
            collection = Some(collection_key(self.prefix, &key));
        }
        if let EquipmentKind::Deployable(kind) = kind {
            deployable_extension(&mut r, s, kind)?;
            if kind.deployed() {
                // Its blast is the tag's detonation damage, a mine's own explosion when the tag
                // names none.
                let mine = first(s, "proximity_mine")?;
                let own = reference(s, "detonation_damage_effect", "jpt!").ok().flatten().is_some();
                let v = match mine {
                    Some(m) if !own => self.damage_slot(&mut refs, &key, m, "explosion_damage_effect")?,
                    _ => self.damage_slot(&mut refs, &key, s, "detonation_damage_effect")?,
                };
                set(&mut r, "item.detonation_damage_effect", v)?;
                // The cover the spawner makes converts as a level's crate or scenery is, and the
                // extension names it for the step's `SpawnCover`.
                if let Some(cover) = spawned_object(s)? {
                    match self.spawned_object(cover, false) {
                        Ok(k) => set(&mut r, "h3_spawned_object", Val::tag(k.group, refs.id(&k)))?,
                        Err(why) => self.loss(&key, format!("{what}: the spawned object did not convert: {why}; nothing spawns")),
                    }
                }
                self.loss(
                    &key,
                    format!(
                        "{what}: what the deployed item's volumes do is the equipment step's reach and rates (by design: Halo 2 has no volume that heals, drains or lifts; {})",
                        "docs/games/h3/equipment.md"
                    ),
                );
                collection = Some(collection_key(self.prefix, &key));
            } else {
                self.loss(&key, format!("{what}: the variant's custom powerup traits are not read: it grants Halo 2's over shield for {} seconds", CUSTOM_POWERUP.1));
            }
        }
        let root = built(d, &r)?;
        self.push(Out { key: key.clone(), root, raw: Vec::new(), refs });
        if let Some(at) = collection {
            self.push(single_entry(at, &key)?);
        }
        Ok(key)
    }
}

/// The numbers of a `weap`'s extension root: the whole flag words, the
/// weapon type (7 is the Spartan laser) and the melee damage reporting
/// type, which Halo 2's own fields hold only in part.
fn weapon_extension(r: &mut Record, s: &Struct) -> Result<()> {
    put(r, "h3_weapon_flags", num(s, WEAPON_FLAG_FIELD)?)?;
    put(r, "h3_secondary_flags", num(s, "weapon_secondary_flags")?)?;
    put(r, "h3_weapon_type", num(s, "weapon_type")?)?;
    put(r, "h3_melee_damage_reporting_type", num(s, "melee_damage_reporting_type")?)
}

/// The numbers of one `h3_triggers` element: the Halo 3 behaviour (0 to
/// 7), the charge drain and the lock-on times.
fn trigger_extension(x: &mut Record, t: &Struct) -> Result<()> {
    put(x, "behavior_h3", num(t, "behavior")?)?;
    put(x, "charged_drain_rate", num(t, "charged_drain_rate")?)?;
    for n in ["lock_on_hold_time", "lock_on_acquire_time", "lock_on_grace_time"] {
        put(x, n, num(t, n)?)?;
    }
    Ok(())
}

/// The numbers of one `h3_barrels` element: the whole flag word, the
/// look-pitch error and the damage reporting type.
fn barrel_extension(x: &mut Record, b: &Struct) -> Result<()> {
    put(x, "h3_barrel_flags", num(b, "flags")?)?;
    for n in ["minimum_error_look_pitch_rate", "full_error_look_pitch_rate", "look_pitch_error_power"] {
        put(x, n, num(b, n)?)?;
    }
    put(x, "h3_damage_effect_reporting_type", num(b, "damage_effect_reporting_type")?)
}

/// The Halo 3 projectile blocks (`brute_grenade`, `fire_bomb_grenade`,
/// `conical_spread`) in the `proj` extension: `h3_blocks` says which the
/// source had (bit 0, 1, 2), the fields of a block it lacked stay zero.
fn projectile_extension(r: &mut Record, s: &Struct) -> Result<()> {
    let mut have = 0i64;
    if let Some(b) = elements(s, "brute_grenade")?.first() {
        have |= 1;
        for n in [
            "minimum_angular_velocity",
            "maximum_angular_velocity",
            "spin_angular_velocity",
            "angular_damping",
            "drag_angle_k",
            "drag_speed_k",
            "drag_exponent",
            "attach_sample_radius",
            "attach_acceleration_k",
            "attach_acceleration_s",
            "attach_acceleration_e",
            "attach_acceleration_damping",
        ] {
            put(r, &format!("brute_grenade_{n}"), num(b, n)?)?;
        }
    }
    if let Some(b) = elements(s, "fire_bomb_grenade")?.first() {
        have |= 2;
        put(r, "fire_bomb_projection_offset", num(b, "projection_offset")?)?;
    }
    if let Some(b) = elements(s, "conical_spread")?.first() {
        have |= 4;
        put(r, "conical_spread_yaw_count", num(b, "yaw_count")?)?;
        put(r, "conical_spread_pitch_count", num(b, "pitch_count")?)?;
        put(r, "conical_spread_distribution_exponent", num(b, "distribution_exponent")?)?;
        put(r, "conical_spread_angle", num(b, "spread")?)?;
    }
    put(r, "h3_blocks", Num::Int(have))
}

/// One converted grenade slot of the globals: the keys of the tags the
/// slot names (`None` for a null reference or one that did not convert,
/// named in the losses).
#[derive(Debug, Clone, Default)]
pub struct GrenadeKeys {
    /// The `effe` of the throw.
    pub throwing_effect: Option<TagKey>,
    /// The pickup `eqip`, converted as a grenade of the slot's type.
    pub equipment: Option<TagKey>,
    /// The thrown `proj`.
    pub projectile: Option<TagKey>,
}

/// The grenade table's tags ([`convert_grenades`]).
#[derive(Debug, Clone, Default)]
pub struct ConvertedGrenades {
    /// One entry per slot given, in order.
    pub slots: Vec<GrenadeKeys>,
    /// The tags written: effects, equipment, projectiles and what they name.
    pub tags: Vec<Out>,
    /// The shader keys the render models of `tags` name (the claymore's
    /// and firebomb's models are reached only through this table).
    pub materials: BTreeSet<TagKey>,
    /// What did not convert, by the Halo 3 tag's key (or `owner`).
    pub losses: Vec<(TagKey, String)>,
}

/// Converts what each of the globals' grenade `slots` names, as the slot's
/// type (0 fragmentation, 1 plasma, 2 spike, 3 firebomb; at most four): the
/// throwing effect as an effect, the pickup as a grenade equipment, the
/// projectile as a projectile, each with its own chain. A reference that
/// does not convert leaves its slot empty and is a loss under `owner`.
pub fn convert_grenades<R: Read + Seek>(
    set: &mut MapSet<R>,
    prefix: &str,
    halo2: &[String],
    sounds: Option<&mut Sounds<'_, R>>,
    owner: &TagKey,
    slots: &[h3_map::weapon::GrenadeSlot],
    particles: Option<&[ParticleShader]>,
) -> ConvertedGrenades {
    let mut cx = Cx {
        set,
        prefix,
        halo2,
        sounds,
        tags: Vec::new(),
        done: BTreeSet::new(),
        debris_keys: BTreeMap::new(),
        projecting: BTreeSet::new(),
        sound_keys: BTreeMap::new(),
        effect_keys: BTreeMap::new(),
        particles,
        particle_keys: BTreeMap::new(),
        materials: BTreeSet::new(),
        losses: Vec::new(),
    };
    let mut out = Vec::new();
    for (k, slot) in slots.iter().take(4).enumerate() {
        let mut keys = GrenadeKeys::default();
        if !slot.throwing_effect.is_none() {
            match cx.effect(slot.throwing_effect) {
                Ok(key) => keys.throwing_effect = key,
                Err(e) => cx.loss(owner, format!("grenade {k}: the throwing effect did not convert: {e}")),
            }
        }
        if !slot.equipment.is_none() {
            match cx.equipment(slot.equipment, EquipmentKind::Grenade(k as i16)) {
                Ok(key) => keys.equipment = Some(key),
                Err(e) => cx.loss(owner, format!("grenade {k}: the pickup equipment did not convert: {e}")),
            }
        }
        if !slot.projectile.is_none() {
            match cx.projectile(slot.projectile) {
                Ok(key) => keys.projectile = Some(key),
                Err(e) => cx.loss(owner, format!("grenade {k}: the projectile did not convert: {e}")),
            }
        }
        out.push(keys);
    }
    ConvertedGrenades { slots: out, tags: cx.tags, materials: cx.materials, losses: cx.losses }
}

/// What an item converts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Weapon,
    /// A weapon held by a vehicle, squad or starting unit. It may
    /// have no world model.
    UnitWeapon,
    Equipment(EquipmentKind),
}

/// Halo's control-room squad weapons and the standard laser the script
/// exchanges for Johnson's overloaded variant. Only the beam lacks a model.
pub fn control_room_gear(prefix: &str) -> [TagKey; 3] {
    [
        r"objects\characters\monitor\weapons\monitor_beam\monitor_beam",
        r"objects\weapons\support_high\spartan_laser\spartan_laser_overloaded",
        r"objects\weapons\support_high\spartan_laser\spartan_laser",
    ].map(|path| crate::structure::key(prefix, FourCC(*b"weap"), path))
}

/// Campaign profile weapons without a world placement. The importer can
/// export these as unit weapons when no sandbox row or alias needs a pickup.
/// An explicit source model still uses the complete model conversion.
pub fn profile_only_weapons(src: &crate::scenario::Source, prefix: &str) -> BTreeSet<TagKey> {
    campaign_unit_weapons(src, prefix, std::iter::empty())
}

/// Allow additional squad-held weapons through the same world-placement
/// exclusion as starting profiles. A world pickup always requires a model.
pub fn campaign_unit_weapons(
    src: &crate::scenario::Source,
    prefix: &str,
    additional: impl IntoIterator<Item = TagKey>,
) -> BTreeSet<TagKey> {
    let mut keys: BTreeSet<_> = src
        .profiles
        .iter()
        .flat_map(|p| p.primary.iter().chain(&p.secondary))
        .filter(|o| o.group == "weap")
        .map(|o| o.key(prefix))
        .chain(additional.into_iter().filter(|k| k.group == FourCC(*b"weap")))
        .collect();
    for object in src.placements.iter().filter_map(|p| p.object.as_ref()) {
        if object.group == "weap" {
            keys.remove(&object.key(prefix));
        }
    }
    keys
}

/// Converts the weapon or equipment `id` of `set` and the tags under it
/// (model chain, projectiles, damage effects), every key under `prefix`;
/// `halo2` are Halo 2's global material names. The first tag of the result
/// is the item. An error names why the item cannot be placed: no model, a
/// layout that does not read, a barrel's projectile that does not convert,
/// a kind Halo 2 has no counterpart for. Effects convert without their
/// sounds ([`convert_item_with`] stores them).
pub fn convert_item<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    kind: ItemKind,
) -> Result<Object> {
    convert_item_with(set, id, prefix, halo2, kind, None)
}

/// [`convert_item`], storing each sound the item and its effects name
/// through `sounds` ([`Sounds`]).
pub fn convert_item_with<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    kind: ItemKind,
    sounds: Option<&mut Sounds<'_, R>>,
) -> Result<Object> {
    convert_item_with_particles(set, id, prefix, halo2, kind, sounds, None)
}

/// [`convert_item_with`], converting the particle systems of the item's
/// effects on Halo 2's compiled particle stems `particles`
/// (`h1_objects::particles::particle_shaders`): with `None` they are left
/// out, named ([`crate::particles`]).
pub fn convert_item_with_particles<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    kind: ItemKind,
    sounds: Option<&mut Sounds<'_, R>>,
    particles: Option<&[ParticleShader]>,
) -> Result<Object> {
    let group = set.main.tag_group(id)?.to_string();
    let want = match kind {
        ItemKind::Weapon | ItemKind::UnitWeapon => "weap",
        ItemKind::Equipment(_) => "eqip",
    };
    if group != want {
        return Err(Error::Unsupported(format!("a {group} tag converted as {want}")));
    }
    let mut cx = Cx {
        set,
        prefix,
        halo2,
        sounds,
        tags: Vec::new(),
        done: BTreeSet::new(),
        debris_keys: BTreeMap::new(),
        projecting: BTreeSet::new(),
        sound_keys: BTreeMap::new(),
        effect_keys: BTreeMap::new(),
        particles,
        particle_keys: BTreeMap::new(),
        materials: BTreeSet::new(),
        losses: Vec::new(),
    };
    let key = match kind {
        ItemKind::Weapon => cx.weapon(id, false)?,
        ItemKind::UnitWeapon => cx.weapon(id, true)?,
        ItemKind::Equipment(k) => cx.equipment(id, k)?,
    };
    let mut tags = cx.tags;
    // The item first.
    if let Some(i) = tags.iter().position(|t| t.key == key) {
        let item = tags.remove(i);
        tags.insert(0, item);
    }
    Ok(Object { key, tags, materials: cx.materials, losses: cx.losses })
}

/// The effects and sounds a tag outside an item names (the global
/// materials' sweeteners, [`crate::materials`]), each converted once as an
/// item's are: an `effe` through [`effects::convert`] (its damage effects
/// with it), a `snd!` stored through `sounds`.
#[derive(Debug, Clone, Default)]
pub struct Converted {
    /// Per reference given, in order: the converted tag's key, or `None`
    /// (why is in `losses`).
    pub keys: Vec<Option<TagKey>>,
    /// The tags written (effects, damage effects); stored sounds are the
    /// sink's.
    pub tags: Vec<Out>,
    /// The shader keys the render models of `tags` name: the converted
    /// models are stored, so the shaders they name must be (a firebomb's
    /// projectile reached through an effect has a model of its own).
    pub materials: BTreeSet<TagKey>,
    /// What did not convert, by the Halo 3 tag's key (or `owner`).
    pub losses: Vec<(TagKey, String)>,
}

fn reference_context<'a, 's, R: Read + Seek>(
    set: &'a mut MapSet<R>,
    prefix: &'a str,
    halo2: &'a [String],
    sounds: Option<&'a mut Sounds<'s, R>>,
    particles: Option<&'a [ParticleShader]>,
) -> Cx<'a, 's, R> {
    Cx {
        set,
        prefix,
        halo2,
        sounds,
        tags: Vec::new(),
        done: BTreeSet::new(),
        debris_keys: BTreeMap::new(),
        projecting: BTreeSet::new(),
        sound_keys: BTreeMap::new(),
        effect_keys: BTreeMap::new(),
        particles,
        particle_keys: BTreeMap::new(),
        materials: BTreeSet::new(),
        losses: Vec::new(),
    }
}

/// Standalone exports have no reference slots. An effect with no playable
/// parts or an empty material table returns Ok(None) and names its losses.
/// A failed export must still be reported even if no scenario reaches it.
#[derive(Debug)]
pub struct EffectLibrary {
    /// Successfully exported roots and dependencies.
    pub tags: Vec<Out>,
    /// Materials needed by those exports.
    pub materials: BTreeSet<TagKey>,
    /// Omissions, including entries with no playable parts.
    pub losses: Vec<(TagKey, String)>,
    /// Failed conversions, independent of the scenario's references.
    pub errors: Vec<(TagKey, String)>,
}

fn library_export(convert: impl FnOnce() -> Result<()>) -> std::result::Result<(), String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(convert)) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(format!("library export: {e}")),
        Err(_) => Err("library export: the conversion panicked".into()),
    }
}

/// Export the rest of the effect library after objects and material
/// sweeteners. A standalone light or particle is a root for export even
/// when no event names it. These are not additional scenario roots.
pub fn effect_library<R: Read + Seek>(
    set: &mut MapSet<R>,
    prefix: &str,
    globals: &[String],
    sounds: Option<&mut Sounds<'_, R>>,
    particles: Option<&[ParticleShader]>,
    written: impl Fn(&TagKey) -> bool,
) -> EffectLibrary {
    let mut cx = reference_context(set, prefix, globals, sounds, particles);
    let mut errors = Vec::new();
    for group in ["foot", "effe", "proj", "jpt!", "ligh", "lens", "prt3", "decs", "cntl"] {
        for id in cx.set.main.tags_of_group(FourCc::new(group).expect("effect group")) {
            let Ok(key) = cx.key(id) else { continue };
            let output = match group {
                "decs" => TagKey::new(FourCC(*b"deca"), key.path.clone()),
                "cntl" => TagKey::new(FourCC(*b"cont"), key.path.clone()),
                _ => key.clone(),
            };
            if written(&output) || cx.done.contains(&output) {
                continue;
            }
            let convert = || -> Result<()> {
                match group {
                    "foot" => { cx.foot(&key, id)?; }
                    "effe" => { cx.effect(id)?; }
                    "proj" => { cx.projectile(id)?; }
                    "jpt!" => { cx.damage(id)?; }
                    "ligh" => { cx.light(id)?; }
                    "lens" => { cx.lens(id)?; }
                    "prt3" => { cx.particle(id).map_err(invalid)?; }
                    "decs" => { cx.decal(id).map_err(invalid)?; }
                    "cntl" => { cx.contrail_system(id)?; }
                    _ => unreachable!(),
                }
                Ok(())
            };
            if let Err(why) = library_export(convert) {
                errors.push((key, why));
            }
        }
    }
    EffectLibrary { tags: cx.tags, materials: cx.materials, losses: cx.losses, errors }
}

/// Converts the effect or sound each of `refs` names ([`Converted`]):
/// `owner` is the key a reference of another group is named under.
pub fn convert_refs<R: Read + Seek>(
    set: &mut MapSet<R>,
    prefix: &str,
    halo2: &[String],
    sounds: Option<&mut Sounds<'_, R>>,
    owner: &TagKey,
    refs: &[(FourCc, H3Id)],
    particles: Option<&[ParticleShader]>,
) -> Converted {
    let mut cx = reference_context(set, prefix, halo2, sounds, particles);
    let mut keys = Vec::with_capacity(refs.len());
    for &(group, id) in refs {
        let named = cx.key(id).map_or_else(|_| format!("{group} {id:?}"), |k| k.to_string());
        let key = match group.to_string().as_str() {
            "effe" => match cx.effect(id) {
                Ok(k) => k,
                Err(e) => {
                    cx.loss(owner, format!("{named}: the effect did not convert: {e}"));
                    None
                }
            },
            // A looping sound (a material's rolling or grinding sweetener) goes through the same
            // sound store, which converts it as it does a vehicle's engine loop.
            "snd!" | "lsnd" => match cx.sound(id) {
                Ok(k) => Some(k),
                Err(why) => {
                    cx.loss(owner, format!("{named}: the sound is not stored: {why}"));
                    None
                }
            },
            "jpt!" => match cx.damage(id) {
                Ok(k) => Some(k),
                Err(e) => {
                    cx.loss(owner, format!("{named}: the damage effect did not convert: {e}"));
                    None
                }
            },
            "foot" => match cx.foot(owner, id) {
                Ok(k) => k,
                Err(e) => {
                    cx.loss(owner, format!("{named}: the material effects did not convert: {e}"));
                    None
                }
            },
            g => {
                cx.loss(owner, format!("{named}: a {g}, which Halo 2's slot does not play; left empty"));
                None
            }
        };
        keys.push(key);
    }
    Converted { keys, tags: cx.tags, materials: cx.materials, losses: cx.losses }
}

/// Halo 2's `first_person` block from Halo 3's elements by their place
/// (`None` for one that names no converted graph): slot 0 is the Spartan's,
/// slot 1 the Elite's, each taking the other's when it has none (a Halo 3
/// weapon with a single element serves both characters; Halo 2 ends the first
/// person for an Elite whose index is past the block). Elements from the
/// third on follow as they are. Nothing at all gives an empty block.
pub fn character_slots(elements: Vec<Option<Record>>) -> Vec<Record> {
    let first = |i: usize| elements.get(i).cloned().flatten();
    let (spartan, elite) = (first(0).or_else(|| first(1)), first(1).or_else(|| first(0)));
    let (Some(spartan), Some(elite)) = (spartan, elite) else { return Vec::new() };
    let mut out = vec![spartan, elite];
    out.extend(elements.into_iter().skip(2).flatten());
    out
}

#[cfg(test)]
#[path = "arsenal_tests.rs"]
mod tests;
