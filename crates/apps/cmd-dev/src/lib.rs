//! H2's developer commands: the agent client, emit, films, lockstep, memory, movies, parity and the store. A library of the `h2` bin (`crates/apps/cli`),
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
#[allow(unused_imports)]
use cmd_live::*;
#[allow(unused_imports)]
use cmd_drive::*;

pub mod agent_cmd;
pub mod agent_flight;
pub mod agent_hot_cmd;
pub mod agent_maps;
#[cfg(feature = "desktop")]
pub mod agent_picture;
pub mod agent_raw;
pub mod agent_run;
pub mod agent_sim;
pub mod agent_ui_crawl;
#[cfg(feature = "desktop")]
pub mod emit_cache;
#[cfg(feature = "desktop")]
pub mod emit_output;
pub mod film_cmd;
#[cfg(feature = "desktop")]
pub mod lockstep_cmd;
pub mod mem_cmd;
#[cfg(feature = "desktop")]
pub mod movies_cmd;
#[cfg(feature = "desktop")]
pub mod parity;
pub mod sim_store_cmd;
#[cfg(feature = "desktop")]
pub mod store_prepare;
