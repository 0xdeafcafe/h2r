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

pub mod card;
pub mod check;
pub mod index;
pub mod join;

pub use card::{Card, Receipt, Row};
pub use check::{Context, Problem, Report, Resolver};
pub use index::{Index, Loaded};

#[cfg(test)]
mod tests;
