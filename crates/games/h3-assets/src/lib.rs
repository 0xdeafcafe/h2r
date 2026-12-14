//! Halo 3 assets as Halo 2 tags: bitmaps (`docs/games/h3/bitmaps.md`) and
//! sounds (`docs/games/h3/sound.md`).
//!
//! - [`bitmaps`] converts a Halo 3 `bitm` ([`h3_map::bitmap`]) to a Halo 2
//!   `bitm` block tree in the [`h1_assets::models::Converted`] shape.
//! - [`sounds`] converts a Halo 3 `snd!` (XMA2 decoded, Xbox ADPCM
//!   encoded), `lsnd` and `snde` to Halo 2's.
//! - [`store`] puts the result under a `halo3\` key through a [`store::Sink`].
//!
//! No game data is in this crate or its tests; the Halo 3 disc is read only by
//! `#[ignore]` tests, from `$H3_ISO`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod bitmaps;
pub mod ramp;
pub mod sounds;
pub mod store;

/// Why a Halo 3 asset did not convert.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Reading the Halo 3 map failed.
    #[error("halo 3 map: {0}")]
    H3(#[from] h3_map::Error),
    /// Halo 2's texture layout refused the image.
    #[error("texture: {0}")]
    Texture(#[from] assets::Error),
    /// The tag store refused.
    #[error("store: {0}")]
    Store(#[from] h1_store::Error),
    /// Swizzling a level failed.
    #[error("swizzle: {0}")]
    Swizzle(#[from] gfx::swizzle::SwizzleError),
    /// The image or request is out of range or contradictory.
    #[error("invalid: {0}")]
    Invalid(String),
    /// A format or kind with no Halo 2 equivalent and no named conversion.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// An array bitmap: Halo 2 has no texture array, so it is no Halo 2
    /// `bitm`. The import's other outputs read the arrays the game draws
    /// from the map (the lightmap bundle, the water pack;
    /// docs/games/h3/bitmaps.md, "Arrays").
    #[error("array bitmap: {0}")]
    Array(String),
    /// The source explicitly has no playable take. A damaged resource,
    /// unsupported populated codec or failed decode is a different error.
    #[error("no playable sound: {0}")]
    EmptySound(String),
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod sounds_tests;
#[cfg(test)]
mod tests;
