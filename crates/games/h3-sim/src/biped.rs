//! The Halo 3 biped step (docs/rewrites/h3-bipeds.md, "How it works").
//!
//! Empty: ground mode is slice 6, airborne and jump slice 7, collision
//! slice 8.

use crate::Step;
use crate::state::H3Object;

/// What the step does not do yet, for the caller's gap.
pub const UNPORTED: &str = "the Halo 3 biped step is not ported (docs/rewrites/h3-bipeds.md, slices 6 to 10)";

/// One tick of `object`.
pub fn step(object: &mut H3Object) -> Step {
    let _ = object;
    Step::Unported(UNPORTED)
}
