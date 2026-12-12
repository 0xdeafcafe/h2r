//! Guest records read by the render hooks and scene builders. The
//! `frame-step` feature includes the view and object walks. Renderer
//! builds use the shared record readers without those walks.

#[cfg(feature = "frame-step")]
pub mod aux_depth;
pub mod camera;
#[cfg(feature = "frame-step")]
pub mod decorators;
pub mod layer_inputs;
#[cfg(feature = "frame-step")]
pub mod light_passes;
#[cfg(feature = "frame-step")]
pub mod nearby_casters;
pub mod object_lighting;
pub mod object_nodes;
#[cfg(feature = "frame-step")]
pub mod object_walk;
pub mod objects;
#[cfg(feature = "frame-step")]
pub mod post;
pub mod prt;
pub mod skip;
pub mod streams;
pub mod structure_lit;
#[cfg(feature = "frame-step")]
pub mod structure_parameters;
#[cfg(feature = "frame-step")]
pub mod sky;
#[cfg(feature = "frame-step")]
pub mod sky_rows;
pub mod world_layers;
#[cfg(feature = "frame-step")]
pub mod world_ranges;
