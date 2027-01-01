//! Native GPU renderer (docs/engine/native-render/native-renderer.md).
//!
//! It draws from [`frame_scene::FrameScene`] (docs/engine/frame-scene/frame-scene.md).
//! The render bridge uses `scene_extract` for the simulation's frame
//! step. The renderer uses only the record readers that its remaining
//! guest hooks need.
//!
//! Stage 1, the static world: the structure BSP's opaque geometry is read
//! from the map's tags once ([`load`], [`world`]), uploaded once
//! ([`gpu`]), and drawn each frame from the game's render camera
//! ([`camera`]) with frustum-culled indirect draws ([`cull`]). The frame
//! step reads the geometry records ([`skip`]) without changing layer masks.
//!
//! Stage 2, objects and skinning: render models read once per tag
//! ([`model_load`], [`model`]), uploaded once ([`model_gpu`]), and drawn
//! per view from the game's own node matrices ([`objects`],
//! [`instances`]), skinned on the GPU.
//!
//! Stage 3, transparents: sorted geometry entries ([`transparent`])
//! use native vertex bindings at their original indexed draws.
//!
//! Stage 4b, planar fog: the world's materials drawn again with their own
//! layer-16 passes, the fog unit resolved per view from the device's
//! state ([`fog`], [`fog_gpu`]), and the water edge blend, layer 6, with
//! its scene-copy and reflection inputs supplied per view
//! ([`water_gpu`]).

// A run of ranges is the data's shape even when it holds one, and the
// guest's min/max order decides NaN, which `clamp` would not keep.
#![allow(clippy::single_range_in_vec_init, clippy::manual_clamp)]
#[cfg(feature = "gpu")]
pub mod base_look;
pub mod bodies;
/// The seam a game's shader family plugs into the world pass through, and
/// the view block every family program shares (docs/dev/multi-game.md,
/// "Seams"; docs/engine/native-render/h1-shaders.md).
#[cfg(feature = "gpu")]
pub mod family;
/// Water surfaces, tessellated and displaced (docs/engine/native-render/water.md).
#[cfg(feature = "gpu")]
pub mod water;
pub mod camera;
pub mod cone_shadows;
pub mod contrail_material;
pub mod cull;
pub mod cull_snapshot;
pub mod day_cycle;
pub mod exposure;
#[cfg(feature = "gpu")]
pub mod hot_params;
#[cfg(feature = "gpu")]
pub mod cull_gpu;
pub mod decal;
pub mod decal_material;
pub mod decal_scene;
pub mod part_scene;
pub mod shader_cache;
pub mod weather_fade;
pub mod weather_place;
pub mod weather_quad;
#[cfg(feature = "gpu")]
pub mod cinematic_gpu;
#[cfg(feature = "gpu")]
pub mod cloud_cover;
pub mod film_lights;
pub mod plant_light;
pub mod scripted_exposure;
#[cfg(feature = "gpu")]
pub mod clouds;
#[cfg(feature = "gpu")]
pub mod mist;
#[cfg(feature = "gpu")]
pub mod falling;
pub mod lightning;
#[cfg(feature = "gpu")]
pub mod native_reload;
#[cfg(feature = "gpu")]
pub mod glamour;
#[cfg(feature = "gpu")]
pub mod smaa;
#[cfg(feature = "gpu")]
pub mod decal_gpu;
pub mod decorators;
#[cfg(feature = "gpu")]
pub mod decorators_gpu;
#[cfg(feature = "gpu")]
pub mod decorators_load;
pub mod effect_geometry;
pub mod effect_immediate;
pub mod effect_material;
pub mod flare_draw_gpu;
pub mod flare_gpu;
pub mod fog_quad;
pub mod fog_screen;
pub mod fog_fans;
#[cfg(feature = "gpu")]
pub mod engine_states;
pub mod fog;
#[cfg(feature = "gpu")]
pub mod fog_gpu;
#[cfg(feature = "gpu")]
pub mod frame_graph;
pub mod head_seal;
pub mod live_view;
pub mod hand_pose;
pub mod rig_probe;
pub mod immersive;
pub mod wide_face;
pub mod eye_flight;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub mod zero_copy;
pub mod vr_cull;
pub mod sight;
#[cfg(feature = "gpu")]
pub mod hud_layer;
pub mod stereo;
#[cfg(feature = "gpu")]
pub mod head_present;
#[cfg(feature = "gpu")]
pub mod frame_owner;
pub mod gels;
// Vehicle headlights as soft beams under Dynamic (headlights.md).
pub mod headlights;
#[cfg(feature = "gpu")]
pub mod glow;
pub mod glow_lights;
#[cfg(feature = "gpu")]
pub mod material_look;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod hud;
pub mod hud_sensor;
#[cfg(feature = "gpu")]
pub mod hud_material;
pub mod instances;
pub mod layer_items;
#[cfg(feature = "gpu")]
pub mod layer_pass;
#[cfg(feature = "gpu")]
pub mod layers_load;
#[cfg(feature = "gpu")]
pub mod cutouts;
#[cfg(feature = "gpu")]
pub mod level_world;
pub mod light_choice;
#[cfg(feature = "gpu")]
pub mod light_gpu;
#[cfg(feature = "gpu")]
pub mod light_look;
#[cfg(feature = "gpu")]
pub mod light_models;
#[cfg(feature = "gpu")]
pub mod light_stage_pool;
#[cfg(feature = "gpu")]
pub mod light_probe;
pub mod light_toggles;
pub mod lights;
#[cfg(feature = "gpu")]
pub mod load;
#[cfg(feature = "gpu")]
pub mod look;
pub mod markers;
#[cfg(feature = "gpu")]
pub mod markers_hill;
pub mod instance_models;
pub mod model;
#[cfg(feature = "gpu")]
pub mod model_gpu;
#[cfg(feature = "gpu")]
pub mod model_load;
#[cfg(feature = "gpu")]
pub mod object_program;

/// The object pass memo's counters (`native_object_pass_compiled`,
/// `native_object_pass_reused`); none without the `gpu` feature.
pub fn object_pass_memo_counters() -> Vec<(&'static str, u64)> {
    #[cfg(feature = "gpu")]
    return object_program::pass_memo_counters().collect();
    #[cfg(not(feature = "gpu"))]
    Vec::new()
}
/// The object load's stage texture counters (`native_object_stage_texture_prepared`,
/// `native_object_stage_texture_shared`); none without the `gpu` feature.
pub fn object_stage_texture_counters() -> Vec<(&'static str, u64)> {
    #[cfg(feature = "gpu")]
    return object_program_gpu::stage_texture_counters().collect();
    #[cfg(not(feature = "gpu"))]
    Vec::new()
}
#[cfg(feature = "gpu")]
pub mod object_program_gpu;
#[cfg(feature = "gpu")]
pub mod masked_clear;
#[cfg(feature = "gpu")]
pub mod ocean_gpu;
#[cfg(feature = "gpu")]
pub mod object_state;
pub mod object_streams;
pub mod object_tap;
pub mod model_view;
pub mod overlay;
pub mod ui_fit;
#[cfg(feature = "gpu")]
pub mod page;
#[cfg(feature = "gpu")]
pub mod particle_compute;
#[cfg(feature = "gpu")]
pub mod particle_definition;
#[cfg(feature = "gpu")]
pub mod particle_light;
pub mod particle_material;
pub mod particle_mirror;
pub mod particle_models;
#[cfg(feature = "gpu")]
pub mod particle_set;
#[cfg(feature = "gpu")]
pub mod sprite_stack;
// The transparent surfaces' depth the soft particles read.
#[cfg(feature = "gpu")]
pub mod surface_depth;
#[cfg(feature = "gpu")]
pub mod particle_ranges;
#[cfg(feature = "gpu")]
pub mod effect_bitmaps;
#[cfg(feature = "gpu")]
pub mod ribbon_draw;
pub mod particle_system;
pub mod particles;
// Live pass switches (`render.toggle`'s `pass.*`): pure, read by render-bridge too.
pub mod passes;
// The executed frame graph as a tree and its private overrides (`render.passes`).
pub mod pass_tree;
// The view's debug mode (`render.mode`): wireframe, normals, depth, overdraw, lightmap.
pub mod debug_mode;
// Live structure switches (`render.toggle`'s `structure.*`), and the ray
// `render.pick` casts at the drawn world.
pub mod structure_toggles;
pub mod world_pick;
#[cfg(feature = "gpu")]
pub mod guest_shader;
#[cfg(feature = "gpu")]
pub mod pass_state;
#[cfg(feature = "gpu")]
pub mod pipelines;
#[cfg(feature = "gpu")]
pub mod program;
#[cfg(feature = "gpu")]
pub mod lighting;
#[cfg(feature = "gpu")]
pub mod options;
#[cfg(feature = "gpu")]
pub mod cursor;
#[cfg(feature = "gpu")]
pub mod render_scale;
#[cfg(feature = "gpu")]
pub mod renderer;
#[cfg(feature = "gpu")]
pub mod stage;
#[cfg(feature = "gpu")]
pub mod screen_gpu;
#[cfg(feature = "gpu")]
pub mod screen_look;
#[cfg(feature = "gpu")]
pub mod shadow_gpu;
#[cfg(feature = "gpu")]
pub mod shadow_look;
pub mod shadows;
pub mod showcase;
pub mod sorted_entries;
#[cfg(feature = "gpu")]
pub mod showcase_gpu;
// The decodes the object load shares and their counters (once_table.rs).
pub mod once_table;
#[cfg(feature = "gpu")]
pub mod stage_images;
pub mod sun_casters;
pub mod surface_fog;
pub mod sky_bodies;
pub mod sky_far;
#[cfg(feature = "gpu")]
pub mod sky_far_layer;
pub mod sky_paint;
pub mod sky_compose;
pub mod sky_phase;
pub mod sky_ring;
pub mod sun_live;
pub mod own_light;
#[cfg(feature = "gpu")]
mod air_shown;
// The sun of the world being drawn, as the frame noted it (world_sun.rs).
pub mod world_sun;
pub mod sun_cycle;
pub mod sun_tap;
pub mod sun_tiles;
#[cfg(feature = "gpu")]
pub mod sun_tiles_gpu;
#[cfg(feature = "gpu")]
pub mod local_shadows;
#[cfg(feature = "gpu")]
pub mod sun_world;
#[cfg(feature = "gpu")]
pub mod bundle_world;
pub mod cluster_light;
#[cfg(feature = "gpu")]
pub mod sky_draw;
#[cfg(feature = "gpu")]
pub mod sky_shape;
pub mod flare_debug;
#[cfg(feature = "gpu")]
pub mod atmosphere;
pub mod nobake;
#[cfg(feature = "gpu")]
pub mod sky_visibility;
pub mod text;
#[cfg(feature = "gpu")]
pub mod texture_groups;
pub mod transparent;
#[cfg(feature = "gpu")]
pub mod transparent_sort;
#[cfg(feature = "gpu")]
pub mod ui_gpu;
#[cfg(feature = "gpu")]
pub mod water_gpu;
#[cfg(feature = "gpu")]
pub mod snapshot_gpu;
#[cfg(feature = "gpu")]
pub mod target_stats;
pub mod target_tap;
pub mod subpart_map;
pub mod weather_scene;
pub mod world;

pub use scene_extract::layout::{object_lighting, object_nodes, objects, skip, world_layers};
/// The sorted list's order, which the one frame's layer 15 draws
/// structure and object parts in (docs/engine/native-render/objects/native-objects.md).
pub use frame_scene::layer_sort;

#[cfg(feature = "gpu")]
pub use lighting::Lighting;
#[cfg(feature = "gpu")]
pub use options::RenderOptions;
#[cfg(feature = "gpu")]
pub use frame_owner::FrameOwner;
#[cfg(feature = "gpu")]
pub use page::PageFrames;
#[cfg(feature = "gpu")]
pub use renderer::{HostedFrame, Renderer};
#[cfg(feature = "gpu")]
pub use stage::{
    EyeFormat, Frame, FrameBuilder, FrameOp, Readback, ReadbackResult, Stage, StageWork, frame_builder,
};
