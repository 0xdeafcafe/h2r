//! H2's Halo 1 commands: h1 and the Halo 1 import and its package. A library of the `h2` bin (`crates/apps/cli`),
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

#[cfg(feature = "desktop")]
pub mod h1_cards;
#[cfg(feature = "desktop")]
pub mod h1_cmd;
#[cfg(feature = "desktop")]
pub mod h1_import;
#[cfg(feature = "desktop")]
pub use ::h1_import::console as h1_store_console;
#[cfg(feature = "desktop")]
pub mod h1_store_import;
#[cfg(feature = "desktop")]
pub mod h3_store_console;
#[cfg(feature = "desktop")]
pub mod h3_store_glyphs;
#[cfg(feature = "desktop")]
pub mod h3_store_hud;
#[cfg(feature = "desktop")]
pub mod h3_store_import;
#[cfg(feature = "desktop")]
pub mod h3_store_info;
#[cfg(feature = "desktop")]
pub mod h3_store_level;
#[cfg(feature = "desktop")]
pub mod h3_store_losses;
#[cfg(feature = "desktop")]
pub(crate) use ::h1_import::workers as import_workers;
