//! H2's driven-game commands: the bots and co-op tests, their drives and verdicts, follow and watch. A library of the `h2` bin (`crates/apps/cli`),
//! which names each module with a `use` in `main.rs`; it does not depend on `boot` or `game`.
//!
//! The shared helpers (`cli-common`) and the lower command crates answer to `crate::x` here
//! through private globs, so a module names them as it did inside the bin.

#[allow(unused_imports)]
#[cfg(feature = "desktop")]
use cli_common::*;
#[allow(unused_imports)]
use cmd::*;
#[allow(unused_imports)]
use cmd_h1::*;
#[allow(unused_imports)]
use cmd_live::*;

#[cfg(feature = "desktop")]
pub mod bots_drive;
#[cfg(feature = "desktop")]
pub mod bots_nav;
#[cfg(feature = "desktop")]
pub mod bots_progress;
#[cfg(feature = "desktop")]
pub mod bots_test_cmd;
#[cfg(feature = "desktop")]
pub mod bots_verdict;
#[cfg(feature = "desktop")]
pub mod coop_drive;
#[cfg(feature = "desktop")]
pub mod coop_level;
#[cfg(feature = "desktop")]
pub mod coop_probe_cmd;
#[cfg(feature = "desktop")]
pub mod coop_test_cmd;
#[cfg(feature = "desktop")]
pub mod coop_verdict;
#[cfg(all(unix, feature = "desktop"))]
pub mod follow;
#[cfg(all(unix, feature = "desktop"))]
pub mod watch;
