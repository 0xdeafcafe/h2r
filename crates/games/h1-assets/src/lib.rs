//! Halo 1 assets as Halo 2 tags: bitmaps, models, sounds, skies and text.
//!
//! Each module was a crate of its own and keeps its documentation.

#![forbid(unsafe_code)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod bitmaps;
pub mod glyphs;
pub mod models;
pub mod sky;
pub mod sounds;
pub mod store;
pub mod text;
