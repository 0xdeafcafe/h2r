//! A Halo 2 level's own water and a package's placed water, as the renderer
//! draws them, for the game and for the level view that draws a level with no
//! game (docs/engine/native-render/water.md).
//!
//! ```text
//!  the BSP's water shaders ─> h2::discover ─> h2::build ─┐
//!  the package's document: styles, rectangles, sheets ───┼─> surfaces::apply ─> h2::new, h2::encode
//!  the level's faces ─> shore::ground_of ─────────────────┤
//!  the player's imported Halo 3 ─> Pictures ──────────────┘
//!  the level's faces and their lightmap pages ─> light::Baked ─> light::lay, between the two
//! ```
//!
//! [`surfaces::BuiltIn`] is a water of the level's own as it is listed,
//! picked and styled: its ID is the key of its style in the document.

pub mod h2;
pub mod light;
#[cfg(test)]
mod reflection_tests;
mod sheets;
pub mod shore;
pub mod styles;
pub mod surfaces;

/// Halo 3's maps from the player's own, and its ripples.
pub use h3_water::{Pictures, ripple};
