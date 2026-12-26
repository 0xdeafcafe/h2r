//! The shader documents of `h2studio`, UI-free
//! (docs/tools/shader-edit/shader-documents.md):
//!
//! - [`instance`]: a retail shader tag (`shad`) as a person reads it. Its
//!   pictures, colours, numbers and curves are named slots, wired to the
//!   passes its template (`stem`) draws. An untouched document writes back
//!   the bytes it read.
//! - [`graph`]: a shader of our own, as nodes and wires, compiled to WGSL
//!   for our renderer.
//! - [`canvas`]: where the nodes and wires of both lie, for whoever draws
//!   them.
//!
//! Nothing here reads a file, a clock or the game: the owner hands in tags
//! and takes tags and text back, so the crate builds for the browser.

pub mod canvas;
pub mod graph;
pub mod instance;

/// Why a document refused, in a sentence for the person who asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

/// A result whose error is a sentence.
pub type Result<T> = std::result::Result<T, Refused>;

pub(crate) fn refuse<T>(why: impl Into<String>) -> Result<T> {
    Err(Refused(why.into()))
}
