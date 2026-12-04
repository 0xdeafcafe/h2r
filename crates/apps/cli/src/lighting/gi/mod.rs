//! Live GI's offline half on the disc (docs/rewrites/native-render/lighting/live-gi.md,
//! slice G1) and the GPU tracer's bench (gpu-lightmaps.md, slice 1).
//!
//! The core (the BVH, the tracer, transport, solve, fit and cache) is the
//! `light-bake` crate, which knows nothing of the disc. `disc` reads a BSP
//! into its inputs, `bake` is the `h2 lighting bake` verb and `rays` the
//! `h2 lighting rays` bench. Nothing here draws or runs at play time.
pub(super) mod bake;
pub(super) mod disc;
pub(super) mod rays;

pub(super) use light_bake::*;
