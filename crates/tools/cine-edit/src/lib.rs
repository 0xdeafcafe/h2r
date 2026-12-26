//! The cinematic document and its timeline
//! (docs/apps/studio/cinematics.md, "The cinematic timeline").
//!
//! | Module | Has |
//! |---|---|
//! | [`doc`] | the `.cine.yaml` document, and what its shots compile to |
//! | [`timeline`] | tracks, clips and what they hold |
//! | [`play`] | the picture at any time |
//!
//! A picture depends on the document and the time alone, so playing,
//! scrubbing back and exporting agree. No files, devices, clocks or
//! threads: the caller reads and writes the text.

mod check;
pub mod doc;
pub mod play;
mod shake;
pub mod timeline;
mod upgrade;

#[cfg(test)]
mod doc_tests;
#[cfg(test)]
mod play_tests;
#[cfg(test)]
mod timeline_tests;

pub use doc::Cinematic;
pub use play::{Frame, Player};
pub use timeline::{Clip, Kind, MAIN, RATE, Sequence, Timeline, Track, What};
