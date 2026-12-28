//! The render side of our additions to the game: the glue that hands the guest's frame to
//! the native renderer, the HUD and overlay draws, the loading screen, relighting, the
//! VR grip and tuning packages, the sky clouds package and the debug views. It sits above
//! `game-core` and below `game`, which re-exports it, and below `h1-runtime`.
//!
//! The core's modules answer to `crate::x` here through a private glob, so a render
//! module names them as it did inside `game`.
#![recursion_limit = "256"]

use game_core::*;

pub mod render_glue;
// The agent's render.* and profile.gpu handlers and the capture state behind
// them (docs/extensions/agent/agent-api-render.md); core's presents and tick
// marks reach them through `game_core::capture_hooks`.
pub mod render_agent;
pub mod render_cluster;
pub mod render_gpu_profile;
// render.spawn_view, render.view, render.view.current and render.flycam: the
// private camera and the free camera (docs/extensions/agent/agent-api-render.md).
pub mod agent_flycam;
pub mod agent_spawn_view;
// render.marks and render.coop_look, over state core keeps.
pub mod render_core_methods;
#[cfg(feature = "gpu")]
pub mod vr_grip_package;
pub mod vr_tuning_package;
pub mod sky_tags;
pub mod sky_light_package;
pub mod material_look_package;
pub mod debug_views;
pub mod render_scratch;
// The flare state held by the render between frames (docs/engine/sim-bridge/sim-render-split.md, slice 6).
pub mod flare_store;
pub mod cinematic_pass;
#[cfg(feature = "gpu")]
pub mod hud_native;
#[cfg(feature = "gpu")]
pub mod hud_overlay;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub mod upscale;
#[cfg(feature = "gpu")]
pub mod loading_host;
#[cfg(feature = "gpu")]
pub mod instance_draw;
#[cfg(feature = "gpu")]
mod terrain_draw;
#[cfg(feature = "gpu")]
mod built_light;
pub mod lights_agent;
// Which levels' models read the live probe for their cubes, by the game crates' claims (docs/dev/multi-game.md, "Seams"). The seam lives in `engine` so a game crate registers it without depending on this crate.
pub use engine::render::live_cubes;
#[cfg(all(feature = "gpu", feature = "movie-player"))]
pub mod movie_display_glue;
#[cfg(feature = "gpu")]
pub mod native_decals_glue;
#[cfg(feature = "gpu")]
pub mod native_decorators_glue;
#[cfg(feature = "gpu")]
pub mod native_first_person_glue;
#[cfg(feature = "gpu")]
pub mod native_first_person_load;
#[cfg(feature = "gpu")]
pub mod level_air;
#[cfg(feature = "gpu")]
pub mod level_mist;
#[cfg(feature = "gpu")]
pub mod native_fog_glue;
#[cfg(feature = "gpu")]
pub mod native_gels_glue;
#[cfg(feature = "gpu")]
pub mod native_gels_scene;
#[cfg(feature = "gpu")]
pub mod native_layers_glue;
#[cfg(feature = "gpu")]
pub mod native_hud_glue;
#[cfg(feature = "gpu")]
pub mod modal_blur_glue;
#[cfg(feature = "gpu")]
pub mod native_cinematic_glue;
#[cfg(feature = "gpu")]
pub mod native_lights_glue;
#[cfg(feature = "gpu")]
pub mod native_glow_lights;
#[cfg(feature = "gpu")]
pub mod native_shadows_glue;
#[cfg(feature = "gpu")]
pub mod native_objects_glue;
#[cfg(feature = "gpu")]
pub mod native_particles_glue;
#[cfg(feature = "gpu")]
pub mod native_effect_items;
#[cfg(feature = "gpu")]
pub mod native_particles_admission;
#[cfg(feature = "gpu")]
pub mod native_particle_systems;
#[cfg(feature = "gpu")]
pub mod native_particle_models_glue;
#[cfg(feature = "gpu")]
pub mod native_post_glue;
#[cfg(feature = "gpu")]
pub mod native_post_load;
#[cfg(feature = "gpu")]
#[cfg(test)]
mod native_refusals;
#[cfg(feature = "gpu")]
pub mod native_targets_glue;
#[cfg(feature = "gpu")]
pub mod native_flare_draw_glue;
#[cfg(feature = "gpu")]
pub mod native_fog_fans_glue;
#[cfg(feature = "gpu")]
pub mod native_fog_quad_glue;
#[cfg(feature = "gpu")]
pub mod native_flare_query_glue;
#[cfg(feature = "gpu")]
pub mod native_ocean_glue;
#[cfg(feature = "gpu")]
pub mod native_water_glue;
// A level's own water, which a process with no game draws too.
#[cfg(feature = "gpu")]
pub use level_water::h2 as native_water_h2;
#[cfg(feature = "gpu")]
pub mod native_water_authored;
#[cfg(feature = "gpu")]
pub mod native_world_glue;
#[cfg(feature = "gpu")]
pub mod native_cluster_glue;
#[cfg(feature = "gpu")]
pub mod render_cluster_glue;
#[cfg(feature = "gpu")]
pub mod render_census;
#[cfg(feature = "gpu")]
pub(crate) mod relight;
#[cfg(feature = "gpu")]
pub mod lightmap_state;
#[cfg(feature = "gpu")]
pub mod auto_rebake;
#[cfg(feature = "gpu")]
pub mod scene_glue;
#[cfg(feature = "gpu")]
pub mod render_object;
#[cfg(feature = "gpu")]
pub mod render_object_shaders;
#[cfg(feature = "gpu")]
pub mod render_particles;
#[cfg(feature = "gpu")]
pub mod render_sun_tiles;
#[cfg(feature = "gpu")]
pub mod render_sun_coverage;
#[cfg(feature = "gpu")]
pub mod render_lights;
#[cfg(feature = "gpu")]
pub mod render_flares;
#[cfg(feature = "gpu")]
pub mod render_first_person;
#[cfg(feature = "gpu")]
pub mod render_effects;
#[cfg(feature = "gpu")]
pub mod render_pick;
#[cfg(feature = "gpu")]
pub mod world_pick_agent;
#[cfg(feature = "gpu")]
pub mod render_target;
#[cfg(feature = "desktop-runtime")]
pub mod render_probe;
