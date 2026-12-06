//! Halo 1 vehicle and biped physics as a native sim system
//! (docs/rewrites/h1-physics.md).
//!
//! | Module | Holds |
//! |---|---|
//! | [`lookup`] | the `h1mv` lookup a definition's mark leads to |
//! | [`state`] | the per-object state and its saved layout |
//! | [`store`] | [`H1Store`], the world's `H1` section |
//! | [`world`] | [`world::World`], the structure queries the step asks, and an analytic world |
//! | [`features`], [`structure`] | Halo 1's collision features and their tests, and the game's `World` over `sim-collision` |
//! | [`physics`] | the staged physics path of `0x84d40`: frame, mass point forces, ground probe |
//! | [`vehicle`], [`biped`] | the two steps (empty: the port's slices fill them) |
//!
//! The oracle rig (`tests/oracle`, ignored, disc-only) produces reference
//! trajectories from Halo 1's own routines for the port to match.
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`.
#![deny(clippy::disallowed_methods)]

pub mod biped;
pub mod features;
pub mod lookup;
pub mod physics;
pub mod state;
pub mod store;
pub mod structure;
pub mod vehicle;
pub mod world;

#[cfg(test)]
mod tests;

pub use store::H1Store;

/// What a step did this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The Halo 1 step moved the object: Halo 2's update does not run.
    Ran,
    /// The step is not ported: a named gap (`logging::gap!`), which the
    /// caller logs before Halo 2's update runs. Each step's slice deletes
    /// this answer for its object kind.
    Unported(&'static str),
}
