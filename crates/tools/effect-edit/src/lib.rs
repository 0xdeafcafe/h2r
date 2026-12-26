//! The effect documents of `h2studio`, UI-free
//! (docs/tools/effect-edit/effect-documents.md).
//!
//! An effect tag (`effe`) is a list of events the game plays one after
//! another. [`EffectTag`] shows it as a [`Timeline`] of items, each with a
//! start, a length and its curves, and takes [`Edit`]s with undo. An
//! untouched document writes back the bytes it read, and so does every
//! curve nobody changed.
//!
//! Nothing here reads a file, a clock or the game: the owner hands in tags
//! and takes tags back, so the crate builds for the browser.

mod clip;
mod curve;
mod drive;
mod edit;
mod fields;
mod place;
mod tag;
mod templates;
mod view;

pub use clip::Clip;
pub use curve::{
    Carries, Line, Shape, WAVES, Wave, Written, line as sample, read as keys, write as fit,
};
pub use drive::{Combine, CurveId, CurveName, Drive, INPUTS, Modifier};
pub use edit::Edit;
pub use fields::{Field, Plain};
pub use key_curves;
pub use place::Place;
pub use tag::{EFFE, EffectTag};
pub use templates::Template;
pub use view::{
    CurveView, EmitterView, EventView, Item, ItemId, Kind, List, Note, Reference, Timeline,
};

/// One game tick, the shortest an event lasts and the usual length of one.
pub const TICK: f64 = 1.0 / 30.0;

/// Why a document refused, in a sentence for the person who asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

/// A result whose error is a sentence.
pub type Result<T> = std::result::Result<T, Refused>;

pub(crate) fn refuse<T>(why: impl Into<String>) -> Result<T> {
    Err(Refused(why.into()))
}
