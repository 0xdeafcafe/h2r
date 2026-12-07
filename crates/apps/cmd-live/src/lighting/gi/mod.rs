//! Live GI's offline half on the disc (docs/engine/native-render/lighting/live-gi.md,
//! slice G1) and the GPU tracer's bench (gpu-lightmaps.md, slice 1).
//!
//! The core (the BVH, the tracer, transport, solve, fit and cache) is the
//! `light-bake` crate, which knows nothing of the disc. `disc` reads a BSP
//! into its inputs, `bake` is the `h2 lighting bake` verb and `rays` the
//! `h2 lighting rays` bench. `receivers_mesh` reads a BSP as the GPU
//! lightmap bake's inputs and `lightmaps` is the `h2 lighting lightmaps`
//! verb: it bakes them into the BSP's bundle, or with `--census` counts them.
//! `level_bake` bakes a BSP another game's source claims
//! (`light_bake::level::LevelSource`, gpu-lightmaps.md, "Other games").
//! Nothing here draws or runs at play time.
pub(super) mod bake;
pub(super) mod disc;
pub(super) mod level_bake;
pub(super) mod lightmaps;
pub(super) mod rays;
pub(super) mod receivers_mesh;

pub(super) use light_bake::*;
