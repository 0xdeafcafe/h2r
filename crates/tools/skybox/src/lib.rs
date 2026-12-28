//! 3D skies (docs/apps/studio/design/skybox.md): the pieces a sky is made of,
//! read from the game's own skies and built into a sky the game draws.
//!
//! - [`shape`]: [`Shape`], a piece's triangles: its middle, and the separate
//!   bits it falls into.
//! - [`model`]: [`Model`], a sky model of the game's as the parts it draws.
//! - [`look`]: [`Look`], what a part's shader draws it with.
//! - [`picture`]: a picture read from the game, dyed and resized, and
//!   [`Paint`], what of a sky is painted.
//! - [`cut`]: [`Cutter`], which finds what a [`sky_edit::Cut`] names.
//! - [`library`]: the pieces of a map's skies, with what each one is.
//! - [`open`](mod@open): a sky of the game's as a document.
//! - [`haze`]: [`Haze`], the air before a piece, worked into its picture.
//! - [`take`]: [`Bring`], a sky of the game's, or some of it, for a level.
//! - [`scene`]: [`Scene`], a document's pieces where they stand at an hour,
//!   and which of them a way hits.
//! - [`build`](mod@build): [`Prepared`], a scene ready to go into a map, and
//!   what puts it there.
//! - [`game`]: what of a layer a built sky does not do, in words.
//! - [`light`]: [`LevelLight`], a sky's light as a level of the game's has it,
//!   and what its baked light is multiplied by for another.
//! - [`draw`]: [`Camera`] and [`Canvas`], a sky drawn with no window.
//!
//! The game draws only the parts of a sky model that are transparent and
//! whose shader has a pass of the sky's layer, in the model's order and with
//! no depth among them (`crates/extensions/level-objects/src/sky.rs`).
//!
//! The crate opens no file: [`Sources`] gives it the tags of a map, and
//! [`files`] holds what a caller read and decoded.

pub mod build;
pub mod carried;
pub mod cut;
pub mod draw;
pub mod edit;
pub mod files;
pub mod game;
pub mod haze;
pub mod library;
pub mod light;
pub mod look;
pub mod model;
pub mod open;
pub mod picture;
mod record;
pub mod scene;
pub mod shape;
pub mod take;

pub use build::{Installed, Prepared};
pub use cut::{Cutout, Cutter, Mesh};
pub use draw::{Camera, Canvas};
pub use files::{Files, Held};
pub use haze::Haze;
pub use library::{Entry, Sort};
pub use light::LevelLight;
pub use look::Look;
pub use model::Model;
pub use open::Opened;
pub use picture::{Paint, Picture};
pub use scene::{Placed, Scene};
pub use shape::{Point, Shape};
pub use take::Bring;

use tags::repo::TagSource;

/// Why something of a sky could not be read or built.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn bad(why: impl Into<String>) -> Error {
    Error(why.into())
}

/// `what`, for a `map_err`: the error with what it is about before it.
pub(crate) fn of<E: std::fmt::Display>(what: impl std::fmt::Display) -> impl FnOnce(E) -> Error {
    move |e| Error(format!("{what}: {e}"))
}

/// Where the pieces and the pictures of a sky come from.
pub trait Sources {
    /// The tags of one of the game's maps, by its file's name with no
    /// ending. Asked for many times: it is the caller's to keep one open.
    fn map(&mut self, map: &str) -> Result<&mut dyn TagSource>;
    /// A mesh of the map's own.
    fn mesh(&mut self, name: &str) -> Result<Mesh>;
    /// A picture of the map's own.
    fn picture(&mut self, name: &str) -> Result<Picture>;
}

#[cfg(test)]
mod tests;
