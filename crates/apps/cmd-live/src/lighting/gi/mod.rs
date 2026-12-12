//! Live GI's offline half on the disc (docs/engine/native-render/lighting/live-gi.md,
//! slice G1) and the GPU tracer's bench (gpu-lightmaps.md, slice 1).
//!
//! The core (the BVH, the tracer, transport, solve and cache) is the
//! `light-bake` crate, which knows nothing of the disc. `disc` reads a BSP
//! into its inputs, `rays` is the `h2 lighting rays` bench and
//! `receivers_mesh` reads a BSP as the GPU lightmap bake's inputs
//! (`seams`). Nothing here bakes a retail map: the game draws each map's
//! shipped lightmaps as they are. Nothing here draws or runs at play time.
pub(super) mod disc;
pub(super) mod rays;
pub(super) mod receivers_mesh;

pub(super) use light_bake::*;
