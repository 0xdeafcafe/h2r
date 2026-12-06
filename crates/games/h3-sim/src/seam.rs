//! The movement seam (docs/dev/multi-game.md, "Seams"): the step
//! `sim-objects` dispatches to under the `halo3` movement key, claimed by
//! the definition's format ([`crate::lookup`]). The composition root calls
//! [`register`] once at startup.

use std::sync::Arc;

use sim_objects::movement::{Kind, MovementModel};
use sim_objects::steps::{self, MovementStep, MovementSteps, Step};
use sim_tags::formats::TagFormat;

/// Halo 3's movement: bipeds only; Halo 3's vehicles run Halo 2's update
/// (docs/tools/h3/vehicles.md).
pub struct Halo3Movement;

impl MovementStep for Halo3Movement {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn serves(&self, kind: Kind) -> bool {
        kind == Kind::Biped
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn step(&self, _: Kind, _: u32) -> Step {
        // The per-biped state is the world's `H3` section, which this
        // handle-only seam does not reach yet: slice 6 widens it with the
        // first ported mode (docs/rewrites/h3-bipeds.md).
        Step::Unported(crate::biped::UNPORTED)
    }
}

/// Registers Halo 3's movement in the process's registry
/// ([`sim_objects::steps::register`]).
pub fn register() {
    steps::register(Arc::new(Halo3Movement));
}

/// Registers Halo 3's movement in a registry the host holds.
pub fn register_in(steps: &mut MovementSteps) {
    steps.register(Arc::new(Halo3Movement));
}
