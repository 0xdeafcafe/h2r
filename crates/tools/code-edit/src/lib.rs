//! Text editing and language services shared by Studio's code editors.

mod buffer;
mod language;
mod search;

pub use buffer::{Buffer, Motion, Selection};
pub use language::{Completion, Language, Token, TokenKind};
pub use search::FindOptions;

#[cfg(test)]
mod tests;
