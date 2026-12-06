//! The vehicle physics types the jump table at `f069c` dispatches
//! (docs/rewrites/sim-objects/object-update-bodies-units.md, "Slice 10 body"), as
//! typed kernels over guest memory, one module per retail function. Each
//! stays a [`crate::callout::Callout`] kernel: the contact buffer `205be0`
//! fills is guest memory and the solver they end in takes pointers into
//! their frames. [`h3_extension`] adds the `vehi` engine extension's
//! Halo 3 behaviours on top of a type, for a definition that carries it.

pub mod f2360;
pub mod f3010;
pub mod f4800;
pub mod h3_extension;
pub mod leaves;
