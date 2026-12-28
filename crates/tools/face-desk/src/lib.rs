//! What the My face page decides (docs/apps/studio/face-page.md): what a take
//! of a face says once it is read ([`Heard`]), where it was guessed
//! ([`guesses`]), what a person chose of it ([`Settings`]) and the
//! performance that makes ([`made`]), and when somebody stopped talking
//! ([`Hush`]). Nothing here opens a camera, a microphone or a window.
//!
//! Ticks are the game's, 30 a second.

pub mod made_up;
mod made;
mod sight;
mod take;
mod timing;

pub use made::{Settings, made, sources, stretch_at};
pub use sight::{Guess, blinks, Light, Part, Seen, Why, guesses, light, next_guess, sight, take_words};
pub use take::{Heard, Hush, loud, sound_tracks, word_tracks};
pub use timing::{fit_to, timed};

/// Ticks a second.
pub const HZ: f64 = mocap::FPS as f64;
