//! The vehicle physics types the jump table at `f069c` dispatches
//! (docs/engine/sim-objects/object-update-bodies-units.md,
//! "Slice 10 body"), as typed kernels over guest memory, one module per
//! vehicle type, the contact solver `2056e0` they end in ([`solve`]) and its
//! contact forces `206090` ([`forces`]). Each stays a
//! [`crate::callout::Callout`] kernel: the contact buffer `205be0` fills is
//! guest memory and the solver and the forces take pointers into their
//! frames. Each type calls the solver kernel directly, and the solver the
//! forces kernel, at the `ESP` retail's call would give it.
//!
//! | Type | Vehicle | Retail | Module |
//! |---|---|---|---|
//! | 0 | human tank (treads) | `f1cd0` | [`human_tank`] |
//! | 1 | human jeep (wheels) | `f1f80` | [`human_jeep`] |
//! | 3 | human plane | `f2360` | [`human_plane`] |
//! | 4 | alien scout (Ghost, Wraith) | `f3010` | [`alien_scout`] |
//! | 5 | alien fighter (Banshee) | `f4800` | [`alien_fighter`] |
//! | 6 | turret: the solver alone | `2056e0` | [`solve`] |

pub mod alien_fighter;
pub mod alien_scout;
pub mod forces;
pub mod human_jeep;
pub mod human_plane;
pub mod human_tank;
pub mod leaves;
pub mod solve;
