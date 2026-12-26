//! New buildings from the game's own whole ones
//! (docs/apps/studio/building-tool.md, "Chunks").
//!
//! A real structure is cut right across. Where the cut looks the same in two
//! places, what lies between is a chunk with its walls, floors, trim, base
//! and top: it can come again, or be left out, and the building stays
//! closed. A cut also closes against its own mirror image, and against the
//! same cut of another structure. Every step leads from one closed building
//! to another, so nothing is ever fitted or filled.
//!
//! - [`mass`]: a building as faces, and cutting it in two.
//! - [`source`]: a structure off a level, squared up and set on the ground.
//! - [`section`]: what a cut shows, and whether two cuts are the same.
//! - [`wing`]: a cut through one wing or tower, the rest left as it is.
//! - [`step`]: what is done to a building, and whether its seams closed.
//! - [`chunk`]: the bays, storeys and stretches a building has.
//! - [`body`]: whether it is one body, or parts of it hang in the air.
//! - [`glow`]: glowing strips, built unlit.
//! - [`stairs`](mod): its flights, their rhythm and where they lead.
//! - [`judge`]: a building in numbers, the same for the game's and ours.
//! - [`grow`]: many buildings tried from a style's structures, the best kept.
//! - [`form`]: a building's own file: names and numbers, no geometry.
//! - [`stock`]: a style's structures as bytes, for a caller's cache.
//!
//! No face is ever made up: each is a face of the level, or part of one,
//! moved. The same input gives the same output on every machine: nothing
//! that decides uses trigonometry, a hash map's order or a clock.
#![forbid(unsafe_code)]

pub mod body;
pub mod chunk;
pub mod form;
pub mod glow;
pub mod grow;
pub mod judge;
mod luck;
pub mod mass;
pub mod section;
pub mod source;
pub mod stairs;
pub mod step;
pub mod stock;
pub mod wing;

#[cfg(test)]
mod fixtures;

pub use body::{Bodies, bodies};
pub use chunk::{Chunk, chunks};
pub use form::Form;
pub use grow::{Made, Study, Styled, Wish};
pub use judge::{Band, Judged, judge};
pub use mass::{Axis, Mass, Palette, Side, Skin};
pub use section::{Section, sections};
pub use source::Source;
pub use stairs::{Stairs, stairs};
pub use step::{Seam, Step, apply};
pub use stock::Stock;
pub use wing::{Cuts, Place, Wing};

/// What can go wrong building from a file.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("The building does not read: {0}")]
    Unread(String),
    #[error("The building uses {0}, which is not one of its style's structures.")]
    Missing(String),
    #[error("One part of the building runs into another.")]
    Crowded,
}

pub type Result<T> = std::result::Result<T, Error>;
