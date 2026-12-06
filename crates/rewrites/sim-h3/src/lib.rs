//! Halo 3 biped movement, shields and damage as a native sim system
//! (docs/rewrites/h3-bipeds.md).
//!
//! | Module | Holds |
//! |---|---|
//! | [`lookup`] | the marker lookup at object creation: a definition in Halo 3's format has Halo 3's data |
//! | [`state`] | the per-biped state and its saved layout |
//! | [`store`] | [`H3Store`], the world's `H3` section |
//! | [`biped`] | the step the biped update branches to (empty: slices 6 to 10 fill it) |
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`.
#![deny(clippy::disallowed_methods)]

pub mod biped;
pub mod lookup;
pub mod state;
pub mod store;

#[cfg(test)]
mod tests;

pub use store::H3Store;

/// What a step did this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The Halo 3 step moved the object: Halo 2's update does not run.
    Ran,
    /// The step is not ported: a named gap the caller logs before Halo 2's
    /// update runs. Each step's slice deletes this answer.
    Unported(&'static str),
}
