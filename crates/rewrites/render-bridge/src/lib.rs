//! The guest side of the native renderer: the frame step, its stage
//! hooks, the guest D3D entries and the frame wait
//! (docs/graphics/framescene.md).

#[cfg(feature = "native-render")]
pub mod effect_materials;
#[cfg(feature = "native-render")]
pub mod effects_shadow;
#[cfg(feature = "native-render")]
pub mod late_sorted;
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
#[cfg(feature = "native-render")]
pub mod native_gels;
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
pub mod native_particles;
#[cfg(feature = "native-render")]
pub mod particle_births;
#[cfg(feature = "native-render")]
pub mod native_particle_walk;
#[cfg(feature = "native-render")]
pub mod native_effects;
#[cfg(feature = "native-render")]
mod native_billboards;
#[cfg(feature = "native-render")]
pub mod native_flare_draw;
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
pub mod pass_setup;
pub mod flare_setup;
#[cfg(feature = "native-render")]
pub mod fog_effect;
#[cfg(feature = "native-render")]
pub mod view_camera;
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
#[cfg(feature = "native-render")]
pub mod native_world;
#[cfg(feature = "native-render")]
pub mod native_world_layers;
pub mod open_shader;
pub mod cut;
pub mod frame_step;
pub mod display;
pub mod frame_wait;
pub mod device_state;
pub mod guest_entries;
pub mod game_random;
pub mod render_frame;
pub mod producers;
pub mod rasterizer;
#[cfg(feature = "native-render")]
pub mod render_loop;
pub mod render_timing;
#[cfg(feature = "native-render")]
pub mod scene_step;
pub mod scope_zoom_hud;
pub mod ui_layout;

/// Guest-call lists for the render features shared by all boot profiles.
pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("display", display::GUEST_CALLS),
    ("frame_wait", frame_wait::GUEST_CALLS),
    ("rasterizer", rasterizer::GUEST_CALLS),
];

/// Guest-call lists for render features installed by GPU boot profiles.
#[cfg(feature = "native-render")]
pub const GPU_GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("flare_setup", flare_setup::GUEST_CALLS),
    ("layer_build", native_world::LAYER_BUILD_GUEST_CALLS),
    ("pass_setup", pass_setup::GUEST_CALLS),
    ("regions", native_scene_lists::REGION_GUEST_CALLS),
    ("render_frame", render_frame::GUEST_CALLS),
    ("view_records", native_scene_lists::view_records::GUEST_CALLS),
    ("light_gather::frame", engine::render::light_gather::frame::GUEST_CALLS),
    (
        "light_gather::first_person",
        engine::render::light_gather::first_person::GUEST_CALLS,
    ),
    (
        "light_gather::first_person_effects",
        engine::render::light_gather::first_person_effects::GUEST_CALLS,
    ),
    ("light_gather::items", engine::render::light_gather::items::GUEST_CALLS),
    ("light_gather::passes", engine::render::light_gather::passes::GUEST_CALLS),
    (
        "light_gather::object_shadows",
        engine::render::light_gather::object_shadows::GUEST_CALLS,
    ),
    (
        "light_gather::object_shadows::rows",
        engine::render::light_gather::object_shadows::rows::GUEST_CALLS,
    ),
    (
        "light_gather::object_shadows::caster",
        engine::render::light_gather::object_shadows::caster::GUEST_CALLS,
    ),
];
