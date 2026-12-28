//! The core of Studio's building tool
//! (docs/tools/building-kit/building-pieces.md):
//! a level's own geometry as pieces and modules, and the plan a person draws.
//! `building-chunks` makes the buildings.
//!
//! - [`structure`]: a level as this crate is handed it. Nothing here reads
//!   a file; the caller decodes the owner's disc.
//! - [`style`]: which levels a building may take its pieces from.
//! - [`pieces`]: the level cut into pieces ([`Library::read`]), each with
//!   its role and its open edges measured.
//! - [`modules`]: the pieces put together into what a builder calls one
//!   thing, each with its joins to what stood beside it.
//! - [`fit`]: which modules close a join, where they go, and why the others
//!   do not.
//! - [`edge`]: which pieces close one open edge, for a structure cut out of
//!   a level.
//! - [`keep`]: a level's modules as bytes, for a caller's cache.
//! - [`plan`]: `building.yaml`, the rooms, doorways and stairs a person
//!   draws.
//! - [`picture`]: geometry drawn plainly, for a sheet or a card.
//! - [`report`]: a library in numbers, to judge a cut by.
//!
//! No face is ever made up: a piece is faces of the level, moved.
//!
//! The same input gives the same output on every machine, the browser
//! included: nothing that decides uses trigonometry, a hash map's order or a
//! clock.
//!
//! A shared map holds recipes and no geometry, and whoever receives it builds
//! it again. So any commit here that makes the same recipe cut or fit
//! differently also raises `starter_map::VERSION`
//! (docs/apps/studio/building-tool.md, "Shared maps").
#![forbid(unsafe_code)]

mod cut;
pub mod edge;
pub mod fit;
pub mod geom;
mod group;
pub mod keep;
pub mod modules;
pub mod picture;
pub mod pieces;
pub mod plan;
mod profile;
pub mod report;
mod role;
pub mod structure;
pub mod style;

#[cfg(test)]
mod fixtures;

pub use cut::{Joined, Settings, Tees};
pub use fit::{Ask, Fit, Fits, Grade, Refusal, Target, fit, fits};
pub use geom::Transform;
pub use group::{Grouping, Solid};
pub use keep::Kept;
pub use modules::{Across, Join, Kind, Module, ModuleId, Passage, Segment, Surface, Turn};
pub use pieces::{Library, Light, Piece, PieceFace, PieceId, Skipped};
pub use plan::Plan;
pub use profile::{Beyond, Door, OpenEdge};
pub use report::{Report, Tries};
pub use role::Role;
pub use structure::{Corner, Face, Material, MaterialKind, Opening, Part, Structure};
pub use style::Style;

/// What can go wrong reading pieces.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    /// A building has one style: the level is not one of the style's.
    #[error("{level} is not a level of the {style} style")]
    OtherLevel { level: String, style: String },
    /// A face names a material the structure does not have.
    #[error("face {face} uses material {material}, and {level} has {count}")]
    Material {
        level: String,
        face: usize,
        material: u16,
        count: usize,
    },
    /// A plan that cannot be built, in a sentence.
    #[error("{0}")]
    Plan(String),
}

pub type Result<T> = std::result::Result<T, Error>;
