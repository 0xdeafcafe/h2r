//! Halo 3 biped movement, shields and damage as a native sim system
//! (docs/rewrites/h3-bipeds.md).
//!
//! | Module | Holds |
//! |---|---|
//! | [`seam`] | [`register`]: the `MovementStep` this crate gives `sim-objects` |
//! | [`lookup`] | the marker lookup at object creation: a definition in Halo 3's format has Halo 3's data |
//! | [`state`] | the per-biped state and its saved layout |
//! | [`store`] | [`H3Store`], the world's `H3` section |
//! | [`biped`] | the step the biped update branches to (empty: slices 6 to 10 fill it) |
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`.
#![deny(clippy::disallowed_methods)]

pub mod biped;
pub mod lookup;
pub mod seam;
pub mod state;
pub mod store;

#[cfg(test)]
mod tests;

pub use seam::register;
pub use sim_objects::steps::Step;
pub use store::H3Store;
