//! The GPU and retail-data layer under the native renderer, on wgpu.
//!
//! The renderer itself lives in `native-render` (docs/engine/native-render/native-renderer.md);
//! this crate holds what it and the app shell share. See
//! `docs/platform/gfx/graphics.md` for the design and `docs/graphics/retire-d3d.md`
//! for what the crate no longer holds.
//!
//! 1. **Retail data**, no GPU needed and unit-tested: [`format`] (the Xbox
//!    `D3DFORMAT` set the tags still name), [`swizzle`] (Morton addressing),
//!    [`dxt`] (CPU DXT decoder), [`convert`] (texel expansion), [`texture`]
//!    (header parsing, mip/cube/volume layout, the decode pipeline), [`xdk`]
//!    (the retail render-state table) and [`external`] (the stage interface
//!    the native passes implement).
//! 2. **Pass state and pipelines**: [`state`] (typed render and texture-stage
//!    state), [`vertex`] (primitive types, FVF, declarations), [`translate`]
//!    (state to wgpu descriptors), [`pipeline`] and [`compile`] (pipeline
//!    keys and the background compiler), [`pipeline_store`] (the persisted
//!    key list), [`program`] and [`guest_program`] (translated shader
//!    program inputs).
//! 3. **GPU plumbing**: [`context`] (device and queue), [`presenter`] (render
//!    targets and the window-agnostic presenter), [`renderer`] (draw packets
//!    and their encoder), [`ring`] (upload rings), [`churn`] (resource and
//!    pass counters), [`blit`], [`readback`], [`depth_bits`], [`raster`]
//!    (render scale), [`timing`] (GPU time per stage), [`turn`] (the
//!    render thread's submits and the window's present, one at a time), [`present_camera`] and [`world_lines`] (the editor's
//!    line overlay), [`options`] (compile workers and the pipeline cache,
//!    from the environment or the caller).
//!
//! On wasm32 the same layer runs on WebGPU in a Web Worker
//! (docs/apps/web-runtime/wasm32-port.md, `gfx`): `GfxContext::for_offscreen_canvas`
//! makes the device asynchronously on the worker's `OffscreenCanvas`, the
//! caller passes the [`options`], pipelines are built inline, the pipeline
//! cache is off, and [`Presenter::present`] is called once per page frame.

#[cfg(feature = "gpu")]
pub mod blit;
pub mod astc;
#[cfg(feature = "gpu")]
pub mod churn;
#[cfg(feature = "gpu")]
pub mod compile;
#[cfg(feature = "gpu")]
pub mod context;
pub mod convert;
#[cfg(feature = "gpu")]
pub mod depth_bits;
pub mod dxt;
pub mod external;
pub mod format;
pub mod foveation;
pub mod guest_program;
pub mod guest_projection;
pub mod inflight;
pub mod nv12;
pub mod pass_state;
#[cfg(feature = "gpu")]
pub mod options;
#[cfg(feature = "gpu")]
pub mod pipeline;
#[cfg(feature = "gpu")]
pub mod pipeline_store;
pub mod present_camera;
#[cfg(feature = "gpu")]
pub mod presenter;
#[cfg(feature = "gpu")]
pub mod program;
pub mod raster;
#[cfg(feature = "gpu")]
pub mod readback;
#[cfg(all(feature = "gpu", target_os = "macos"))]
pub mod surface;
#[cfg(all(feature = "gpu", windows))]
#[path = "surface_d3d12.rs"]
pub mod surface;
#[cfg(all(test, feature = "gpu", any(target_os = "macos", windows)))]
mod surface_tests;
#[cfg(feature = "gpu")]
pub mod renderer;
#[cfg(feature = "gpu")]
pub mod ring;
pub mod state;
pub mod swizzle;
pub mod texture;
#[cfg(feature = "gpu")]
pub mod texture_memory;
#[cfg(feature = "gpu")]
pub mod timing;
#[cfg(feature = "gpu")]
pub mod translate;
#[cfg(feature = "gpu")]
pub mod turn;
pub mod vertex;
pub mod world_lines;
pub mod xdk;

#[cfg(feature = "gpu")]
pub use context::{GfxContext, GfxError, GpuHost, instance, instance_for};
#[cfg(feature = "gpu")]
pub use options::GfxOptions;
pub use format::{D3DFormat, HostFormat};
/// The display's gamma ramp the present applies.
pub use frame_types::display::gamma as display_gamma;
#[cfg(feature = "gpu")]
pub use presenter::{Acquired, OffscreenTarget, Presenter, RenderTarget};
#[cfg(feature = "gpu")]
pub use renderer::{BoundGroup, DrawSummary, RecordedDraw, ScissorRect};
pub use state::{Clear, RenderState};
pub use texture::{DecodeOptions, TextureDesc, decode_texture};
