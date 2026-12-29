//! The game's own levels, read off the owner's disc for the tools that
//! build with them.
//!
//! - [`building`]: a level's structures as `building_kit` is handed them,
//!   with their rooms, doorways and placed objects.
//! - [`structures`]: a level as `structure_pack` cuts structures from it, with
//!   its collision and what is placed in it.
//! - [`chunks`]: a building style's own structures, cut out, closed and kept
//!   in a cache folder, as `building_chunks` builds with them.
//! - [`cutter`]: the structures and buildings a shared level names, cut again
//!   on the machine of whoever builds it.
//! - [`elsewhere`]: the levels a cut can be from, the disc's and those brought
//!   from another game; [`wholes`]: each of them as one thing to stand in a
//!   map.
//! - [`palettes`]: everything the maps place, and the loose rocks and plants
//!   in the levels' own geometry, sorted into `level_palettes::Catalogue`.
//! - [`pack`]: the player's pack of structures, written to their data
//!   directory; [`looks`]: what a level's materials are drawn with;
//!   [`sight`]: one object of a level's geometry, to draw a picture of.
//! - [`ready`]: what the Building tool needs of a level, one level at a time
//!   and before anyone asks.
//! - [`rooms`]: a style's single pieces, and a building put together from
//!   them as a level takes it.
//!
//! The crates these are read for hold no file code, so they also run in the
//! browser. Everything here opens the disc.
#![forbid(unsafe_code)]

pub mod building;
pub mod chunks;
pub mod cutter;
pub mod elsewhere;
pub mod looks;
pub mod pack;
pub mod pack_levels;
pub mod palettes;
pub mod ready;
pub mod rooms;
mod side_by_side;
pub mod sight;
pub mod structures;
pub mod wholes;

#[cfg(not(target_arch = "wasm32"))]
pub use side_by_side::alone;
pub use side_by_side::side_by_side;
