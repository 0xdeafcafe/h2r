//! Structured logging (docs/runtime/logging/logging.md): `tracing` events with a
//! level and a subsystem target, one filter (`H2_LOG`), a bounded ring the
//! agent API reads (`log.read`), and an optional JSON lines file
//! (`H2_LOG_JSON`).
//!
//! Call sites use the macros re-exported here, with the subsystem as the
//! target in snake case: `logging::info!(target: "native_lights", "...")`.
//! A message that should show once a run uses [`warn_once!`].

pub mod gap;
mod init;
pub mod once;
pub mod ring;

pub use init::{ENV_FILTER, ENV_JSON, init, init_with, ring};
pub use tracing::{Level, debug, enabled, error, info, trace, warn};
