//! The visual bible's reference cards (docs/apps/studio/visual-bible.md):
//! plain data and the checks over it, with no disc and no GPU.
//!
//! - [`card`]: the card file and the rows beside it (`measures.json`,
//!   `receipt.json`).
//! - [`check`]: the eight checks of `reference.check`, each a function of
//!   a card, the rows on this machine and a [`check::Resolver`].
//! - [`index`]: the committed cards read in path order, and the index over
//!   them with its revision.
//! - [`join`]: a card's values and rules with this machine's measures put
//!   in.
//! - [`sample`]: colour shares of a picture (`reference.sample`).
//! - [`survey`]: each material's surface area (`geometry.survey`).
//! - [`measure`]: the one door into `measures.json` (`reference.measure`).
//! - [`brief`]: a brief cut from the cards (`reference.brief`).
//! - [`sources`]: the citation catalogue, `content/reference/sources.md`.
//! - [`encyclopedia`]: the articles of `content/reference/encyclopedia/`:
//!   parse, index, resolve `[[links]]`, backlinks and their check.

pub mod card;
pub mod check;
pub mod encyclopedia;
pub mod index;
pub mod join;
pub mod measure;
pub mod sample;
pub mod sources;
pub mod survey;
pub mod brief;

pub use card::{Card, Receipt, Row};
pub use check::{Context, Problem, Report, Resolver};
pub use index::{Index, Loaded};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod measure_tests;
