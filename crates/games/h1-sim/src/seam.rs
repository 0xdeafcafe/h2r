//! The movement seam (docs/dev/multi-game.md, "Seams"): the step
//! `sim-objects` dispatches to under the `halo1` movement key, claimed by
//! the definition's format (a converted Halo 1 tag, `TagFormat::Halo1`).
//! The composition root calls [`register`] once at startup.
//!
//! The step serves both kinds. It reaches the world's `H1` store through
//! the host ([`StepHost::store`]); no host holds that store yet (the
//! store is not registered with `sim_objects::steps::register_store`, so a
//! world saves no `H1` section), so the step answers the named gap
//! [`NO_STORE`] and Halo 2's update carries the object, as before.

use std::sync::Arc;

use sim_objects::movement::{Kind, MovementModel};
use sim_objects::steps::{self, MovementStep, MovementSteps, Step, StepHost};
use sim_tags::formats::TagFormat;

/// A host's answer while no `H1` store is attached to it.
pub const NO_STORE: &str = "the host holds no H1 store (docs/games/h1/physics.md, slice 8 attaches it)";

/// Halo 1's movement: the vehicle step (`0x39450`) and the biped step
/// (`0x4c980`) of a definition that names an `h1mv` entry.
pub struct Halo1Movement;

impl MovementStep for Halo1Movement {
    fn model(&self) -> MovementModel {
        MovementModel::Halo1
    }

    fn serves(&self, _: Kind) -> bool {
        true
    }

    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo1
    }

    fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
        // The step needs the world's `H1` store and the structure's `World`
        // through the host; no host offers them until slice 8, so every
        // object is a named gap and Halo 2's update carries it.
        Step::Unported(NO_STORE)
    }
}

/// Registers Halo 1's movement in the process's registry
/// ([`sim_objects::steps::register`]).
pub fn register() {
    steps::register(Arc::new(Halo1Movement));
}

/// Registers Halo 1's movement in a registry the host holds.
pub fn register_in(steps: &mut MovementSteps) {
    steps.register(Arc::new(Halo1Movement));
}
