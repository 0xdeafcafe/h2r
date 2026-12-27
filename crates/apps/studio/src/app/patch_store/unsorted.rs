//! The package a save with none chosen goes to, and what pages call it.

/// The package edits go to when none is chosen.
pub const SCRATCH: &str = "scratch";

/// What a page calls [`SCRATCH`]: **Unsorted**, the package a save joins
/// when no package is chosen. What is in it is saved and applied to builds;
/// it cannot be released or exported until its changes are moved into a
/// package (docs/apps/studio/frame.md, "Saves to").
pub const SCRATCH_LABEL: &str = "Unsorted";

/// Why Unsorted cannot be exported or released.
pub const UNSORTED_OFF: &str = "Move these into a package first: Unsorted cannot be released";

/// What a page calls package `id`: [`SCRATCH_LABEL`] for scratch, else
/// the id.
pub fn package_label(id: &str) -> &str {
    if id == SCRATCH { SCRATCH_LABEL } else { id }
}
