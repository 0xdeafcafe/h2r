//! Hand-written Rust replacements for Halo 2 engine functions.
//!
//! This is stage 2 of `docs/ARCHITECTURE.md`: readable code that takes over
//! from the generated scaffolding one guest function at a time, behind the
//! runtime's override table. Generated code keeps reading the same guest
//! structures directly, so every type here is a *view* over guest memory with
//! the original layout, reached through [`GuestMemory`].
//!
//! - [`tags`]: `tag_get_checked` and `tag_group_find` over the published
//!   cache index.
//! - [`datum`]: datum arrays (allocation, salts, lookup, iteration).
//! - [`render`]: read-only views of the live lights and scene layers
//!   (`docs/engine/native-render/lighting/vibey-lighting.md`, "Phase 0 findings").
//! - [`light_constants`]: `0x0004a1e0`'s per-light globals block, computed
//!   bit for bit without writing guest memory.
//! - [`shadow_constants`]: `0x00048ee0`'s shadow block, the same way.
//! - [`light_passes`]: the per-light pass flags and which implementation a
//!   lit material's layer-12 and layer-13 passes draw.
//! - [`screen_effects`]: which of the scenario's screen effects draw
//!   (`0x00134fc0`, the loop of `render_screen_effects`).
//! - [`hud_effects`]: a HUD widget's effects on its basis (`0x0022bcaf`).
//! - [`hud_sensor`]: the motion sensor's place and its draw calls
//!   (`0x001a2823`).
//! - [`function_eval`]: the tag function evaluator `0x0013b390` with the
//!   CRT's `fmod` and `pow`, bit for bit.
//! - [`map_status`]: the map cache status `0x213f10`, answered from its
//!   last result while nothing it reads has changed.
//! - [`view_projection`]: the view projection builder `0x0002fb70`, bit
//!   for bit.
//!
//! Re-exported from `guest_layout` (docs/dev/crate-structure.md, S2):
//! [`points`], the one table of named guest functions and globals;
//! [`point_shapes`], what each point expects at its address; [`view`],
//! typed views; [`entry`], async entries, Rust bodies that await guest
//! calls; [`testing`], sparse guest memory for tests; [`locale`],
//! localized-string lookup; and [`abi`], the per-function
//! calling-convention adapters and the table of overridable addresses.
//!
//! Each function's recovered contract (registers, memory effects, failure
//! paths, quirks reproduced on purpose) is in `docs/engine/`.

pub mod camera_mode;
pub mod colour_pass;
pub mod contrail_ribbon;
pub mod frame_ledger;
pub mod read_census;
pub mod depth_of_field;
pub mod campaign_squad_pool;
pub mod filter_step;
pub mod fog_fans;
pub mod fog_layers;
pub mod function_eval;
pub mod hud_effects;
pub mod hud_sensor;
pub mod glow;
pub mod lifecycle;
pub mod lifecycle_objects;
pub mod light_constants;
pub mod light_passes;
pub mod map_status;
pub mod objectives;
pub mod ocean_grid;
pub mod parity_trace;
pub mod particle_emission;
pub mod particle_seen;
pub mod particle_model;
pub mod particle_walk;
pub mod planar_fog;
pub mod render;
pub mod render_census;
pub mod render_loop;
pub mod scene_list_math;
pub mod screen_effect;
pub mod screen_effects;
pub mod screen_grid;
pub mod shadow_arm;
pub mod shadow_constants;
pub mod skull_gate;
pub mod frame_services;
pub mod game_seam;
pub mod game_shared;
pub mod havok_bracket;
pub mod havok_evict;
pub mod havok_level_agents;
pub mod havok_level_body;
pub mod havok_passes;
pub mod havok_pressure;
pub mod havok_teardown;
pub mod havok_rebuild;
pub mod havok_world_build;
pub mod havok_agent;
pub mod havok_array;
pub mod havok_split;
pub mod havok_shell;
pub mod havok_timer;
pub mod lights_seam;
pub mod players_seam;
pub mod tick_phases;
pub mod cinematic_skip;
pub mod hs_actions;
pub mod hs_guest;
pub mod hs_object_lists;
pub mod hs_pool;
pub mod hs_runtime;
pub mod hs_syntax;
// Historical fixed-size partition fixture; the runtime reserves campaign_squad_pool.
#[cfg(test)]
mod squad_pool;
pub mod ui_backdrop;
pub mod view_projection;
pub mod light_frusta;
pub mod view_records;
pub mod visibility_setup;
pub mod ui_model;

#[cfg(feature = "runtime-glue")]
pub mod sim_anim;
#[cfg(feature = "runtime-glue")]
pub mod sim_effects;
#[cfg(feature = "runtime-glue")]
pub mod sim_native;
#[cfg(feature = "runtime-glue")]
pub mod sim_lightmap;
#[cfg(feature = "runtime-glue")]
pub mod sim_objects;
#[cfg(feature = "runtime-glue")]
pub mod sim_seats;
pub mod envelope;
pub mod record_callees;
pub mod record_close;
pub mod sim_tick;
pub mod store_stats;
// Guest address to system and name, for the nested timing by call target.
pub mod guest_owner;
pub mod countdown_requests;
pub mod hs_update;
pub mod ai_update;
pub mod effect_seen;
pub mod players_phases;
pub mod animation_manager;
pub mod graph_clips;
pub mod effects_seam;
pub mod tick_poses;

#[cfg(feature = "runtime-glue")]
pub mod native_cache_flush;
#[cfg(feature = "runtime-glue")]
pub mod sim_physics;
#[cfg(feature = "runtime-glue")]
pub mod voice_transform;

// The guest boundary and the named points live in guest-layout
// (docs/dev/crate-structure.md, S2); other crates name them there.
#[allow(unused_imports)]
use guest_layout::{abi, datum, entry, handle, locale, memory, point_shapes, points, sound, tags, testing, view};
#[cfg(feature = "runtime-glue")]
#[allow(unused_imports)]
use guest_layout::runtime_glue;
#[allow(unused_imports)]
use guest_layout::{point_loc, point_ret, point_sig, record};

#[cfg(test)]
mod tests;
