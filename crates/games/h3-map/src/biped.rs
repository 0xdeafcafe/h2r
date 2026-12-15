//! The numbers Halo 3's biped step reads, from a retail map's tags.
//!
//! Three readers over the typed tags of [`crate::def`]: [`Biped`] from a `bipd`
//! (the biped part and character physics, `+0x30c..+0x43c`), [`DamageInformation`]
//! from an `hlmt` (`new_damage_info`, `+0x88`) and [`Globals`] from the `matg`
//! (`player_information`, `player_control`, `falling_damage` and
//! `damage_table`). Each field is read under its definition's name and keeps
//! the unit the tag stores (angles in radians). `docs/games/h3/bipeds.md`
//! says what reads each one.

use std::io::{Read, Seek};

use crate::tag::{Struct, Tag};
use crate::{Error, FourCc, H3Map, Result, TagId};

/// One struct's fields by name, with an error that names the struct and field
/// when a definition lacks it or holds another type.
pub(crate) struct Fields<'a> {
    pub(crate) s: &'a Struct,
    pub(crate) what: &'static str,
}

impl<'a> Fields<'a> {
    pub(crate) fn missing(&self, name: &str) -> Error {
        Error::Invalid(format!("{}: no field `{name}` of the expected type", self.what))
    }

    pub(crate) fn f32(&self, name: &str) -> Result<f32> {
        self.s.float(name).ok_or_else(|| self.missing(name))
    }

    pub(crate) fn int(&self, name: &str) -> Result<i64> {
        self.s.int(name).ok_or_else(|| self.missing(name))
    }

    pub(crate) fn u32(&self, name: &str) -> Result<u32> {
        self.int(name).map(|v| v as u32)
    }

    pub(crate) fn range(&self, name: &str) -> Result<(f32, f32)> {
        match self.s.floats(name) {
            Some([a, b]) => Ok((*a, *b)),
            _ => Err(self.missing(name)),
        }
    }

    pub(crate) fn datum(&self, name: &str) -> Result<TagId> {
        self.s.tag_ref(name).map(|r| r.datum).ok_or_else(|| self.missing(name))
    }

    pub(crate) fn block(&self, name: &str) -> Result<&'a [Struct]> {
        let s: &'a Struct = self.s;
        s.block(name).ok_or_else(|| self.missing(name))
    }
}

pub(crate) fn check_group(tag: &Tag, code: &str, what: &str) -> Result<()> {
    let want = FourCc::new(code).expect("fourcc");
    if tag.def.code == want {
        Ok(())
    } else {
        Err(Error::Invalid(format!("{what}: tag is group {:?}, not {code}", tag.def.code)))
    }
}

/// A biped's movement numbers: the biped part of a `bipd` and its character
/// physics. Angles are radians; speeds are world units per second.
#[derive(Debug, Clone, PartialEq)]
pub struct Biped {
    /// Campaign team inherited by squads without an override (`+0xfc`).
    pub default_team: u32,
    /// `moving_turning_speed` (`+0x30c`).
    pub moving_turning_speed: f32,
    /// `biped_flags` (`+0x310`).
    pub biped_flags: u32,
    /// `stationary_turning_threshold` (`+0x314`).
    pub stationary_turning_threshold: f32,
    /// `jump_velocity` (`+0x318`).
    pub jump_velocity: f32,
    /// `maximum_soft_landing_time` (`+0x31c`).
    pub maximum_soft_landing_time: f32,
    /// `maximum_hard_landing_time` (`+0x320`).
    pub maximum_hard_landing_time: f32,
    /// `minimum_soft_landing_velocity` (`+0x324`).
    pub minimum_soft_landing_velocity: f32,
    /// `minimum_hard_landing_velocity` (`+0x328`).
    pub minimum_hard_landing_velocity: f32,
    /// `maximum_hard_landing_velocity` (`+0x32c`).
    pub maximum_hard_landing_velocity: f32,
    /// `death_hard_landing_velocity` (`+0x330`).
    pub death_hard_landing_velocity: f32,
    /// `stun_duration` (`+0x334`).
    pub stun_duration: f32,
    /// Eye heights above the biped origin in world units (`+0x338..+0x33c`).
    pub standing_camera_height: f32,
    /// `crouching_camera_height` (`+0x33c`): the eye height when crouched.
    pub crouching_camera_height: f32,
    /// `crouch_transition_time` (`+0x340`).
    pub crouch_transition_time: f32,
    /// Pitch range in radians (`+0x344..+0x348`).
    pub camera_interpolation_start: f32,
    /// `camera_interpolation_end` (`+0x348`): the end of the pitch range.
    pub camera_interpolation_end: f32,
    /// Camera movement scales and exclusion distance (`+0x34c..+0x358`).
    pub camera_forward_movement_scale: f32,
    /// `camera_side_movement_scale` (`+0x350`).
    pub camera_side_movement_scale: f32,
    /// `camera_vertical_movement_scale` (`+0x354`).
    pub camera_vertical_movement_scale: f32,
    /// `camera_exclusion_distance` (`+0x358`).
    pub camera_exclusion_distance: f32,
    /// `crouch_transition_velocity` (`+0x370`).
    pub crouch_transition_velocity: f32,
    /// `stunned_movement_threshold`, a `unit` field (`+0x194`).
    pub stunned_movement_threshold: f32,
    /// `biped_flags_2` (`+0x38c`).
    pub biped_flags_2: u32,
    /// `height_standing` (`+0x390`).
    pub height_standing: f32,
    /// `height_crouching` (`+0x394`).
    pub height_crouching: f32,
    /// `radius` (`+0x398`).
    pub radius: f32,
    /// `mass` (`+0x39c`).
    pub mass: f32,
    /// `living_global_material_name` (`+0x3a0`), a string id.
    pub living_global_material_name: u32,
    /// `dead_global_material_name` (`+0x3a4`), a string id.
    pub dead_global_material_name: u32,
    /// `maximum_slope_angle` (`+0x3d0`).
    pub maximum_slope_angle: f32,
    /// `downhill_falloff_angle` (`+0x3d4`).
    pub downhill_falloff_angle: f32,
    /// `downhill_cutoff_angle` (`+0x3d8`).
    pub downhill_cutoff_angle: f32,
    /// `uphill_falloff_angle` (`+0x3dc`).
    pub uphill_falloff_angle: f32,
    /// `uphill_cutoff_angle` (`+0x3e0`).
    pub uphill_cutoff_angle: f32,
    /// `downhill_velocity_scale` (`+0x3e4`).
    pub downhill_velocity_scale: f32,
    /// `uphill_velocity_scale` (`+0x3e8`).
    pub uphill_velocity_scale: f32,
    /// `cosine_maximum_slope_angle` (`+0x3ec`).
    pub cosine_maximum_slope_angle: f32,
    /// `negative_sine_downhill_falloff_angle` (`+0x3f0`).
    pub negative_sine_downhill_falloff_angle: f32,
    /// `negative_sine_downhill_cutoff_angle` (`+0x3f4`).
    pub negative_sine_downhill_cutoff_angle: f32,
    /// `sine_uphill_falloff_angle` (`+0x3f8`).
    pub sine_uphill_falloff_angle: f32,
    /// `sine_uphill_cutoff_angle` (`+0x3fc`).
    pub sine_uphill_cutoff_angle: f32,
    /// `climb_inflection_angle` (`+0x400`).
    pub climb_inflection_angle: f32,
    /// `airborne_reaction_time_scale` (`+0x404`).
    pub airborne_reaction_time_scale: f32,
    /// `ground_adhesion_velocity_scale` (`+0x408`).
    pub ground_adhesion_velocity_scale: f32,
    /// `gravity_scale` (`+0x40c`).
    pub gravity_scale: f32,
    /// `bank_angle` (`+0x410`).
    pub bank_angle: f32,
    /// `bank_apply_time` (`+0x414`).
    pub bank_apply_time: f32,
    /// `bank_decay_time` (`+0x418`).
    pub bank_decay_time: f32,
    /// `pitch_ratio` (`+0x41c`).
    pub pitch_ratio: f32,
    /// `maximum_velocity` (`+0x420`).
    pub maximum_velocity: f32,
    /// `maximum_sidestep_velocity` (`+0x424`).
    pub maximum_sidestep_velocity: f32,
    /// `acceleration` (`+0x428`).
    pub acceleration: f32,
    /// `deceleration` (`+0x42c`).
    pub deceleration: f32,
    /// `angular_velocity_maximum` (`+0x430`).
    pub angular_velocity_maximum: f32,
    /// `angular_acceleration_maximum` (`+0x434`).
    pub angular_acceleration_maximum: f32,
    /// `crouch_velocity_modifier` (`+0x438`).
    pub crouch_velocity_modifier: f32,
    /// `flying_flags` (`+0x43c`).
    pub flying_flags: u32,
    /// `cosine_stationary_turning_threshold` (`+0x36c`).
    pub cosine_stationary_turning_threshold: f32,
    /// `ground_normal_dampening` (`+0x4b0`).
    pub ground_normal_dampening: f32,
    /// `root_offset_maximum_scale` (`+0x4b4`).
    pub root_offset_maximum_scale: f32,
    /// `root_offset_dampening` (`+0x4b8`).
    pub root_offset_dampening: f32,
    /// `following_camera_scale` (`+0x4bc`).
    pub following_camera_scale: f32,
    /// `root_leaning_scale` (`+0x4c0`).
    pub root_leaning_scale: f32,
    /// `foot_roll_maximum` (`+0x4c4`).
    pub foot_roll_maximum: f32,
    /// `foot_pitch_maximum` (`+0x4c8`).
    pub foot_pitch_maximum: f32,
    /// `pivot_on_foot_scale` (`+0x4cc`).
    pub pivot_on_foot_scale: f32,
    /// `pivot_minimum_foot_delta` (`+0x4d0`).
    pub pivot_minimum_foot_delta: f32,
    /// `pivot_stride_length_scale` (`+0x4d4`).
    pub pivot_stride_length_scale: f32,
    /// `pivot_throttle_scale` (`+0x4d8`).
    pub pivot_throttle_scale: f32,
    /// `pivot_offset_dampening` (`+0x4dc`).
    pub pivot_offset_dampening: f32,
    /// `melee_damage`, a `unit` reference to a `jpt!` (`+0x1d8`).
    pub melee_damage: TagId,
    /// `boarding_melee_damage`, a `unit` reference to a `jpt!` (`+0x1e8`).
    pub boarding_melee_damage: TagId,
    /// `eviction_melee_damage`, a `unit` reference to a `jpt!` (`+0x208`).
    pub eviction_melee_damage: TagId,
    /// `landing_melee_damage`, a `unit` reference to a `jpt!` (`+0x228`).
    pub landing_melee_damage: TagId,
    /// `flurry_melee_damage`, a `unit` reference to a `jpt!` (`+0x238`).
    pub flurry_melee_damage: TagId,
    /// How many `pill_shapes` the tag has (a standing and a crouching pill).
    pub pill_shapes: usize,
    /// The `model` reference (`+0x34`): the `hlmt` holding the damage information.
    pub model: TagId,
}

impl Biped {
    /// Reads the fields of a typed `bipd` tag.
    pub fn from_tag(tag: &Tag) -> Result<Self> {
        check_group(tag, "bipd", "biped")?;
        let f = Fields { s: &tag.root, what: "bipd" };
        Ok(Self {
            default_team: f.u32("default_team")?,
            moving_turning_speed: f.f32("moving_turning_speed")?,
            biped_flags: f.u32("biped_flags")?,
            stationary_turning_threshold: f.f32("stationary_turning_threshold")?,
            jump_velocity: f.f32("jump_velocity")?,
            maximum_soft_landing_time: f.f32("maximum_soft_landing_time")?,
            maximum_hard_landing_time: f.f32("maximum_hard_landing_time")?,
            minimum_soft_landing_velocity: f.f32("minimum_soft_landing_velocity")?,
            minimum_hard_landing_velocity: f.f32("minimum_hard_landing_velocity")?,
            maximum_hard_landing_velocity: f.f32("maximum_hard_landing_velocity")?,
            death_hard_landing_velocity: f.f32("death_hard_landing_velocity")?,
            stun_duration: f.f32("stun_duration")?,
            standing_camera_height: f.f32("standing_camera_height")?,
            crouching_camera_height: f.f32("crouching_camera_height")?,
            crouch_transition_time: f.f32("crouch_transition_time")?,
            camera_interpolation_start: f.f32("camera_interpolation_start")?,
            camera_interpolation_end: f.f32("camera_interpolation_end")?,
            camera_forward_movement_scale: f.f32("camera_forward_movement_scale")?,
            camera_side_movement_scale: f.f32("camera_side_movement_scale")?,
            camera_vertical_movement_scale: f.f32("camera_vertical_movement_scale")?,
            camera_exclusion_distance: f.f32("camera_exclusion_distance")?,
            crouch_transition_velocity: f.f32("crouch_transition_velocity")?,
            stunned_movement_threshold: f.f32("stunned_movement_threshold")?,
            biped_flags_2: f.u32("biped_flags_2")?,
            height_standing: f.f32("height_standing")?,
            height_crouching: f.f32("height_crouching")?,
            radius: f.f32("radius")?,
            mass: f.f32("mass")?,
            living_global_material_name: f.u32("living_global_material_name")?,
            dead_global_material_name: f.u32("dead_global_material_name")?,
            maximum_slope_angle: f.f32("maximum_slope_angle")?,
            downhill_falloff_angle: f.f32("downhill_falloff_angle")?,
            downhill_cutoff_angle: f.f32("downhill_cutoff_angle")?,
            uphill_falloff_angle: f.f32("uphill_falloff_angle")?,
            uphill_cutoff_angle: f.f32("uphill_cutoff_angle")?,
            downhill_velocity_scale: f.f32("downhill_velocity_scale")?,
            uphill_velocity_scale: f.f32("uphill_velocity_scale")?,
            cosine_maximum_slope_angle: f.f32("cosine_maximum_slope_angle")?,
            negative_sine_downhill_falloff_angle: f.f32("negative_sine_downhill_falloff_angle")?,
            negative_sine_downhill_cutoff_angle: f.f32("negative_sine_downhill_cutoff_angle")?,
            sine_uphill_falloff_angle: f.f32("sine_uphill_falloff_angle")?,
            sine_uphill_cutoff_angle: f.f32("sine_uphill_cutoff_angle")?,
            climb_inflection_angle: f.f32("climb_inflection_angle")?,
            airborne_reaction_time_scale: f.f32("airborne_reaction_time_scale")?,
            ground_adhesion_velocity_scale: f.f32("ground_adhesion_velocity_scale")?,
            gravity_scale: f.f32("gravity_scale")?,
            bank_angle: f.f32("bank_angle")?,
            bank_apply_time: f.f32("bank_apply_time")?,
            bank_decay_time: f.f32("bank_decay_time")?,
            pitch_ratio: f.f32("pitch_ratio")?,
            maximum_velocity: f.f32("maximum_velocity")?,
            maximum_sidestep_velocity: f.f32("maximum_sidestep_velocity")?,
            acceleration: f.f32("acceleration")?,
            deceleration: f.f32("deceleration")?,
            angular_velocity_maximum: f.f32("angular_velocity_maximum")?,
            angular_acceleration_maximum: f.f32("angular_acceleration_maximum")?,
            crouch_velocity_modifier: f.f32("crouch_velocity_modifier")?,
            flying_flags: f.u32("flying_flags")?,
            cosine_stationary_turning_threshold: f.f32("cosine_stationary_turning_threshold")?,
            ground_normal_dampening: f.f32("ground_normal_dampening")?,
            root_offset_maximum_scale: f.f32("root_offset_maximum_scale")?,
            root_offset_dampening: f.f32("root_offset_dampening")?,
            following_camera_scale: f.f32("following_camera_scale")?,
            root_leaning_scale: f.f32("root_leaning_scale")?,
            foot_roll_maximum: f.f32("foot_roll_maximum")?,
            foot_pitch_maximum: f.f32("foot_pitch_maximum")?,
            pivot_on_foot_scale: f.f32("pivot_on_foot_scale")?,
            pivot_minimum_foot_delta: f.f32("pivot_minimum_foot_delta")?,
            pivot_stride_length_scale: f.f32("pivot_stride_length_scale")?,
            pivot_throttle_scale: f.f32("pivot_throttle_scale")?,
            pivot_offset_dampening: f.f32("pivot_offset_dampening")?,
            melee_damage: f.datum("melee_damage")?,
            boarding_melee_damage: f.datum("boarding_melee_damage")?,
            eviction_melee_damage: f.datum("eviction_melee_damage")?,
            landing_melee_damage: f.datum("landing_melee_damage")?,
            flurry_melee_damage: f.datum("flurry_melee_damage")?,
            pill_shapes: f.block("pill_shapes")?.len(),
            model: f.datum("model")?,
        })
    }
}

/// One instant response of a damage section (`instant_responses`): what
/// the section does when its damage crosses a threshold. String ids are
/// not resolved (the map does that); the reference fields are named in
/// [`InstantResponse::references`], not followed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InstantResponse {
    /// `response_type`, an enum value as stored.
    pub response_type: i64,
    /// `constraint_damage_type`, an enum value as stored.
    pub constraint_damage_type: i64,
    /// `constraint_group_name`, an unresolved string id.
    pub constraint_group_name: u32,
    /// `flags`, the response's flag bits.
    pub flags: u32,
    /// `damage_threshold`: the damage at which the response fires.
    pub damage_threshold: f32,
    /// `region`, an unresolved string id naming the region the response changes.
    pub region: u32,
    /// `new_state`: the state `region` moves to (enum value).
    pub new_state: i64,
    /// `secondary_region`, an unresolved string id.
    pub secondary_region: u32,
    /// `secondary_new_state`: the state `secondary_region` moves to (enum value).
    pub secondary_new_state: i64,
    /// `destroy_instance_group_index`, an index into the model's instance groups.
    pub destroy_instance_group_index: i64,
    /// `custom_response_behavior`, an enum value as stored.
    pub custom_response_behavior: i64,
    /// `custom_response_label`, an unresolved string id.
    pub custom_response_label: u32,
    /// `effect_marker_name`, an unresolved string id.
    pub effect_marker_name: u32,
    /// `damage_effect_marker_name`, an unresolved string id.
    pub damage_effect_marker_name: u32,
    /// `response_delay`, the wait before the response fires.
    pub response_delay: f32,
    /// `delay_effect_marker_name`, an unresolved string id.
    pub delay_effect_marker_name: u32,
    /// `ejecting_seat_label`, an unresolved string id.
    pub ejecting_seat_label: u32,
    /// `skip_fraction`, as stored.
    pub skip_fraction: f32,
    /// `destroyed_child_object_marker_name`, an unresolved string id.
    pub destroyed_child_object_marker_name: u32,
    /// `total_damage_threshold`, as stored.
    pub total_damage_threshold: f32,
    /// The tag references the response names (`generic_transition_effect`,
    /// `specific_transition_effect`, `transition_damage_effect`,
    /// `delay_effect`).
    pub references: Vec<&'static str>,
}

/// One damage section of a model's damage information.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DamageSection {
    /// `name`, a string id.
    pub name: u32,
    /// `flags`.
    pub flags: u32,
    /// `vitality_percentage`.
    pub vitality_percentage: f32,
    /// `stun_time`.
    pub stun_time: f32,
    /// `recharge_time`.
    pub recharge_time: f32,
    /// `runtime_recharge_velocity`.
    pub runtime_recharge_velocity: f32,
    /// The section's instant responses in order.
    pub instant_responses: Vec<InstantResponse>,
}

/// One aim-assist target of a model (`hlmt +0x94`, `0x20` bytes each): a
/// marker the shooter's aim assist and lock-on take as a point of the body.
/// Angles are radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelTarget {
    /// `marker_name` (`+0x0`), a string id.
    pub marker: u32,
    /// `size` (`+0x4`): the target sphere's radius.
    pub size: f32,
    /// `cone_angle` (`+0x8`).
    pub cone_angle: f32,
    /// `damage_section_index` (`+0xc`).
    pub damage_section_index: i64,
    /// `variant_index` (`+0xe`).
    pub variant_index: i64,
    /// `targeting_relevance` (`+0x10`).
    pub targeting_relevance: f32,
    /// `lock_on_flags` (`+0x18`): 0 human tracking, 1 plasma tracking,
    /// 2 headshot, 3 vulnerable, 4 always plasma tracking, 5 and 6 Halo 3's.
    pub lock_on_flags: u32,
    /// `lock_on_distance` (`+0x1c`).
    pub lock_on_distance: f32,
}

impl ModelTarget {
    /// The `targets` block of a typed `hlmt` tag, in order.
    pub fn from_tag(tag: &Tag) -> Result<Vec<Self>> {
        check_group(tag, "hlmt", "model")?;
        Fields { s: &tag.root, what: "hlmt" }
            .block("targets")?
            .iter()
            .map(|t| {
                let f = Fields { s: t, what: "hlmt targets" };
                Ok(Self {
                    marker: f.u32("marker_name")?,
                    size: f.f32("size")?,
                    cone_angle: f.f32("cone_angle")?,
                    damage_section_index: f.int("damage_section_index")?,
                    variant_index: f.int("variant_index")?,
                    targeting_relevance: f.f32("targeting_relevance")?,
                    lock_on_flags: f.u32("lock_on_flags")?,
                    lock_on_distance: f.f32("lock_on_distance")?,
                })
            })
            .collect()
    }
}

/// A model's `new_damage_info` (`hlmt +0x88`, `0x100` bytes), the first
/// element: body and shield vitality, stun and recharge.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DamageInformation {
    /// `flags`.
    pub flags: u32,
    /// `collision_damage_reporting_type` (`+0x10`), Halo 3's enum value.
    pub collision_reporting_type: u8,
    /// `response_damage_reporting_type` (`+0x11`), Halo 3's enum value.
    pub response_reporting_type: u8,
    /// The shield effect references the model names (`shield_damaged_effect`,
    /// `shield_depleted_effect`, `shield_recharging_effect`).
    pub shield_effects: Vec<&'static str>,
    /// `indirect_global_material_name` (`+0x4`), a string id: the body's
    /// global material for a hit that names no collision material.
    pub indirect_material: u32,
    /// `shield_global_material_name` (`+0x80`), a string id.
    pub shield_material: u32,
    /// `maximum_vitality` (`+0x28`).
    pub maximum_vitality: f32,
    /// `minimum_stun_damage` (`+0x2c`).
    pub minimum_stun_damage: f32,
    /// `stun_time` (`+0x30`).
    pub stun_time: f32,
    /// `recharge_time` (`+0x34`).
    pub recharge_time: f32,
    /// `recharge_fraction` (`+0x38`).
    pub recharge_fraction: f32,
    /// `maximum_shield_vitality` (`+0x7c`).
    pub maximum_shield_vitality: f32,
    /// `shield_minimum_stun_damage` (`+0x84`).
    pub shield_minimum_stun_damage: f32,
    /// `shield_stun_time` (`+0x88`).
    pub shield_stun_time: f32,
    /// `shield_recharge_time` (`+0x8c`).
    pub shield_recharge_time: f32,
    /// `shield_damaged_threshold` (`+0x90`).
    pub shield_damaged_threshold: f32,
    /// `shield_recharge_velocity` (`+0xe0`).
    pub shield_recharge_velocity: f32,
    /// `health_recharge_velocity` (`+0xe4`).
    pub health_recharge_velocity: f32,
    /// The damage sections in order.
    pub sections: Vec<DamageSection>,
}

impl DamageInformation {
    /// Reads the first `new_damage_info` of a typed `hlmt` tag; `None` when the
    /// model has none.
    pub fn from_tag(tag: &Tag) -> Result<Option<Self>> {
        check_group(tag, "hlmt", "model")?;
        let Some(info) = Fields { s: &tag.root, what: "hlmt" }.block("new_damage_info")?.first() else {
            return Ok(None);
        };
        let f = Fields { s: info, what: "hlmt new_damage_info" };
        let mut sections = Vec::new();
        for s in f.block("damage_sections")? {
            let g = Fields { s, what: "hlmt damage_sections" };
            sections.push(DamageSection {
                name: g.u32("name")?,
                flags: g.u32("flags")?,
                vitality_percentage: g.f32("vitality_percentage")?,
                stun_time: g.f32("stun_time")?,
                recharge_time: g.f32("recharge_time")?,
                runtime_recharge_velocity: g.f32("runtime_recharge_velocity")?,
                instant_responses: g
                    .block("instant_responses")?
                    .iter()
                    .map(|x| {
                        let i = Fields { s: x, what: "hlmt instant_responses" };
                        let references = [
                            "generic_transition_effect",
                            "specific_transition_effect",
                            "transition_damage_effect",
                            "delay_effect",
                        ]
                        .into_iter()
                        .filter(|n| x.tag_ref(n).is_some_and(|r| !r.datum.is_none()))
                        .collect();
                        Ok(InstantResponse {
                            response_type: i.int("response_type")?,
                            constraint_damage_type: i.int("constraint_damage_type")?,
                            constraint_group_name: i.u32("constraint_group_name")?,
                            flags: i.u32("flags")?,
                            damage_threshold: i.f32("damage_threshold")?,
                            region: i.u32("region")?,
                            new_state: i.int("new_state")?,
                            secondary_region: i.u32("secondary_region")?,
                            secondary_new_state: i.int("secondary_new_state")?,
                            destroy_instance_group_index: i.int("destroy_instance_group_index")?,
                            custom_response_behavior: i.int("custom_response_behavior")?,
                            custom_response_label: i.u32("custom_response_label")?,
                            effect_marker_name: i.u32("effect_marker_name")?,
                            damage_effect_marker_name: i.u32("damage_effect_marker_name")?,
                            response_delay: i.f32("response_delay")?,
                            delay_effect_marker_name: i.u32("delay_effect_marker_name")?,
                            ejecting_seat_label: i.u32("ejecting_seat_label")?,
                            skip_fraction: i.f32("skip_fraction")?,
                            destroyed_child_object_marker_name: i.u32("destroyed_child_object_marker_name")?,
                            total_damage_threshold: i.f32("total_damage_threshold")?,
                            references,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?,
            });
        }
        let shield_effects = ["shield_damaged_effect", "shield_depleted_effect", "shield_recharging_effect"]
            .into_iter()
            .filter(|n| info.tag_ref(n).is_some_and(|r| !r.datum.is_none()))
            .collect();
        Ok(Some(Self {
            flags: f.u32("flags")?,
            collision_reporting_type: f.int("collision_damage_reporting_type")? as u8,
            response_reporting_type: f.int("response_damage_reporting_type")? as u8,
            shield_effects,
            indirect_material: f.u32("indirect_global_material_name")?,
            shield_material: f.u32("shield_global_material_name")?,
            maximum_vitality: f.f32("maximum_vitality")?,
            minimum_stun_damage: f.f32("minimum_stun_damage")?,
            stun_time: f.f32("stun_time")?,
            recharge_time: f.f32("recharge_time")?,
            recharge_fraction: f.f32("recharge_fraction")?,
            maximum_shield_vitality: f.f32("maximum_shield_vitality")?,
            shield_minimum_stun_damage: f.f32("shield_minimum_stun_damage")?,
            shield_stun_time: f.f32("shield_stun_time")?,
            shield_recharge_time: f.f32("shield_recharge_time")?,
            shield_damaged_threshold: f.f32("shield_damaged_threshold")?,
            shield_recharge_velocity: f.f32("shield_recharge_velocity")?,
            health_recharge_velocity: f.f32("health_recharge_velocity")?,
            sections,
        }))
    }
}

/// The `matg` `player_information` block (`+0x158`, `0xc0`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerInformation {
    /// `walking_speed`.
    pub walking_speed: f32,
    /// `run_forward`.
    pub run_forward: f32,
    /// `run_backward`.
    pub run_backward: f32,
    /// `run_sideways`.
    pub run_sideways: f32,
    /// `run_acceleration`.
    pub run_acceleration: f32,
    /// `sneak_forward`.
    pub sneak_forward: f32,
    /// `sneak_backward`.
    pub sneak_backward: f32,
    /// `sneak_sideways`.
    pub sneak_sideways: f32,
    /// `sneak_acceleration`.
    pub sneak_acceleration: f32,
    /// `airborne_acceleration`.
    pub airborne_acceleration: f32,
    /// `stun_movement_penalty` (`+0x34`).
    pub stun_movement_penalty: f32,
    /// `stun_turning_penalty` (`+0x38`).
    pub stun_turning_penalty: f32,
    /// `stun_jumping_penalty` (`+0x3c`).
    pub stun_jumping_penalty: f32,
    /// `minimum_stun_time` (`+0x40`).
    pub minimum_stun_time: f32,
    /// `maximum_stun_time` (`+0x44`).
    pub maximum_stun_time: f32,
    /// Seconds idle before the first-person graph may play a pose.
    pub first_person_idle_time: (f32, f32),
    /// Probability of skipping an eligible idle pose.
    pub first_person_skip_fraction: f32,
}

/// The `matg` `player_control` block (`+0x104`, `0x88`): the full-speed ramp.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerControl {
    /// `seconds_to_start` (`+0x20`).
    pub seconds_to_start: f32,
    /// `seconds_to_full_speed` (`+0x24`).
    pub seconds_to_full_speed: f32,
    /// `decay_rate` (`+0x28`).
    pub decay_rate: f32,
    /// `full_speed_multiplier` (`+0x2c`).
    pub full_speed_multiplier: f32,
}

/// The `matg` `falling_damage` block (`+0x170`, `0x78`). The damage entries
/// are the `jpt!` tags it names.
#[derive(Debug, Clone, PartialEq)]
pub struct FallingDamage {
    /// `harmful_falling_distance`: from, to.
    pub harmful_falling_distance: (f32, f32),
    /// `falling_damage`, the damage effect of a fall.
    pub falling_damage: TagId,
    /// `jumping_damage`.
    pub jumping_damage: TagId,
    /// `soft_landing_damage`.
    pub soft_landing_damage: TagId,
    /// `hard_landing_damage`.
    pub hard_landing_damage: TagId,
    /// `script_damage`.
    pub script_damage: TagId,
    /// `maximum_falling_distance`.
    pub maximum_falling_distance: f32,
    /// `distance_damage`.
    pub distance_damage: TagId,
    /// `maximum_falling_velocity`.
    pub maximum_falling_velocity: f32,
    /// `damage_velocity_bounds`: from, to.
    pub damage_velocity_bounds: (f32, f32),
}

/// One damage group of a damage table: its name and the armour modifiers
/// (armour name string id, damage multiplier).
#[derive(Debug, Clone, PartialEq)]
pub struct DamageGroup {
    /// `name`, a string id.
    pub name: u32,
    /// `armor_modifiers`: name string id, `damage_multiplier`.
    pub armor_modifiers: Vec<(u32, f32)>,
}

/// The player-related blocks of the `matg`.
#[derive(Debug, Clone, PartialEq)]
pub struct Globals {
    /// The first `player_information` element.
    pub player_information: PlayerInformation,
    /// The first `player_control` element.
    pub player_control: PlayerControl,
    /// The first `falling_damage` element.
    pub falling_damage: FallingDamage,
    /// `damage_table`: one list of damage groups per element (the second is
    /// the one a game variant flag selects).
    pub damage_tables: Vec<Vec<DamageGroup>>,
}

fn first<'a>(f: &Fields<'a>, name: &str) -> Result<Fields<'a>> {
    let what: &'static str = match name {
        "player_information" => "matg player_information",
        "player_control" => "matg player_control",
        _ => "matg falling_damage",
    };
    let s = f.block(name)?.first().ok_or_else(|| Error::Invalid(format!("matg: `{name}` has no element")))?;
    Ok(Fields { s, what })
}

impl Globals {
    /// Reads the player blocks of a typed `matg` tag.
    pub fn from_tag(tag: &Tag) -> Result<Self> {
        check_group(tag, "matg", "globals")?;
        let root = Fields { s: &tag.root, what: "matg" };

        let p = first(&root, "player_information")?;
        let player_information = PlayerInformation {
            walking_speed: p.f32("walking_speed")?,
            run_forward: p.f32("run_forward")?,
            run_backward: p.f32("run_backward")?,
            run_sideways: p.f32("run_sideways")?,
            run_acceleration: p.f32("run_acceleration")?,
            sneak_forward: p.f32("sneak_forward")?,
            sneak_backward: p.f32("sneak_backward")?,
            sneak_sideways: p.f32("sneak_sideways")?,
            sneak_acceleration: p.f32("sneak_acceleration")?,
            airborne_acceleration: p.f32("airborne_acceleration")?,
            stun_movement_penalty: p.f32("stun_movement_penalty")?,
            stun_turning_penalty: p.f32("stun_turning_penalty")?,
            stun_jumping_penalty: p.f32("stun_jumping_penalty")?,
            minimum_stun_time: p.f32("minimum_stun_time")?,
            maximum_stun_time: p.f32("maximum_stun_time")?,
            first_person_idle_time: p.range("first_person_idle_time")?,
            first_person_skip_fraction: p.f32("first_person_skip_fraction")?,
        };

        let c = first(&root, "player_control")?;
        let player_control = PlayerControl {
            seconds_to_start: c.f32("seconds_to_start")?,
            seconds_to_full_speed: c.f32("seconds_to_full_speed")?,
            decay_rate: c.f32("decay_rate")?,
            full_speed_multiplier: c.f32("full_speed_multiplier")?,
        };

        let d = first(&root, "falling_damage")?;
        let falling_damage = FallingDamage {
            harmful_falling_distance: d.range("harmful_falling_distance")?,
            falling_damage: d.datum("falling_damage")?,
            jumping_damage: d.datum("jumping_damage")?,
            soft_landing_damage: d.datum("soft_landing_damage")?,
            hard_landing_damage: d.datum("hard_landing_damage")?,
            script_damage: d.datum("script_damage")?,
            maximum_falling_distance: d.f32("maximum_falling_distance")?,
            distance_damage: d.datum("distance_damage")?,
            maximum_falling_velocity: d.f32("maximum_falling_velocity")?,
            damage_velocity_bounds: d.range("damage_velocity_bounds")?,
        };

        let mut damage_tables = Vec::new();
        for table in root.block("damage_table")? {
            let t = Fields { s: table, what: "matg damage_table" };
            let mut groups = Vec::new();
            for g in t.block("damage_groups")? {
                let g = Fields { s: g, what: "matg damage_groups" };
                let mut armor_modifiers = Vec::new();
                for m in g.block("armor_modifiers")? {
                    let m = Fields { s: m, what: "matg armor_modifiers" };
                    armor_modifiers.push((m.u32("name")?, m.f32("damage_multiplier")?));
                }
                groups.push(DamageGroup { name: g.u32("name")?, armor_modifiers });
            }
            damage_tables.push(groups);
        }

        Ok(Self { player_information, player_control, falling_damage, damage_tables })
    }
}

/// Reads a `bipd` of the map by its tag id.
pub fn read_biped<R: Read + Seek>(map: &mut H3Map<R>, id: TagId) -> Result<Biped> {
    Biped::from_tag(&map.read_typed(id)?)
}

/// Reads the damage information of an `hlmt` of the map by its tag id.
pub fn read_damage_information<R: Read + Seek>(map: &mut H3Map<R>, id: TagId) -> Result<Option<DamageInformation>> {
    DamageInformation::from_tag(&map.read_typed(id)?)
}

/// Reads the aim-assist targets of an `hlmt` of the map by its tag id.
pub fn read_model_targets<R: Read + Seek>(map: &mut H3Map<R>, id: TagId) -> Result<Vec<ModelTarget>> {
    ModelTarget::from_tag(&map.read_typed(id)?)
}

/// Reads the map's `matg` player blocks.
pub fn read_globals<R: Read + Seek>(map: &mut H3Map<R>) -> Result<Globals> {
    let id = map.singleton(FourCc::new("matg").expect("fourcc"))?;
    Globals::from_tag(&map.read_typed(id)?)
}
