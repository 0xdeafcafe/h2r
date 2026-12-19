//! The live Incursion Director (docs/apps/studio/incursion-neural.md):
//! one watching Director per Incursion run, over a [`director::obs::GameLink`].
//!
//! * [`director::live`] runs the Director: its [`director::live::Handle`],
//!   its [`director::live::Config`] and the seam a session brain plugs into
//!   ([`director::live::BrainFactory`]). Neural and scripted runs need no
//!   brain from outside.
//! * [`director::obs`] reaches the game: [`director::obs::ClientLink`] over
//!   a socket or an in-process transport ([`director::obs::Game`]).
//! * [`director::expedition`] is the game-side driver and region upload
//!   the Director and Studio's expedition share.
//! * [`companion`] is the direct-play entry: wait for the private
//!   Incursion host, then run one neural Director until the game returns.
//!
//! The game process runs it in-process (`boot::incursion_director`);
//! Studio runs it for editor-hosted runs with its own Rush brain.

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod companion;
pub mod director;
