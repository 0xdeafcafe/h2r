//! A building put together from single pieces of the game's own levels, round
//! rooms that have names (docs/tools/building-rooms/building-rooms.md).
//!
//! `building_kit` cuts a level into modules with joins and says which close
//! a join. This crate has the building: which modules stand where, in which
//! room, which of their joins are open, and what a person does to it.
//!
//! - [`doc`]: the building's own file: rooms, pieces and what was asked for.
//! - [`stood`]: the pieces where they stand, and the edges nothing closes.
//! - [`clash`]: whether a piece runs through those that stand there.
//! - [`offer`]: what fits an open edge, or begins a room.
//! - [`put`]: a piece put there, taken away, and its mirror image.
//! - [`fill`]: the open edges closed one after the other, by a seed.
//! - [`check`]: whether it holds up: edges, ways in, and one style.
//! - [`body`]: the building as faces, for its picture and the level.
//!
//! No face is ever made up: each is a face of the level, moved. The same
//! input gives the same output on every machine: nothing that decides uses
//! trigonometry, a hash map's order or a clock. A change that builds the same
//! file differently also raises `starter_map::VERSION`.
#![forbid(unsafe_code)]

pub mod body;
pub mod check;
pub mod clash;
pub mod doc;
pub mod fill;
pub mod offer;
pub mod put;
pub mod stood;

/// An invented room's pieces, for this crate's tests and Studio's.
#[doc(hidden)]
pub mod fixtures;

pub use body::Body;
pub use check::{Check, State};
pub use doc::{Building, Floor, Light, Placed, Room, Sides};
pub use fill::Filling;
pub use offer::{Names, Offer, Search, Way};
pub use stood::{EdgeKey, OpenEdge, Side, Stood};

/// The most triangles a level can hold, and so a building.
pub const FACES: usize = building_chunks::grow::FACES;

/// What cannot be done, in a sentence.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("The building does not read: {0}")]
    Unread(String),
    #[error("The building uses the piece {0}, which its style does not have")]
    Missing(String),
    #[error("The building has no room {0}")]
    NoRoom(u32),
    #[error("The building has no piece {0}")]
    NoPiece(u32),
    #[error("Nothing is open there any more")]
    NoEdge,
    #[error("A room is called {0} already")]
    NameTaken(String),
    #[error("A room's name is small letters, digits and underscores")]
    Name,
    #[error("A building has one floor or more, and at most {}", doc::MOST_FLOORS)]
    Floors,
    #[error("A building has one room or more")]
    LastRoom,
    #[error("It would run through what stands there")]
    Clash,
    #[error("It would have {0} triangles, and a level holds {FACES}")]
    Faces(usize),
}

pub type Result<T> = std::result::Result<T, Error>;
