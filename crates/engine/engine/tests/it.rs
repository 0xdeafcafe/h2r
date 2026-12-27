//! This crate's integration test files as one test binary: one link and one
//! executable instead of 16 (docs/dev/build-speed.md).
//!
//! Each file stays where it was and is a module here. Its tests gain the
//! file's name as a prefix, so `cargo test -p engine --test it colour_pass_differential::`
//! runs what `--test colour_pass_differential` did. A new file needs a `mod` line below, or
//! a `[[test]]` of its own in Cargo.toml when it must have a process to
//! itself (the last test here fails until it has one or the other).

#[path = "apply_differential.rs"]
mod apply_differential;
#[path = "camera_frame_differential.rs"]
mod camera_frame_differential;
#[path = "colour_pass_differential.rs"]
mod colour_pass_differential;
#[path = "contrail_ribbon_differential.rs"]
mod contrail_ribbon_differential;
#[path = "cs_motion_differential.rs"]
mod cs_motion_differential;
#[path = "differential.rs"]
mod differential;
#[path = "eye_differential.rs"]
mod eye_differential;
#[path = "first_person_leaves_differential.rs"]
mod first_person_leaves_differential;
#[path = "glow_differential.rs"]
mod glow_differential;
#[path = "layer_differential.rs"]
mod layer_differential;
#[path = "level_agents_differential.rs"]
mod level_agents_differential;
#[path = "player_leave_differential.rs"]
mod player_leave_differential;
#[path = "player_set_differential.rs"]
mod player_set_differential;
#[path = "lifecycle_differential.rs"]
mod lifecycle_differential;
#[path = "light_constants.rs"]
mod light_constants;
#[path = "light_constants_differential.rs"]
mod light_constants_differential;
#[path = "light_frusta_differential.rs"]
mod light_frusta_differential;
#[path = "light_gather.rs"]
mod light_gather;
#[path = "light_gather_differential.rs"]
mod light_gather_differential;
#[path = "lights_colour_differential.rs"]
mod lights_colour_differential;
#[path = "lights_lists_differential.rs"]
mod lights_lists_differential;
#[path = "light_passes.rs"]
mod light_passes;
#[path = "light_passes_differential.rs"]
mod light_passes_differential;
#[path = "map_status_differential.rs"]
mod map_status_differential;
#[path = "ocean_grid_differential.rs"]
mod ocean_grid_differential;
#[path = "particle_clock_differential.rs"]
mod particle_clock_differential;
#[path = "particle_emission_differential.rs"]
mod particle_emission_differential;
#[path = "particle_inputs_differential.rs"]
mod particle_inputs_differential;
#[path = "particle_emitter_differential.rs"]
mod particle_emitter_differential;
#[path = "particle_place_differential.rs"]
mod particle_place_differential;
#[path = "particle_shape_differential.rs"]
mod particle_shape_differential;
#[path = "particle_update_differential.rs"]
mod particle_update_differential;
#[path = "particle_walk_differential.rs"]
mod particle_walk_differential;
#[path = "point_shapes.rs"]
mod point_shapes;
#[path = "prt_differential.rs"]
mod prt_differential;
#[path = "record_differential.rs"]
mod record_differential;
#[path = "screen_effects_differential.rs"]
mod screen_effects_differential;
#[path = "screen_grid_differential.rs"]
mod screen_grid_differential;
#[path = "screen_record_differential.rs"]
mod screen_record_differential;
#[path = "shadow_constants.rs"]
mod shadow_constants;
#[path = "shadow_constants_differential.rs"]
mod shadow_constants_differential;
#[path = "sim_anim_differential.rs"]
mod sim_anim_differential;
#[path = "sim_anim_graph_differential.rs"]
mod sim_anim_graph_differential;
#[path = "sim_collision_differential.rs"]
mod sim_collision_differential;
#[path = "sim_effects_differential.rs"]
mod sim_effects_differential;
#[path = "sim_objects_differential.rs"]
mod sim_objects_differential;
#[path = "sim_havok_commit_total.rs"]
mod sim_havok_commit_total;
#[path = "sim_havok_differential.rs"]
mod sim_havok_differential;
#[path = "sim_havok_halo_callback_differential.rs"]
mod sim_havok_halo_callback_differential;
#[path = "sim_havok_halo_contacts_differential.rs"]
mod sim_havok_halo_contacts_differential;
#[path = "sim_havok_halo_effects_differential.rs"]
mod sim_havok_halo_effects_differential;
#[path = "sim_havok_halo_hold_differential.rs"]
mod sim_havok_halo_hold_differential;
#[path = "sim_havok_halo_pool_differential.rs"]
mod sim_havok_halo_pool_differential;
#[path = "sim_havok_point_differential.rs"]
mod sim_havok_point_differential;
#[path = "safe_queries_differential.rs"]
mod safe_queries_differential;
#[path = "sim_lightmap_differential.rs"]
mod sim_lightmap_differential;
#[path = "sim_native_differential.rs"]
mod sim_native_differential;
#[path = "sim_parity.rs"]
mod sim_parity;
#[path = "sim_physics_differential.rs"]
mod sim_physics_differential;
#[path = "weld_differential.rs"]
mod weld_differential;
#[path = "weld_leaves_differential.rs"]
mod weld_leaves_differential;
#[path = "sim_physics_kernel.rs"]
mod sim_physics_kernel;
#[path = "sim_seats_differential.rs"]
mod sim_seats_differential;
#[path = "sim_tick_differential.rs"]
mod sim_tick_differential;
#[path = "sim_tier_differential.rs"]
mod sim_tier_differential;
#[path = "states_differential.rs"]
mod states_differential;
#[path = "tick_phases_differential.rs"]
mod tick_phases_differential;
#[path = "variant_record_differential.rs"]
mod variant_record_differential;
#[path = "view_projection_differential.rs"]
mod view_projection_differential;
#[path = "view_records_differential.rs"]
mod view_records_differential;
#[path = "views.rs"]
mod views;

include!("../../../../scripts/it_guard.rs");
