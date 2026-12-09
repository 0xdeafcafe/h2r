//! Halo 3's water on Halo 2 maps' ocean and pools (docs/engine/native-render/water.md,
//! "Halo 2"): the Halo 2 tag reader's side of the neutral water module. It
//! reads a Halo 2 water shader's draw (its ripple bitmap, its reflection
//! bitmap, its tile) into a neutral [`level_packs::water_pack::Look`] and
//! makes [`level_packs::water_pack::Surface`] rows of the BSP's water: the
//! ocean's plane at its definition's height, and each pool part's triangles.
//! `native_render::water` draws and simulates them; nothing there names this
//! game.
//!
//! | Piece | Where |
//! |---|---|
//! | the draw's inputs from a resolved implementation, the look, the maps | [`look`] |
//! | the ocean plane, the pool surfaces | [`surface`] |
//! | the pack and texture pack the two make, and what they replace | [`pack`] |
//! | the world's load, the GPU bind, the stage's draw | `crate::native_h2_water_glue` |
//!
//! Nothing here needs a GPU: it is plain data in and out, so its tests run
//! on synthetic tags.
//!
//! A surface the reader cannot make is a named gap ([`Gap`], a message),
//! logged once by the glue, and that surface draws as retail does.

pub mod look;
pub mod pack;
pub mod surface;

#[cfg(test)]
mod tests;

/// Why a water surface is not made: a message naming the shader or the
/// surface and what did not read.
pub type Gap = String;
