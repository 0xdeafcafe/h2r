//! Our additions to the game: the façade over `game-core` and the leaf crates.
//! It keeps registration, the plan and the agent's methods, which name every feature.
//!
//! `boot` is the composition root above this crate and re-exports it.
#![recursion_limit = "256"]

// Everything in the core crate answers to `game::x` and `crate::x` as before.
pub use game_core::*;
// The VR modules answer to `game::x` too.
pub use game_vr::*;

pub mod actor_net;
pub mod agent_methods;
pub mod forge_controls;
pub mod forge_glue;
pub mod forge_hud;
pub mod forge_readout;
pub mod forge_screens;
pub mod forge_place_at_start;
pub mod forge_record;
pub mod forge_spare_clips;
pub mod forge_spawn_weight;
mod forge_map;
mod agent_route;
pub mod render_glue;
#[cfg(feature = "gpu")]
pub mod vr_grip_package;
pub mod vr_tuning_package;
pub mod sky_clouds_package;
pub mod debug_views;
pub mod firefight;
// Rules scripts on the authoritative machine (docs/formats/rules/rules-engine.md).
#[cfg(feature = "rules")]
pub mod rules;
pub mod render_scratch;
// The flare state held by the render between frames (docs/rewrites/sim-bridge/sim-render-split.md, slice 6).
pub mod flare_store;
mod guest_calls;
pub use guest_calls::GUEST_CALL_LISTS;
pub mod h1_recordings;
pub mod h1_conversation;
pub mod h1_particle_physics;
pub mod h1_flag;
pub mod h1_glow;
pub mod h1_lightning;
pub mod h1_sound_promotion;
pub mod h1_cinematics;
pub mod h1_script_builtins;
pub mod h1_squad_storage;
pub mod hs_runtime;
pub mod h1_ai_control;
pub mod h1_command_atoms;
#[cfg(feature = "gpu")]
pub mod hud_native;
#[cfg(feature = "gpu")]
pub mod hud_overlay;
#[cfg(feature = "gpu")]
pub mod loading_host;
#[cfg(feature = "gpu")]
pub mod instance_draw;
pub mod h1_hud_text;
pub mod lights_agent;
pub mod monitor_model;
#[cfg(all(feature = "gpu", feature = "movie-player"))]
pub mod movie_display_glue;
#[cfg(feature = "gpu")]
#[cfg(feature = "gpu")]
pub mod native_decals_glue;
#[cfg(feature = "gpu")]
pub mod native_decorators_glue;
#[cfg(feature = "gpu")]
#[cfg(feature = "gpu")]
pub mod native_first_person_glue;
#[cfg(feature = "gpu")]
pub mod native_first_person_load;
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
pub mod native_shadow_chain;
#[cfg(feature = "gpu")]
pub mod native_shadows_draw;
#[cfg(feature = "gpu")]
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
pub mod native_post_glue;
#[cfg(feature = "gpu")]
pub mod native_post_load;
#[cfg(feature = "gpu")]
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
#[cfg(feature = "gpu")]
pub mod native_ocean_glue;
#[cfg(feature = "gpu")]
pub mod native_water_glue;
#[cfg(feature = "gpu")]
pub mod native_world_glue;
#[cfg(feature = "gpu")]
pub mod render_census;
#[cfg(feature = "gpu")]
pub(crate) mod relight;
#[cfg(feature = "gpu")]
pub mod native_world_layers_glue;
#[cfg(feature = "gpu")]
pub mod scene_glue;
#[cfg(feature = "gpu")]
pub mod render_object;
#[cfg(feature = "gpu")]
pub mod render_object_shaders;
#[cfg(feature = "gpu")]
pub mod render_particles;
#[cfg(feature = "gpu")]
pub mod render_lights;
#[cfg(feature = "gpu")]
pub mod render_flares;
#[cfg(feature = "gpu")]
pub mod render_effects;
#[cfg(feature = "gpu")]
pub mod render_pick;
#[cfg(feature = "gpu")]
pub mod render_target;
#[cfg(feature = "desktop-runtime")]
pub mod render_probe;
// The feature registration boot and the browser share (registration.rs),
// and the browser's whole plan over it (plan.rs).
pub mod registration;
/// What a unit test of the kit calls where boot would have registered the leaves' screens
/// (`ui_kit::screen_registry`) and the modes' hooks (`mode_hooks`, `forge_view`): the root names
/// the façade's registration, so no core module does.
#[cfg(test)]
pub(crate) fn register_leaf_screens() {
    registration::register_screens();
    registration::register_mode_hooks();
}

/// Hands [`register_leaf_screens`] to `game-core` (`game_core::LEAF_INSTALL`)
/// when this crate's test binary starts, before any test: core's lazy test
/// installs then register the leaves as boot does. A start-up entry, as
/// the `ctor` crate makes, without the dependency.
#[cfg(test)]
#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
static INSTALL_LEAVES_FOR_TESTS: extern "C" fn() = {
    extern "C" fn install() {
        let _ = game_core::LEAF_INSTALL.set(register_leaf_screens);
    }
    install
};
pub mod plan;
pub mod player_bot;
pub mod player_goto;
pub mod snapshot_probe;
pub mod pogo;
pub mod pogo_agent;
pub mod pogo_camera;
pub mod pogo_mode;
pub mod pogo_pose;
pub mod pogo_pose_glue;
pub mod pogo_ride;
pub mod pogo_sound;
// `audio.meter`: the host mixer's output level (docs/platform/audio/audio.md).
pub mod mixer_meter;
pub mod pogo_skeleton;
pub mod superbounce_assist;
pub mod superbounce_capsule;
pub mod superbounce_charge;
pub mod superbounce_flight;
pub mod superbounce_ghost;
pub mod superbounce_guide;
pub mod objective_hud;
pub mod superbounce_hud;
pub mod superbounce_prompts;
pub mod superbounce_readout;
pub mod superbounce_reload;
pub mod superbounce_seams;
pub mod superbounce_second;
pub mod superbounce_targets;
pub mod superbounce_world;
pub mod superbounce_mode;
pub mod superbounce_verify;
pub mod superbounce_view;
pub mod teabag;
pub mod theater;
pub mod theater_ui;
#[path = "actor_net/link.rs"]
pub mod actor_net_link;

// The announcer against the superbounce HUD: both crates, so the test lives here.
#[cfg(test)]
#[path = "medal_announcer_tests.rs"]
mod medal_announcer_tests;

// Core tests that need the leaves' screens and mode hooks.
#[cfg(test)]
mod core_whole_game_tests;
