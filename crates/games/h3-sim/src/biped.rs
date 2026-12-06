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
/// One tick of `object` with its motion and `bipd`.
pub fn step_with(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd) -> Step {
    if object.mode != Mode::Ground {
        return Step::Unported(NOT_GROUND);
    }
    let n = Numbers::of(bipd);
    let Some(normal) = motion.ground_normal else {
        return Step::Unported(NO_CONTACT);
    };
    let mut next = *motion;
    if let Err(why) = ground::tick(&n, &mut next, normal) {
        return Step::Unported(why);
    }
    *motion = next;
    object.grounded = true;
    object.crouching = motion.crouching;
    Step::Ran
}

/// One tick of `object` when the host gave no motion: unported.
pub fn step(object: &mut H3Object) -> Step {
    let _ = object;
    Step::Unported(UNPORTED)
}
