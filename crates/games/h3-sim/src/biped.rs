//! The Halo 3 biped step (docs/rewrites/h3-bipeds.md, "How it works").
//!
//! The ground mode is ported ([`crate::ground`]); airborne, jump, landing
//! and dead are slice 7, collision slice 8, so a biped in any other mode,
//! or on the ground with no contact from the move yet, is unported.

use sim_objects::steps::Motion;
use sim_tags::generated::Bipd;

use crate::Step;
use crate::ground::{self, Numbers};
use crate::state::{H3Object, Mode};

/// What the step does not do yet, for the caller's gap.
pub const UNPORTED: &str = "the Halo 3 biped step is not ported (docs/rewrites/h3-bipeds.md, slices 6 to 10)";
/// The host has no motion record or `bipd` for the object.
pub const NO_MOTION: &str = "the host gives the Halo 3 step no motion record or bipd (docs/rewrites/h3-bipeds.md, slice 6)";
/// The mode is not the ground's.
pub const NOT_GROUND: &str = "the Halo 3 airborne and dead modes are not ported (docs/rewrites/h3-bipeds.md, slice 7)";
/// The move reported no ground under a ground biped.
pub const NO_CONTACT: &str = "the Halo 3 ground step has no ground contact from the move (docs/rewrites/h3-bipeds.md, slice 8)";
/// The bipd sets a field the ground step does not port.
pub const CLIMB_INFLECTION: &str = "climb_inflection_angle is set and the Halo 3 ground step does not bend the direction by it";

/// One tick of `object` with its motion and `bipd`.
pub fn step_with(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd) -> Step {
    if object.mode != Mode::Ground {
        return Step::Unported(NOT_GROUND);
    }
    let n = Numbers::of(bipd);
    if n.climb_inflection_angle != 0.0 {
        return Step::Unported(CLIMB_INFLECTION);
    }
    let Some(normal) = motion.ground_normal else {
        return Step::Unported(NO_CONTACT);
    };
    ground::tick(&n, motion, normal);
    object.grounded = true;
    object.crouching = motion.crouch_held;
    Step::Ran
}

/// One tick of `object` when the host gave no motion: unported.
pub fn step(object: &mut H3Object) -> Step {
    let _ = object;
    Step::Unported(UNPORTED)
}
