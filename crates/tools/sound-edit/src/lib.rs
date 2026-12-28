//! The sound editor, UI-free: waveform edits as a list over a source WAV
//! that is never rewritten (docs/apps/studio/studio-redesign.md, "The sound
//! editor"), and a many-track document of clips over such sources
//! (docs/tools/sound-edit/sound-editor.md). See the README.
mod doc;
mod edit;
pub mod envelope;
mod fft;
pub mod flac;
pub mod fx;
pub mod generate;
pub mod lag;
pub mod lipsync;
pub mod loops;
pub mod mix;
pub mod mixdown;
pub mod mouth;
pub mod mouths;
pub mod overview;
pub mod pool;
pub mod project;
pub mod spectrogram;
pub mod take;
pub mod target;
pub mod tempo;
mod wave;
pub mod words;

#[cfg(test)]
mod tests;

pub use doc::{Mouth, Permutation, PermutationPatch, SoundDoc};
pub use edit::{
    DEFAULT_CEILING_DBFS, Edit, MAX_GAIN_DB, RenderError, apply, insert, remove, render, reorder, undo,
};
pub use mix::{Behind, Mixer};
pub use mouths::Mouths;
pub use pool::{Audio, Loading, Pool};
pub use project::{History, Project};
pub use target::{GameFormat, Looping, SoundKind, Target, When};
pub use wave::Wave;
