//! Halo 1 vehicle and biped physics as a native sim system
//! (docs/games/h1/physics.md).
//!
//! | Module | Holds |
//! |---|---|
//! | [`seam`] | the `MovementStep` this crate gives `sim-objects`, and the `H1` store it registers |
//! | [`drive_facets`] | the level build's `vehicle.drive` for Halo 1: a converted vehicle's own drive read from its `h1mv` entry, and an `h1mv` entry made for a Halo 2-form vehicle, on `tags::facets`' registry |
//! | [`reconcile`] | the hand-off between the Halo 1 pose and the host's rigid body |
//! | [`gravity`] | Halo 1's gravity for the objects Halo 2's update moves, on `sim-objects`' gravity seam |
//! | [`contact_filter`] | Halo 1 vehicles against the structure: the Havok contacts the step owns, rejected on `sim-havok`'s contact filter seam |
//! | [`functions`] | Halo 1's object functions the converter carries, evaluated with Halo 1's formulas through `sim-objects`' native function seam |
//! | [`floats`] | the water values of a Halo 1 `phys`, for the engine's buoyancy step on a level's waves |
//! | [`lookup`] | the `h1mv` lookup a definition's mark leads to |
//! | [`outputs`] | what the vehicle step leaves for the function and animation readers: the function inputs, suspension bytes, travel and blur |
//! | [`state`] | the per-object state and its saved layout |
//! | [`store`] | [`H1Store`], the world's `H1` section |
//! | [`world`] | [`world::World`], the structure queries the step asks, and an analytic world |
//! | [`features`], [`structure`] | Halo 1's collision features and their tests, and the game's `World` over `sim-collision` |
//! | [`physics`] | the staged physics path of `0x84d40`: frame, mass point forces, ground probe |
//! | [`vehicle`] | the vehicle step `0x39450`: its head, common tail and end, the type controls (the boat, plane and flying controls named gaps), the thrusters and the function export |
//! | [`biped`] | the biped step: orientation, facing and jump (`0x478d0`, `0x48090`, `0x4b170`), the move block and target (`0x4b9d0`, `0x49600`'s head); the move's collide part, ground fit and seat branch are named gaps (slices 14, 15) |
//! | [`host`] | the biped step on a live host: the frame from the host's motion and back |
//! | [`grenade`] | the grenade release `0x40320`: the launch step this crate gives `sim-objects`' grenade seam |
//!
//! The oracle rig (`tests/oracle`, ignored, disc-only) produces reference
//! trajectories from Halo 1's own routines for the port to match.
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`.
#![deny(clippy::disallowed_methods)]

pub mod biped;
pub mod contact_filter;
pub mod drive_facets;
pub mod features;
mod instances;
pub mod floats;
pub mod functions;
pub mod gravity;
pub mod grenade;
pub mod host;
pub mod lookup;
pub mod outputs;
pub mod physics;
pub mod reconcile;
pub mod seam;
pub mod state;
pub mod store;
pub mod structure;
pub mod vehicle;
pub mod world;

#[cfg(test)]
mod tests;

/// Registers Halo 1's movement step, its `H1` store and its grenade release
/// ([`seam::register`]), its `vehicle.drive` reader and maker for the level
/// build ([`drive_facets::register`]), its object functions ([`functions::register`]) and
/// its gravity ([`gravity::register`]) and its vehicles' contact filter
/// ([`contact_filter::register`]) in the process's registries: the
/// composition root, once at startup.
pub fn register() {
    seam::register();
    drive_facets::register();
    functions::register();
    gravity::register();
    contact_filter::register();
}

pub use store::H1Store;

/// What a step did this tick: `Ran` moved the object (Halo 2's update does
/// not run); `Unported` is a named gap the caller logs before Halo 2's
/// update runs. Each step's slice deletes the answer for its object kind.
pub use sim_objects::steps::Step;
