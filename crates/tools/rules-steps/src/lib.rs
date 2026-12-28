//! A handler or a function of a game type as a person reads it
//! (docs/tools/rules-steps/rules-steps.md): when it runs, what it asks, what
//! it goes over, what it sets and what it does.
//!
//! Everything reads the text as it is being typed and answers with byte
//! ranges and edits of that text. Nothing here is kept beside the text, so
//! the two views of a script cannot disagree.

mod says;
mod steps;
mod tokens;

pub use says::NewKind;
pub use steps::{Block, Edit, Head, Piece, Slot, SlotKind, Step, Verb, gaps, heads, put, read};
