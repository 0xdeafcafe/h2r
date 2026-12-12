//! The guest side of the native renderer: the frame step, its stage
//! hooks, the guest D3D entries and the frame wait
//! (docs/engine/frame-scene/frame-scene.md).

#[cfg(feature = "native-render")]
pub mod effect_materials;
#[cfg(feature = "native-render")]
pub mod effects_shadow;
#[cfg(feature = "native-render")]
pub mod native_decal_decorators;
#[cfg(feature = "native-render")]
pub mod native_decals;
#[cfg(feature = "native-render")]
pub mod native_decorators;
#[cfg(feature = "native-render")]
pub mod native_first_person;
#[cfg(feature = "native-render")]
pub mod native_fog;
#[cfg(feature = "native-render")]
pub mod native_fog_fans;
#[cfg(feature = "native-render")]
pub mod native_fog_quad;
pub mod gap;
pub mod sky_flare_sun;
/// Not gated: `hud.inputs.set` writes it without the native renderer.
pub mod hud_held;
#[cfg(test)]
mod frame_world_ratchet;
pub mod loading_share;
/// Not gated: the agent reads it without the native renderer.
pub mod load_progress;
#[cfg(feature = "native-render")]
pub mod native_hud;
#[cfg(feature = "native-render")]
pub mod native_layers;
#[cfg(feature = "native-render")]
pub mod native_movie;
#[cfg(feature = "native-render")]
pub mod native_lights;
#[cfg(feature = "native-render")]
pub mod native_map_work;
#[cfg(feature = "native-render")]
pub mod native_objects;
#[cfg(feature = "native-render")]
pub mod object_ledger;
#[cfg(feature = "native-render")]
pub mod native_particles;
#[cfg(feature = "native-render")]
pub mod particle_births;
#[cfg(feature = "native-render")]
pub mod native_particle_walk;
#[cfg(feature = "native-render")]
pub mod native_particle_models;
#[cfg(feature = "native-render")]
pub mod native_effects;
#[cfg(feature = "native-render")]
mod native_billboards;
#[cfg(feature = "native-render")]
pub mod native_flare_draw;
#[cfg(feature = "native-render")]
pub mod flare_pass;
#[cfg(feature = "native-render")]
pub mod native_flare_query;
/// Not gated: the hot-edit glue pushes with or without the native renderer.
pub mod native_edits;
#[cfg(feature = "native-render")]
pub mod native_post;
#[cfg(feature = "native-render")]
pub mod native_scene_lists;
#[cfg(feature = "native-render")]
pub mod frame_tail;
#[cfg(feature = "native-render")]
pub mod fade_record;
#[cfg(feature = "native-render")]
pub mod native_targets;
#[cfg(feature = "native-render")]
pub mod view_setup;
#[cfg(feature = "native-render")]
pub mod scene_begin;
#[cfg(feature = "native-render")]
pub mod pass_setup;
#[cfg(feature = "native-render")]
pub mod flare_setup;
#[cfg(feature = "native-render")]
pub mod target_bind;
#[cfg(feature = "native-render")]
pub mod native_shadows;
#[cfg(feature = "native-render")]
pub mod native_sky;
#[cfg(feature = "native-render")]
pub mod native_transparents;
#[cfg(feature = "native-render")]
pub mod native_water;
#[cfg(feature = "native-render")]
pub mod water_end;
pub mod water_stats;
#[cfg(feature = "native-render")]
pub mod native_world;
#[cfg(feature = "native-render")]
pub mod native_world_layers;
pub mod open_shader;
pub mod cut;
pub mod decal_pool;
pub mod cache_flush;
pub mod front_end;
pub mod late_seam;
pub mod render_unreached;
pub mod frame_step;
pub mod display;
pub mod frame_wait;
#[cfg(feature = "native-render")]
pub mod map_load;
pub mod device_state;
pub mod guest_entries;
pub mod game_random;
/// The window lens on the view end's projection words, and the session's
/// fit for the cameras the Rust view end projects.
pub mod lens_fit;
#[cfg(feature = "native-render")]
pub mod one_frame;
#[cfg(feature = "native-render")]
pub mod render_frame;
#[cfg(feature = "native-render")]
pub mod scene_executor;
pub mod producers;
pub mod rasterizer;
pub mod render_timing;
#[cfg(feature = "native-render")]
pub mod scene_step;
#[cfg(feature = "native-render")]
pub mod sim_view;
pub mod scope_zoom_hud;
pub mod ui_layout;

/// Guest-call lists for the render features shared by all boot profiles.
pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("display", display::GUEST_CALLS),
    ("frame_wait", frame_wait::GUEST_CALLS),
    ("rasterizer", rasterizer::GUEST_CALLS),
    ("front_end", front_end::GUEST_CALLS),
];

/// Guest-call lists for render features installed by GPU boot profiles.
#[cfg(feature = "native-render")]
pub const GPU_GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("pass_setup", pass_setup::GUEST_CALLS),
    ("one_frame", one_frame::GUEST_CALLS),
    ("one_frame::menu", one_frame::menu::GUEST_CALLS),
    ("one_frame::effects", one_frame::EFFECT_DRAW_CALLS),
    ("one_frame::attachments", one_frame::ATTACHMENT_CALLS),
    ("one_frame::lights", one_frame::LIGHT_FLARE_CALLS),
    ("native_billboards", native_billboards::GUEST_CALLS),
    ("render_frame", render_frame::GUEST_CALLS),
    (
        "light_gather::first_person_effects",
        engine::render::light_gather::first_person_effects::GUEST_CALLS,
    ),
];
