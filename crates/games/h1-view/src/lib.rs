//! What Studio shows of a Halo 1 map, read-only (docs/apps/studio/editor.md,
//! "Halo 1 maps").
//!
//! - [`view`]: Halo 1 maps from a disc or a folder, and what the editor
//!   shows of one map (its structure BSPs' triangles and its multiplayer
//!   placements).
//! - [`art`]: a Halo 1 map's base maps and lightmap pages.
//!
//! Nothing here writes. Converting a map to Halo 2 is `h1-convert`'s job.

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod art;
pub mod view;
