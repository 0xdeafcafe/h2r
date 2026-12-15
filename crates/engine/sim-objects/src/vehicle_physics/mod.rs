//! The vehicle physics types the jump table at `f069c` dispatches
//! (docs/engine/sim-objects/object-update-bodies-units.md,
//! "Slice 10 body"), as typed kernels over guest memory, one module per retail
//! function, and the contact solver `2056e0` they end in ([`solve`]). Each
//! stays a [`crate::callout::Callout`] kernel: the contact buffer `205be0`
//! fills is guest memory and the solver takes pointers into their frames.
//! Each type calls the solver kernel directly, at the `ESP` retail's call
//! would give it.

pub mod f1cd0;
pub mod f1f80;
pub mod f2360;
pub mod f3010;
pub mod f4800;
pub mod leaves;
pub mod solve;
