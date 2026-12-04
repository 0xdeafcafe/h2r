//! The Forge's side of our additions to the game: the monitor's controls, glue, HUD and
//! readout, the Forge map and its screens, and the monitor's model. It sits above
//! `game-core` and `game-rules` and below `game`, which re-exports it, and below
//! `game-theater`.
//!
//! The core's and the rules crate's modules answer to `crate::x` here through private
//! globs, so a Forge module names them as it did inside `game`.
#![recursion_limit = "256"]

use game_core::*;
use game_rules::*;

pub mod forge_controls;
pub mod forge_glue;
pub mod forge_hud;
pub mod forge_readout;
pub mod forge_screens;
pub mod forge_place_at_start;
pub mod forge_record;
pub mod forge_spare_clips;
pub mod forge_spawn_weight;
mod forge_map;
pub mod monitor_model;
