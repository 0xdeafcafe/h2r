//! Block-out (docs/apps/studio/blockout.md): a level made of brushes on a
//! grid, sized against the player.
//!
//! - [`gauges`]: the player's and the vehicles' sizes, read from the base
//!   map's tags, the verdicts a brush's size gets, and what the World draws
//!   for them (slice 1).
//! - [`doc`]: `blockout.yaml`, the brushes (slice 2).
//! - [`materials`]: the starter materials, the disc's shaders in three sets.
//! - [`ground`]: a level's ground and cliffs as squares that repeat, each
//!   picture at the size it has on its own level.
//! - [`mood`]: the level's sun, sky fill and sky over the template's.
//! - [`solid`]: convex solids in the world, clipped and subtracted.
//! - [`build`]: the document to a structure of faces, materials and
//!   collision that `content_kit::stage::kit::install_with` writes as the
//!   level's structure BSP (slice 2).
//!
//! The pieces of a map built from it (spawns, flags, the crates of `piece`
//! brushes, the package) are `starter-map`'s.
#![forbid(unsafe_code)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod build;
pub mod doc;
pub mod gauges;
pub mod mood;
pub mod solid;

pub use build::{Built, FaceOwner, Instance, InstanceFace, InstanceHull, Report, build, instance, material_name};
pub use doc::{Brush, Document, Form, WATER_ROLE};
pub use gauges::{Gauges, Measured};
pub use materials::Starter;
pub use mood::Mood;
pub use surface_materials::{ground, starter as materials};

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The document is not one this build takes.
    #[error("block-out document: {0}")]
    Document(String),
    /// A material name that comes to no shader.
    #[error("block-out material: {0}")]
    Material(String),
    /// The base map lacks what the gauges read.
    #[error("block-out base: {0}")]
    Base(String),
    /// The brushes do not build.
    #[error("block-out build: {0}")]
    Build(String),
}

impl From<surface_materials::Error> for Error {
    fn from(e: surface_materials::Error) -> Error {
        match e {
            surface_materials::Error::Material(why) => Error::Material(why),
            surface_materials::Error::Map(why) => Error::Base(why),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
