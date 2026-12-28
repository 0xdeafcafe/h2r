//! The cinematic document and its timeline
//! (docs/tools/cine-edit/cinematic-timeline.md).
//!
//! | Module | Has |
//! |---|---|
//! | [`doc`] | the `.cine.yaml` document, and what its shots compile to |
//! | [`differs`] | what a document has that its saved copy has not, and one part put back |
//! | [`timeline`] | tracks, clips and what they hold |
//! | [`play`] | the picture at any time |
//! | [`compile`] | the timeline as a script, and what the game can't play of it |
//! | [`walk`] | an actor on a path, as an animation |
//!
//! [`History`] holds a document with its undo steps, [`Timeline::edit`]
//! opens a sequence for edits, [`Change`] is an edit as plain data, [`Snap`] says where a drag lands, and
//! [`File`] keeps the text of a document nobody changed.
//!
//! A picture depends on the document and the time alone, so playing,
//! scrubbing back and exporting agree. No files, devices, clocks or
//! threads: the caller reads and writes the text.

mod change;
mod check;
pub mod compile;
pub mod differs;
pub mod doc;
mod edit;
mod ending;
mod file;
mod history;
pub mod lamp;
pub mod play;
mod shake;
mod snap;
pub mod timeline;
mod upgrade;
pub mod walk;

#[cfg(test)]
mod change_tests;
#[cfg(test)]
mod compile_tests;
#[cfg(test)]
mod differs_tests;
#[cfg(test)]
mod doc_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod play_tests;
#[cfg(test)]
mod timeline_tests;
#[cfg(test)]
mod walk_tests;

pub use change::Change;
pub use compile::{LIMITS, Limit};
pub use doc::Cinematic;
pub use edit::{Clipboard, Edge, Edit, Ripple, Selection};
pub use file::File;
pub use history::History;
/// The keys a timeline's values have.
pub use key_curves::{self, Ease, Keyed};
pub use play::{Frame, Player};
pub use snap::Snap;
pub use timeline::{Clip, Kind, MAIN, RATE, Sequence, Timeline, Track, What};
