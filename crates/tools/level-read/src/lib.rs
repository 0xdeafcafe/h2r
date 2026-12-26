//! The game's own levels, read off the owner's disc for the tools that
//! build with them.
//!
//! - [`building`]: a level's structures as `building_kit` is handed them,
//!   with their rooms, doorways and placed objects.
//! - [`structures`]: a level as `structure_pack` cuts structures from it, with
//!   its collision and what is placed in it.
//!
//! The crates these are read for hold no file code, so they also run in the
//! browser. Everything here opens the disc.
#![forbid(unsafe_code)]

pub mod building;
pub mod structures;
