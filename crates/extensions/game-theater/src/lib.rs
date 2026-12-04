//! Theater's side of our additions to the game: the film recorder and player, the playback
//! screens and HUD, and the Forge monitor's film. It sits above `game-core`, `game-rules`
//! and `game-forge` and below `game`, which re-exports it.
//!
//! The other crates' modules answer to `crate::x` here through private globs, so a Theater
//! module names them as it did inside `game`.
#![recursion_limit = "256"]

use game_core::*;
use game_forge::*;
use game_rules::*;

pub mod theater;
pub mod theater_ui;
