//! A new asset, made step by step (docs/apps/studio/new-asset-flow.md):
//! what New asset saves in a package, and what is still missing before a
//! game takes it.
//!
//! - [`doc`]: [`Asset`], the document. Each step says how it was made
//!   ([`Way`]): brought in, built here, or by AI from the concept.
//! - [`marks`]: wheels, seats, weight, lights and muzzles standing on the
//!   model, in its own space.
//! - [`steps`]: the tree down the left of the page: every step, whether it
//!   is done, missing, can wait or is borrowed, and each fault with its fix.
//!
//! - [`shape`]: what the model's file measures: boxes, triangles, holes.
//! - [`cut`]: fewer triangles, and the pieces that touch nothing.
//! - [`guess`]: a first guess at the marks, from the parts.
//! - [`sheet`]: the model sheet's views, and its scale from one length.
//! - [`set`]: any field by its path. [`history`]: undo.
//!
//! The crate opens no file, starts no thread and knows no window. Files are
//! named by their path in the package, under [`Asset::folder`].

pub mod cut;
pub mod doc;
pub mod guess;
pub mod history;
pub mod marks;
pub mod set;
pub mod shape;
pub mod sheet;
pub mod steps;

pub use doc::{Asset, Attach, Concept, Damage, Hurt, Kind, Look, Material, Model, Part, Role, Sheet, Start, Try, View, Way};
pub use history::History;
pub use marks::{Drive, Mark, Physics, Seat, Side, Sits, What, Wheel};
pub use shape::Shaped;
pub use steps::{Facts, Fault, Fix, State, Step, StepId, steps};

/// Why a document was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{0:?} is not a name: letters, digits and _, up to 31")]
    Name(String),
    #[error("two parts are called {0}")]
    Part(String),
    #[error("two marks are called {0}")]
    Mark(String),
    #[error("{0} is not a number that fits")]
    Number(String),
    #[error("it was made by a newer ick (format {0})")]
    Newer(u32),
}
