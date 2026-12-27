//! What cuts a level's structures and buildings off a disc, for whoever
//! builds the level from its list alone (docs/apps/studio/shared-recipes.md,
//! "Building it"). `level_read::cutter` is the one that reads a disc.

use std::path::Path;

use crate::pack::Packed;
use crate::placed::Building;
use crate::recipe::Recipe;

/// Cuts what a [`crate::Placements`] names.
pub trait Cutter {
    /// The levels of the disc that a building with the file `form` is made of.
    fn levels(&self, form: &str) -> Result<Vec<String>, String>;

    /// Cuts `recipes` into the pack of the data directory `data`.
    fn structures(&self, data: &Path, recipes: &[Recipe]) -> Result<(), String>;

    /// Makes `building` again from its file `form`, with its pictures under
    /// `dir`. One that is not of the key it has is refused.
    fn building(&self, dir: &Path, building: &Building, form: &str) -> Result<Packed, String>;
}
