//! The vehicle physics types the jump table at `f069c` dispatches
//! (docs/engine/object-update-bodies-units.md, "Vehicle physics types"), as
//! typed kernels over guest memory, one module per retail function. Each
//! stays a [`crate::callout::Callout`] kernel: the contact buffer `205be0`
//! fills is guest memory and the solver they end in takes pointers into
//! their frames.

pub mod f2360;
