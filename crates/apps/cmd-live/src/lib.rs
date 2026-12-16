//! H2's Live commands: accounts, admin, art, maps, mods and their captures, the Map Pack and lighting. A library of the `h2` bin (`crates/apps/cli`),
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
#[allow(unused_imports)]
use cmd_h1::*;

#[cfg(feature = "desktop")]
pub mod forge_looks;
#[cfg(feature = "desktop")]
pub mod lighting;
#[cfg(feature = "desktop")]
pub mod mappack_cmd;
#[cfg(feature = "desktop")]
pub mod live_admin;
#[cfg(feature = "desktop")]
pub mod live_art;
#[cfg(feature = "desktop")]
pub mod live_basemap;
#[cfg(feature = "desktop")]
pub mod live_catalog;
#[cfg(feature = "desktop")]
pub mod live_cmd;
#[cfg(feature = "desktop")]
pub mod live_features;
#[cfg(feature = "desktop")]
pub mod live_frames;
#[cfg(feature = "desktop")]
pub mod live_geometry;
#[cfg(feature = "desktop")]
pub mod live_halo1;
#[cfg(feature = "desktop")]
pub mod live_store_levels;
#[cfg(feature = "desktop")]
pub mod live_store_looks;
#[cfg(feature = "desktop")]
pub mod live_hosts;
#[cfg(feature = "desktop")]
pub mod live_layers;
#[cfg(feature = "desktop")]
pub mod live_looks;
#[cfg(feature = "desktop")]
pub mod live_mappack;
#[cfg(feature = "desktop")]
pub mod live_maps;
#[cfg(feature = "desktop")]
pub mod live_maps_details;
#[cfg(feature = "desktop")]
pub mod live_mod_capture;
#[cfg(feature = "desktop")]
pub mod live_mod_contents;
#[cfg(feature = "desktop")]
pub mod live_mod_features;
#[cfg(feature = "desktop")]
pub mod live_mod_import;
#[cfg(feature = "desktop")]
pub mod live_models;
#[cfg(feature = "desktop")]
pub mod live_mods;
#[cfg(feature = "desktop")]
pub mod live_pack_import;
#[cfg(feature = "desktop")]
pub mod live_plasma;
#[cfg(feature = "desktop")]
pub mod live_query;
#[cfg(feature = "desktop")]
pub mod live_recovery;
#[cfg(feature = "desktop")]
pub mod live_rules;
#[cfg(feature = "desktop")]
pub mod live_render;
#[cfg(feature = "desktop")]
pub mod live_scenario;
#[cfg(feature = "desktop")]
pub mod live_scripted;
#[cfg(feature = "desktop")]
pub mod live_sky;
#[cfg(feature = "desktop")]
pub mod live_weapons;
#[cfg(feature = "desktop")]
pub mod live_weather;
