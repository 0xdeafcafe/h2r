//! New buildings from the game's own whole ones
//! (docs/tools/building-chunks/building-chunks.md, "How it works").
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
//! - [`walk`](mod): whether a player can walk into it from the ground, and
//!   where.
//! - [`grow`]: many buildings tried from a style's structures, the best kept.
//! - [`hold`]: a building in a person's hand: its handles, what else fits,
//!   and what is wrong with it.
//! - [`parts`]: its storeys, roof, openings and stairs, each changed by
//!   itself. [`patch`]: a block of one building put in another.
//! - [`shape`]: how alike two are from above, whatever their style.
//! - [`stand`]: a building as a level takes one, and how the ground meets it.
//! - [`card`]: its picture. [`outline`](mod): its lines, where it does not
//!   stand yet.
//! - [`form`]: a building's own file: names and numbers, no geometry.
//! - [`stock`]: a style's structures as bytes, for a caller's cache.
//!
//! No face is ever made up: each is a face of the level, or part of one,
//! moved. The same input gives the same output on every machine: nothing
//! that decides uses trigonometry, a hash map's order or a clock. A change
//! that builds the same [`Form`] differently also raises
//! `starter_map::VERSION`: a shared map is built again by who receives it.
#![forbid(unsafe_code)]

pub mod body;
pub mod card;
pub mod chunk;
pub mod form;
pub mod glow;
pub mod grow;
pub mod hold;
pub mod judge;
mod luck;
pub mod mass;
mod outline;
pub mod parts;
pub mod patch;
pub mod section;
pub mod shape;
pub mod source;
pub mod stairs;
pub mod stand;
pub mod step;
pub mod stock;
pub mod walk;
pub mod wing;

#[cfg(test)]
mod fixtures;

pub use body::{Bodies, bodies};
pub use chunk::{Chunk, chunks};
pub use form::Form;
pub use grow::{Made, Picked, Study, Styled, Wish};
pub use hold::{Check, Fit, Handle, Held, Pulls};
pub use judge::{Band, Class, Door, Judged, doors, judge};
pub use mass::{Axis, Mass, Palette, Side, Skin};
pub use outline::outline;
pub use parts::{Kind, Part, Storey, Wall, storeys};
pub use patch::{Block, hit, hit_of};
pub use section::{Section, sections};
pub use shape::Shape;
pub use source::Source;
pub use stairs::{Flight, Stairs, flights, stairs};
pub use stand::{Footing, Frame, Standing, footing};
pub use step::{Puts, Seam, Step, apply};
pub use stock::Stock;
pub use walk::WayIn;
pub use wing::{Cuts, Place, Wing};

/// Metres to a unit.
const METRES: f32 = 3.048;

/// What can go wrong with a building.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("The building does not read: {0}")]
    Unread(String),
    #[error("The building uses {0}, which is not one of its style's structures.")]
    Missing(String),
    #[error("One part of the building runs into another.")]
    Crowded,
    #[error("The two parts do not meet there: {0:.1} units of edge would be open.")]
    Open(f32),
    #[error("It would have {0} triangles, more than a level can hold.")]
    Faces(usize),
    #[error("Nothing of it can be made {0}.")]
    NoPull(&'static str),
    #[error("The building has no handle {0}.")]
    NoHandle(String),
    #[error("The building has no part {0}.")]
    NoPart(String),
    #[error("That storey can be from {:.1} m to {:.1} m high.", METRES * .0, METRES * .1)]
    Storey(f32, f32),
    #[error("No wall beside {0} meets all the way round it, so it stays.")]
    NoWall(String),
}

pub type Result<T> = std::result::Result<T, Error>;
