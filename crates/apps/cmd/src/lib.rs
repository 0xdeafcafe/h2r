//! The shared h2 command modules: bitmap export, play sessions, the tunnel, the web build and the Live account store. A library of the `h2` bin (`crates/apps/cli`),
//! which names each module with a `use` in `main.rs`; it does not depend on `boot` or `game`.
//!
//! The shared helpers (`cli-common`) and the lower command crates answer to `crate::x` here
//! through private globs, so a module names them as it did inside the bin.

#[allow(unused_imports)]
#[cfg(feature = "desktop")]
use cli_common::*;

#[cfg(feature = "desktop")]
pub mod bitmap;
#[cfg(feature = "desktop")]
pub mod play_session;
#[cfg(feature = "desktop")]
pub mod tunnel;
#[cfg(feature = "desktop")]
pub mod web_build;
pub mod live_accounts;
