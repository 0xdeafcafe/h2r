#![cfg(feature = "gpu")]

#[path = "world_layers_gpu/frame_graph.rs"]
mod frame_graph;

#[path = "world_layers_gpu/sun_tiles.rs"]
mod sun_tiles;

#[path = "world_layers_gpu/sun_world.rs"]
mod sun_world;

#[path = "world_layers_gpu/local_shadows.rs"]
mod local_shadows;

#[path = "world_layers_gpu/stage_timing.rs"]
mod stage_timing;
