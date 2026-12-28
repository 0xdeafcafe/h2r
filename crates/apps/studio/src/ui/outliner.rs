//! Shared placement search and selection for World, plus the reference
//! level's expansion state. Editable levels use the World Level pane.
mod rows;
pub(super) mod tree;
pub use rows::{Click, click, folds};
pub(crate) use rows::placement_matches;
pub(super) use rows::{instance_columns, matches};
