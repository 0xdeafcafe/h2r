//! Typed decoding of Campaign Evolved tag bulk payloads.
//!
//! The on-disk layout determines record widths and child chunk order. A
//! caller-supplied definition supplies the class and field vocabulary.
#![forbid(unsafe_code)]

pub mod decode;
pub mod defs;
mod layout;
pub mod tree;

pub use decode::{decode, read_tag};
pub use defs::{Definition, Definitions, FieldDef, StructDef};
pub use tree::{Field, Struct, Tag, TagRef, Value};

/// A malformed tag, mismatched definition or unreadable file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The tag or definition is invalid.
    #[error("{0}")]
    Invalid(String),
    /// The container could not read the asset.
    #[error(transparent)]
    Container(#[from] campaign_evolved_map::Error),
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}
