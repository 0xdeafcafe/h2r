//! Studio's water (docs/apps/studio/water-and-sky.md): what a map's water is,
//! and what it comes to on the map's ground.
//!
//! - [`doc`]: [`Waters`], the document: how the ground's water level looks,
//!   and the bodies of water beside it. [`Op`] changes it, and gives the op
//!   that undoes it.
//! - [`look`]: colour, clarity, waves and foam, by name.
//! - [`dress`]: a look by a share, with another mixed in, and by plain words.
//! - [`halo`]: whose water it is, Halo 1, Halo 2 or Halo 3.
//! - [`lay`]: [`Pools`], the document laid on a [`ground_edit::Ground`]: where
//!   each body is wet, how high it stands and how far the shore is.
//!   [`lake`]: water that fills the ground round a place. [`river`]: water
//!   that runs down a path.
//! - [`mesh`]: a body as triangles, small by the shore and large in the open.
//! - [`query`]: how deep it is somewhere, what is drowned, who can ford it,
//!   and whether it cuts the map in parts.
//! - [`rects`]: a body as the level rectangles the running game places.
//! - [`game`]: what of it a running game draws.
//!
//! The crate opens no file, starts no thread and knows no window. The same
//! document on the same ground gives the same water.

pub mod doc;
pub mod dress;
pub mod game;
pub mod halo;
pub mod lake;
pub mod lay;
pub mod look;
pub mod mesh;
pub mod query;
pub mod rects;
pub mod river;

pub use doc::{Bend, Body, Level, Op, Shape, Under, Waters};
pub use dress::{Part, Wear};
pub use halo::Halo;
pub use lay::{LEVEL, Laid, Note, Pools};
pub use look::{Foam, Look, Waves};
pub use mesh::{Sheet, Vertex};
pub use query::{Extent, Ford, How, Parts, Sunk, Thing, Wader, Wet};
pub use rects::Rect;
pub use water_shore::ShoreKind;
pub(crate) use water_shore::{calm, smooth};

/// Why an edit or a body was refused. Nothing has changed when one is
/// returned.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    /// A value it cannot take.
    #[error("{what}: {why}")]
    Bad { what: String, why: String },
    /// The ground refused a shape or an op.
    #[error(transparent)]
    Ground(#[from] ground_edit::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn bad(what: impl Into<String>, why: impl Into<String>) -> Error {
    Error::Bad { what: what.into(), why: why.into() }
}

/// `v`, refused unless it is finite and in `lo..=hi`.
pub(crate) fn within(what: &str, v: f32, lo: f32, hi: f32) -> Result<f64> {
    if v.is_finite() && v >= lo && v <= hi {
        Ok(f64::from(v))
    } else {
        Err(bad(what, format!("{v} is not between {lo} and {hi}")))
    }
}

#[cfg(test)]
mod tests;
