//! The main menu's scene in the browser (docs/apps/play-web/web-scene.md): the
//! first thing the site draws of Halo 2 itself. After the visitor presses
//! Play and the boot load finishes, the page's scene worker loads this
//! module, which reads the main menu scenario's structure BSPs, their
//! lightmap pages and their base maps from the visitor's own files and
//! draws them with wgpu on WebGPU into an OffscreenCanvas, the camera on a
//! slow orbit. No guest code: the reads are the format and asset crates'
//! and the renderer is this crate's.
//!
//! - [`scene`]: the load, over any `Read + Seek` source (host tests use a
//!   built map; the browser the worker's files).
//! - [`render`]: the GPU half, the same on the host and the web.
//! - [`camera`]: the orbit and its matrices.
//! - `web` (wasm32 only): the wasm-bindgen exports, `start` and
//!   `Viewer::frame`, and the worker's file reads.

pub mod camera;
pub mod render;
pub mod scene;
#[cfg(target_arch = "wasm32")]
mod web;
