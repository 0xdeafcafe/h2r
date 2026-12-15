//! Object function values over the Rust evaluator
//! (`sim_objects::functions`; docs/engine/sim-objects/object-update.md).
//!
//! - [`parity`]: the tag-function curve evaluator `13b390`, answered at
//!   every call (`sim_bridge::sim_objects` installs it).
//! - [`library`]: the map's object-function library, the native exports'
//!   evaluation and the native render's function reads.
//!
//! `bab40` itself and the ancestry levels' import handlers are typed
//! entries over the `sim_objects` kernels (`sim_bridge::sim_function_values`).

/// The curve evaluator's capture arm, reached by `sim_bridge`.
pub mod parity;
/// The map's object-function library over the Rust evaluator
/// (`sim_objects::functions::evaluator`), reached by `sim_bridge` and the
/// render bridge.
pub mod library;
#[cfg(test)]
mod curve_tests;
