//! The Halo 1 import into the tag store, shared by the `h2` CLI and the
//! browser (docs/games/h1/asset-store.md, "Import CLI";
//! docs/apps/web-runtime/web-content.md, "Halo 1").
//!
//! - [`import`]: the import itself.
//! - [`console`]: its console lines and full log.
//! - [`disc`]: a disc by path or by a reader the host gives.
//! - [`workers`]: the bounded fan-out its readers use.
//!
//! A change here or in a converter it uses runs `cargo xtask import-check
//! --game halo1` before any ick build
//! (docs/tools/import-check/import-check.md).

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod console;
pub mod disc;
pub mod import;
pub mod workers;
