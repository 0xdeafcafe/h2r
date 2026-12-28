//! A level's weather in Halo 2's own terms (docs/apps/studio/weather.md):
//! what a sky document's rain or snow is as the game's own `weat` tag, and
//! where under a level's roofs none of it falls.
//!
//! - [`fall`]: which of the disc's weather tags a document becomes, and the
//!   tag's numbers scaled by the document's.
//! - [`dry`]: the places kept dry, as the game's weather polyhedra.
//! - [`outside`]: the clusters it falls in.
//!
//! The crate opens no file and holds nothing of the disc but the names and
//! places of its tags. +z is up; a unit is ten feet.

pub mod dry;
pub mod fall;
mod outline;
pub mod outside;

pub use dry::{Dry, MOST, Place};
pub use fall::{Falling, Kind, Tag};
