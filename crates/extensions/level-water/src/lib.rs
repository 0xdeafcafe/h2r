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
//!
//! Without the feature `gpu` this is what the simulation shares with the
//! drawing: the same surfaces, waves, shores and [`volumes`] of Halo 3's
//! water, laid by the same code.

#[cfg(feature = "gpu")]
pub mod h2;
#[cfg(feature = "gpu")]
pub mod light;
#[cfg(all(test, feature = "gpu"))]
mod reflection_tests;
pub mod sea;
mod sheets;
pub mod shore;
mod split;
pub mod styles;
pub mod surfaces;
pub mod volumes;

pub use split::split;

/// Halo 3's maps from the player's own, and its ripples.
pub use h3_water::{Pictures, ripple};
