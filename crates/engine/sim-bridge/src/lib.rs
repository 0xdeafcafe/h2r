//! The guest side of the native simulation: adapters from hook entries to
//! the sim crates, the installs under `impl.sim.native`, the tick driver
//! (docs/engine/sim-rewrite.md).

pub mod boundary;
pub mod callouts;
pub mod parity;
mod port_callout;
mod collision_locations;
mod collision_geometry;
mod collision_light_lists;
mod collision_lists;
mod collision_object_ports;
mod collision_ports;
mod collision_ray_walk;
mod collision_sweep_ports;
mod display_layout_ports;
pub mod sim_ai_host;
mod sim_ai_entries;
pub mod object_writes;
pub mod effect_writes;
pub mod light_writes;
mod physics_store;
pub mod envelope_watch;
pub mod player_reads;
pub mod ai_reads;
pub mod sim_frame;
pub mod sim_native;
pub mod animation_codecs;
pub mod havok_shape_agents;
pub mod unit_action_motion;
pub mod biped_motion_methods;
pub mod damage_math;
pub mod havok_agent_methods;
pub mod havok_motion_methods;
pub mod projectile_methods;
pub mod ai_clump_math;
pub mod behavior_math;
pub mod effect_math;
pub mod havok_box_contacts;
pub mod math_callbacks;
pub mod math_x87;
pub mod multiplayer_math;
pub mod unit_float_actions;
pub mod unit_motion_actions;
pub mod unit_motion_queries;
pub mod vehicle_weapon_math;
pub mod sim_effects;
pub mod sim_effects_parts;
pub mod sim_effect_bodies;
pub mod sim_effect_events;
pub mod sim_decal_build;
pub mod sim_page_pool;
pub mod sim_objects;
pub mod sim_projectile;
pub mod sim_projectile_leaves;
pub mod sim_projectile_tree;
pub mod sim_biped;
pub mod sim_biped_leaves;
pub mod sim_creature;
pub mod sim_item;
pub mod sim_hit_readers;
pub mod sim_glass;
pub mod sim_units;
pub mod sim_vehicle;
pub mod step_structure;
pub mod sim_weapon;
pub mod sim_weapon_leaves;
pub mod sim_weapon_writers;
pub mod sim_weapon_fire;
pub mod sim_melee;
pub mod sim_seat;
pub mod sim_scenery;
pub mod sim_walks;
pub mod sim_device;
pub mod sim_device_slots;
pub mod sim_device_use;
pub mod sim_grenade;
pub mod sim_equipment;
pub mod sim_machine;
pub mod sim_mover_record;
pub mod sim_damage_update;
pub mod sim_damage_leaves;
pub mod sim_placement_respawn;
pub mod sim_pool_setup;
pub mod sim_physics_components;
pub mod sim_havok_heap;
pub mod sim_damage_appliers;
pub mod sim_damage_flash;
pub mod sim_object_writers;
pub mod typed_entries;
// The typed object entries the port's lanes fill, one module each
// (`typed_entries::ALL`).
pub mod sim_object_callouts;
pub mod sim_wake_getters;
pub mod sim_transforms;
pub mod sim_object_new;
pub mod sim_object_delete;
pub mod sim_function_values;
pub mod sim_object_update;
pub mod sim_post_pose;
pub mod sim_type_imports_a;
pub mod sim_poses_crate;
pub mod sim_vehicle_import;
pub mod sim_type_imports_b;
pub mod sim_vehicle_forces;
pub mod sim_sound;
pub mod sim_ext;
pub mod tag_names;
pub mod tag_store;
pub mod level_water;
pub mod lifecycle;
pub mod netgame_equipment;
pub mod sim_physics;
pub mod sim_seats;
pub mod sim_lightmap;
pub mod sim_status_poll;
pub mod present;
pub mod tick;
pub mod unit_mouth;
pub mod net_world;
pub mod frame_world;
pub mod world;
#[cfg(test)]
mod untyped;
#[cfg(test)]
mod lifted_diff;
#[cfg(test)]
mod lifecycle_objects_tests;
#[cfg(test)]
mod net_diff;

/// Guest-call lists declared by the simulation features.
pub const GUEST_CALL_GROUPS: &[&[(&str, &[u32])]] = &[
    tick::GUEST_CALL_LISTS,
    sim_sound::entries::GUEST_CALL_LISTS,
    GUEST_CALL_LISTS,
    engine::sim_anim::GUEST_CALL_LISTS,
    engine::sim_effects::GUEST_CALL_LISTS,
    engine::sim_native::GUEST_CALL_LISTS,
    engine::sim_physics::GUEST_CALL_LISTS,
    engine::sim_seats::GUEST_CALL_LISTS,
];

pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("sim_bridge::sim_effects_parts", sim_effects_parts::GUEST_CALLS),
    ("engine::lifecycle_objects", ::sim_objects::table::lifecycle::GUEST_CALLS),
];
