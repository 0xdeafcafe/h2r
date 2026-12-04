//! The rules half of our additions to the game: the rules script runtime, the Firefight host,
//! the actors' net replication and the objective HUD. It sits above `game-core` and below
//! `game`, which re-exports it behind its `rules` feature, and below `game-forge`.
//!
//! The core's modules answer to `crate::x` here through a private glob, so a rules module
//! names them as it did inside `game`.
#![recursion_limit = "256"]

use game_core::*;

pub mod actor_net;
pub mod firefight;
pub mod objective_hud;
// Rules scripts on the authoritative machine (docs/formats/rules/rules-engine.md).
#[cfg(feature = "rules")]
pub mod rules;
#[path = "actor_net/link.rs"]
pub mod actor_net_link;
