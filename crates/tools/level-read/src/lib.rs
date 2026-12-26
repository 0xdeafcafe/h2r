//! The game's own levels, read off the owner's disc for the tools that
//! build with them.
//!
//! - [`building`]: a level's structures as `building_kit` is handed them,
//!   with their rooms, doorways and placed objects.
//! - [`structures`]: a level as `structure_pack` cuts structures from it, with
//!   its collision and what is placed in it.
//! - [`chunks`]: a building style's own structures, cut out, closed and kept
//!   in a cache folder, as `building_chunks` builds with them.
//! - [`looks`]: each material's colour and picture, from its texture.
//! - [`palettes`]: everything the maps place, and the loose rocks and plants
//!   in the levels' own geometry, sorted into `level_palettes::Catalogue`.
//!
//! The crates these are read for hold no file code, so they also run in the
//! browser. Everything here opens the disc.
#![forbid(unsafe_code)]

pub mod building;
pub mod chunks;
pub mod looks;
pub mod palettes;
mod side_by_side;
pub mod structures;

pub use side_by_side::side_by_side;
