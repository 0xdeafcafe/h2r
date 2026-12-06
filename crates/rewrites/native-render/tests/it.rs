//! This crate's integration test files as one test binary: one link and one
//! executable instead of 13 (docs/dev/build-speed.md).
//!
//! Each file stays where it was and is a module here. Its tests gain the
//! file's name as a prefix, so `--test it cull_gpu::` runs what
//! `--test cull_gpu` did. A new file needs a `mod` line below, or a
//! `[[test]]` of its own in Cargo.toml when it must have a process to
//! itself (the last test here fails until it has one or the other).

#[path = "clouds_gpu.rs"]
mod clouds_gpu;
#[path = "cull_gpu.rs"]
mod cull_gpu;
#[path = "debug_mode_gpu.rs"]
mod debug_mode_gpu;
#[path = "decals_gpu.rs"]
mod decals_gpu;
#[path = "edits_gpu.rs"]
mod edits_gpu;
#[path = "h1_plasma.rs"]
mod h1_plasma;
#[path = "h1_foundation.rs"]
mod h1_foundation;
#[path = "h1_world.rs"]
mod h1_world;
#[path = "h1_objects.rs"]
mod h1_objects;
#[path = "h3_exposure.rs"]
mod h3_exposure;
#[path = "h3_world.rs"]
mod h3_world;
#[path = "gpu.rs"]
mod gpu;
#[path = "markers_gpu.rs"]
mod markers_gpu;
#[path = "model_rows_differential.rs"]
mod model_rows_differential;
#[path = "models_gpu.rs"]
mod models_gpu;
#[path = "object_layer3_levels_disc.rs"]
mod object_layer3_levels_disc;
#[path = "object_lighting_differential.rs"]
mod object_lighting_differential;
#[path = "offscreen_caster_differential.rs"]
mod offscreen_caster_differential;
#[path = "particles_compute_gpu.rs"]
mod particles_compute_gpu;
#[path = "particles_flash_disc.rs"]
mod particles_flash_disc;
#[path = "ribbons_gpu.rs"]
mod ribbons_gpu;
#[path = "showcase_gpu.rs"]
mod showcase_gpu;
#[path = "stereo_gpu.rs"]
mod stereo_gpu;
#[path = "transparent_sort_gpu.rs"]
mod transparent_sort_gpu;
#[path = "world_layers_gpu.rs"]
mod world_layers_gpu;

include!("../../../../scripts/it_guard.rs");
