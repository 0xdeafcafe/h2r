//! H2's dedicated-host commands: the host supervisor and the server's map. A library of the `h2` bin (`crates/apps/cli`),
//! which names each module with a `use` in `main.rs`; it does not depend on `boot` or `game`.
//!
//! The shared helpers (`cli-common`) and the lower command crates answer to `crate::x` here
//! through private globs, so a module names them as it did inside the bin.

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

#[allow(unused_imports)]
#[cfg(feature = "desktop")]
use cli_common::*;
#[allow(unused_imports)]
use cmd::*;

pub mod host_cmd;
#[cfg(feature = "desktop")]
pub mod server_map;
