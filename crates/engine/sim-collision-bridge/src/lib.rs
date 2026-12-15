//! Guest collision entries installed by `sim-bridge`.
//!
//! The adapters read the checked guest bus, run [`sim_collision`] queries
//! and commit the register and memory changes of an admitted call.
//! `engine` and read-only callers also use these adapters without installing
//! hooks. See docs/engine/sim-collision/collision-queries.md.
#![deny(clippy::disallowed_methods)]

pub mod bsp;
pub mod clusters;
pub mod glass;
pub mod glue;
pub mod mopp;
pub mod preflight;
pub mod queries;
pub mod replay;
pub mod source_audit;
pub mod sources;
pub mod wide_install;
pub mod wide_twin;
