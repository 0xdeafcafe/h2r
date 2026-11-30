//! The projectile's kernels under the kinds' namespace
//! (docs/rewrites/sim-world/sim-world-design.md, "Stores"): the typed part of the body,
//! the step and the update's view. The modules stay where they are; this is
//! the name the `World` rows use.

pub use crate::projectile_part::ProjectilePart;
pub use crate::{projectile, projectile_step};
