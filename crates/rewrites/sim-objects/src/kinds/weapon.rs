//! The weapon's kernels under the kinds' namespace
//! (docs/rewrites/sim-world/sim-world-design.md, "Stores"): the update `fdfb0` and its
//! three groups, the leaf queries, the barrel and magazine writers, and the
//! typed part of the body. The modules stay where they are; this is the
//! name the `World` rows use.

pub use crate::weapon::part::WeaponPart;
pub use crate::weapon::{WeaponHost, barrels, leaves, part, state, triggers, update, writers};
